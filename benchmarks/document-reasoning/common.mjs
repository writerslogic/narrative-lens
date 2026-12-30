import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { performance } from 'node:perf_hooks';
import { ManuscriptSession } from '../../index.mjs';

export const rules = ['NL-NARRATIVE-DEPENDENCY'];
export const digest = text => createHash('sha256').update(text).digest('hex');
export const joined = scenes => scenes.map(s => s.text).join('\n\n');
export const configuration = { rules, nli: 'disabled' };

export function manuscript(documentId, scenes) {
  return { documentId, scenes, configuration };
}

export async function attach(session, revision, scenes, data, extractionId = 'evidence-v1') {
  const source = { extractionId, sha256: digest(joined(scenes)), scenes: await session.narrativeSourceScenes(revision) };
  return (await session.setNarrativeEvidence(revision, { source, statements: data.statements, relations: data.relations })).revision;
}

export async function drain(session, revision, { requireNarrative = true } = {}) {
  const started = performance.now();
  let evaluated = 0, work = 0;
  for (let i = 0; i < 64; i++) {
    const delta = await session.step(revision, { maxMillis: 30000, maxWorkUnits: 1024 });
    assert.equal(delta.revision, revision);
    assert.ok(!delta.diagnostics.some(d => d.code === 'retained_budget_exhausted'));
    evaluated += delta.narrativeObservationsEvaluated;
    work += delta.workUnits;
    if (delta.priority === 'deep') {
      const ms = performance.now() - started;
      const [current, report] = await session.currentReport();
      assert.equal(current, revision);
      assert.ok(report && (!requireNarrative || report.narrative));
      return { report, evaluated, work, retainedBytes: delta.retainedBytes, ms };
    }
  }
  throw new Error('Session did not reach a deep report');
}

export async function fresh(book, data, extractionId) {
  const session = new ManuscriptSession();
  const initial = await session.submit(book);
  const revision = await attach(session, initial, book.scenes, data, extractionId);
  return drain(session, revision);
}

export function quantiles(samples) {
  const sorted = [...samples].sort((a, b) => a - b);
  return Object.fromEntries([50, 95, 99].map(p => [
    `p${p}`, sorted.length ? Number(sorted[Math.ceil(p / 100 * sorted.length) - 1].toFixed(4)) : null,
  ]));
}

export function metrics(rows) {
  const confusion = { tp: 0, fp: 0, fn: 0, tn: 0 };
  let decided = 0, correct = 0, exactEvidence = 0, exactConflict = 0, correctRejections = 0, unresolved = 0, work = 0, invalid = 0;
  for (const { gold, predicted, exact } of rows) {
    const yes = value => value === 'contradicted';
    const a = yes(gold), p = yes(predicted);
    if (gold === 'unresolved') unresolved++;
    if (predicted === 'invalid') {
      invalid++;
      if (a) confusion.fn++;
      continue;
    }
    confusion[a ? p ? 'tp' : 'fn' : p ? 'fp' : 'tn']++;
    if (gold === predicted) {
      correct++;
      exactEvidence += Number(exact && gold !== 'unresolved');
      exactConflict += Number(exact && gold === 'contradicted');
    }
    if (gold !== 'unresolved' && predicted === gold) work++;
    if (predicted === 'unresolved' && gold === 'unresolved') correctRejections++;
    if (predicted !== 'unresolved') decided++;
  }
  const { tp, fp, fn, tn } = confusion;
  return {
    n: rows.length, ...confusion, invalid,
    precision: tp + fp ? tp / (tp + fp) : null,
    recall: tp + fn ? tp / (tp + fn) : null,
    f1: tp + fp + fn ? 2 * tp / (2 * tp + fp + fn) : null,
    accuracy: correct / rows.length,
    binaryAccuracy: (tp + tn) / rows.length,
    sufficientEvidenceRate: rows.length > unresolved ? exactEvidence / (rows.length - unresolved) : null,
    conflictEvidenceRecall: tp + fn ? exactConflict / (tp + fn) : null,
    coverage: decided / rows.length,
    selectiveAccuracy: decided ? work / decided : null,
    unresolvedRecall: unresolved ? correctRejections / unresolved : null,
    unresolvedPrecision: rows.length > decided + invalid ? correctRejections / (rows.length - decided - invalid) : null,
  };
}

export function paired(a, b, stat = rows => metrics(rows).accuracy, clusters = a.map((_, i) => i)) {
  assert.equal(a.length, b.length);
  assert.equal(a.length, clusters.length);
  const grouped = new Map();
  for (const [i, key] of clusters.entries()) {
    const group = grouped.get(key) ?? [];
    group.push(i);
    grouped.set(key, group);
  }
  const groups = [...grouped.values()];
  let seed = 108129581;
  const values = Array.from({ length: 2000 }, () => {
    const ids = groups.flatMap(() => {
      seed = (Math.imul(1664525, seed) + 1013904223) >>> 0;
      return groups[Math.floor(seed * groups.length / 2 ** 32)];
    });
    return stat(ids.map(i => a[i])) - stat(ids.map(i => b[i]));
  }).sort((x, y) => x - y);
  return { clusters: groups.length, delta: stat(a) - stat(b), low95: values[50], high95: values[1949] };
}

export function spanAssertions(scenes, reading) {
  const sources = [...reading.observations.map(o => o.source), ...reading.relations?.map(r => r.cue) ?? []];
  const text = new Map(scenes.map(s => [s.id, s.text]));
  for (const e of sources) {
    const source = text.get(e.sceneId);
    assert.equal(source.slice(e.range.utf16Start, e.range.utf16End), e.quote);
    assert.equal(Buffer.from(source).subarray(e.range.byteStart, e.range.byteEnd).toString(), e.quote);
  }
}
