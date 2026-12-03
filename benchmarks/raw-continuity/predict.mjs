import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { appendFileSync, existsSync, readFileSync } from 'node:fs';
import { parseArgs } from 'node:util';
import { digest, joined, load } from './corpus.mjs';
import { ask, mergePairs, proposedPairs, reviewPairs, sourceLines } from './learned.mjs';
import { rankPairs } from './ranker.mjs';
import { graphStateReadings } from './graph-states.mjs';

const { values, positionals } = parseArgs({
  allowPositionals: true,
  options: {
    manifest: { type: 'string' },
    id: { type: 'string', multiple: true },
    jobs: { type: 'string', default: '1' },
    model: { type: 'string' },
    pairs: { type: 'string' },
    ranker: { type: 'string' },
    proposals: { type: 'string' },
  },
});
const [mode, port, corpus, graph, output] = positionals;
assert.ok(['extract', 'direct', 'paired', 'pair-direct', 'scout', 'guided', 'focused', 'verified', 'graph-states'].includes(mode) &&
  port && corpus && graph && output && values.model,
  'Pass extract|direct|paired|pair-direct|scout|guided PORT CORPUS GRAPH_ADAPTER OUTPUT --model MODEL_ID');
const jobs = Number(values.jobs);
assert.ok(Number.isInteger(jobs) && jobs >= 1 && jobs <= 8);
const endpoint = port === 'horde' ? port : Number(port);
const corpusWorks = load(corpus);
const manifest = values.manifest && JSON.parse(readFileSync(values.manifest)).included;
const selected = new Set(manifest?.map(row => row.id) ?? values.id ?? corpusWorks.map(w => w.id));
const works = corpusWorks.filter(w => selected.has(w.id));
assert.equal(works.length, selected.size);
if (endpoint === 'horde') {
  assert.ok(works.every(w => /^flawed_fictions_(?:long_)?\d+$/.test(w.id)),
    'Anonymous remote inference accepts published study works only');
  assert.ok(jobs <= 2);
}
const ranked = values.pairs && new Map(readFileSync(values.pairs, 'utf8').trim().split('\n').map(line => {
  const row = JSON.parse(line);
  return [row.id, row];
}));
const ranker = values.ranker && JSON.parse(readFileSync(values.ranker, 'utf8')).coefficients;
const proposals = values.proposals && new Map(readFileSync(values.proposals, 'utf8').trim().split('\n').map(line => {
  const row = JSON.parse(line);
  assert.equal(row.mode, 'direct');
  return [row.id, row];
}));
if (mode === 'verified') assert.ok(proposals && works.every(work => proposals.has(work.id)));
if (mode === 'paired' || mode === 'pair-direct') {
  assert.ok(ranked && works.every(work => ranked.has(work.id)), 'Pair-focused inference requires ranked pairs for every manuscript');
}
const revision = digest(Buffer.concat([
  readFileSync(new URL('./learned.mjs', import.meta.url)),
  readFileSync(new URL('./ranker.mjs', import.meta.url)),
  readFileSync(new URL('./graph-states.mjs', import.meta.url)),
  readFileSync(new URL('./chronicle.mjs', import.meta.url)),
  Buffer.from(JSON.stringify(ranker ?? null)),
  Buffer.from(values.pairs ? digest(readFileSync(values.pairs)) : ''),
  Buffer.from(values.proposals ? digest(readFileSync(values.proposals)) : ''),
]));
const current = new Map(existsSync(output) ? readFileSync(output, 'utf8').trim().split('\n')
  .filter(Boolean).map(line => {
    const row = JSON.parse(line);
    assert.equal(row.model, values.model);
    assert.equal(row.mode, mode);
    assert.equal(row.revision, revision);
    return [row.id, row];
  }) : []);
const pending = [];
for (const work of works) {
  const sha256 = digest(joined(work.scenes));
  const expected = manifest?.find(row => row.id === work.id)?.sha256;
  if (expected) assert.equal(sha256, expected);
  if (current.has(work.id)) {
    assert.equal(sha256, current.get(work.id).sha256);
  } else {
    pending.push({ work, sha256 });
  }
}

const queue = pending.values();
await Promise.all(Array.from({ length: jobs }, async () => {
  for (const { work, sha256 } of queue) {
    const upstream = ['extract', 'scout', 'guided', 'focused', 'verified', 'graph-states'].includes(mode) ? JSON.parse(execFileSync(graph, {
      input: JSON.stringify({ scenes: work.scenes }) + '\n', encoding: 'utf8', maxBuffer: 16 * 1024 * 1024,
    })) : undefined;
    if (upstream) assert.ok(!upstream.error, upstream.error);
    const lines = sourceLines(work, upstream);
    const candidatePairs = ranker
      ? rankPairs(ranked?.get(work.id), ranker, 5)
      : reviewPairs(ranked?.get(work.id));
    let prediction;
    if (mode === 'graph-states') {
      prediction = { result: graphStateReadings(lines, Buffer.from(joined(work.scenes))), finish: 'stop', ms: 0 };
    } else if (mode === 'verified') {
      const source = proposals.get(work.id);
      assert.equal(source.sha256, sha256);
      const pairs = proposedPairs(source.result, lines);
      prediction = await ask(endpoint, work, lines, 'verified', pairs, values.model);
      if (prediction.result) {
        const structural = graphStateReadings(lines, Buffer.from(joined(work.scenes)));
        prediction.result.candidates.push(...structural.candidates);
      }
    } else if (mode === 'guided' || mode === 'focused') {
      const proposal = await ask(endpoint, work, lines, mode === 'focused' ? 'chronicle' : 'scout', [], values.model);
      const proposed = proposedPairs(proposal.result, lines);
      const pairs = mergePairs(proposed.slice(0, 3), candidatePairs);
      prediction = await ask(endpoint, work, lines, 'paired', pairs, values.model);
      prediction.scout = { result: proposal.result, ms: proposal.ms, finish: proposal.finish };
      prediction.ms += proposal.ms;
    } else {
      prediction = await ask(endpoint, work, lines, mode, candidatePairs, values.model);
    }
    appendFileSync(output, JSON.stringify({ id: work.id, sha256, model: values.model, mode, revision, ...prediction }) + '\n');
  }
}));
