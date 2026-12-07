import assert from 'node:assert/strict';
import { digest, joined, sentences, words } from './corpus.mjs';
import { chronicle } from './chronicle.mjs';
import { localModelResponse, localModelTimeout } from './study-provider.mjs';

const kinds = ['knowledge', 'possession', 'location'];
const scopes = ['actual', 'testimony', 'belief', 'possible'];
const choice = (...values) => ({ type: 'string', enum: values });
const string = { type: 'string', maxLength: 96 };
const integer = { type: 'integer' };
const boolean = { type: 'boolean' };
const object = properties => ({
  type: 'object', additionalProperties: false, required: Object.keys(properties), properties,
});
const list = (items, maxItems) => ({ type: 'array', items, maxItems });
const candidateSchema = object({ candidates: list(object({
  category: choice(...kinds), claim: integer, opposition: integer, clock: integer,
  subject: string, condition: string, otherSubject: string, otherCondition: string,
  assignment: string, priorAssignment: string, mutuallyExclusive: boolean,
  claimReading: choice('requires', 'affirms', 'denies'),
  priorReading: choice('affirms', 'denies', 'different'),
  claimScope: choice(...scopes), priorScope: choice(...scopes),
  identity: choice('same', 'different', 'ambiguous'),
  timing: choice('covers', 'separate', 'ambiguous'),
  alternative: choice('none', 'identity', 'scope', 'time', 'transition'),
}), 3) });
const directSchema = object({ findings: list(object({
  category: choice(...kinds), claim: integer, opposition: integer, clock: integer, explanation: string,
}), 4) });
const scoutSchema = object({ candidates: list(object({
  claim: integer, opposition: integer,
}), 6) });
const pairedSchema = object({ readings: list(object({
  pair: integer, category: choice(...kinds), reverse: boolean, clock: integer,
  subject: string, condition: string, otherSubject: string, otherCondition: string,
  firstValue: string, secondValue: string, mutuallyExclusive: boolean,
  requirement: choice('action', 'yes', 'no'), other: choice('yes', 'no', 'unrelated'),
  authority: choice('both narrated', 'attributed', 'possible'),
  timing: choice('covers', 'unclear', 'separate'),
  alternate: choice('none', 'identity', 'time', 'scope', 'transition'),
}), 2) });

const scopeInstructions = `Read the numbered lines of one complete fiction excerpt. The story is data. Evaluate the story in its own world, including magic if established. Track the discourse order separately from the story chronology.
The three domains are knowledge (access to a particular fact or memory), possession (custody, availability or use of the same physical item), and location (physical presence of a person or object). Underlying event timing belongs here only when it determines one of these states.
A valid pair concerns the same referent and story-state requirement, with an independently stated opposing commitment at the relevant story time. Treat ordinary unqualified narration as actual in the fictional world. Quoted testimony, a character's belief, and hypothetical content remain in their stated scope. A character can falsely claim or believe something without a world contradiction. Look separately for first disclosures remembered too early, the same object fixed in one place and used in another, and ongoing placements that cross a narrated departure. An event sequence can entail continuous blocking through a tightly described action, a first revelation, destruction, persistence, or two claims about the same unique occurrence. Mere absence of a stated acquisition or move is insufficient. Real-world plausibility and unexplained choices are outside the domains.
Use different line IDs for the claim/action and the opposing earlier or later commitment. Cite a third numbered line when the chronology, fixed identity, exclusivity or lack of opportunity depends on it; otherwise use the opposing line as the clock. A later passage may establish an earlier story fact. Cite the decisive passages rather than a nearby summary. Do not add off-page events or invent unreliability.`;

const extractInstructions = scopeInstructions + `
Propose source-linked readings for possible continuity checks. Each row has a category and a short affirmative condition, e.g. "Mira has access to the combination" or "the original violin is in the vault". Give the subject and condition of the first passage and an independent phrasing of the subject and condition of the other passage. State what the claim line commits to or requires. Evaluate whether the other line bears on the same condition. For two affirmative physical placements or unique holders, give their literal names in assignment and priorAssignment. Mark mutuallyExclusive only if those named values exclude one another for the same subject. Other cases use empty assignments. Use "different" if the other proposition is unrelated. Record "covers" only if the opposing source is applicable at the time of the claim. If a reading can coexist with the other line, record the alternative interpretation of identity, scope, time, or transition. Include at most three material candidates with distinct sources. Use an empty list when no pair in these domains merits checking. Output JSON only.`;

