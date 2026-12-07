import assert from 'node:assert/strict';
import { appendFileSync, existsSync, readFileSync } from 'node:fs';
import { ask, sourceLines } from './learned.mjs';
import { digest, joined, load } from './corpus.mjs';

const [corpus, manifest, original, continuation] = process.argv.slice(2);
assert.ok(continuation, 'Pass CORPUS MANIFEST ORIGINAL_PREDICTIONS CONTINUATION');
const rows = path => readFileSync(path, 'utf8').trim().split('\n').filter(Boolean).map(JSON.parse);
const initial = rows(original);
assert.ok(initial.length > 0);
const { model, revision } = initial[0];
assert.equal(model, 'Qwen/Qwen3.8-Flash-Next');
assert.ok(initial.every(r => r.model === model && r.revision === revision && r.mode === 'direct'));
const resumed = existsSync(continuation) ? rows(continuation) : [];
const existing = new Map([...initial, ...resumed].map(r => [r.id, r.sha256]));
assert.equal(existing.size, initial.length + resumed.length);
const selected = new Map(JSON.parse(readFileSync(manifest)).included.map(r => [r.id, r.sha256]));
const prompts = digest(readFileSync(new URL('./learned.mjs', import.meta.url)));
for (const work of load(corpus)) {
  if (!selected.has(work.id)) continue;
  assert.match(work.id, /^flawed_fictions_long_\d+$/);
  const sha256 = digest(joined(work.scenes));
  assert.equal(sha256, selected.get(work.id));
  if (existing.has(work.id)) {
    assert.equal(sha256, existing.get(work.id));
    continue;
  }
  let prediction;
  try {
    prediction = await ask('horde', work, sourceLines(work), 'direct', [], model);
  } catch (error) {
    const denied = /^Anonymous Horde HTTP (\d{3}) \((\w+)\) for flawed_fictions_long_\d+$/.exec(error.message);
    if (!denied) throw error;
    prediction = { result: null, finish: 'provider_rejected', error: { status: Number(denied[1]), code: denied[2] } };
  }
  appendFileSync(continuation, JSON.stringify({ id: work.id, sha256, model, mode: 'direct', revision,
    resumedProtocol: { promptSource: prompts, originalRows: initial.length }, ...prediction }) + '\n');
}
