import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { analyzeManuscriptContinuity } from '../../index.mjs';
import { digest, joined, load } from './corpus.mjs';
import { proofSources, recordedProvider } from './replay-provider.mjs';

const [corpus, predictions, option] = process.argv.slice(2);
const allowUnrecorded = option === '--allow-unrecorded';
assert.ok(predictions && (!option || allowUnrecorded), 'Pass CORPUS RECORDED_PUBLIC_JSONL [--allow-unrecorded]');
const source = readFileSync(predictions, 'utf8');
const addonSha256 = digest(readFileSync(process.env.NAPI_RS_NATIVE_LIBRARY_PATH));
const revision = digest(Buffer.concat([Buffer.from(source), Buffer.from(option ?? ''), ...['../../index.js', '../../semantic-projection.cjs', './replay-provider.mjs',
  './replay-predictions.mjs'].map(path => readFileSync(new URL(path, import.meta.url)))]));
const works = new Map(load(corpus).map(w => [w.id, w]));
for (const original of source.trim().split('\n').map(JSON.parse)) {
  const work = works.get(original.id);
  assert.ok(work);
  assert.equal(original.mode, 'public');
  assert.equal(original.addonSha256, addonSha256);
  assert.equal(original.sha256, digest(joined(work.scenes)));
  const { provider, checkComplete, coverage } = recordedProvider(original.trace, allowUnrecorded);
  const begin = performance.now();
  const { trace, report } = await analyzeManuscriptContinuity({ documentId: work.id, scenes: work.scenes,
    configuration: { rules: ['NL-NARRATIVE-DEPENDENCY'], nli: 'disabled' } }, provider, { model: original.model });
  if (!allowUnrecorded) checkComplete();
  assert.deepEqual(trace.passages, original.trace.passages);
  assert.deepEqual(trace.observations, original.trace.observations);
  assert.deepEqual(trace.pairs.map(p => [p.a, p.b]), original.trace.pairs.map(p => [p.a, p.b]));
  const readings = t => t.pairs.flatMap(p => p.interpretations?.map(r => r.raw) ?? []);
  const links = t => t.pairs.flatMap(p => p.links ?? []);
  if (allowUnrecorded) {
    for (const decisions of [readings, links]) {
      const prior = new Set(decisions(original.trace).map(d => JSON.stringify(d)));
      assert.ok(decisions(trace).every(d => prior.has(JSON.stringify(d))), 'Replay introduced an unrecorded interpretation');
    }
  } else {
    assert.deepEqual(readings(trace), readings(original.trace));
    assert.deepEqual(links(trace), links(original.trace));
  }
  console.log(JSON.stringify({ id: work.id, sha256: original.sha256, model: original.model, mode: 'public', revision, addonSha256,
    originalModelMs: original.trace.modelMs, originalRevision: original.revision, liveModelCalls: 0, replayCoverage: coverage(),
    totalMs: performance.now() - begin, reportFindings: report.findings, trace: { ...trace, inferences: proofSources(trace, report) } }));
}
