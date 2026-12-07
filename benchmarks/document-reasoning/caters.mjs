import assert from 'node:assert/strict';
import { readFileSync, readdirSync } from 'node:fs';
import { join } from 'node:path';
import { fresh, manuscript, paired, spanAssertions } from './common.mjs';
import { project } from './graph.mjs';

const key = (a, b) => a + '/' + b;
const score = (counts, found, gold) => {
  const hits = [...found].filter(edge => gold.has(edge)).length;
  counts.tp += hits;
  counts.fp += found.size - hits;
  counts.fn += gold.size - hits;
};

function loadPair(path) {
  const text = readFileSync(path + '.txt', 'utf8');
  const labels = readFileSync(path + '.ann', 'utf8');
  const offsets = [0];
  for (const c of text) offsets.push(offsets.at(-1) + c.length);
  const stories = [];
  let cursor = 0;
  for (const paragraph of text.split('***\n')) {
    const scenes = [];
    for (const m of paragraph.matchAll(/[^\r\n]+/g)) {
      const raw = m[0];
      if (!raw.trim()) continue;
      const id = 's' + scenes.length;
      scenes.push({ id, text: raw, offset: cursor + m.index });
    }
    if (scenes.length) stories.push({ scenes, mentions: [], before: new Set(), cause: new Set() });
    cursor += paragraph.length + 4;
  }
  const index = new Map();
  for (const row of labels.split('\n')) {
    const match = /^(T\d+)\tEvent (\d+) (\d+)\t(.*)$/.exec(row);
    if (!match) continue;
    const [, id, a, b, quote] = match;
    const [start, stop] = [offsets[Number(a)], offsets[Number(b)]];
    assert.equal(text.slice(start, stop), quote);
    for (const story of stories) {
      const scene = story.scenes.find(s => start >= s.offset && stop <= s.offset + s.text.length);
      if (scene) {
        const span = [start, stop].map(x => Buffer.byteLength(scene.text.slice(0, x - scene.offset)));
        story.mentions.push({ id, sceneId: scene.id, span });
        index.set(id, story);
        break;
      }
    }
  }
  for (const row of labels.split('\n')) {
    const match = /^R\d+\t([A-Z_]+) Arg1:(T\d+) Arg2:(T\d+)/.exec(row);
    if (!match) continue;
    const [, kind, from, to] = match;
    const doc = index.get(from);
    if (!doc || doc !== index.get(to)) continue;
    if (kind.endsWith('BEFORE')) doc.before.add(key(from, to));
    if (kind.startsWith('CAUSE_')) doc.cause.add(key(from, to));
  }
  return stories;
}

export async function evaluateCaters(binary, folder) {
  const counters = ['rawBefore', 'establishedBefore', 'rawCause', 'establishedCause'];
  const metrics = Object.fromEntries(counters.map(name => [name, { tp: 0, fp: 0, fn: 0 }]));
  const perWork = Object.fromEntries(counters.map(name => [name, []]));
  let works = 0, goldEvents = 0, mappedEvents = 0;
  for (const file of readdirSync(folder).filter(s => s.endsWith('.ann')).sort()) {
    for (const story of loadPair(join(folder, file.slice(0, -4)))) {
      const scenes = story.scenes.map(({ id, text }) => ({ id, text }));
      const data = project(binary, scenes);
      const { report } = await fresh(manuscript('caters-' + works, scenes), data, 'graph-candidate');
      const r = report.narrative;
      spanAssertions(scenes, r);
      const goldId = o => {
        const matched = story.mentions.filter(m => m.sceneId === o.source.sceneId && o.trigger &&
          m.span[0] <= o.trigger.byteStart && o.trigger.byteEnd <= m.span[1]);
        return matched.length === 1 ? matched[0].id : o.id;
      };
      const endpoints = r.observations.map(goldId);
      const relationEdges = rows => new Set(rows.map(r => key(endpoints[r.from], endpoints[r.to])));
      const consume = kind => r.inferences.filter(i => i.kind === kind && i.status === 'established' && i.relation !== undefined)
        .map(i => r.relations[i.relation]);
      for (const [name, edges, gold] of [
        ['rawBefore', (r.relations ?? []).filter(r => r.kind === 'before'), story.before],
        ['establishedBefore', consume('temporal_sequence'), story.before],
        ['rawCause', (r.relations ?? []).filter(r => r.kind === 'cause'), story.cause],
        ['establishedCause', consume('textual_cause'), story.cause],
      ]) {
        const found = relationEdges(edges);
        const work = { tp: 0, fp: 0, fn: 0 };
        score(work, found, gold);
        for (const k of ['tp', 'fp', 'fn']) metrics[name][k] += work[k];
        perWork[name].push(work);
      }
      goldEvents += story.mentions.length;
      mappedEvents += new Set(endpoints.filter(s => /^T\d+$/.test(s))).size;
      works++;
    }
  }
  for (const row of Object.values(metrics)) {
    row.precision = row.tp + row.fp ? row.tp / (row.tp + row.fp) : null;
    row.recall = row.tp + row.fn ? row.tp / (row.tp + row.fn) : null;
    row.f1 = row.tp + row.fp + row.fn ? 2 * row.tp / (2 * row.tp + row.fp + row.fn) : null;
  }
  const statistic = key => rows => {
    const {tp, fp, fn} = rows.reduce((sum, r) =>
      ({tp: sum.tp + r.tp, fp: sum.fp + r.fp, fn: sum.fn + r.fn}), {tp: 0, fp: 0, fn: 0});
    return key === 'precision' ? tp / Math.max(1, tp + fp) : 2 * tp / Math.max(1, 2 * tp + fp + fn);
  };
  return { works, goldEvents, mappedEvents, metrics,
    pairedBeforePrecision: paired(perWork.establishedBefore, perWork.rawBefore, statistic('precision')),
    pairedBeforeF1: paired(perWork.establishedBefore, perWork.rawBefore, statistic('f1')),
  };
}
