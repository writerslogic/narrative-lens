import assert from 'node:assert/strict';
import { ManuscriptSession } from '../../index.mjs';
import { drain, manuscript, quantiles } from './common.mjs';

const filler = ' The light fell across the long empty hall.'.repeat(95);
const scenes = Array.from({ length: 100 }, (_, i) => ({
  id: 'scene-' + i,
  text: `Anna wanted to leave through door ${i}. Anna decided to leave through door ${i}.` + filler,
}));
const session = new ManuscriptSession();
const revision = await session.submit(manuscript('preview', scenes));
await drain(session, revision);

async function measure(operation) {
  const samples = [];
  for (const { id } of scenes.slice(0, 20)) {
    const start = performance.now();
    const result = await operation(id);
    samples.push(performance.now() - start);
    assert.ok(result.length);
  }
  return quantiles(samples);
}

const decisionsMs = await measure(() => session.decisions(revision));
const previewMs = await measure(async sceneId => {
  const preview = await session.previewEdit(revision, { kind: 'remove', sceneId });
  assert.equal(preview.revision, revision);
  assert.equal(preview.requiresExtraction, false);
  return preview.impacts;
});
assert.equal((await session.currentReport())[0], revision);
console.log(JSON.stringify({ scenes: scenes.length, samples: 20, decisionsMs, previewMs }));
