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

test('an upstream patch keeps omitted inputs and withdraws null ones', async () => {
  const session = new ManuscriptSession();
  const text = '😀 Zoë left.';
  const graph = {
    analysis: { candidates: [], conflicts: [], aggregates: [] }, characters: [], mentions: [],
    timeline: [], events: [], dialogue: { lines: [], unattributed: 0 }, knowledge: [],
    propositions: [{ kind: 'action', rule: 'finite', span: [3, 11], predicate: [7, 11], arguments: [],
      polarity: 'asserted', factuality: 'asserted', modality: 'actual' }],
  };
  const readability = { flesch_reading_ease: 0, flesch_kincaid_grade: 9.5, gunning_fog: 0,
    coleman_liau: 0, automated_readability: 0, words: 2, sentences: 1 };
  await session.submit({ documentId: 'patch', scenes: [{ id: 'a', text }] });
  const patch = async (revision, fields) =>
    (await session.patchUpstream(revision, { sceneId: 'a', textRevision: 1, ...fields })).revision;
  const grade = async revision => (await session.step(revision, { maxMillis: 30000 })).metrics[0].grade;
  assert.equal(await patch(1, { narrativeUtf16: graph }), 2);
  assert.equal(await patch(2, { readability }), 3);
  assert.equal((await session.sceneGraphEvidence(3, 'a')).propositions.length, 1);
  assert.equal(await grade(3), 9.5);
  assert.equal(await patch(3, {}), 3);
  assert.equal(await patch(3, { narrativeUtf16: null }), 4);
  assert.equal(await session.sceneGraphEvidence(4, 'a'), null);
  assert.equal(await grade(4), 9.5);
  assert.equal(await patch(4, { readability: null }), 5);
  assert.notEqual(await grade(5), 9.5);
  await assert.rejects(patch(5, { narrative: null, narrativeUtf16: graph }), /one narrative evidence format/);
});

test('propositions keep endpoint stance and Unicode arguments without promoting conditions to prerequisites', async () => {
  const session = new ManuscriptSession();
  const text = '🕯 If Zoë left, the gate opened.';
  const at = phrase => [text.indexOf(phrase), text.indexOf(phrase) + phrase.length];
  const graph = {
    analysis: { candidates: [], conflicts: [], aggregates: [] }, characters: [], mentions: [],
    timeline: [], dialogue: { lines: [], unattributed: 0 }, knowledge: [],
    events: [{ kind: 'journey', actor: 'zoë', span: at('Zoë left'), trigger: at('left') }],
    propositions: [
      { kind: 'action', rule: 'finite', span: at('Zoë left'), predicate: at('left'),
        arguments: [{ role: 'agent', span: at('Zoë'), entity: 'zoë' }],
        polarity: 'asserted', factuality: 'hypothetical', modality: 'conditional', speaker: 'mara',
        listener: 'sam', utterance: at('If Zoë left, the gate opened') },
      { kind: 'state_change', rule: 'finite', span: at('the gate opened'), predicate: at('opened'),
        arguments: [{ role: 'subject', span: at('the gate'), entity: null }],
        polarity: 'asserted', factuality: 'asserted', modality: 'actual' },
    ],
    propositionLinks: [{ kind: 'condition', from: at('left'), to: at('opened'), cue: at('If') }],
  };
  await session.submit({ documentId: 'proposition-test', scenes: [{ id: 'one', text }],
    configuration: { rules: ['NL-NARRATIVE-DEPENDENCY'], chronology: true } });
  const broken = structuredClone(graph);
  broken.propositionLinks[0].from = at('Zoë');
  await assert.rejects(session.setUpstream(1, { sceneId: 'one', textRevision: 1, narrativeUtf16: broken }),
    /upstream narrative coordinates/);
  const supplied = await session.setUpstream(1, { sceneId: 'one', textRevision: 1, narrativeUtf16: graph });
  const kept = await session.sceneGraphEvidence(supplied.revision, 'one');
  assert.equal(kept.textRevision, 1);
  const [source, target] = kept.propositions;
  assert.equal(source.speaker, 'mara');
  assert.equal(source.listener, 'sam');
  assert.equal(source.factuality, 'hypothetical');
  assert.equal(source.modality, 'conditional');
  assert.equal(source.arguments[0].entity, 'zoë');
  assert.equal(Buffer.from(text).subarray(...source.arguments[0].span).toString(), 'Zoë');
  assert.equal(target.arguments[0].entity, null);
  assert.deepEqual(kept.propositionLinks[0].from, source.predicate);
  assert.deepEqual(kept.propositionLinks[0].to, target.predicate);
  await session.step(supplied.revision, { maxMillis: 30000 });
  const observed = await session.sceneObservations(supplied.revision, 'one');
  assert.equal(observed.length, 1);
  assert.equal(observed[0].fact.role, 'event');
  assert.deepEqual(observed[0].premises, []);
  const edit = await session.update(supplied.revision, { kind: 'text', sceneId: 'one',
    start: 0, end: 2, replacement: '☂' });
  await assert.rejects(session.sceneGraphEvidence(supplied.revision, 'one'), /revision has changed/);
  assert.equal(await session.sceneGraphEvidence(edit.revision, 'one'), null);
});

