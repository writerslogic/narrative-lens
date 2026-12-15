const { createHash } = require('node:crypto')

// Calibrated on the fresh2 development split with qwen3:4b-instruct (Q4_K_M). Scores are log10 odds of Yes.
const DEFAULT_THRESHOLD = -5
const MIN_WORDS = 3
const PARTNERS = 2
const CONTEXT_THRESHOLD = -6
const SYSTEM = 'You check the continuity of fiction. Judge only what the story states. People may lie, guess, imagine or ' +
  'be mistaken, and situations change over time: neither is a contradiction.'
const say = (n, text) => `Sentence [${n}] says: "${text}"\n`
const questions = {
  screen: (a, x) => say(a, x) +
    `Is sentence [${a}] contradicted by another sentence of this story, so that both cannot be true? Answer Yes or No.`,
  partner: (a, x) => say(a, x) +
    `Which other sentence of this story most directly contradicts sentence [${a}]? Answer with its number only.`,
  contradiction: (a, x, b, y) => say(a, x) + say(b, y) +
    'Do these two sentences contradict each other, so that both cannot be true in this story? Answer Yes or No.',
  exclusion: (a, x, b, y) => say(b, y) + say(a, x) +
    'Is it impossible for both of these sentences to be true in this story? Answer Yes or No.',
  compatibility: (a, x, b, y) => say(a, x) + say(b, y) +
    'Can both sentences be true in this story, for example because time passes between them, or they concern ' +
    'different things, or one is only what someone says or believes? Answer Yes or No.',
  context: (a, x, b, y, c, z) => say(a, x) + say(b, y) + say(c, z) +
    `Does sentence [${c}] help show that sentences [${a}] and [${b}] describe the same moment, or that both cannot ` +
    'hold? Answer Yes or No.',
  kind: (a, x, b, y) => say(a, x) + say(b, y) +
    'These sentences conflict. What do they disagree about? A: where a person or thing is. B: who has, holds, carries ' +
    'or wears an object, or whether it still exists. C: what a character knows, has heard, has seen or remembers. ' +
    'D: something else. Answer with the letter only.',
}
const kinds = { A: 'presence', B: 'custody', C: 'access', D: 'other' }
const MAX_CACHED_BYTES = 1024 * 1024
const MAX_CACHED = 4096

class InvalidLogprobs extends TypeError {}

function topTokens(response) {
  const choice = response?.choices?.[0]
  const first = choice?.logprobs?.content?.[0]
  if (!Array.isArray(first?.top_logprobs)) {
    throw new InvalidLogprobs('Screened continuity requires top_logprobs for the first answer token; disable model reasoning in the provider')
  }
  return [{ token: first.token, logprob: first.logprob }, ...first.top_logprobs]
    .filter(t => typeof t?.token === 'string' && Number.isFinite(t.logprob))
}

// Log10 odds of the first answer token among the given options, or null when no option is ranked.
function odds(tokens, yes, no) {
  const mass = { yes: 0, no: 0 }
  const seen = new Set()
  for (const { token, logprob } of tokens) {
    if (seen.has(token)) continue
    seen.add(token)
    const word = token.trim().toLowerCase()
    if (word === yes) mass.yes += Math.exp(logprob)
    else if (word === no) mass.no += Math.exp(logprob)
  }
  if (!mass.yes && !mass.no) return null
  return Math.log10(Math.max(mass.yes, 1e-12) / Math.max(mass.no, 1e-12))
}

function letter(tokens) {
  let best = null
  for (const { token, logprob } of tokens) {
    const word = token.trim().replace(/[).:]$/u, '').toUpperCase()
    if (kinds[word] && (!best || logprob > best.logprob)) best = { word, logprob }
  }
  return best && kinds[best.word]
}

function remember(cache, key, value) {
  if (!cache) return
  const bytes = 2 * key.length + 64
  while (cache.bytes + bytes > MAX_CACHED_BYTES || cache.entries.size >= MAX_CACHED) {
    const oldest = cache.entries.keys().next().value
    cache.bytes -= cache.entries.get(oldest).bytes
    cache.entries.delete(oldest)
  }
  cache.entries.set(key, { content: JSON.stringify(value), bytes })
  cache.bytes += bytes
}

