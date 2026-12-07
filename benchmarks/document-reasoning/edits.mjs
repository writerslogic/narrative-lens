import assert from 'node:assert/strict';
import { performance } from 'node:perf_hooks';
import { ManuscriptSession } from '../../index.mjs';
import { attach, digest, drain, fresh, joined, manuscript, quantiles, spanAssertions } from './common.mjs';
import { project, publishedClusters, publishedWorks } from './graph.mjs';

const description = 'Maren traced the edge of the waterline, watching the reflections break on the stones. A boat knocked softly against the pier. Across the inlet, a light winked behind the haze. She folded the torn corner of the map and listened.';
const filler = (' ' + description).repeat(12);
const names = ['Maren', 'Nora', 'Noor', 'Ada', 'Luis', 'Sol', 'Imani', 'Iris'];
const stateQuote = (id, value) => 'Gauge ' + id + ' was ' + (value ? 'operable' : 'inoperable') + ' at the inspection.';
const note = i => '🧭 ' + names[i % names.length] + ' logged the reading for gauge ' + i + '. ';
const past = i => ({ id: 'prior-' + i, text: note(i) + stateQuote(i, true) + filler });
const opposing = i => ({ id: 'later-' + i, text: stateQuote(i, false) + filler });

function evidence(scenes, tracks) {
  const sources = new Map();
  let cursor = 0;
  for (const scene of scenes) {
    sources.set(scene.id, [cursor, scene.text]);
    cursor += Buffer.byteLength(scene.text) + 2;
  }
  const statements = [];
  for (let i = 0; i < tracks; i++) for (const [role, value] of [['prior', true], ['later', false]]) {
    const owned = sources.get(role + '-' + i);
    if (!owned) continue;
    const [offset, text] = owned;
    const actual = value && text.includes(stateQuote(i, true));
    const quote = stateQuote(i, actual);
    const at = text.indexOf(quote);
    assert.ok(at >= 0);
    const start = offset + Buffer.byteLength(text.slice(0, at));
    const length = Buffer.byteLength(quote);
    statements.push({ id: role + '-' + i, span: [start, start + length],
      semantics: { scope: { kind: 'narrated', viewpoint: null } },
      interval: { lane: 'story', earliest: 'inspection', latest: 'inspection' },
      fact: { role: 'assertion', thread: 'operable gauge ' + i, value: actual },
    });
  }
  return { statements, relations: [] };
}

function apply(scenes, edit) {
  const i = scenes.findIndex(s => s.id === (edit.sceneId ?? edit.scene?.id));
  switch (edit.kind) {
    case 'replace': scenes[i] = edit.scene; break;
    case 'text': {
      const { text } = scenes[i];
      scenes[i] = { ...scenes[i], text: text.slice(0, edit.start) + edit.replacement + text.slice(edit.end) };
      break;
    }
    case 'insert': scenes.splice(edit.index, 0, edit.scene); break;
    case 'remove': scenes.splice(i, 1); break;
    case 'move': scenes.splice(edit.index, 0, scenes.splice(i, 1)[0]); break;
    default: throw new Error(edit.kind);
  }
}

function mutators(scenes, i) {
  const a = 'prior-' + i, b = 'later-' + i, split = b + '-rest';
  const lookup = id => scenes.find(s => s.id === id);
  const changed = lookup(a).text.indexOf('operable');
  return [
    () => [{ kind: 'text', sceneId: a, start: changed, end: changed, replacement: 'in' }],
    () => [{ kind: 'replace', scene: past(i) }],
    () => [{ kind: 'move', sceneId: b, index: 0 }],
    () => [
      { kind: 'replace', scene: { id: b, text: stateQuote(i, false) } },
      { kind: 'insert', index: 1, scene: { id: split, text: filler.trimStart() } },
    ],
    () => [
      { kind: 'remove', sceneId: split },
      { kind: 'replace', scene: opposing(i) },
    ],
    () => [{ kind: 'remove', sceneId: a }],
    () => [{ kind: 'insert', index: 0, scene: past(i) }],
    () => [],
  ].map((fn, j) => ({
    type: ['copy edit', 'replace', 'reorder', 'split', 'merge', 'delete', 'restore', 'reopen'][j],
    edits: fn,
  }));
}

