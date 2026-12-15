const test = require('node:test');
const assert = require('node:assert/strict');
const { createHash } = require('node:crypto');
const { analyzeManuscript, analyzeManuscriptAsync, compareManuscriptReports, ManuscriptContext, ManuscriptSession } = require('../../index.js');
const input = () => ({ documentId: 'novel', knownCharacters: ['Zoë'], scenes: [
  { id: 'cellar', text: '😀 Zoë was in the cellar. Someone locked the door.' },
  { id: 'garden', text: 'Zoë entered the garden. Zoë saw saw the bird.' },
], configuration: { rules: ['NL-CONTINUITY-LOCKED', 'NL-GRAMMAR-REPETITION'] } });

test('document relations bind current source versions and map cross-scene spans', async () => {
  const scenes = [
    { id: 'filing', text: 'The clerk filed it.' },
    { id: 'record', text: '🧭 Record A. Zoë signed it.' },
  ];
  const manuscript = { documentId: 'mapped', scenes, configuration: { rules: ['NL-NARRATIVE-DEPENDENCY'] } };
  const s = new ManuscriptSession();
  let revision = await s.submit(manuscript);
  const text = scenes.map(scene => scene.text).join('\n\n');
  const span = quote => {
    const start = Buffer.byteLength(text.slice(0, text.indexOf(quote)));
    return [start, start + Buffer.byteLength(quote)];
  };
  const semantics = { scope: { kind: 'narrated' } };
  const evidence = {
    source: { extractionId: 'current-extraction', sha256: createHash('sha256').update(text).digest('hex'),
      scenes: await s.narrativeSourceScenes(revision) },
    statements: [['file', 'The clerk filed it.'], ['sign', 'Zoë signed it.']].map(([id, quote]) => ({
      id, span: span(quote), fact: { role: 'event', thread: id }, semantics,
    })),
    relations: [{ id: 'typed-before', kind: 'before', from: 'sign', to: 'file', cue: span('Record A.') }],
  };
  revision = (await s.setNarrativeEvidence(revision, evidence)).revision;
  for (let i = 0; i < 5; i++) if ((await s.step(revision)).priority === 'deep') break;
  const [, report] = await s.currentReport();
  const { relations, inferences, observations } = report.narrative;
  assert.equal(relations[0].cue.quote, 'Record A.');
  assert.equal(relations[0].cue.range.byteStart, 5);
  assert.equal(relations[0].cue.range.utf16Start, 3);
  assert.equal(observations[relations[0].from].source.sceneId, 'record');
  assert.equal(observations[relations[0].to].source.sceneId, 'filing');
  assert.equal(inferences[0].kind, 'temporal_sequence');
  assert.equal(inferences[0].status, 'established');
  assert.deepEqual(inferences[0].proofs[0].relations, [0]);
  assert.deepEqual(require('../../index.js').parseManuscriptReport(report), report);
  revision = (await s.update(revision, { kind: 'text', sceneId: 'record', start: 0, end: 2, replacement: '🚦' })).revision;
  await assert.rejects(s.setNarrativeEvidence(revision, evidence), /source revision/);
  assert.equal((await s.currentReport())[1], null);
});

test('manuscript evidence, async results, and cache mutations match fresh results', async () => {
  const m = input();
  const context = new ManuscriptContext(1024 * 1024);
  const first = context.analyze(m);
  assert.deepEqual(await analyzeManuscriptAsync(m), first);
  assert.equal(first.findings.length, 2);
  for (const f of first.findings) for (const e of f.evidence) {
    const scene = m.scenes.find(s => s.id === e.sceneId);
    assert.equal(scene.text.slice(e.range.utf16Start, e.range.utf16End), e.quote);
    assert.equal(Buffer.from(scene.text).subarray(e.range.byteStart, e.range.byteEnd).toString(), e.quote);
  }
  assert.deepEqual(await context.analyzeAsync(m), first);
  assert.equal(context.stats().reusedScenes, 2);
  m.scenes[0].text = 'Zoë was in the cellar.';
  m.scenes.reverse();
  const changed = await context.analyzeAsync(m);
  assert.deepEqual(changed, analyzeManuscript(m));
  const diff = compareManuscriptReports(first, changed);
  assert.equal(diff.resolved.length, 1);
  assert.equal(diff.persistent.length, 1);
  context.clear();
  assert.equal(context.stats().entries, 0);
  assert.throws(() => context.analyze({ ...m, scenes: [m.scenes[0], m.scenes[0]] }), /unique/);
  assert.throws(() => analyzeManuscript({ ...m, configuration: { typo: true } }), /invalid manuscript/);
});

