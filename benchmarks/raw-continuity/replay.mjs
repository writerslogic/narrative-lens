import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { ManuscriptSession } from '../../index.mjs';
import { attach, drain, fresh, manuscript, quantiles, spanAssertions } from '../document-reasoning/common.mjs';
import { joined, load } from './corpus.mjs';
import { graphStateReadings } from './graph-states.mjs';
import { projectReadings, sourceLines } from './learned.mjs';

const [short, adapter] = process.argv.slice(2);
assert.ok(short && adapter);
const work = load(short).find(w => w.id === 'flawed_fictions_196');
assert.ok(work, 'The replay uses a previously inspected development example');
const scenes = structuredClone(work.scenes);
const a = scenes.find(scene => scene.text.includes('came down from Heaven'));
const b = scenes.find(scene => scene.text.includes('who was still in the heavens'));
assert.ok(a && b);
const repair = s => s.replace('who was still in the heavens', 'who had already come down to the earth');
const negated = a.text.replace('he came down from Heaven', 'he never came down from Heaven');
const report = s => s.replace('Then the Evil One appeared before the Spirit of Creation, who was still in the heavens,',
  'Then a crow claimed that the Spirit of Creation was still in the heavens,');
assert.notEqual(repair(b.text), b.text);
assert.notEqual(report(b.text), b.text);
const source = () => ({ id: work.id, scenes });
const book = manuscript(work.id + '-revision', scenes);

function evidence() {
  const data = JSON.parse(execFileSync(adapter, [], {
    input: JSON.stringify({ scenes }) + '\n', encoding: 'utf8', maxBuffer: 16 * 1024 * 1024,
  }));
  assert.ok(!data.error, data.error);
  const lines = sourceLines(source(), data);
  return projectReadings(source(), lines, data, graphStateReadings(lines, Buffer.from(joined(scenes))));
}

let session = new ManuscriptSession();
let revision = await session.submit(book);
let previous;
const changes = [
  ['initial', [], 1],
  ['negation', [{ kind: 'replace', scene: { ...a, text: negated } }], 0],
  ['attribution', [{ kind: 'replace', scene: a }, { kind: 'replace', scene: { ...b, text: report(b.text) } }], 0],
  ['reorder', [{ kind: 'replace', scene: b }, { kind: 'move', sceneId: a.id, index: scenes.length - 1 }], 0],
  ['restore chronological telling', [{ kind: 'move', sceneId: a.id, index: 0 }], 1],
  ['correct the location', [{ kind: 'replace', scene: { ...b, text: repair(b.text) } }], 0],
  ['withdraw the departure', [{ kind: 'replace', scene: b }, { kind: 'remove', sceneId: a.id }], 0],
  ['reopen', [], 0],
];
const rows = [];
for (const [label, edits, expected] of changes) {
  if (label === 'reopen') {
    session = new ManuscriptSession();
    revision = await session.submit(book);
  }
  let submitMs = 0;
  for (const edit of edits) {
    const started = performance.now();
    const delta = await session.update(revision, edit);
    submitMs = Math.max(submitMs, performance.now() - started);
    revision = delta.revision;
    const i = scenes.findIndex(scene => scene.id === (edit.sceneId ?? edit.scene.id));
    if (edit.kind === 'replace') scenes[i] = edit.scene;
    else if (edit.kind === 'remove') scenes.splice(i, 1);
    else scenes.splice(edit.index, 0, scenes.splice(i, 1)[0]);
  }
  const start = performance.now();
  const data = evidence();
  const extractionMs = performance.now() - start;
  const snapshot = { statements: data.statements, relations: data.relations };
  revision = await attach(session, revision, scenes, snapshot, 'raw-revision');
  const actual = await drain(session, revision);
  const rebuilt = await fresh(book, snapshot, 'raw-revision');
  assert.deepEqual(actual.report, rebuilt.report);
  spanAssertions(scenes, actual.report.narrative);
  const count = actual.report.narrative.inferences.filter(r => r.kind === 'history_conflict' && r.status === 'contradicted').length;
  assert.equal(count, expected, label);
  if (expected) {
    const finding = actual.report.findings.find(f => f.message.includes('inferred correspondence'));
    assert.ok(finding);
    if (previous) assert.equal(finding.fingerprint, previous);
    previous = finding.fingerprint;
  }
  rows.push({ label, count, submitMs, extractionMs, stepMs: actual.ms,
    evaluated: actual.evaluated, freshEvaluated: rebuilt.evaluated, retainedBytes: actual.retainedBytes });
}
console.log(JSON.stringify({ equalReports: rows.length, submitMs: quantiles(rows.slice(1).map(r => r.submitMs)),
  stepMs: quantiles(rows.map(r => r.stepMs)), rows }, null, 2));
