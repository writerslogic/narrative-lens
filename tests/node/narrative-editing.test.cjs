const test = require('node:test')
const assert = require('node:assert/strict')
const { ManuscriptSession } = require('../../index.js')

async function draft() {
  const { drain } = await import('../../benchmarks/document-reasoning/common.mjs')
  const scenes = ['Ada learned the code.', 'Ada made her choice.', 'The door opened.'].map((text, i) => ({ id: 's' + i, text }))
  const session = new ManuscriptSession()
  let revision = await session.submit({ documentId: 'story', scenes, configuration: { rules: ['NL-NARRATIVE-DEPENDENCY'] } })
  const facts = ['knowledge', 'decision', 'event'].map((role, i) => ({ role, thread: ['code', 'enter', 'entry'][i], actor: 'ada' }))
  for (const [i, scene] of scenes.entries()) {
    const change = await session.update(revision, { kind: 'annotate', sceneId: scene.id, textRevision: 1, observations: [
      { id: 'c' + i, source: { sceneId: scene.id, utf16Start: 0, utf16End: scene.text.length, quote: scene.text },
        fact: facts[i], premises: i ? [{ relation: 'prerequisite', fact: facts[i - 1] }] : [] },
    ] })
    revision = change.revision
  }
  const { report } = await drain(session, revision)
  return { session, report, revision, drain }
}

test('a preview traces proof loss through a surviving decision and isolates edits', async () => {
  const { session, report, revision, drain } = await draft()
  const cut = { kind: 'remove', sceneId: 's0' }
  const [decision] = await session.decisions(revision)
  assert.equal(decision.truncated, false)
  const { inferences, observations } = report.narrative
  assert.equal(observations[decision.decision].fact.role, 'decision')
  assert.equal(observations[inferences[decision.grounds[0]].support[0]].source.quote, 'Ada learned the code.')
  assert.deepEqual(decision.questions, [])
  const preview = await session.previewEdit(revision, cut)
  assert.deepEqual(preview.repairScenes, { 'author/c1': 's1', 'author/c2': 's2' })
  assert.ok(preview.impacts.some(x => x.anchor === 'author/c2' && x.via === 'author/c1'))
  assert.equal(preview.repairScenes['author/c0'], undefined)
  assert.match(preview.suggestions['author/c1'], /code/u)
  assert.match(preview.suggestions['author/c2'], /door/u)
  assert.deepEqual(await session.previewEdit(revision, cut), preview)
  assert.deepEqual((await session.previewEdit(revision, { kind: 'move', sceneId: 's0', index: 0 })).impacts, [])
  const moved = await session.previewEdit(revision, { kind: 'move', sceneId: 's0', index: 2 })
  assert.equal(moved.repairScenes['author/c1'], 's1')
  await assert.rejects(session.previewEdit(revision, { kind: 'remove', sceneId: 'unknown' }))
  await assert.rejects(session.decisions(revision + 1))
  assert.deepEqual(await session.currentReport(), [revision, report])
  const change = await session.update(revision, cut)
  await assert.rejects(session.previewEdit(revision, cut))
  const edited = await drain(session, change.revision)
  const [, comparison] = await session.compareCurrent(report)
  assert.deepEqual(comparison.narrativeImpacts, preview.impacts)
  const [unsupported] = await session.decisions(change.revision)
  assert.match(unsupported.questions[0], /ada.*code/u)
  assert.equal(edited.report.narrative.inferences[unsupported.grounds[0]].status, 'unsupported')
})

test('asserted Graph resolutions inherit only a matching character’s earlier goal', async () => {
  const { drain } = await import('../../benchmarks/document-reasoning/common.mjs')
  const text = 'Anna wanted to leave. Anna decided to leave. Beth decided to leave. Anna did not decide to stay.'
  const session = new ManuscriptSession()
  const revision = await session.submit({ documentId: 'goals', scenes: [{ id: 'one', text }],
    configuration: { rules: ['NL-NARRATIVE-DEPENDENCY'] } })
  const { report: { narrative } } = await drain(session, revision)
  const actions = await session.decisions(revision)
  assert.equal(actions.length, 2)
  assert.deepEqual(actions.map(a => narrative.observations[a.decision].fact.actor), ['anna', 'beth'])
  assert.match(narrative.observations[actions[0].disclosedGoal].source.quote, /Anna wanted to leave/u)
  assert.equal(actions[0].grounds.length, 0)
  assert.match(actions[0].questions[0], /still apply/u)
  assert.equal(actions[1].disclosedGoal, null)
  assert.equal(actions[1].grounds.length, 0)
  assert.ok(actions[1].questions.some(q => q.includes('beth')))
})

test('document claims need post-cut evidence and stale extraction cannot enter a preview', async () => {
  const { attach, drain } = await import('../../benchmarks/document-reasoning/common.mjs')
  const { createHash } = require('node:crypto')
  const session = new ManuscriptSession()
  const scenes = [{ id: 'one', text: 'Lea waited.' }, { id: 'two', text: 'Lea stayed.' }]
  const base = await session.submit({ documentId: 'extracted', scenes, configuration: { rules: ['NL-NARRATIVE-DEPENDENCY'] } })
  const revision = await attach(session, base, scenes, { statements: [], relations: [] })
  const { report } = await drain(session, revision)
  const edit = { kind: 'remove', sceneId: 'one' }
  const pending = await session.previewEdit(revision, edit)
  assert.equal(pending.requiresExtraction, true)
  assert.deepEqual(pending.impacts, [])
  const evidence = { statements: [], relations: [], source: { extractionId: 'revised', sha256: '0'.repeat(64),
    scenes: (await session.narrativeSourceScenes(revision)).filter(row => row.sceneId === 'two') } }
  await assert.rejects(session.previewEdit(revision, edit, evidence))
  evidence.source.sha256 = createHash('sha256').update(scenes[1].text).digest('hex')
  assert.equal((await session.previewEdit(revision, edit, evidence)).requiresExtraction, false)
  assert.deepEqual(await session.currentReport(), [revision, report])
})

test('a cut preserves a second proof and reports the surviving witness', async () => {
  const { drain } = await import('../../benchmarks/document-reasoning/common.mjs')
  const texts = ['Anna knew the signal.', 'Anna learned the signal independently.', 'Anna chose the road.']
  const scenes = texts.map((text, i) => ({ id: 'v' + i, text }))
  const session = new ManuscriptSession()
  let revision = await session.submit({ documentId: 'alternatives', scenes,
    configuration: { rules: ['NL-NARRATIVE-DEPENDENCY'] } })
  const fact = { role: 'knowledge', thread: 'signal', actor: 'anna' }
  for (const [i, scene] of scenes.entries()) {
    const observation = { id: 'w' + i,
      source: { sceneId: scene.id, utf16Start: 0, utf16End: scene.text.length, quote: scene.text }, fact }
    if (i === 2) {
      observation.fact = { role: 'decision', thread: 'route', actor: 'anna' }
      observation.premises = [{ relation: 'prerequisite', fact }]
    }
    revision = (await session.update(revision, { kind: 'annotate', sceneId: scene.id, textRevision: 1,
      observations: [observation] })).revision
  }
  await drain(session, revision)
  const pending = await session.previewEdit(revision, { kind: 'remove', sceneId: 'v0' })
  const kept = pending.impacts.find(impact => impact.anchor === 'author/w2')
  assert.equal(kept.change, 'retained')
  assert.deepEqual(kept.afterEvidence, ['author/w1'])
  assert.deepEqual(pending.repairScenes, {})
  assert.deepEqual(pending.suggestions, {})
})