export async function runEdits(tracks = 80, cycles = 6) {
  const scenes = Array.from({ length: tracks }, (_, i) => [past(i), opposing(i)]).flat();
  const book = manuscript('harbor-manuscript', scenes);
  let session = new ManuscriptSession();
  let revision = await session.submit(book);
  const initial = evidence(scenes, tracks);
  revision = await attach(session, revision, scenes, initial);
  assert.equal((await drain(session, revision)).report.findings.length, tracks);
  const samples = [];
  for (let cycle = 0; cycle < cycles; cycle++) {
    const i = cycle * 37 % tracks;
    for (const { type, edits } of mutators(scenes, i)) {
      const submitMs = [];
      const starting = performance.now();
      if (type === 'reopen') {
        session = new ManuscriptSession();
        const before = performance.now();
        const promise = session.submit(book);
        submitMs.push(performance.now() - before);
        revision = await promise;
      }
      for (const edit of edits()) {
        const before = performance.now();
        const promise = session.update(revision, edit);
        submitMs.push(performance.now() - before);
        revision = (await promise).revision;
        assert.equal((await session.currentReport())[1], null);
        apply(scenes, edit);
      }
      const data = evidence(scenes, tracks);
      const preparedAt = performance.now();
      const extractionId = 'observed-edit-' + samples.length;
      revision = await attach(session, revision, scenes, data, extractionId);
      const actual = await drain(session, revision);
      const elapsedMs = performance.now() - starting;
      const freshStart = performance.now();
      const rebuilt = await fresh(book, data, extractionId);
      const freshMs = performance.now() - freshStart;
      assert.deepEqual(actual.report, rebuilt.report);
      spanAssertions(scenes, actual.report.narrative);
      const expected = type === 'copy edit' || type === 'delete' ? tracks - 1 : tracks;
      assert.equal(actual.report.findings.length, expected);
      const confirmed = actual.report.findings.some(f => f.evidence.some(e => e.quote === stateQuote(i, true))
        && f.evidence.some(e => e.quote === stateQuote(i, false)));
      assert.equal(confirmed, expected === tracks);
      samples.push({ type, evaluated: actual.evaluated, freshEvaluated: rebuilt.evaluated,
        work: actual.work, freshWork: rebuilt.work, retainedBytes: actual.retainedBytes,
        freshRetainedBytes: rebuilt.retainedBytes, timeToMatchedFindingMs: confirmed ? elapsedMs : null,
        submitMs: Math.max(...submitMs), attachAndAnalysisMs: elapsedMs - (preparedAt - starting), incrementalMs: elapsedMs, freshMs });
    }
  }
  const stats = ['submitMs', 'incrementalMs', 'attachAndAnalysisMs', 'freshMs', 'timeToMatchedFindingMs',
    'evaluated', 'freshEvaluated', 'work', 'freshWork', 'retainedBytes', 'freshRetainedBytes'];
  const warm = samples.filter(r => r.type !== 'reopen');
  return {
    scenes: scenes.length, words: joined(scenes).split(/\s+/).length, tracks, cycles,
    equalReports: samples.length,
    retained: Object.fromEntries(stats.map(k => [k, quantiles(warm.map(s => s[k]).filter(v => v !== null))])),
    freshReopen: Object.fromEntries(stats.map(k => [k, quantiles(samples.filter(s => s.type === 'reopen').map(s => s[k]).filter(v => v !== null))])),
    workReduction: 1 - warm.reduce((sum, s) => sum + s.evaluated, 0) / warm.reduce((sum, s) => sum + s.freshEvaluated, 0),
    peakRssBytes: process.resourceUsage().maxRSS * 1024,
    samples,
  };
}

export async function rawEdits(binary, filename) {
  const works = publishedWorks(filename);
  const clusters = publishedClusters(works);
  const seen = new Set();
  const chosen = works.map((work, i) => ({ work, group: clusters[i] }))
    .filter(({ work }) => work.book.scenes.length >= 8)
    .sort((a, b) => digest(a.work.book.documentId).localeCompare(digest(b.work.book.documentId)))
    .filter(({ group }) => {
      if (seen.has(group)) return false;
      seen.add(group);
      return true;
    }).slice(0, 6);
  const rows = [];
  const sentences = new Intl.Segmenter('en', { granularity: 'sentence' });
  for (const { work } of chosen) {
    const book = structuredClone(work.book);
    const scenes = book.scenes;
    const initialScene = scenes.find((s, i) => i < scenes.length - 1 && [...sentences.segment(s.text)].length > 1);
    if (!initialScene) continue;
    const pivot = initialScene.id;
    const split = [...sentences.segment(initialScene.text)][1].index;
    const tail = pivot + '-split';
    let session = new ManuscriptSession();
    let revision = await session.submit(book);
    revision = await attach(session, revision, scenes, project(binary, scenes));
    await drain(session, revision);
    const other = scenes.find(s => s.id !== pivot);
    const phases = [
      ['text', [{ kind: 'text', sceneId: other.id, start: other.text.length, end: other.text.length, replacement: ' Outside, the morning was cool.' }]],
      ['move', [{ kind: 'move', sceneId: pivot, index: scenes.length - 1 }]],
      ['split', [{ kind: 'replace', scene: { id: pivot, text: initialScene.text.slice(0, split).trimEnd() } },
        { kind: 'insert', scene: { id: tail, text: initialScene.text.slice(split) }, index: scenes.length }]],
      ['merge', [{ kind: 'remove', sceneId: tail }, { kind: 'replace', scene: initialScene }]],
      ['delete', [{ kind: 'remove', sceneId: other.id }]],
      ['reopen', []],
    ];
    for (const [type, edits] of phases) {
      if (type === 'reopen') {
        session = new ManuscriptSession();
        revision = await session.submit(book);
      }
      for (const edit of edits) {
        revision = (await session.update(revision, edit)).revision;
        assert.equal((await session.currentReport())[1], null);
        apply(scenes, edit);
      }
      const extractionStarted = performance.now();
      const data = project(binary, scenes);
      const extractionMs = performance.now() - extractionStarted;
      const id = 'raw-' + type;
      revision = await attach(session, revision, scenes, data, id);
      const actual = await drain(session, revision);
      const expected = await fresh(book, data, id);
      assert.deepEqual(actual.report, expected.report);
      spanAssertions(scenes, actual.report.narrative);
      rows.push({ work: book.documentId, type, extractionMs, freshEvaluated: expected.evaluated,
        evaluated: actual.evaluated, retainedBytes: actual.retainedBytes });
    }
  }
  return { works: new Set(rows.map(r => r.work)).size, equalReports: rows.length, rows };
}
