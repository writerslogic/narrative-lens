import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { readFileSync, readdirSync } from 'node:fs';
import { join } from 'node:path';
import { performance } from 'node:perf_hooks';
import { digest, manuscript, fresh, metrics, paired, quantiles, spanAssertions } from './common.mjs';

export function project(binary, scenes) {
  const result = JSON.parse(execFileSync(binary, { input: JSON.stringify({ scenes }) + '\n',
    encoding: 'utf8', maxBuffer: 64 * 1024 * 1024 }));
  assert.ok(!result.error, result.error);
  return result;
}

const temporalControls = [
  { label: 'reverse-dateline', text: 'In 1904 Alice opened the gate.\n\nOn 1901-03-04 Robert inspected the gate.', status: 'established' },
  { label: 'modal-flashback', text: 'The alarm rang.\n\nTwo hours earlier, Nora might have closed the hatch.', status: 'unresolved' },
];

export async function projectionControls(binary) {
  const rows = [];
  for (const { label, text, status } of temporalControls) {
    const split = text.split('\n\n').map((text, i) => ({ id: 'passage-' + i, text }));
    const expected = { single: null, split: null };
    for (const [mode, scenes] of [['single', [{ id: 'all', text }]], ['split', split]]) {
      const data = project(binary, scenes);
      const { report } = await fresh(manuscript(label + '-' + mode, scenes), data, 'graph-candidate');
      const r = report.narrative;
      spanAssertions(scenes, r);
      const relation = r.relations.find(x => x.kind === 'before');
      const row = r.inferences.find(x => x.kind === 'temporal_sequence' && x.relation !== undefined);
      assert.ok(relation);
      assert.equal(data.extracted_relations.before, 1);
      assert.equal(data.cross_scene_relations.before ?? 0, Number(mode === 'split'));
      assert.equal(row.status, status);
      const without = await fresh(manuscript(label + '-' + mode, scenes), {
        ...data, relations: data.relations.filter(x => x.kind !== 'before'),
      });
      assert.equal(without.report.narrative.inferences.filter(r => r.kind === 'temporal_sequence').length, 0);
      expected[mode] = { status: row.status, cue: relation.cue.quote, from: r.observations[relation.from].trigger,
        to: r.observations[relation.to].trigger, fromScene: r.observations[relation.from].source.sceneId,
        toScene: r.observations[relation.to].source.sceneId };
    }
    const localBeforeLinks = split.reduce((n, s) => n + (project(binary, [s]).extracted_relations.before ?? 0), 0);
    assert.equal(localBeforeLinks, 0);
    rows.push({ label, ...expected, localBeforeLinks });
  }
  for (const [year, status, witnesses] of [['1990', 'established', ['state']], ['1992', 'unresolved', []]]) {
    const scenes = [
      { id: 'change', text: 'Nora changed from quiet to restless in 1991.' },
      { id: 'state', text: 'Nora was quiet in ' + year + '.' },
    ];
    const data = project(binary, scenes);
    const { report } = await fresh(manuscript('transition-' + year, scenes), data, 'graph-candidate');
    const row = report.narrative.inferences.find(r => r.kind === 'state_change');
    assert.equal(row?.status, status);
    const witnessScenes = row.support.map(i => report.narrative.observations[i].source.sceneId);
    assert.deepEqual(witnessScenes, witnesses);
    rows.push({ label: 'transition-' + year, status, witnessScenes });
  }
  return rows;
}