function client(provider, model, signal, trace, cache, limit) {
  return async (stage, story, question, maxTokens = 1) => {
    const content = `${story}\n\n${question}`
    if (Buffer.byteLength(content) > limit) {
      trace.filters.model_input_budget = (trace.filters.model_input_budget ?? 0) + 1
      return null
    }
    signal.throwIfAborted()
    const request = { model, temperature: 0, max_tokens: maxTokens, logprobs: true, top_logprobs: 10,
      messages: [{ role: 'system', content: SYSTEM }, { role: 'user', content }] }
    const key = cache && createHash('sha256').update(JSON.stringify(request)).digest('hex')
    const previous = cache?.entries.get(key)
    if (previous) {
      cache.entries.delete(key)
      cache.entries.set(key, previous)
      trace.models.push({ stage, ms: 0, invalid: false, cacheHit: true })
      return JSON.parse(previous.content)
    }
    const started = performance.now()
    let response
    try {
      response = await provider(request, { signal })
    } catch (error) {
      signal.throwIfAborted()
      throw error
    }
    signal.throwIfAborted()
    const ms = performance.now() - started
    const tokens = topTokens(response)
    const text = response.choices[0].message?.content
    const value = { tokens, text: typeof text === 'string' ? text.slice(0, 64) : '' }
    trace.models.push({ stage, ms, invalid: false })
    remember(cache, key, value)
    return value
  }
}

function invalid(trace, stage) {
  trace.models.at(-1).invalid = true
  trace.filters[`invalid_${stage}`] = (trace.filters[`invalid_${stage}`] ?? 0) + 1
}

const words = text => text.match(/[\p{L}\p{N}]+/gu)?.length ?? 0

function windows(source, fraction = 0.60) {
  const ranges = []
  const limit = Math.floor(source.modelInputBytes * fraction)
  let size = 0
  let from = 1
  for (const [i, p] of source.passages.entries()) {
    const bytes = p.span[1] - p.span[0] + 10
    if (size + bytes > limit) {
      if (from <= i) ranges.push([from, i])
      from = i + 1
      size = 0
    }
    size += bytes
  }
  if (from <= source.passages.length) ranges.push([from, source.passages.length])
  return ranges
}

function label(text) {
  const flat = text.replace(/\s+/gu, ' ').trim()
  if (flat.length <= 120) return flat
  const cut = flat.slice(0, 120)
  return cut.slice(0, Math.max(cut.lastIndexOf(' '), 60)) + '…'
}