test('typed causes need an independent compatible clock before entering frozen dependencies', async () => {
  const text = 'Because Zoë arrived, Sam slipped later.';
  const at = phrase => [text.indexOf(phrase), text.indexOf(phrase) + phrase.length];
  const from = at('arrived'), to = at('slipped');
  const graph = {
    analysis: { candidates: [], conflicts: [], aggregates: [] }, characters: [], mentions: [],
    timeline: [], events: [], dialogue: { lines: [], unattributed: 0 }, knowledge: [],
    propositions: [['Zoë arrived', from], ['Sam slipped', to]].map(([clause, predicate]) => ({
      kind: 'action', rule: 'finite', span: at(clause), predicate, arguments: [],
      polarity: 'asserted', factuality: 'asserted', modality: 'actual',
    })),
    propositionLinks: [{ kind: 'cause', from, to, cue: at('Because') }],
  };
  const read = async links => {
    const session = new ManuscriptSession();
    await session.submit({ documentId: 'proposition-time', scenes: [{ id: 'one', text }],
      configuration: { rules: ['NL-NARRATIVE-DEPENDENCY'], chronology: true } });
    const { revision } = await session.setUpstream(1, { sceneId: 'one', textRevision: 1,
      narrativeUtf16: { ...graph, propositionLinks: [...graph.propositionLinks, ...links] } });
    await session.step(revision, { maxMillis: 30000 });
    await session.step(revision, { maxMillis: 30000 });
    const [, report] = await session.currentReport();
    return report.narrative.inferences.filter(row => row.kind === 'dependency');
  };
  assert.deepEqual(await read([]), []);
  const [derived] = await read([{ kind: 'before', from, to, cue: at('later') }]);
  assert.equal(derived.status, 'established');
  assert.deepEqual(await read([{ kind: 'before', from, to, cue: at('Because') }]), []);
  assert.deepEqual(await read([
    { kind: 'before', from, to, cue: at('later') }, { kind: 'overlap', from, to, cue: at('later') },
  ]), []);
});

