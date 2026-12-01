import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { performance } from 'node:perf_hooks';
import { resolve } from 'node:path';
import api from '../index.js';

const [fixture, mode, scaleArg = '1', roundsArg = '100', baselineAddon] = process.argv.slice(2);
const scale = Number(scaleArg), rounds = Number(roundsArg);
if (!fixture || !['context', 'session'].includes(mode) || ![scale, rounds].every(n => Number.isSafeInteger(n) && n > 0)) {
  throw new Error('Supply manuscript.json, context or session, number of copies, and number of edits.');
}
const source = JSON.parse(readFileSync(fixture));
const manuscript = {
  ...source,
  scenes: Array.from({ length: scale }, (_, copy) => source.scenes.map(scene => ({ ...scene, id: scene.id + '-' + copy }))).flat(),
};
const budget = { maxWorkUnits: 32, maxMillis: 100, retainedBytes: 256 * 1024 * 1024 };
const addon = baselineAddon ? createRequire(import.meta.url)(resolve(baselineAddon)) : api;
const session = mode === 'session' ? new api.ManuscriptSession() : null;
const context = session ? null : new addon.ManuscriptContext(budget.retainedBytes);
const samples = { submit: [], first: [], completion: [], unchanged: [], workUnits: [], evaluated: [], timerInterval: [] };
let revision, report, retained, words;
function quantiles(values) {
  if (!values.length) return null;
  const sorted = [...values].sort((a, b) => a - b);
  return Object.fromEntries([50, 95, 99].map(p => ['p' + p, sorted[Math.ceil(p / 100 * sorted.length) - 1]]));
}
async function drain() {
  let units = 0, evaluated = 0;
  for (;;) {
    const delta = await session.step(revision, budget);
    units += delta.workUnits;
    evaluated += delta.narrativeObservationsEvaluated;
    retained = delta.retainedBytes;
    if (delta.priority === 'deep') return { units, evaluated };
    if (!delta.workUnits || delta.diagnostics.some(d => d.code === 'retained_budget_exhausted')) {
      throw new Error('Analysis could not reach the requested completeness at the specified budget.');
    }
  }
}
const start = performance.now();
let initialSubmitMs;
if (session) {
  const initial = session.submit(manuscript);
  initialSubmitMs = performance.now() - start;
  revision = await initial;
  await drain();
} else {
  const initial = context.analyzeAsync(manuscript);
  initialSubmitMs = performance.now() - start;
  report = await initial;
}
const coldMs = performance.now() - start;
let last = performance.now();
const timer = setInterval(() => {
  const now = performance.now();
  samples.timerInterval.push(now - last);
  last = now;
}, 1);
try {
  for (let i = 0; i < rounds; i++) {
    const scene = manuscript.scenes[(i * 37) % manuscript.scenes.length];
    const at = scene.text.length;
    const replacement = i % 2 ? ' She took a breath.' : ' The bell rang.';
    scene.text += replacement;
    const t = performance.now();
    if (session) {
      const job = session.update(revision, { kind: 'text', sceneId: scene.id, start: at, end: at, replacement });
      samples.submit.push(performance.now() - t);
      revision = (await job).revision;
      const local = await session.step(revision, { ...budget, priority: 'local', visibleScenes: [scene.id], visibleOnly: true, maxWorkUnits: 1 });
      assert.equal(local.metrics[0].sceneId, scene.id);
      samples.first.push(performance.now() - t);
      const { units, evaluated } = await drain();
      samples.workUnits.push(units + local.workUnits);
      samples.evaluated.push(evaluated);
    } else {
      const job = context.analyzeAsync(manuscript);
      samples.submit.push(performance.now() - t);
      report = await job;
      samples.first.push(performance.now() - t);
      const stats = context.stats();
      retained = stats.retainedBytes;
      samples.workUnits.push(stats.recomputedScenes);
    }
    samples.completion.push(performance.now() - t);
    if (i % 5 === 0) {
      const t = performance.now();
      if (session) assert.equal((await session.step(revision, budget)).workUnits, 0);
      else await context.analyzeAsync(manuscript);
      samples.unchanged.push(performance.now() - t);
    }
  }
} finally {
  clearInterval(timer);
}
const peakRssBytes = process.resourceUsage().maxRSS * 1024;
if (session) {
  [, report] = await session.currentReport();
  assert.deepEqual(report, await api.analyzeManuscriptAsync(manuscript));
}
words = report.metrics.reduce((sum, row) => sum + row.wordCount, 0);
console.log(JSON.stringify({
  mode, scale, rounds, scenes: manuscript.scenes.length, initialWords: words - rounds * 3 - Math.floor(rounds / 2),
  coldMs, initialSubmitMs, ...Object.fromEntries(Object.entries(samples).map(([k, v]) => [k, quantiles(v)])),
  peakRssBytes, retained, findings: report.findings.length, observations: report.narrative?.observations.length,
  ...session && { equivalentToFresh: true },
}));