// Screens each sentence for a conflict with the rest of its window, finds and verifies its partner, and
// lowers a verified pair to two opposing statements that the native reasoner reports.
async function screen(source, provider, model, signal, cache, threshold = DEFAULT_THRESHOLD) {
  const { passages } = source
  const statements = []
  const relations = []
  const contexts = []
  const text = n => passages[n - 1].text.replace(/\s+/gu, ' ').trim()
  const trace = { strategy: 'screened', threshold, passages, observations: source.hints, pairs: [], filters: {},
    models: [], omittedScenes: source.omittedScenes, omittedHints: source.omittedHints, graphRuns: source.graphRuns,
    graphMs: source.graphMs, sourceMs: source.sourceMs, projectionMs: 0, retrieval: { windows: [] } }
  const started = performance.now()
  const ask = client(provider, model, signal, trace, cache, source.modelInputBytes)
  const yes = async (stage, story, question) => {
    const answer = await ask(stage, story, question)
    if (!answer) return null
    const value = odds(answer.tokens, 'yes', 'no')
    if (value === null) invalid(trace, stage)
    return value
  }
  const supported = []
  for (const [lo, hi] of windows(source)) {
    trace.retrieval.windows.push([lo, hi])
    const story = passages.slice(lo - 1, hi).map((p, i) => `[${lo + i}] ${p.text.replace(/\s+/gu, ' ').trim()}`).join('\n')
    const eligible = []
    for (let n = lo; n <= hi; n++) if (words(passages[n - 1].text) >= MIN_WORDS) eligible.push(n)
    if (eligible.length < 2) continue
    const scores = new Map()
    for (const n of eligible) {
      const value = await yes('screen', story, questions.screen(n, text(n)))
      if (value !== null) scores.set(n, value)
    }
    const ranked = [...scores].sort((x, y) => y[1] - x[1]).map(([n]) => n)
    for (const a of ranked.slice(0, Math.max(3, Math.ceil(eligible.length / 10)))) {
      const partners = new Set(ranked.filter(n => n !== a).slice(0, 3))
      const named = await ask('partner', story, questions.partner(a, text(a)), 6)
      const b = Number(/\d+/u.exec(named?.text ?? '')?.[0])
      if (eligible.includes(b) && b !== a) partners.add(b)
      const checked = []
      const consider = async b => {
        const contradiction = await yes('pair', story, questions.contradiction(a, text(a), b, text(b)))
        if (contradiction !== null) checked.push({ a, b, screen: scores.get(a), contradiction })
      }
      const verify = async pair => {
        const args = [pair.a, text(pair.a), pair.b, text(pair.b)]
        pair.exclusion = await yes('pair', story, questions.exclusion(...args))
        pair.compatibility = await yes('pair', story, questions.compatibility(...args))
        pair.score = [pair.contradiction, pair.exclusion, pair.compatibility].includes(null) ? null :
          Math.min(pair.contradiction, pair.exclusion, -pair.compatibility)
        return pair
      }
      for (const b of partners) await consider(b)
      const verified = []
      for (const pair of checked.sort((x, y) => y.contradiction - x.contradiction).slice(0, PARTNERS)) {
        verified.push(await verify(pair))
      }
      // A screened sentence with a supported conflict gets its opposing passage from the whole window.
      if (verified.some(p => p.score !== null && p.score >= threshold)) {
        const tried = new Set(checked.map(p => p.b))
        const before = checked.length
        for (const b of eligible) if (b !== a && !tried.has(b)) await consider(b)
        for (const pair of checked.slice(before).sort((x, y) => y.contradiction - x.contradiction).slice(0, PARTNERS)) {
          pair.refined = true
          verified.push(await verify(pair))
        }
      }
      for (const pair of verified) {
        trace.pairs.push(pair)
        if (pair.score === null) pair.outcome = 'invalid_model_output'
        else if (pair.score < threshold) pair.outcome = 'below_threshold'
        else {
          Object.assign(pair, { story, lo, hi })
          supported.push(pair)
        }
      }
    }
  }
  // Each passage supports at most one finding, from its strongest pair.
  const used = new Set()
  const admitted = []
  for (const pair of supported.sort((x, y) => y.score - x.score)) {
    if (used.has(pair.a) || used.has(pair.b)) {
      pair.outcome = 'duplicate_pair'
      delete pair.story
    } else {
      used.add(pair.a)
      used.add(pair.b)
      admitted.push(pair)
    }
  }
  for (const pair of admitted) {
    const { a, b, story, lo, hi } = pair
    delete pair.story
    delete pair.lo
    delete pair.hi
    const answer = await ask('kind', story, questions.kind(a, text(a), b, text(b)))
    pair.kind = answer && letter(answer.tokens)
    if (answer && !pair.kind) invalid(trace, 'kind')
    if (pair.kind !== 'presence' && pair.kind !== 'custody' && pair.kind !== 'access') {
      pair.outcome = 'outside_domains'
      continue
    }
    // The screened passage `a` denies what its partner `b` states.
    const id = `screened/${a}/${b}`
    const fact = { role: pair.kind, actor: `continuity/${a}/${b}`, thread: label(passages[b - 1].text), value: true }
    const scope = { kind: 'narrated', viewpoint: null }
    const A = passages[a - 1].span
    const B = passages[b - 1].span
    statements.push({ id: `${id}/stated`, span: B, trigger: B, fact, semantics: { scope }, premises: [] },
      { id: `${id}/denied`, span: A, trigger: A, fact: { ...fact, value: false }, semantics: { scope }, premises: [] })
    relations.push({ id: `${id}/during`, kind: 'during', from: `${id}/stated`, to: `${id}/denied`, cue: A })
    pair.outcome = 'admitted'
    pair.admitted = { statements: [`${id}/stated`, `${id}/denied`], relations: [`${id}/during`] }
    // The strongest remaining sentence of the window is cited as context for the timing or exclusivity.
    let context = null
    for (let c = lo; c <= hi; c++) {
      if (c === a || c === b || words(passages[c - 1].text) < MIN_WORDS) continue
      const value = await yes('context', story, questions.context(a, text(a), b, text(b), c, text(c)))
      if (value !== null && value >= CONTEXT_THRESHOLD && (!context || value > context.value)) context = { c, value }
    }
    if (context) {
      pair.contextPassage = context.c
      contexts.push({ relationId: `${id}/during`, span: passages[context.c - 1].span })
    }
  }
  trace.modelMs = trace.models.some(m => !m.cacheHit) ? trace.models.reduce((ms, m) => ms + m.ms, 0) : null
  trace.projectionMs = Math.max(0, performance.now() - started - (trace.modelMs ?? 0))
  trace.admitted = { statements, relations, ...(contexts.length ? { contexts } : {}) }
  trace.outcome = statements.length ? 'admitted' : trace.models.some(m => m.invalid) && !trace.pairs.length ?
    'invalid_model_output' : trace.pairs.length ? 'unsupported_assumptions' : 'no_eligible_pairs'
  return { evidence: { source: source.source, statements, relations }, trace, contexts }
}

module.exports = { screen, DEFAULT_THRESHOLD, InvalidLogprobs }