test('proposition identity survives a coordinate-only splice', async () => {
  const text = 'Zoë opened the gate.';
  const session = new ManuscriptSession();
  const revision = await session.submit({ documentId: 'rebased', knownCharacters: ['Zoë'],
    scenes: [{ id: 'one', text }], configuration: { rules: ['NL-NARRATIVE-DEPENDENCY'] } });
  const find = async rev => {
    // The first step publishes local findings, the second reads the scene's Graph evidence.
    for (let i = 0; i < 2; i++) await session.step(rev, { priority: 'local', visibleScenes: ['one'], maxMillis: 30000 });
    return (await session.sceneObservations(rev, 'one')).find(o => o.id.startsWith('graph/predicate/') &&
      o.trigger && o.source.quote.includes('opened the gate'));
  };
  const before = await find(revision);
  assert.ok(before);
  const replacement = 'A hush fell. ';
  const edit = await session.update(revision, { kind: 'text', sceneId: 'one', start: 0, end: 0, replacement });
  const after = await find(edit.revision);
  assert.ok(after);
  assert.equal(after.id, before.id);
  assert.equal(after.trigger.utf16Start, before.trigger.utf16Start + replacement.length);
});

test('Graph content and quotation scopes cannot reenter the reading as narrator assertions', async () => {
  const text = '🕯 Nora imagined that Mara died. “Eli married Tess,” said Jo. Nora was not ready.';
  const at = part => {
    const start = text.indexOf(part);
    assert.notEqual(start, -1);
    const byteStart = Buffer.byteLength(text.slice(0, start));
    return [byteStart, byteStart + Buffer.byteLength(part)];
  };
  const typed = (clause, predicate, options = {}) => ({
    kind: 'action', rule: 'finite', span: at(clause), predicate: at(predicate),
    arguments: [], polarity: 'asserted', factuality: 'asserted', modality: 'actual', ...options,
  });
  const imagined = typed('Nora imagined that Mara died', 'imagined', { kind: 'belief' });
  const content = typed('Mara died', 'died');
  const quote = typed('Eli married Tess', 'married', {
    factuality: 'reported', speaker: 'jo', listener: 'eli', utterance: at('Eli married Tess'),
  });
  const deniedStart = at('Nora was not ready')[0];
  const denied = typed('Nora was not ready', 'ready', {
    kind: 'state', polarity: 'denied',
    arguments: [
      { role: 'subject', span: [deniedStart, deniedStart + 4], entity: 'nora' },
      { role: 'state', span: at('ready'), entity: null },
    ],
  });
  const graph = {
    analysis: { candidates: [], conflicts: [], aggregates: [] }, characters: [], mentions: [], knowledge: [],
    dialogue: { lines: [], unattributed: 0 },
    events: [{ kind: 'death', actor: 'mara', span: content.span, trigger: content.predicate }],
    timeline: [{
      candidate: { subject: 'eli', relation: 'married', object: 'tess', span: quote.span,
        confidence: 0.9, rule: 'provided' },
      polarity: 'asserted', state: 'married', ends_state: false,
    }],
    propositions: [imagined, content, quote, denied],
    proposition_links: [{ kind: 'content', from: imagined.predicate, to: content.predicate, cue: at('that') }],
  };
  const session = new ManuscriptSession();
  const revision = await session.submit({ documentId: 'scopes', scenes: [{ id: 'one', text }],
    configuration: { rules: ['NL-NARRATIVE-DEPENDENCY'] } });
  const edit = await session.setUpstream(revision, { sceneId: 'one', textRevision: 1, narrative: graph });
  await session.step(edit.revision, { priority: 'local', maxMillis: 30000 });
  const kept = await session.sceneGraphEvidence(edit.revision, 'one');
  assert.deepEqual(kept.propositions[1].predicate, content.predicate);
  assert.equal(kept.propositions[2].speaker, 'jo');
  assert.equal(kept.propositions[2].listener, 'eli');
  assert.equal(kept.propositions[2].factuality, 'reported');
  assert.equal(kept.propositions[3].polarity, 'denied');
  assert.equal(kept.propositions[3].arguments[0].entity, 'nora');
  const claims = async rev => (await session.sceneObservations(rev, 'one'))
    .map(o => [o.source.quote, o.fact.role, o.fact.value, o.fact.actor]);
  assert.deepEqual(await claims(edit.revision), [['Nora was not ready', 'assertion', false, null]]);

  const attributed = await session.setUpstream(edit.revision, { sceneId: 'one', textRevision: 1,
    narrative: { ...graph, dialogue: {
      lines: [{ speaker: 'jo', listener: 'eli', span: quote.span, spoken_spans: [quote.span] }],
      unattributed: 0,
    } } });
  await session.step(attributed.revision, { priority: 'local', maxMillis: 30000 });
  assert.deepEqual(await claims(attributed.revision), [
    ['Eli married Tess', 'tell', true, 'jo'],
    ['Nora was not ready', 'assertion', false, null],
  ]);
});