function plain(text) {
  return text.replace(/<\/?(?:p|li|br|m)(?:\s*\/)?>/gi, ' ')
    .replace(/&(amp|lt|gt|quot|apos|nbsp|#39);/g, (_, ref) =>
      ({ amp: '&', lt: '<', gt: '>', quot: '"', apos: "'", nbsp: ' ', '#39': "'" })[ref])
    .replace(/\s+/g, ' ').trim();
}

const normalize = text => plain(text).normalize('NFKC').toLowerCase().replace(/\[.*?\]/g, '')
  .replace(/[^\p{L}\p{N}\s]/gu, '').replace(/\s+/g, ' ').trim();
const segmenter = new Intl.Segmenter('en', { granularity: 'sentence' });

function sentences(text) {
  return [...segmenter.segment(text)].map(({ segment }) => normalize(segment)).filter(Boolean);
}

function sourceLines(storySentences, field) {
  const items = field.split('</li>').flatMap(line => sentences(plain(line))).filter(s => s !== 'na');
  return new Set(storySentences.filter(s => items.some(item => item && s.includes(item))));
}

function possibleLines(storySentences, quote) {
  const parts = sentences(quote);
  return storySentences.filter(s => parts.some(part => s.includes(part)));
}

export function publishedWorks(filename) {
  return JSON.parse(readFileSync(filename, 'utf8')).map(row => {
    const scenes = row.story.split('</p>').map(plain).filter(Boolean)
      .map((text, i) => ({ id: 'p' + i, text }));
    const storySentences = scenes.flatMap(s => sentences(s.text));
    return { book: manuscript(row.example_id, scenes), gold: row.cont_error ? 'contradicted' : 'established',
      storySentences, offending: sourceLines(storySentences, row.cont_error_lines), opposing: sourceLines(storySentences, row.contradicted_lines) };
  });
}

export function pairedSpanMatch(work, a, b) {
  const match = (left, right) => possibleLines(work.storySentences, left).some(s => work.offending.has(s)) &&
    possibleLines(work.storySentences, right).some(s => work.opposing.has(s));
  return match(a, b) || match(b, a);
}

export function publishedClusters(works) {
  const parent = works.map((_, i) => i);
  const tokens = works.map(work => {
    const words = work.storySentences.join(' ').split(' ');
    return new Set(words.slice(4).map((_, i) => words.slice(i, i + 5).join(' ')));
  });
  const find = i => parent[i] === i ? i : (parent[i] = find(parent[i]));
  for (let i = 0; i < works.length; i++) {
    for (let j = 0; j < i; j++) {
      const a = tokens[i], b = tokens[j];
      if (Math.min(a.size, b.size) < Math.max(a.size, b.size) * 0.6) continue;
      let intersection = 0;
      for (const gram of a) if (b.has(gram)) intersection++;
      if (intersection / (a.size + b.size - intersection) >= 0.6) parent[find(i)] = find(j);
    }
  }
  return parent.map((_, i) => find(i));
}

function scoreStory(work, findings) {
  const predicted = findings.length ? 'contradicted' : 'unresolved';
  const exact = findings.some(f => f.evidence.some(a => a.role === 'primary' &&
    f.evidence.some(b => b.role === 'conflict' && pairedSpanMatch(work, a.quote, b.quote))));
  return { gold: work.gold, predicted, exact };
}

function rawGraphJudgment(scenes, data, closure) {
  const { statements, relations } = data;
  const bytes = Buffer.from(scenes.map(s => s.text).join('\n\n'));
  const isWorld = s => s.semantics.scope.kind === 'narrated' &&
    !relations.some(r => r.kind === 'content' && r.to === s.id);
  const world = statements.filter(isWorld);
  const offsets = new Map(world.map(s => [s.id, s]));
  const findings = [];
  const add = (a, b) => findings.push({ evidence: [[a, 'primary'], [b, 'conflict']].map(([s, role]) =>
    ({ role, quote: bytes.subarray(...s.span).toString() })) });
  const tracks = new Map();
  for (const s of world.filter(s => s.fact.role === 'assertion')) {
    const key = [s.fact.thread, s.fact.actor, s.interval?.lane, s.interval?.perspective].join('\0');
    const others = tracks.get(key) ?? [];
    for (const previous of others) {
      if (s.fact.value !== previous.fact.value && s.interval && previous.interval && s.interval.earliest === s.interval.latest &&
          previous.interval.earliest === previous.interval.latest && previous.interval.latest === s.interval.latest) add(s, previous);
    }
    others.push(s);
    tracks.set(key, others);
  }
  const forward = new Map();
  const edges = relations.filter(r => r.kind === 'before' && offsets.has(r.from) && offsets.has(r.to));
  for (const r of edges) {
    const next = forward.get(r.from) ?? [];
    next.push(r.to);
    forward.set(r.from, next);
  }
  for (const { from, to } of edges) {
    const a = offsets.get(from), b = offsets.get(to);
    let bad = a.interval && b.interval && b.interval.latest < a.interval.earliest;
    if (closure && !bad) {
      const pending = [to], seen = new Set(pending);
      for (const v of pending) for (const next of forward.get(v) ?? []) if (!seen.has(next)) {
        pending.push(next); seen.add(next);
      }
      bad = seen.has(from);
    }
    if (bad) add(b, a);
  }
  return findings;
}

export async function externalQuality(binary, filename) {
  const works = publishedWorks(filename);
  const clusters = publishedClusters(works);
  const lens = [], flat = [], links = [], failures = [], extractionMs = [], firstFindingMs = [];
  const counts = { statements: 0, mappedStatements: 0, links: 0, transported: 0, semantic: {}, typedStatus: {}, observedWorks: 0,
    goldWithAlignablePair: works.filter(w => w.offending.size && w.opposing.size).length,
    goldWithBothPropositionPassages: 0, goldWithOpposedStateKey: 0, goldWithTypedRelationBetweenPassages: 0 };
  for (const work of works) {
    const { book } = work;
    const t = performance.now();
    const data = project(binary, book.scenes);
    extractionMs.push(performance.now() - t);
    counts.statements += data.extracted_statements;
    counts.mappedStatements += data.statements.length;
    counts.links += Object.values(data.extracted_relations).reduce((a, b) => a + b, 0);
    counts.transported += data.relations.length;
    counts.observedWorks += Number(data.statements.length !== 0);
    const { report } = await fresh(book, data, 'graph-candidate');
    const r = report.narrative;
    spanAssertions(book.scenes, r);
    if (work.gold === 'contradicted') {
      const indexes = expected => new Set(r.observations.flatMap((o, i) =>
        possibleLines(work.storySentences, o.source.quote).some(line => expected.has(line)) ? [i] : []));
      const a = indexes(work.offending), b = indexes(work.opposing);
      counts.goldWithBothPropositionPassages += Number(a.size > 0 && b.size > 0);
      counts.goldWithOpposedStateKey += Number([...a].some(i => [...b].some(j => {
        const x = r.observations[i].fact, y = r.observations[j].fact;
        return i !== j && x.role === 'assertion' && y.role === 'assertion' && x.actor === y.actor
          && x.thread === y.thread && x.value !== y.value;
      })));
      counts.goldWithTypedRelationBetweenPassages += Number((r.relations ?? []).some(x =>
        (a.has(x.from) && b.has(x.to)) || (b.has(x.from) && a.has(x.to))));
    }
    for (const row of r.inferences) {
      const key = row.kind + '/' + row.status;
      counts.typedStatus[key] = (counts.typedStatus[key] ?? 0) + 1;
      if (row.relation !== undefined) counts.semantic[key] = (counts.semantic[key] ?? 0) + 1;
    }
    const predicted = scoreStory(work, report.findings);
    if (predicted.exact) firstFindingMs.push(performance.now() - t);
    lens.push(predicted);
    flat.push(scoreStory(work, rawGraphJudgment(book.scenes, data, false)));
    links.push(scoreStory(work, rawGraphJudgment(book.scenes, data, true)));
    if ((predicted.predicted === 'contradicted' && !predicted.exact || work.gold === 'contradicted') && failures.length < 12) {
      const ids = new Set(data.statements.map(s => s.id));
      failures.push({ id: book.documentId, gold: work.gold, prediction: predicted.predicted, evidenceAligned: predicted.exact,
        statementCount: ids.size, linkCounts: data.extracted_relations,
        datedStatements: data.statements.filter(s => s.interval).length, transitions: data.statements.filter(s => s.semantics.replaces).length });
    }
  }
  const binaryAccuracy = rows => metrics(rows).binaryAccuracy;
  return {
    dataset: 'FlawedFictions primary public split, revision 733717281afdb715538b753f0f85ef7d55568b85',
    works: works.length, clusters: new Set(clusters).size, counts,
    lens: metrics(lens), flat: metrics(flat), graph: metrics(links),
    pairedBinaryAccuracy: { versusFlat: paired(lens, flat, binaryAccuracy, clusters), versusGraph: paired(lens, links, binaryAccuracy, clusters) },
    extractionMs: quantiles(extractionMs), timeToMatchedFindingMs: quantiles(firstFindingMs),
    peakRssBytes: process.resourceUsage().maxRSS * 1024,
    failures,
    inputSha256: digest(readFileSync(filename)),
  };
}

export async function nonlinear(binary, directory) {
  const measures = { works: 0, goldEdges: 0, crossSceneBefore: 0, crossSceneCause: 0, projectedCause: 0, truePositive: 0,
    acceptedGraphCause: 0, acceptedGraphTruePositive: 0, crossSceneStateSupport: 0, stateSupportGoldOverlap: 0,
    storiesWithPredicateAtBothGoldEndpoints: 0 };
  const sourceIds = new Set();
  for (const filename of readdirSync(directory).filter(s => s.endsWith('.json')).sort()) {
    const work = JSON.parse(readFileSync(join(directory, filename), 'utf8'));
    if (work.story_id === 'S01' || work.source_index === 1) continue;
    assert.ok(!sourceIds.has(work.source_index));
    sourceIds.add(work.source_index);
    const { events, edges } = work.story_graph;
    const scenes = work.syuzhet_order.map(n => ({ id: events[n - 1].id, text: work.events_chronological[n - 1] }));
    const key = (a, b) => a + '/' + b;
    const gold = new Set(edges.filter(e => e.type === 'CAUSES').map(e => key(e.from, e.to)));
    const data = project(binary, scenes);
    const { report } = await fresh(manuscript('nonlinear-' + measures.works, scenes), data, 'graph-candidate');
    const r = report.narrative;
    const sceneOf = i => r.observations[i].source.sceneId;
    const linked = routes => new Set(routes.map(x => [sceneOf(x.from), sceneOf(x.to)])
      .filter(([a, b]) => a !== b).map(([a, b]) => key(a, b)));
    const graph = linked((r.relations ?? []).filter(l => l.kind === 'cause'));
    const positive = linked(r.inferences.filter(i => i.relation !== undefined && i.kind === 'textual_cause' && i.status === 'established')
      .map(i => r.relations[i.relation]));
    const stateSupport = linked(r.inferences.filter(i => i.kind === 'state_change' && i.status === 'established')
      .flatMap(i => i.support.map(from => ({ from, to: i.anchor }))));
    measures.works++;
    measures.goldEdges += gold.size;
    measures.crossSceneBefore += data.cross_scene_relations.before ?? 0;
    measures.crossSceneCause += data.cross_scene_relations.cause ?? 0;
    measures.projectedCause += positive.size;
    measures.acceptedGraphCause += graph.size;
    measures.truePositive += [...positive].filter(k => gold.has(k)).length;
    measures.acceptedGraphTruePositive += [...graph].filter(k => gold.has(k)).length;
    measures.crossSceneStateSupport += stateSupport.size;
    measures.stateSupportGoldOverlap += [...stateSupport].filter(k => gold.has(k)).length;
    const scenesWithObservedPredicates = new Set(r.observations.map(o => o.source.sceneId));
    measures.storiesWithPredicateAtBothGoldEndpoints += [...gold].filter(k => k.split('/').every(x => scenesWithObservedPredicates.has(x))).length;
  }
  return measures;
}