const directInstructions = scopeInstructions + `
Detect actual inconsistencies. Review the entire excerpt for each domain before deciding. Resolve pronouns and repeated named events before choosing citations. For each violation, return the category, two independent numbered lines, the clock, and a short explanation of the conflicting commitments. One source must rule out what the other explicitly states or demonstrably requires. Return an empty list if there is no such pair. Output JSON only.`;

const scoutInstructions = `You are looking for passages to cross-check in raw fiction. Read the entire numbered story. Return pairs of line numbers giving the best candidate conflicts in three domains. Look for someone acting on information they could not yet know, handling a specific object they did not have, or being somewhere the story rules out. A physical object in two incompatible places qualifies. First acquisition or revelation can be told in a later passage. Compare paraphrases, pronouns, and scene order. Seek the two independent lines that carry the conflicting requirements. We will test alternative readings later. Return up to six candidates, with the interesting action or claim first and its best opposing line second. For a story with no relevant pair, return an empty list. JSON only.`;
const chronicleInstructions = `These numbered observations are selected from one narrative in discourse order. The omitted parts are unknown here. Seek two independent lines with opposing commitments about what a character knows, who has an item, or where someone or something is. Search both backward and forward for each actor or item. A denial of experience conflicts with a memory of it, a continuous absence conflicts with physical use, and a completed departure conflicts with still being there in the same episode. Those examples use different words for opposing states. Choose at most six plausible pairs to investigate in the full story. Use the actual line numbers. An empty list means no useful pair. Return JSON only.`;

const pairInstructions = `Given proposed evidence pairs from one work of fiction, read Source A and Source B of each pair separately. Other numbered lines clarify who or when. They cannot substitute for claims in Source A or Source B. Return at most two readings for pairs that commit to apparently incompatible states of the same subject.
category: knowledge for a character's information, memory, or a substantive fact that could not have reached them; possession for access to or handling of an item; location for physical presence at a place.
By default the second line of a pair is the claim/action; reverse=true uses the first line as the claim/action. Name the subject and give a short affirmative condition in plain English, e.g. "Mira has the brass key". Independently name the subject and express the relevant condition of the other line in its words. Use up to 8 words per condition. Mark the claim as yes, no, or action (would require the condition to hold). Mark the other line as yes, no, or unrelated to that condition. Contradictory claims may use different words.
Only use "both narrated" for actual story-world evidence. A statement made, believed, or imagined by a character is an attributed or possible account unless the narration independently commits to it.
For location or custody, name each source's actual place or exclusive holder in firstValue and secondValue (claim first, opposing source second). Use mutuallyExclusive=true only for two physically incompatible placements or exclusive holders of the same person or object. A room within a building, shared custody, and going somewhere at different times allow both descriptions. Use empty values for other cases. Two incompatible assignments can both be affirmative.
Use "covers" only when the other line commits to its state during the same story instant or a continuous stretch containing the action, or both are about the same unique event. Identify the number of a line that licenses this temporal alignment. If a real transition, repeat event, different referent, or uncertainty leaves the lines compatible, mark that possibility; a general gap with no temporal commitment is unclear.
Example: the heroine never left until dawn, and the heroine walked in the neighboring town during that night. The condition that she could be in the neighboring town during the night is denied by the earlier narration; location, covers. A different town in a later chapter is separate. A rival saying they saw her there is attributed. If there is no material candidate, return {"readings":[]}.`;
const verifierInstructions = scopeInstructions + `
Audit proposed evidence from another reader. The first number of each proposal is the action or placement to check. The second is a suggested opposing source. Read both verbatim and inspect the entire account for earlier and later commitments. You may move either citation by one line to reach its decisive clause. A proposal is frequently wrong.
Use the condition that the claim states or necessarily requires. For example, "Ada has prior access to the combination" is required by an action explicitly done from memory. A narrated denial of such access is a priorReading of denies. Give the other source's own short state description in otherCondition. If the proposed opposition merely describes another fact, a related object, or a later ordinary state, use different or separate. Two affirmative claims about the location of one physical object are location, even if the object is also owned. Give their literal locations in assignment and priorAssignment. If one holder has the same object to the exclusion of another, the domain is possession. Mark mutuallyExclusive only for genuine non-overlapping assignments.
Do not preserve a proposed warning based on a different subject, a possibility, a repeated event, a stated intervening change, or a compatible sequence. A line that somebody later recalls an earlier experience can require previous access. Give a clock line that ties the two commitments to the same time, continuous episode, or same unique occurrence. If the timing is unsettled use ambiguous. Put an alternative interpretation on record if one can survive the evidence. Return up to three source-linked readings. Use an empty list when the candidate pairs fail the evidence checks. Output JSON only.`;