const propositionGraph = propositions => ({
  analysis: { candidates: [], aggregates: [], conflicts: [] }, characters: [], mentions: [],
  timeline: [], events: [], knowledge: [], dialogue: { lines: [], unattributed: 0 },
  propositions, proposition_links: [],
});

function graphProposition(text, clause, predicate, kind, args, stance = {}) {
  const startOfClause = text.indexOf(clause);
  assert.notEqual(startOfClause, -1);
  const span = phrase => {
    const start = text.indexOf(phrase, startOfClause);
    assert.notEqual(start, -1);
    const byteStart = Buffer.byteLength(text.slice(0, start));
    return [byteStart, byteStart + Buffer.byteLength(phrase)];
  };
  return {
    kind, rule: 'finite', span: span(clause), predicate: span(predicate),
    arguments: args.map(([role, phrase, entity]) => ({ role, span: span(phrase), entity })),
    polarity: 'asserted', factuality: 'asserted', modality: 'actual', ...stance,
  };
}

async function readGraphScenes(sources) {
  const session = new ManuscriptSession();
  const scenes = sources.map(({ id, text, time }) => ({
    id, text, chronology: time ? { lane: 'story', key: time } : undefined,
  }));
  let revision = await session.submit({ documentId: 'transition-projection', scenes,
    configuration: { rules: ['NL-NARRATIVE-DEPENDENCY'] } });
  for (const { id, graph } of sources) {
    revision = (await session.setUpstream(revision, { sceneId: id, textRevision: 1, narrative: graph })).revision;
  }
  for (;;) {
    const row = await session.step(revision, { maxMillis: 30000 });
    if (row.priority === 'deep') break;
    assert.ok(row.workUnits);
  }
  return (await session.currentReport())[1].narrative;
}

