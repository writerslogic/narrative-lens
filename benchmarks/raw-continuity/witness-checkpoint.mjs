import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { appendFileSync, readFileSync } from 'node:fs';
import { ask, proposedPairs, sourceLines } from './learned.mjs';
import { digest, joined, load } from './corpus.mjs';

const [corpus, adapter, directFile, witnessesFile, output, endpoint, model] = process.argv.slice(2);
assert.ok(model, 'Pass CORPUS GRAPH_ADAPTER DIRECT_PREDICTIONS WITNESSES OUTPUT ENDPOINT MODEL');
const cases = new Map(JSON.parse(readFileSync(witnessesFile)).items.map(row => [row.id, row]));
const direct = new Map(readFileSync(directFile, 'utf8').trim().split('\n').map(line => {
  const row = JSON.parse(line);
  assert.equal(row.mode, 'direct');
  return [row.id, row];
}));
const inputs = load(corpus).filter(work => cases.has(work.id));
assert.equal(inputs.length, cases.size);
const hashFiles = paths => digest(Buffer.concat(paths.map(path => readFileSync(path))));
const prompts = hashFiles([new URL('./learned.mjs', import.meta.url)]);
const source = hashFiles([corpus]);
const input = hashFiles([directFile, witnessesFile]);
for (const work of inputs) {
  const started = performance.now();
  const graph = JSON.parse(execFileSync(adapter, [], {
    input: JSON.stringify({ scenes: work.scenes }) + '\n', encoding: 'utf8', maxBuffer: 16 * 1024 * 1024,
  }));
  assert.ok(!graph.error, graph.error);
  const graphMs = performance.now() - started;
  const lines = sourceLines(work, graph);
  const sha256 = digest(joined(work.scenes));
  const prediction = direct.get(work.id);
  assert.equal(prediction?.sha256, sha256);
  const predicted = proposedPairs(prediction.result, lines);
  const witness = cases.get(work.id).witnesses.map(([claim, opposition, clock]) => {
    assert.ok(lines[claim - 1] && lines[opposition - 1] && lines[clock - 1]);
    return { claim, opposition, clock, a: Math.min(claim, opposition), b: Math.max(claim, opposition) };
  });
  const byCondition = {};
  for (const [condition, pairs] of [['predicted', predicted], ['witness', witness]]) {
    byCondition[condition] = { pairs, ...await ask(endpoint === 'horde' ? endpoint : Number(endpoint),
      work, lines, 'verified', pairs, model) };
  }
  appendFileSync(output, JSON.stringify({ id: work.id, sha256, model, prompts, source, input, graphMs,
    proposal: { result: prediction.result, runtime: prediction.ms, invalid: prediction.result === null },
    ...byCondition }) + '\n');
}
