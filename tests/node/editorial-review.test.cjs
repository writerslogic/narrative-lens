const test = require('node:test')
const assert = require('node:assert/strict')

test('a local continuity review credits a finding only with both claims and its timing cue', async () => {
  const { prepare } = await import('../../benchmarks/editorial-review.mjs')
  const ruleId = 'NL-NARRATIVE-DEPENDENCY'
  const sceneId = 'archive'
  const manuscript = { documentId: 'location', configuration: { rules: [ruleId] }, scenes: [{
    id: sceneId, text: 'At noon, Inez was in the archive. At the same instant, Inez was not in the archive.',
  }] }
  const passages = [
    { sceneId, quote: 'Inez was in the archive' },
    { sceneId, quote: 'Inez was not in the archive' },
    { sceneId, quote: 'At the same instant' },
  ]
  const { key } = await prepare({ continuity: true, developmentHashes: [], works: [
    { manuscript, issues: [{ id: 'location', ruleId, passages }] },
  ] })
  assert.deepEqual(key.notes.map(n => n.matches), [['location']])
})

test('independent reviews include missed issues, controls and evidence quality', async () => {
  const { prepare, score } = await import('../../benchmarks/editorial-review.mjs')
  const ruleId = 'NL-GRAMMAR-REPETITION'
  const work = (documentId, text, issues) => ({
    manuscript: { documentId, scenes: [{ id: 'one', text }], configuration: { rules: [ruleId] } }, issues,
  })
  const works = [
    work('first', '🌊 Mira walked walked home. Mira had had enough.', [
      { id: 'duplicate', ruleId, passages: [{ sceneId: 'one', quote: 'walked', utf16Start: 15 }] },
      { id: 'elsewhere', ruleId, passages: [{ sceneId: 'one', quote: 'Mira had' }] },
    ]),
    work('second', 'Please, please listen.', []),
  ]
  const gate = { minWorks: 1, minControls: 1, minIssues: 2, minUsefulRate: 1, minRecall: 0.5, maxHarmRate: 0 }
  const { key, packet } = await prepare({ works, gate, developmentHashes: [], maxNotes: 1, stage: 'copyedit' })
  assert.equal(packet.notes.length, 1)
  assert.equal(packet.notes[0].passages[0].sceneId, 'one')
  assert.equal(packet.notes[0].ruleId, undefined)
  assert.equal(packet.manuscripts[0].issues, undefined)
  const ratings = ['first-editor', 'second-editor'].map(reviewer => ({ reviewer, stage: packet.stage,
    notes: packet.notes.map(({ id }) => ({ id, verdict: 'useful', justified: true, actionable: true, harmful: false })) }))
  const result = score(key, ratings)
  assert.equal(result.usefulRate, 1)
  assert.equal(result.byRule[ruleId].groundedRecall, 0.5)
  assert.equal(result.byRule[ruleId].defaultCandidate, true)
  const conflict = structuredClone(key)
  conflict.notes[0].expectedConflict = true
  const unpaired = score(conflict, ratings).byRule[ruleId]
  assert.equal(unpaired.twoSidedRate, 0)
  assert.equal(unpaired.defaultCandidate, false)
  assert.equal(result.controls, 1)
  assert.equal(result.flaggedControls, 0)
  ratings[1].notes[0].verdict = 'incorrect'
  ratings[1].notes[0].harmful = true
  const disputed = score(key, ratings)
  assert.equal(disputed.disputed, 1)
  assert.equal(disputed.useful, 0)
  assert.equal(disputed.harmful, 1)
  assert.equal(disputed.harmfulFalseAlarms, 0)
  const rejected = structuredClone(ratings)
  rejected[0].notes[0].verdict = 'incorrect'
  assert.equal(score(key, rejected).harmfulFalseAlarms, 1)
  const repeated = structuredClone(works)
  repeated[0].issues[0].passages.push(...repeated[0].issues[0].passages)
  await assert.rejects(prepare({ works: repeated, developmentHashes: [] }))
  assert.equal(disputed.missed, 2)
  assert.equal(disputed.byRule[ruleId].defaultCandidate, false)
  assert.throws(() => score(key, [ratings[0], ratings[0]]))
  assert.throws(() => score(key, [ratings[0], { ...ratings[1], notes: [] }]))
  await assert.rejects(prepare({ works, developmentHashes: [key.works[0].hash] }))
})