test('embedded Content uses Graph canonical keys while retaining identity, polarity, and attribution', async () => {
  const source = (id, time, text, head, child, legacy) => {
    const graph = propositionGraph([head, child]);
    graph.proposition_links.push({ kind: 'content', from: head.predicate, to: child.predicate, cue: head.predicate });
    if (legacy) graph.knowledge.push(legacy);
    return { id, time, text, graph };
  };
  const telling = 'Jo told Mara that Nora went.';
  const told = graphProposition(telling, telling.slice(0, -1), 'told', 'communication', [
    ['speaker', 'Jo', 'jo'], ['recipient', 'Mara', 'mara'],
  ]);
  const went = graphProposition(telling, 'Nora went', 'went', 'action', [
    ['agent', 'Nora', 'nora'],
  ], { factuality: 'embedded' });
  const knowing = 'Mara knew that Nora had gone.';
  const knew = graphProposition(knowing, knowing.slice(0, -1), 'knew', 'knowledge', [
    ['experiencer', 'Mara', 'mara'],
  ]);
  const gone = graphProposition(knowing, 'Nora had gone', 'gone', 'action', [
    ['agent', 'Nora', 'nora'],
  ], { factuality: 'embedded' });
  const quoted = '“Nora was not ready,” Jo said.';
  const said = graphProposition(quoted, 'Jo said', 'said', 'communication', [['speaker', 'Jo', 'jo']]);
  const ready = graphProposition(quoted, 'Nora was not ready', 'ready', 'state', [
    ['subject', 'Nora', 'nora'], ['state', 'ready'],
  ], { factuality: 'reported', polarity: 'denied', speaker: 'jo', listener: 'mara' });
  ready.utterance = ready.span;
  const narrated = 'Nora was ready.';
  const state = graphProposition(narrated, narrated.slice(0, -1), 'ready', 'state', [
    ['subject', 'Nora', 'nora'], ['state', 'ready'],
  ]);
  const question = { ...went, factuality: 'question' };
  const reading = await readGraphScenes([
    source('knows', '02', knowing, knew, gone),
    source('told', '01', telling, told, went, {
      kind: 'told', actor: 'jo', recipient: 'mara', span: told.span, content: went.span,
    }),
    { id: 'narrated', time: '03', text: narrated, graph: propositionGraph([state]) },
    source('quoted', '04', quoted, said, ready),
    source('question', '05', telling, told, question, {
      kind: 'told', actor: 'jo', recipient: 'mara', span: told.span, content: question.span,
    }),
  ]);
  const { observations: obs } = reading;
  const claims = id => obs.filter(o => o.source.sceneId === id);
  assert.deepEqual(claims('told').map(o => o.fact.role), ['tell']);
  assert.deepEqual(claims('knows').map(o => o.fact.role), ['knowledge']);
  assert.equal(claims('told')[0].fact.thread, claims('knows')[0].fact.thread);
  const basis = reading.inferences.find(r => r.kind === 'knowledge_source');
  assert.deepEqual(basis.support.map(i => obs[i].source.sceneId), ['told']);
  const [report] = claims('quoted');
  assert.deepEqual([report.fact.role, report.fact.actor, report.fact.counterpart, report.fact.value],
    ['tell', 'jo', 'mara', false]);
  assert.equal(report.fact.thread, claims('narrated')[0].fact.thread);
  assert.ok(report.source.quote.includes('Nora was not ready') && report.source.quote.includes('Jo said'));
  assert.deepEqual(claims('question'), []);
  assert.ok(obs.every(o => o.fact.role !== 'truth'));

  const unplaced = await readGraphScenes([
    source('told', undefined, telling, told, went),
    source('knows', undefined, knowing, knew, gone),
  ]);
  assert.equal(unplaced.observations.length, 2);
  assert.ok(unplaced.inferences.every(r => r.kind !== 'knowledge_source'));

  const unresolved = child => ({ ...child, arguments: child.arguments.map(({ entity, ...arg }) => arg) });
  const separated = await readGraphScenes([
    source('told', '01', telling, told, unresolved(went)),
    source('knows', '02', knowing, knew, unresolved(gone)),
  ]);
  assert.equal(separated.observations.length, 2);
  assert.notEqual(separated.observations[0].fact.thread, separated.observations[1].fact.thread);
  assert.ok(separated.inferences.every(r => r.kind !== 'knowledge_source'));
});

test('a first state transition can introduce its prior state without a missing setup warning', async () => {
  const { analyzeManuscriptContinuity } = require('../../index.js');
  const { report } = await analyzeManuscriptContinuity({
    documentId: 'opening',
    scenes: [{ id: 'one', text: 'The rooks stopped cawing in the golden sky.' }],
    configuration: { rules: ['NL-NARRATIVE-DEPENDENCY'] },
  });
  assert.ok(report.narrative.inferences.some(i => i.kind === 'dependency' && i.status === 'unsupported'));
  assert.deepEqual(report.findings, []);
});

