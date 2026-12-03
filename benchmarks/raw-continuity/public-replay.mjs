import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { analyzeManuscriptContinuity, ManuscriptSession } from '../../index.mjs';
import { quantiles, spanAssertions } from '../document-reasoning/common.mjs';
import { studyProvider } from './study-provider.mjs';

const [endpoint, model, checkpoint] = process.argv.slice(2);
assert.ok(model, 'Pass PORT|horde MODEL_ID [RECORDED_REPLAY_JSONL]');
const recorded = checkpoint && new Map(readFileSync(checkpoint, 'utf8').trim().split('\n').map(line => {
  const row = JSON.parse(line);
  return [row.label, row.trace];
}));
const perform = recorded ? null : studyProvider(endpoint, model);
const responses = new Map();
let modelCalls = 0;
let replayTrace;
async function provider(request, options) {
  const fingerprint = JSON.stringify(request);
  if (responses.has(fingerprint)) return responses.get(fingerprint);
  let result;
  if (recorded) {
    const pairs = replayTrace.pairs;
    const name = request.response_format.json_schema.name;
    const category = { presence: 'location', access: 'knowledge', custody: 'possession' };
    const content = name === 'lens_propose' ? { findings: pairs.map(p => ({ claim: p.a, opposition: p.b, category: category[p.domain] })) } :
      name === 'lens_observe' ? { readings: pairs.flatMap(p => p.interpretations?.map(r => r.raw) ?? []) } :
        { links: pairs.flatMap(p => p.links ?? []) };
    result = { choices: [{ finish_reason: 'stop', message: { content: JSON.stringify(content) } }] };
  } else {
    modelCalls++;
    result = await perform(request, options);
  }
  responses.set(fingerprint, result);
  return result;
}

const archive = { id: 'office', text: 'The noon bell chimed. At noon on Tuesday, Mara sat inside the shuttered ticket office at the station. She was reading an invoice by the window.' };
const sequential = { id: 'watch', text: 'On Wednesday morning, Mara stood in the tower of a lighthouse two miles from the station. She watched the fishing boats come in.' };
const simultaneous = { ...sequential, text: 'At that same moment on Tuesday, Mara stood in the tower of a lighthouse two miles from the station. She watched the fishing boats come in.' };
const attributed = { ...simultaneous, text: '“At that same moment on Tuesday, Mara stood in the lighthouse tower,” Nils claimed. He had only heard a rumor.' };
const book = { documentId: 'station-chronology', knownCharacters: ['Mara', 'Nils'], scenes: [archive, sequential],
  configuration: { rules: ['NL-NARRATIVE-DEPENDENCY'] } };
const session = new ManuscriptSession();
let revision = await session.submit(book);
const combinations = [
  ['chronological movement', [], 0, null],
  ['create the simultaneous placement', [{ kind: 'replace', scene: simultaneous }], 1, 'watch'],
  ['change the second assertion to testimony', [{ kind: 'replace', scene: attributed }], 0, null],
  ['relocate the disagreement', [{ kind: 'remove', sceneId: 'watch' },
    { kind: 'insert', index: 1, scene: { ...simultaneous, id: 'new-watch' } }], 1, 'new-watch'],
  ['restore ordinary travel after the relocate', [{ kind: 'replace', scene: { ...sequential, id: 'new-watch' } }], 0, null],
];
const rows = [];
for (const [label, edits, expected, sceneId] of combinations) {
  if (recorded) {
    replayTrace = recorded.get(label);
    assert.ok(replayTrace, label);
  }
  let submitMs = 0;
  for (const edit of edits) {
    const begin = performance.now();
    revision = (await session.update(revision, edit)).revision;
    submitMs = Math.max(submitMs, performance.now() - begin);
    if (edit.kind === 'insert') book.scenes.splice(edit.index, 0, edit.scene);
    else {
      const index = book.scenes.findIndex(s => s.id === (edit.sceneId ?? edit.scene.id));
      assert.ok(index >= 0);
      if (edit.kind === 'remove') book.scenes.splice(index, 1);
      else book.scenes[index] = edit.scene;
    }
  }
  const beforeCalls = modelCalls;
  const result = await session.analyzeContinuity(revision, provider, { model });
  revision = result.revision;
  const newCalls = modelCalls - beforeCalls;
  const fresh = await analyzeManuscriptContinuity(book, provider, { model });
  const exact = JSON.stringify(result.report) === JSON.stringify(fresh.report);
  assert.equal(modelCalls, beforeCalls + newCalls);
  spanAssertions(book.scenes, result.report.narrative);
  const { trace } = result;
  const found = trace.findings.length;
  const grounded = !sceneId || trace.findings.some(f => f.evidence.some(e => e.sceneId === sceneId));
  const row = { label, expected, found, grounded, exact, newCalls, submitMs,
    provider: recorded ? 'same recorded model outputs' : 'live structured completions', trace };
  console.log(JSON.stringify(row));
  rows.push(row);
}
console.error(JSON.stringify({ model, checkpoint, modelCalls, summary: rows.map(({ label, found, expected, exact }) => ({ label, found, expected, exact })),
  submitMs: quantiles(rows.slice(1).map(r => r.submitMs)), retainedStepMs: quantiles(rows.map(r => r.trace.retainedStepMs)),
}));
assert.ok(rows.every(r => r.expected === r.found && r.grounded && r.exact));