export function sourceLines(work, graph) {
  const starts = new Map();
  let cursor = 0;
  for (const scene of work.scenes) {
    starts.set(scene.id, [cursor, scene.text]);
    cursor += Buffer.byteLength(scene.text) + 2;
  }
  return sentences(work.scenes).map((row, i) => {
    const [offset, text] = starts.get(row.scene);
    const start = offset + Buffer.byteLength(text.slice(0, row.start));
    const span = [start, start + Buffer.byteLength(row.text)];
    const anchors = graph?.statements.filter(s => {
      const [a, b] = s.trigger ?? s.span;
      return a < span[1] && b > span[0];
    }) ?? [];
    return { ...row, i: i + 1, span, anchors };
  });
}

function promptText(lines, useGraph) {
  return lines.map(line => {
    const facts = line.anchors.filter(a => a.fact.actor && a.trigger).slice(0, 2)
      .map(a => a.fact.actor).filter((a, i, all) => all.indexOf(a) === i);
    return `${line.i}${useGraph && facts.length ? ' [' + facts.join(', ') + ']' : ''} ${line.text}`;
  }).join('\n');
}

export function reviewPairs(row, budget = 4) {
  if (!row) return [];
  const weight = p => p.score * (0.5 + 0.5 * Math.max(p.nliA, p.nliB))
    + 0.4 * Math.sqrt(p.nliA * p.nliB) + 0.4 * Number(p.fixed);
  return row.pairs.filter(p => Math.max(p.nliA, p.nliB) >= 0.15)
    .sort((a, b) => weight(b) - weight(a) || b.score - a.score).slice(0, budget);
}

export function proposedPairs(result, lines) {
  const seen = new Set();
  return (result?.candidates ?? result?.findings ?? []).flatMap(({ claim, opposition, clock }) => {
    if (!lines[claim - 1] || !lines[opposition - 1] || claim === opposition) return [];
    const a = Math.min(claim, opposition);
    const b = Math.max(claim, opposition);
    const key = a + ':' + b;
    if (seen.has(key)) return [];
    seen.add(key);
    return [{ a, b, clock, claim, opposition }];
  });
}

export function mergePairs(primary, secondary, count = 5) {
  const seen = new Set();
  return [...primary, ...secondary].filter(({ a, b }) => {
    const key = a + ':' + b;
    if (seen.has(key)) return false;
    seen.add(key);
    return true;
  }).slice(0, count);
}

function pairText(lines, pairs, complete) {
  const context = new Set();
  const endpoints = new Set(pairs.flatMap(p => [p.a, p.b]));
  for (const { a, b, clock } of pairs) {
    for (const i of [a - 1, a, a + 1, b - 1, b, b + 1, clock]) {
      if (lines[i - 1] && !endpoints.has(i)) context.add(i);
    }
  }
  return [
    ...pairs.map(({ a, b }, i) => `Pair ${i + 1}\nSource A (${a}): ${lines[a - 1].text}\nSource B (${b}): ${lines[b - 1].text}`),
    complete ? 'Complete narrative in discourse order:' : 'Additional context:',
    ...(complete ? lines.map(({ i, text }) => `${i} ${text}`)
      : [...context].sort((a, b) => a - b).map(i => `${i} ${lines[i - 1].text}`)),
  ].join('\n');
}

function verificationText(lines, pairs) {
  return [
    ...pairs.map(({ claim, opposition }) => `Check ${claim} against ${opposition}\n` +
      `Claim ${claim}: ${lines[claim - 1].text}\nOpposition ${opposition}: ${lines[opposition - 1].text}`),
    'Complete narrative:',
    promptText(lines, true),
  ].join('\n');
}