test('named Graph state changes establish only the stated result or termination with an independent prior', async () => {
  const source = (id, time, clause, predicate, kind, args, stance) => ({
    id, time, text: clause + '.',
    graph: propositionGraph([graphProposition(clause, clause, predicate, kind, args, stance)]),
  });
  const base = source('base', '01', 'Mara was anxious', 'was', 'state', [
    ['subject', 'Mara', 'mara'], ['state', 'anxious'],
  ]);
  const change = source('change', '02', 'Jo changed Mara from anxious to calm at noon', 'changed', 'state_change', [
    ['agent', 'Jo', 'jo'], ['patient', 'Mara', 'mara'], ['source', 'anxious'], ['state', 'calm'], ['time', 'at noon'],
  ]);
  const ended = source('ended', '03', 'Mara was no longer calm', 'was', 'state_change', [
    ['subject', 'Mara', 'mara'], ['source', 'calm'],
  ]);
  const later = source('later', '04', 'Mara changed from calm to alert', 'changed', 'state_change', [
    ['subject', 'Mara', 'mara'], ['source', 'calm'], ['state', 'alert'],
  ]);
  const attributed = source('hearsay', '05', 'Mara became silent', 'became', 'state_change', [
    ['subject', 'Mara', 'mara'], ['state', 'silent'],
  ], { factuality: 'reported', speaker: 'jo' });
  const reading = await readGraphScenes([later, base, ended, change, attributed]);
  const { observations: obs } = reading;
  assert.ok(obs.every(o => o.fact.role !== 'truth'));
  assert.ok(obs.every(o => o.source.sceneId !== 'hearsay'));
  const state = (id) => obs.find(o => o.source.sceneId === id && o.fact.role === 'assertion');
  const dependency = id => reading.inferences.find(r => r.kind === 'dependency' && obs[r.anchor].source.sceneId === id);
  assert.equal(state('change').fact.value, true);
  assert.match(state('change').fact.thread, /@mara.*calm/);
  assert.equal(state('ended').fact.value, false);
  assert.equal(state('ended').fact.thread, state('change').fact.thread);
  const changes = obs.filter(o => o.source.sceneId === 'change' && o.fact.role === 'assertion')
  assert.deepEqual(changes.map(o => [o.fact.thread, o.fact.value]), [
    [state('change').fact.thread, true],
    [state('base').fact.thread, false],
  ])
  assert.equal(dependency('change').status, 'established');
  assert.deepEqual(dependency('change').support.map(i => obs[i].source.sceneId), ['base']);
  assert.deepEqual(dependency('ended').support.map(i => obs[i].source.sceneId), ['change']);
  assert.equal(dependency('later').status, 'contradicted');
  assert.deepEqual(dependency('later').conflict.map(i => obs[i].source.sceneId), ['ended']);
});