test('expensive asynchronous analysis leaves timers responsive', async () => {
  const passage = 'Maren stood at the edge of the dock, watching the last ferry pull away without her. The water slapped against the pilings, cold and indifferent. She had missed it on purpose, though she was not yet ready to admit that to herself. ';
  // Grow the manuscript until the analysis outlasts several timer periods on this machine.
  for (let repeats = 12; ; repeats *= 3) {
    const m = { documentId: 'responsive-novel-v1', scenes: Array.from({ length: 160 }, (_, i) => ({ id: `scene-${i}`, text: passage.repeat(repeats) })), configuration: { rules: ['NL-READABILITY-COMPLEX', 'NL-PACING-LONG'] } };
    let ticks = 0;
    const timer = setInterval(() => ticks++, 2);
    const started = performance.now();
    try {
      const report = await analyzeManuscriptAsync(m);
      const elapsed = performance.now() - started;
      assert.equal(report.metrics.length, 160);
      if (elapsed < 60 && repeats < 300) continue;
      assert.ok(ticks >= 3, `expected timer ticks during ${elapsed} ms of native computation; saw ${ticks}`);
      return;
    } finally { clearInterval(timer); }
  }
});

test('context rejects simultaneous work without losing cached state', async () => {
  const context = new ManuscriptContext();
  const m = input();
  const results = await Promise.allSettled([context.analyzeAsync(m), context.analyzeAsync(m)]);
  assert.ok(results.some(r => r.status === 'fulfilled'));
  for (const r of results) if (r.status === 'rejected') assert.match(r.reason.message, /busy/);
  assert.deepEqual(context.analyze(m), analyzeManuscript(m));
});

test('defaults, catalog, report validation and selective invalidation are usable', () => {
  const api = require('../../index.js');
  const defaults = api.defaultManuscriptConfiguration();
  assert.equal(defaults.limits.maxFindings, 10000);
  assert.ok(api.listManuscriptRules().some(r => r.id === 'NL-CONTINUITY-NLI' && r.requiresModel));
  const m = input();
  const context = new api.ManuscriptContext();
  const before = context.analyze(m);
  assert.deepEqual(api.parseManuscriptReport(JSON.parse(JSON.stringify(before))), before);
  const malformed = structuredClone(before);
  malformed.findings[0].confidence.score = 2;
  assert.throws(() => api.parseManuscriptReport(malformed), /confidence/);
  m.configuration.thresholds = { maxGrade: 18 };
  assert.deepEqual(context.analyze(m), api.analyzeManuscript(m));
  assert.equal(context.stats().recomputedMetricsScenes, 0);
  assert.equal(context.stats().recomputedGrammarScenes, 0);
  assert.equal(context.stats().recomputedWorldScenes, 0);
});

test('empty revision deltas cannot hide unavailable selected work or missing coverage', () => {
  const report = analyzeManuscript({
    documentId: 'coverage',
    scenes: [{ id: 'first', text: 'Alice had blue eyes.' }, { id: 'second', text: 'Alice had green eyes.' }],
    knownCharacters: ['Alice'],
    configuration: { rules: ['NL-CONTINUITY-NLI'], nli: 'fallback' },
  });
  assert.equal(report.coverage.find(c => c.analyzer === 'nli').status, 'unavailable');
  const comparison = compareManuscriptReports(report, report);
  assert.equal(comparison.introduced.length, 0);
  assert.equal(comparison.resolved.length, 0);
  assert.equal(comparison.unassessed.length, 0);
  assert.equal(comparison.complete, false);

  const clean = analyzeManuscript({ documentId: 'coverage', scenes: [{ id: 'first', text: 'The rain fell.' }], configuration: { rules: ['NL-GRAMMAR-REPETITION'] } });
  assert.equal(compareManuscriptReports(clean, clean).complete, true);
  const missing = structuredClone(clean);
  missing.coverage = missing.coverage.filter(c => c.analyzer !== 'grammar');
  assert.equal(compareManuscriptReports(missing, clean).complete, false);
});

test('revision session coalesces obsolete analysis and resolves ordered edits', async () => {
  const session = new ManuscriptSession();
  const revision = await session.submit({
    documentId: 'interactive',
    scenes: [{ id: 'a', text: '😀 Alice went went home.' }, { id: 'b', text: 'The sun set.' }],
  });
  const obsolete = session.step(revision);
  const changed = session.update(revision, { kind: 'text', sceneId: 'a', start: 0, end: 2, replacement: '🌙' });
  assert.equal((await obsolete).assessment, 'superseded');
  const current = (await changed).revision;
  const local = await session.step(current, { visibleScenes: ['a'], maxWorkUnits: 1, maxMillis: 30000 });
  assert.equal(local.metrics[0].sceneId, 'a');
  assert.ok(local.upserted.some(f => f.ruleId === 'NL-GRAMMAR-REPETITION'));
  await session.step(current, { maxWorkUnits: 4, maxMillis: 30000 });
  await session.step(current, { maxWorkUnits: 4, maxMillis: 30000 });
  const [reportRevision, report] = await session.currentReport();
  assert.equal(reportRevision, current);
  assert.deepEqual(report, analyzeManuscript({
    documentId: 'interactive',
    scenes: [{ id: 'a', text: '🌙 Alice went went home.' }, { id: 'b', text: 'The sun set.' }],
  }));
});