function pairReadings(result, pairs) {
  if (!Array.isArray(result?.readings)) return null;
  return { candidates: result.readings.flatMap(r => {
    const pair = pairs[r.pair - 1];
    if (!pair) return [];
    const [claim, opposition] = r.reverse ? [pair.a, pair.b] : [pair.b, pair.a];
    const senses = { action: 'requires', yes: 'affirms', no: 'denies', unrelated: 'different' };
    const scope = r.authority === 'both narrated' ? 'actual'
      : r.authority === 'attributed' ? 'testimony' : 'possible';
    const allowedClock = [pair.a - 1, pair.a, pair.a + 1, pair.b - 1, pair.b, pair.b + 1, pair.clock];
    return [{ category: r.category, claim, opposition, clock: allowedClock.includes(r.clock) ? r.clock : opposition,
      subject: r.subject, condition: r.condition, claimReading: senses[r.requirement], priorReading: senses[r.other],
      otherSubject: r.otherSubject, otherCondition: r.otherCondition,
      assignment: r.firstValue, priorAssignment: r.secondValue, mutuallyExclusive: r.mutuallyExclusive,
      claimScope: scope, priorScope: scope, identity: r.alternate === 'identity' ? 'ambiguous' : 'same',
      timing: allowedClock.includes(r.clock) ? r.timing : 'ambiguous', alternative: r.alternate }];
  }) };
}

export async function ask(port, work, lines, mode, pairs = [], model, boundedLocal = false) {
  const horde = port === 'horde';
  const local = !horde && boundedLocal;
  assert.ok(horde ? model === 'Qwen/Qwen3.8-Flash-Next'
    : Number.isInteger(port) && port >= 1024 && port <= 65535);
  const verify = mode === 'verified';
  const paired = mode === 'paired';
  const scout = mode === 'scout' || mode === 'chronicle';
  if ((paired || verify) && !pairs.length) return { result: { candidates: [] }, ms: 0, finish: 'no_pairs' };
  const direct = mode === 'direct' || mode === 'pair-direct';
  if (mode === 'pair-direct' && !pairs.length) return { result: { findings: [] }, ms: 0, finish: 'no_pairs' };
  const options = scout ? [mode === 'chronicle' ? chronicleInstructions : scoutInstructions, scoutSchema]
    : verify ? [verifierInstructions, candidateSchema] : paired ? [pairInstructions, pairedSchema]
    : direct ? [directInstructions, directSchema] : [extractInstructions, candidateSchema];
  const start = performance.now();
  const url = horde ? 'https://oai.aihorde.net/v1/chat/completions' : `http://127.0.0.1:${port}/v1/chat/completions`;
  const tokenLimit = scout ? 220 : paired ? 384 : 896;
  const request = {
    method: 'POST',
    headers: { 'content-type': 'application/json', ...(horde ? { 'X-Title': 'Narrative Lens public corpus study' } : {}) },
    body: JSON.stringify({
      ...(horde ? { model, reasoning_effort: 'medium', horde: { include_reasoning: false, context_fit: 'grow' } } : {}),
      temperature: 0, seed: 20261202, max_tokens: horde ? 1280 : tokenLimit, stream: false,
      response_format: { type: 'json_schema', json_schema: {
        name: mode === 'direct' ? 'findings' : 'readings', strict: true, schema: options[1],
      } },
      messages: [
        { role: 'system', content: options[0] },
        { role: 'user', content: verify ? verificationText(lines, pairs) : paired || mode === 'pair-direct'
          ? pairText(lines, pairs, false)
          : promptText(mode === 'chronicle' ? chronicle(lines) : lines, mode === 'extract' || scout) },
      ],
    }),
    signal: AbortSignal.timeout(horde ? 240000 : local ? localModelTimeout() : 300000),
  };
  let response;
  try {
    response = await (local ? localModelResponse(url, request) : fetch(url, request));
  } catch (error) {
    if (!local) throw error;
    return { result: null, ms: performance.now() - start, finish: 'transport_failure' };
  }
  if (horde && response.status === 429) {
    const seconds = Number(response.headers.get('retry-after') ?? 15);
    if (Number.isFinite(seconds) && seconds <= 60) {
      await response.body?.cancel();
      await new Promise(resolve => setTimeout(resolve, Math.max(5, seconds) * 1000));
      response = await fetch(url, request);
    }
  }
  if (!response.ok && horde) {
    const error = await response.json().catch(() => null);
    throw new Error(`Anonymous Horde HTTP ${response.status} (${error?.error?.code ?? 'unavailable'}) for ${work.id}`);
  }
  if (!response.ok && local) return { result: null, ms: performance.now() - start, finish: 'http_error', status: response.status };
  assert.ok(response.ok, `local inference HTTP ${response.status} for ${work.id}`);
  const output = await response.json().catch(error => {
    if (!local) throw error;
    return {};
  });
  if (horde) assert.equal(output.model, model);
  let result;
  try {
    result = JSON.parse(output.choices[0].message.content);
  } catch {
    result = null;
  }
  if (verify && result) {
    result.candidates = result.candidates.filter(r => pairs.some(p =>
      Math.abs(p.claim - r.claim) <= 1 && Math.abs(p.opposition - r.opposition) <= 1 ||
      Math.abs(p.opposition - r.claim) <= 1 && Math.abs(p.claim - r.opposition) <= 1));
  }
  return { result: paired ? pairReadings(result, pairs) : result,
    tokens: output.usage, ms: performance.now() - start,
    finish: output.choices?.[0]?.finish_reason };
}

