const assert = require('node:assert/strict')
const { test } = require('node:test')
const { analyzeManuscriptContinuity, ManuscriptSession } = require('../../index.js')

const archive = 'At noon, Inez remained inside the archive with the ledgers.'
const clerk = 'The clerk brought her a lamp and went home.'
const roof = 'At that same moment, Inez stood on the courthouse roof two miles away.'
const manuscript = (scenes = [archive, clerk, roof]) => ({ documentId: 'screening',
  scenes: scenes.map((text, i) => ({ id: `s${i}`, text })), configuration: { rules: ['NL-NARRATIVE-DEPENDENCY'] } })
const options = { model: 'contract-test', strategy: 'screened' }

const answer = (token, logprob = -0.01) => ({ choices: [{ finish_reason: 'length', message: { content: token },
  logprobs: { content: [{ token, logprob, top_logprobs: [{ token, logprob },
    { token: token === 'Yes' ? 'No' : 'Yes', logprob: -20 }] }] } }] })

// Answers each screening question from the passage numbers it names; `conflict` is the contradictory pair.
function scripted(conflict, requests = [], kind = 'A', context = 0) {
  return async request => {
    requests.push(request)
    const content = request.messages[1].content
    const question = content.slice(content.lastIndexOf('\n\nSentence [') + 2)
    const named = [...question.matchAll(/^Sentence \[(\d+)\]/gmu)].map(m => Number(m[1]))
    const pair = named.length >= 2 && named.every(n => conflict.includes(n))
    if (question.includes('describe the same moment')) return answer(named[2] === context ? 'Yes' : 'No')
    if (question.includes('Which other sentence')) return answer(String(conflict.find(n => n !== named[0]) ?? 1))
    if (question.includes('What do they disagree about')) return answer(kind)
    if (question.includes('Can both sentences be true')) return answer(pair ? 'No' : 'Yes')
    if (named.length === 2) return answer(pair ? 'Yes' : 'No')
    return answer(conflict.includes(named[0]) ? 'Yes' : 'No')
  }
}

test('screening reports a verified contradiction with both passages through the native reasoner', async () => {
  const requests = []
  const result = await analyzeManuscriptContinuity(manuscript(), scripted([1, 3], requests, 'A', 2), options)
  assert.equal(result.trace.strategy, 'screened')
  assert.equal(result.trace.outcome, 'finding_emitted')
  assert.equal(result.trace.findings.length, 1)
  const [finding] = result.trace.findings
  assert.equal(finding.ruleId, 'NL-NARRATIVE-DEPENDENCY')
  assert.deepEqual(new Set(finding.evidence.map(e => e.sceneId)), new Set(['s0', 's1', 's2']))
  assert.equal(finding.evidence.find(e => e.sceneId === 's1').quote, clerk)
  const admitted = result.trace.pairs.filter(p => p.outcome === 'admitted')
  assert.equal(admitted.length, 1)
  assert.equal(admitted[0].kind, 'presence')
  assert.ok(requests.every(r => r.logprobs === true && r.max_tokens <= 6 && r.messages[1].content.includes(archive)))
})

test('each passage supports at most one screened finding', async () => {
  const result = await analyzeManuscriptContinuity(manuscript(), scripted([1, 2, 3]), options)
  assert.equal(result.trace.findings.length, 1)
  const outcomes = result.trace.pairs.map(p => p.outcome)
  assert.equal(outcomes.filter(o => o === 'admitted').length, 1)
  assert.ok(outcomes.includes('duplicate_pair'))
})

test('screening abstains below the threshold, outside its domains, and when no sentence conflicts', async () => {
  const strict = await analyzeManuscriptContinuity(manuscript(), scripted([1, 3]), { ...options, threshold: 12 })
  assert.equal(strict.trace.findings.length, 0)
  assert.equal(strict.trace.outcome, 'unsupported_assumptions')
  assert.ok(strict.trace.pairs.every(p => p.outcome === 'below_threshold'))
  const other = await analyzeManuscriptContinuity(manuscript(), scripted([1, 3], [], 'D'), options)
  assert.equal(other.trace.findings.length, 0)
  assert.equal(other.trace.pairs.filter(p => p.outcome === 'outside_domains').length, 1)
  const quiet = await analyzeManuscriptContinuity(manuscript(), scripted([]), options)
  assert.equal(quiet.trace.findings.length, 0)
  assert.ok(quiet.trace.pairs.every(p => p.outcome !== 'admitted'))
})

test('screening requires token log probabilities and validates its options', async () => {
  const plain = async () => ({ choices: [{ finish_reason: 'stop', message: { content: 'Yes' } }] })
  await assert.rejects(analyzeManuscriptContinuity(manuscript(), plain, options), /top_logprobs/)
  await assert.rejects(analyzeManuscriptContinuity(manuscript(), scripted([1, 3]), { ...options, threshold: Infinity }),
    /Invalid continuity threshold/)
  await assert.rejects(analyzeManuscriptContinuity(manuscript(), scripted([1, 3]), { model: 'm', threshold: 1 }),
    /Invalid continuity threshold/)
  await assert.rejects(analyzeManuscriptContinuity(manuscript(), scripted([1, 3]), { ...options, witnessPairs: [{ a: 1, b: 3 }] }),
    /witness pairs/)
})

test('an edit that removes the conflict clears the screened finding', async () => {
  const session = new ManuscriptSession()
  const book = manuscript()
  const initial = await session.analyzeContinuity(await session.submit(book), scripted([1, 3]), options)
  assert.equal(initial.trace.findings.length, 1)
  const edit = await session.update(initial.revision, { kind: 'replace', scene: { id: 's2', text: 'That evening, Inez walked home.' } })
  assert.ok(edit.removed.includes(initial.trace.findings[0].fingerprint))
  const resolved = await session.analyzeContinuity(edit.revision, scripted([]), options)
  assert.equal(resolved.trace.findings.length, 0)
})