test('published Narrative Graph UTF-16 evidence is accepted at the source revision', async () => {
  const session = new ManuscriptSession();
  const text = '😀 Zoë learned the truth.';
  await session.submit({
    documentId: 'unicode-evidence',
    scenes: [{ id: 'a', text, chronology: { key: 'a', lane: 'story' } }],
    configuration: { chronology: true },
  });
  const graph = {
    analysis: { candidates: [], conflicts: [], aggregates: [] }, characters: [], mentions: [],
    timeline: [], events: [], dialogue: { lines: [], unattributed: 0 },
    knowledge: [{ kind: 'learned', actor: 'zoë', span: [3, text.length], content: [15, 24] }],
  };
  const bad = { ...graph, knowledge: [{ ...graph.knowledge[0], span: [1, text.length] }] };
  await assert.rejects(session.setUpstream(1, { sceneId: 'a', textRevision: 1, narrativeUtf16: bad }), /UTF-16/);
  const delta = await session.setUpstream(1, { sceneId: 'a', textRevision: 1, narrativeUtf16: graph });
  assert.equal(delta.revision, 2);
  await session.step(2, { maxMillis: 30000 });
  await session.step(2, { maxMillis: 30000 });
  const [, report] = await session.currentReport();
  const evidence = report.chronology.readerKnowledge[0].introduced[0];
  assert.equal(evidence.quote, text.slice(15, 24));
  assert.equal(evidence.range.byteStart, Buffer.byteLength(text.slice(0, 15)));
});

test('editorial review applies, persists and reverses an author decision', async () => {
  const session = new ManuscriptSession();
  await session.submit(input());
  await session.step(1, { maxMillis: 30000 });
  await session.step(1, { maxMillis: 30000 });
  const request = { stage: 'copyedit' };
  const initial = await session.editorialReview(1, request);
  const repeated = initial.notes.find(n => n.finding.ruleId === 'NL-GRAMMAR-REPETITION');
  assert.ok(repeated.whyItMatters.length > 0);
  const record = await session.recordFeedback(1, {
    fingerprint: repeated.finding.fingerprint, stage: 'copyedit', verdict: 'intentional',
  });
  assert.equal((await session.editorialReview(1, request)).reviewed[0].sequence, record.sequence);
  const saved = await session.feedbackSnapshot();
  assert.equal(saved.records[0].feedback.verdict, 'intentional');
  assert.equal(await session.forgetFeedback(1, record.sequence), true);
  assert.equal((await session.editorialReview(1, request)).notes.length, initial.notes.length);
  await assert.rejects(session.restoreFeedback(1, saved), /obsolete/);
});

test('a full analysis queue yields immediately to a revision and its source-bound observations', async () => {
  const session = new ManuscriptSession();
  await session.submit({documentId:'tide',scenes:[{id:'dock',text:'Which ferry?'}]});
  const pending = Array.from({length:64}, () => session.step(1));
  const changed = await session.update(1,{kind:'annotate',sceneId:'dock',textRevision:1,observations:[
    {id:'ship',fact:{role:'question',thread:'the ferry'},source:{sceneId:'dock',utf16Start:0,utf16End:12,quote:'Which ferry?'}}
  ]});
  assert.equal(changed.revision,2);
  assert.ok((await Promise.all(pending)).every(d=>d.assessment==='superseded'));
  assert.equal((await session.sceneObservations(2,'dock'))[0].id,'author/ship');
  await session.step(2);
  await session.step(2);
  assert.equal((await session.readerThrough(2,'dock'))[0].kind,'curiosity');
  assert.deepEqual(JSON.parse(await session.currentReportJson()),await session.currentReport());
});

test('large object submission captures the scene text and metadata before yielding', async () => {
  const session = new ManuscriptSession();
  const words = '🌊'.repeat(128 * 1024);
  const scene = { id: 'dock', text: words };
  const source = { documentId: 'harbor', scenes: [scene], configuration: { rules: [] } };
  const pending = session.submit(source);
  scene.text = 'replacement';
  scene.id = 'other';
  source.configuration.rules.push('NL-GRAMMAR-REPETITION');
  const revision = await pending;
  const result = await session.update(revision, { kind: 'text', sceneId: 'dock', start: words.length, end: words.length, replacement: '.' });
  assert.equal(result.revision, revision + 1);
  await assert.rejects(new ManuscriptSession().submit({ ...source, scenes: [{ id: 'dock', text: words + '\ud800' }] }), /scene text/);
});