const roles = { knowledge: 'access', possession: 'custody', location: 'presence' };
const predicates = {
  access: /\b(?:access to|aware|disclos\w*|discover\w*|experience\w*|forg\w*|hear\w*|heard|informed|knew|know\w*|learn\w*|memor\w*|recall\w*|remember\w*|reveal\w*|sees?|seen|saw|tell\w*|told|understood)\b/i,
  custody: /\b(?:acquir\w*|availab\w*|belong\w*|carr\w*|collect\w*|fetch\w*|gave|given|grasp\w*|had|hand\w*|has|have|held|hid\w*|hold\w*|kept|lock\w*|obtain\w*|own\w*|pocket\w*|possess\w*|retriev\w*|stol\w*|taken|took|transfer\w*|unarmed|used?)\b/i,
  presence: /\b(?:absent|afar|arriv\w*|at|beside|came|come|depart\w*|distant|far|inside|in|lay|left|near|outside|place\w*|present|reach\w*|return\w*|stay\w*|stood|travel\w*|went|within)\b/i,
};
const world = () => ({ kind: 'narrated', viewpoint: null });
const quote = () => ({ kind: 'testimony', speaker: null, listener: null });
const maybe = () => ({ kind: 'possible' });
const semantics = (reading, holder) => ({ scope: reading === 'actual' ? world()
  : reading === 'testimony' ? quote() : reading === 'belief' ? { kind: 'believed', holder } : maybe() });

function id(value) {
  return typeof value === 'string' && value.trim() && Buffer.byteLength(value) <= 256 &&
    !/[\u0000-\u001f\u007f]/u.test(value) ? value.trim() : undefined;
}

function groundedActor(actor, line) {
  const candidate = ' ' + words(line.text).join(' ') + ' ';
  return candidate.includes(' ' + actor + ' ') ||
    line.anchors.some(s => s.fact.actor?.replaceAll('_', ' ') === actor);
}

function withClockContext(source, clock, other, raw, terms) {
  if (source === clock || clock === other || source.scene !== clock.scene ||
      Math.abs(source.i - clock.i) > 1 || terms.every(term => groundedActor(term, source))) return source;
  const span = [Math.min(source.span[0], clock.span[0]), Math.max(source.span[1], clock.span[1])];
  if (span[0] < other.span[1] && other.span[0] < span[1] || span[1] - span[0] > 8192) return source;
  return { ...source, span, text: raw.subarray(...span).toString(), anchors: [...source.anchors, ...clock.anchors] };
}