test('an unplaced state premise needs explicit compatible story order', async () => {
  const text = 'The valve was closed. Then the valve changed from closed to open.';
  const state = graphProposition(text, 'The valve was closed', 'was', 'state', [
    ['subject', 'The valve'], ['state', 'closed'],
  ]);
  const change = graphProposition(text, 'the valve changed from closed to open', 'changed', 'state_change', [
    ['subject', 'the valve'], ['source', 'closed'], ['state', 'open'],
  ]);
  const graph = propositionGraph([state, change]);
  const readingWith = proposition_links => readGraphScenes([{ id: 'one', text,
    graph: { ...graph, proposition_links } }]);
  const row = reading => reading.inferences.find(r => r.kind === 'dependency');
  const unknown = await readingWith([]);
  assert.equal(row(unknown).status, 'unknown');
  assert.deepEqual(row(unknown).support, []);
  const start = text.indexOf('Then');
  const link = { kind: 'before', from: state.predicate, to: change.predicate, cue: [start, start + 4] };
  const ordered = await readingWith([link]);
  assert.equal(row(ordered).status, 'established');
  assert.deepEqual(row(ordered).support.map(i => ordered.observations[i].source.quote), ['The valve was closed']);
  const conflicting = await readingWith([link, { ...link, kind: 'overlap' }]);
  assert.equal(row(conflicting).status, 'unknown');

  const same = 'Nora changed from calm to calm.';
  const only = graphProposition(same, 'Nora changed from calm to calm', 'changed', 'state_change', [
    ['subject', 'Nora', 'nora'], ['source', 'calm'], ['state', 'to calm'],
  ]);
  only.arguments[2].span[0] += 3;
  const self = await readGraphScenes([{ id: 'self', text: same, time: '01', graph: propositionGraph([only]) }]);
  assert.equal(row(self).status, 'unsupported');
  assert.deepEqual(row(self).support, []);

  const before = 'The valve was closed.';
  const after = 'The valve changed from closed to open.';
  const unbound = await readGraphScenes([
    { id: 'before', text: before, time: '01', graph: propositionGraph([
      graphProposition(before, before.slice(0, -1), 'was', 'state', [
        ['subject', 'The valve'], ['state', 'closed'],
      ]),
    ]) },
    { id: 'after', text: after, time: '02', graph: propositionGraph([
      graphProposition(after, after.slice(0, -1), 'changed', 'state_change', [
        ['subject', 'The valve'], ['source', 'closed'], ['state', 'open'],
      ]),
    ]) },
  ]);
  assert.deepEqual(row(unbound).support, []);
  assert.equal(row(unbound).status, 'unsupported');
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
  const overflow = assert.rejects(session.step(1), /queue exceeds/);
  const changed = await session.update(1,{kind:'annotate',sceneId:'dock',textRevision:1,observations:[
    {id:'ship',fact:{role:'question',thread:'the ferry'},source:{sceneId:'dock',utf16Start:0,utf16End:12,quote:'Which ferry?'}}
  ]});
  assert.equal(changed.revision,2);
  await overflow;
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

test('a hosted session waits for evidence of the current text', async () => {
  const { createHash } = require('node:crypto');
  const text = '😀 Zoë left.';
  const sha256 = createHash('sha256').update(text).digest('hex');
  const graph = {
    analysis: { candidates: [], conflicts: [], aggregates: [] }, characters: [], mentions: [],
    timeline: [], events: [], dialogue: { lines: [], unattributed: 0 }, knowledge: [],
    propositions: [{ kind: 'action', rule: 'finite', span: [3, 11], predicate: [7, 11], arguments: [],
      polarity: 'asserted', factuality: 'asserted', modality: 'actual' }],
  };
  const session = new ManuscriptSession({ hosted: true });
  await session.submit({ documentId: 'hosted', scenes: [{ id: 'a', text }],
    configuration: { rules: ['NL-NARRATIVE-DEPENDENCY'] } });
  const local = await session.step(1, { priority: 'local', maxMillis: 30000 });
  assert.ok(local.diagnostics.some(d => d.code === 'graph_evidence_missing'));
  assert.equal(await session.sceneGraphEvidence(1, 'a'), null);
  assert.equal((await session.sceneInputs(1, 'a')).narrative.status, 'missing');
  const patch = narrativeSource => session.patchUpstream(1,
    { sceneId: 'a', textRevision: 1, narrativeUtf16: graph, narrativeSource });
  await assert.rejects(patch(undefined), /requires the source/);
  const { narrativeSource } = await session.inputRequest(1, 'a');
  assert.equal(narrativeSource.sha256, sha256);
  const gap = span => ({ reason: 'boundary_context', span });
  await assert.rejects(patch({ ...narrativeSource, sha256: '0'.repeat(64) }), /different scene text/);
  await assert.rejects(patch({ ...narrativeSource, method: 'graph' }), /method mismatch/);
  await assert.rejects(patch({ ...narrativeSource, gaps: [gap([1, 2])] }), /coverage gaps/);
  const { revision } = await patch({ ...narrativeSource, gaps: [gap([0, 2])] });
  const inputs = await session.sceneInputs(revision, 'a');
  assert.deepEqual(inputs.narrative, { status: 'supplied', source: { ...narrativeSource, gaps: [gap([0, 4])] } });
  assert.equal(inputs.readability.status, 'pending');
});