export function projectReadings(work, lines, graph, readings, ablation = 'full') {
  const statements = [...graph.statements], relations = [...graph.relations];
  const raw = Buffer.from(joined(work.scenes));
  const candidates = {};
  const rejected = {};
  const reject = reason => { rejected[reason] = (rejected[reason] ?? 0) + 1; };
  const submitted = new Set();
  for (const row of readings?.candidates ?? []) {
    let anchor = lines[row.claim - 1], prior = lines[row.opposition - 1];
    const clock = lines[row.clock - 1];
    const subject = id(row.subject), thread = id(row.condition), role = roles[row.category];
    const otherSubject = id(row.otherSubject), priorThread = id(row.otherCondition);
    if (!anchor || !prior || !clock || anchor === prior || !subject || !thread || !otherSubject || !priorThread || !role ||
        !scopes.includes(row.claimScope) || !scopes.includes(row.priorScope)) {
      reject('invalid_candidate');
      continue;
    }
    if (row.identity === 'different' || row.priorReading === 'different') {
      reject('different_proposition');
      continue;
    }
    if (!predicates[role].test(thread) || !predicates[role].test(priorThread)) {
      reject('unsupported_state_projection');
      continue;
    }
    const actor = id(words(subject).join(' '));
    const priorActor = id(words(otherSubject).join(' '));
    if (!actor || !priorActor) {
      reject('invalid_subject');
      continue;
    }
    const place = id(row.assignment), priorPlace = id(row.priorAssignment);
    anchor = withClockContext(anchor, clock, prior, raw, [actor, place && words(place).join(' ')].filter(Boolean));
    prior = withClockContext(prior, clock, anchor, raw, [priorActor, priorPlace && words(priorPlace).join(' ')].filter(Boolean));
    const explicitlyDisjoint = (role === 'presence' || role === 'custody') && row.mutuallyExclusive === true
      && actor === priorActor && place && priorPlace && words(place).join(' ') !== words(priorPlace).join(' ')
      && groundedActor(actor, anchor) && groundedActor(priorActor, prior)
      && groundedActor(words(place).join(' '), anchor) && groundedActor(words(priorPlace).join(' '), prior);
    const groundedIdentity = groundedActor(actor, anchor) && groundedActor(priorActor, prior);
    const requirement = { role, actor, thread, value: row.claimReading !== 'denies',
      ...(explicitlyDisjoint ? { counterpart: place } : {}) };
    const required = row.claimReading === 'requires';
    const key = digest(JSON.stringify([anchor.scene, anchor.text, prior.scene, prior.text, role, actor, thread])).slice(0, 24);
    if (submitted.has(key)) continue;
    submitted.add(key);
    const from = 'reading/' + key + '/source';
    const to = 'reading/' + key + '/target';
    const premises = required ? [{ relation: 'prerequisite',
      fact: requirement }] : [];
    const claimFact = required ? { role: 'event', actor, thread: 'action involving ' + role, value: true }
      : requirement;
    const scope = (reading, holder, line) => {
      if (ablation === 'no_scope') return { scope: world() };
      if (reading === 'testimony') {
        const attributed = line.anchors.find(a => a.semantics?.scope.kind === 'testimony' && a.semantics.scope.speaker);
        if (attributed) return { scope: attributed.semantics.scope };
      }
      return semantics(reading, holder);
    };
    statements.push(
      { id: from, span: prior.span, fact: { role, actor: priorActor, thread: priorThread,
        ...(explicitlyDisjoint ? { counterpart: priorPlace } : {}),
        value: row.priorReading === 'affirms' }, semantics: scope(row.priorScope, otherSubject, prior) },
      { id: to, span: anchor.span, fact: claimFact, semantics: scope(row.claimScope, subject, anchor), premises },
    );
    candidates[to] = { ...row, claimSource: anchor.scene, priorSource: prior.scene,
      clockSource: clock.scene, graphAnchored: [anchor.anchors.length > 0, prior.anchors.length > 0] };
    if (row.timing === 'covers' && ablation !== 'no_time') {
      relations.push({ id: 'during/' + to, kind: 'during', from, to, cue: clock.span });
    }
    if (explicitlyDisjoint && ablation !== 'no_alignment') {
      relations.push({ id: 'exclusion/' + to, kind: 'exclusive', from, to, cue: prior.span });
    } else if (groundedIdentity && (actor !== priorActor || thread !== priorThread) && ablation !== 'no_alignment') {
      relations.push({ id: 'correspondence/' + to, kind: 'correspondence', from, to, cue: prior.span });
    }
    if (ablation !== 'single_reading' && (!groundedIdentity || row.identity === 'ambiguous' || row.alternative !== 'none')) {
      const alternative = to + '/alternative';
      const second = !groundedIdentity || row.identity === 'ambiguous' || row.alternative === 'identity'
        ? { ...claimFact, actor: 'alternative/' + digest(actor).slice(0, 20) } : claimFact;
      const other = required ? premises.map(p => ({
        ...p, fact: { ...p.fact, actor: second.actor },
      })) : [];
      const scope = row.alternative === 'scope' ? maybe() : semantics(row.claimScope, subject).scope;
      statements.push({ id: alternative, span: anchor.span, fact: second, semantics: { scope }, premises: other });
      relations.push({ id: 'alternative/' + to, kind: 'alternative', from: to, to: alternative, cue: anchor.span });
    }
  }
  return { statements, relations, candidates, rejected, sha256: digest(joined(work.scenes)) };
}

export function directFindings(lines, result) {
  return (result?.findings ?? []).map(row => ({
    category: row.category,
    sources: [row.claim, row.opposition, row.clock].flatMap((i, j) => lines[i - 1]
      ? [{ ...lines[i - 1], role: ['primary', 'conflict', 'context'][j] }] : []),
    explanation: row.explanation,
    invalid: !lines[row.claim - 1] || !lines[row.opposition - 1] || row.claim === row.opposition,
  }));
}
