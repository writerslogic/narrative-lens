import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { readFileSync, readdirSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { pathToFileURL } from 'node:url';

const [stockAddon, candidateModule, graphBinary, directory] = process.argv.slice(2);
if (!stockAddon || !candidateModule || !graphBinary || !directory) {
  throw new Error('Supply the frozen stock addon, candidate index.mjs, candidate Graph CLI, and development event-description directory');
}
process.env.NAPI_RS_NATIVE_LIBRARY_PATH = resolve(stockAddon);
const stock = await import('../index.mjs');
delete process.env.NAPI_RS_NATIVE_LIBRARY_PATH;
const candidate = await import(pathToFileURL(resolve(candidateModule)));
const config = { rules: ['NL-NARRATIVE-DEPENDENCY'] };
const key = (a, b) => JSON.stringify([a, b]);
const score = () => ({ tp: 0, fp: 0, fn: 0 });
const metrics = {
  descriptions: 0,
  goldEdges: 0,
  goldEdgesWithBothPredicateScenes: 0,
  goldEdgesWithBothResolvedParticipantScenes: 0,
  goldEdgesWithCrossSceneBeforeEvidence: 0,
  annotatedStateAssignments: 0,
  annotatedPrerequisites: 0,
  documentExtraction: {
    propositions: 0, aligned: 0, argumentSpans: 0, resolvedArguments: 0,
    participantPropositions: 0, resolvedParticipantPropositions: 0,
    stateChanges: 0, stateArguments: 0, contentArguments: 0,
    causeLinks: 0, prerequisiteLinks: 0, conditionLinks: 0,
    unalignedCauseLinks: 0, withinSceneCauseLinks: 0, crossSceneCauseLinks: 0,
    unalignedBeforeLinks: 0, withinSceneBeforeLinks: 0, crossSceneBeforeLinks: 0,
  },
  sceneProjection: {
    propositions: 0, projectedPredicates: 0, assertedActualOccurrences: 0,
    projectedAssertedActualOccurrences: 0, compatibleTypedPremises: 0,
    establishedTypedPremises: 0,
  },
  stockRawEdges: score(), candidateRawEdges: score(), graphCrossSceneCauseEdges: score(),
  oracleEndpointsOnly: score(), oracleEdgesWithoutClock: score(), oracleEdgesWithClock: score(),
  oracleLimitExceeded: 0,
};
const participantRoles = new Set(['agent', 'patient', 'experiencer', 'speaker', 'recipient', 'subject']);
const hit = (metric, predicted, gold) => {
  const tp = [...predicted].filter(p => gold.has(p)).length;
  metric.tp += tp;
  metric.fp += predicted.size - tp;
  metric.fn += gold.size - tp;
};

function extract(scenes) {
  const run = spawnSync(resolve(graphBinary), ['document', '-'], {
    encoding: 'utf8', input: scenes.map(s => s.text).join('\n\n'), maxBuffer: 64 * 1024 * 1024,
  });
  if (run.status !== 0) throw new Error(`Graph development CLI failed (${run.status ?? run.error?.code})`);
  return JSON.parse(run.stdout);
}

function documentEdges(scenes, graph) {
  const data = metrics.documentExtraction;
  let cursor = 0;
  const ranges = scenes.map(s => {
    const start = cursor;
    const end = start + Buffer.byteLength(s.text);
    cursor = end + 2;
    return { id: s.id, start, end };
  });
  const byAnchor = new Map(), predicateScenes = new Set(), participantScenes = new Set();
  for (const p of graph.propositions) {
    data.propositions++;
    const [a, b] = p.span;
    const scene = ranges.find(range => range.start <= a && range.end >= b);
    if (scene) {
      assert.ok(!byAnchor.has(key(...p.predicate)), 'duplicate aligned predicate anchor');
      byAnchor.set(key(...p.predicate), scene.id);
      predicateScenes.add(scene.id);
      data.aligned++;
    }
    const participants = p.arguments.filter(a => participantRoles.has(a.role));
    const resolved = participants.some(a => a.entity != null);
    data.argumentSpans += p.arguments.length;
    data.resolvedArguments += p.arguments.filter(a => a.entity != null).length;
    data.participantPropositions += Number(participants.length > 0);
    data.resolvedParticipantPropositions += Number(resolved);
    data.stateChanges += Number(p.kind === 'state_change');
    data.stateArguments += p.arguments.filter(a => a.role === 'state').length;
    data.contentArguments += p.arguments.filter(a => a.role === 'content').length;
    if (scene && resolved) participantScenes.add(scene.id);
  }
  const causes = new Set(), before = new Set();
  for (const l of graph.proposition_links) {
    const a = byAnchor.get(key(...l.from)), b = byAnchor.get(key(...l.to));
    if (l.kind === 'cause') {
      data.causeLinks++;
      if (!a || !b) data.unalignedCauseLinks++;
      else if (a === b) data.withinSceneCauseLinks++;
      else { data.crossSceneCauseLinks++; causes.add(key(a, b)); }
    }
    if (l.kind === 'before') {
      if (!a || !b) data.unalignedBeforeLinks++;
      else if (a === b) data.withinSceneBeforeLinks++;
      else { data.crossSceneBeforeLinks++; before.add(key(a, b)); }
    }
    data.prerequisiteLinks += Number(l.kind === 'prerequisite');
    data.conditionLinks += Number(l.kind === 'condition');
  }
  return { causes, before, predicateScenes, participantScenes };
}

function frozenEdges(reading) {
  const edges = new Set();
  for (const row of reading.inferences) {
    if (row.kind !== 'textual_cause' &&
        !(row.kind === 'dependency' && row.status === 'established' &&
          reading.observations[row.anchor].premises[row.premise]?.relation === 'explicit_cause')) continue;
    for (const i of row.support) {
      const a = reading.observations[i].source.sceneId, b = reading.observations[row.anchor].source.sceneId;
      if (a !== b) edges.add(key(a, b));
    }
  }
  return edges;
}

async function complete(session, revision) {
  for (;;) {
    const row = await session.step(revision, { maxMillis: 30000, maxWorkUnits: 1024 });
    if (row.priority === 'deep') return (await session.currentReport())[1].narrative;
    assert.ok(row.workUnits, 'analysis did not converge');
  }
}

async function measureProjection(input) {
  const session = new candidate.ManuscriptSession();
  const revision = await session.submit(input);
  const reading = await complete(session, revision);
  const counts = metrics.sceneProjection;
  const triggers = new Map();
  for (const o of reading.observations) {
    if (!o.trigger) continue;
    const id = o.source.sceneId;
    if (!triggers.has(id)) triggers.set(id, new Set());
    triggers.get(id).add(key(o.trigger.byteStart, o.trigger.byteEnd));
    counts.compatibleTypedPremises += o.premises.length * Number(o.id.startsWith('graph/predicate/'));
  }
  counts.establishedTypedPremises += reading.inferences.filter(r => r.kind === 'dependency' &&
    r.status === 'established' && reading.observations[r.anchor].id.startsWith('graph/predicate/')).length;
  for (const scene of input.scenes) {
    const graph = await session.sceneGraphEvidence(revision, scene.id);
    assert.ok(graph, 'Graph evidence was not retained');
    for (const p of graph.propositions) {
      const actual = ['action', 'state_change'].includes(p.kind) &&
        p.factuality === 'asserted' && p.modality === 'actual' && p.polarity === 'asserted' &&
        p.speaker == null && p.utterance == null;
      const projected = triggers.get(scene.id)?.has(key(...p.predicate)) ?? false;
      counts.propositions++;
      counts.projectedPredicates += Number(projected);
      counts.assertedActualOccurrences += Number(actual);
      counts.projectedAssertedActualOccurrences += Number(actual && projected);
    }
  }
  return frozenEdges(reading);
}

async function oracle(input, events, edges, gold) {
  const session = new candidate.ManuscriptSession();
  let revision = await session.submit({ ...input, configuration: { ...config, chronology: true } });
  const byId = new Map(events.map(e => [e.id, e]));
  const statement = id => ({ role: 'assertion', thread: `occurrence ${id}` });
  const empty = { analysis: { candidates: [], aggregates: [], conflicts: [] }, characters: [],
    mentions: [], timeline: [], events: [], knowledge: [], dialogue: { lines: [], unattributed: 0 } };
  const facts = new Map();
  for (const scene of input.scenes) {
    revision = (await session.setUpstream(revision, { sceneId: scene.id, textRevision: 1, narrative: empty })).revision;
    facts.set(scene.id, { id: `occurrence-${scene.id}`, fact: statement(scene.id),
      source: { sceneId: scene.id, utf16Start: 0, utf16End: scene.text.length, quote: scene.text } });
  }
  const annotated = async (map, metric) => {
    for (const [sceneId, annotation] of facts) {
      revision = (await session.update(revision, { kind: 'annotate', sceneId, textRevision: 1,
        observations: [map(sceneId, annotation)] })).revision;
    }
    hit(metric, frozenEdges(await complete(session, revision)), gold);
  };
  await annotated((_, a) => a, metrics.oracleEndpointsOnly);
  const incoming = new Map();
  for (const e of edges) {
    if (!incoming.has(e.to)) incoming.set(e.to, []);
    incoming.get(e.to).push({ relation: 'explicit_cause', fact: statement(e.from) });
  }
  for (const premises of incoming.values()) metrics.oracleLimitExceeded += Math.max(0, premises.length - 8);
  const withEdges = (id, a) => ({ ...a, premises: (incoming.get(id) ?? []).slice(0, 8) });
  await annotated(withEdges, metrics.oracleEdgesWithoutClock);
  await annotated((id, a) => {
    const time = String(byId.get(id).story_time).padStart(5, '0');
    return { ...withEdges(id, a), interval: { lane: 'gold', earliest: time, latest: time } };
  }, metrics.oracleEdgesWithClock);
}

const families = new Set();
for (const filename of readdirSync(directory).filter(f => f.endsWith('.json')).sort()) {
  const work = JSON.parse(readFileSync(join(directory, filename), 'utf8'));
  if (work.story_id === 'S01' || work.source_index === 1) continue;
  assert.ok(!families.has(work.source_index), 'repeated source work');
  families.add(work.source_index);
  const { events, edges } = work.story_graph;
  const scenes = work.syuzhet_order.map(n => ({ id: events[n - 1].id, text: work.events_chronological[n - 1] }));
  const causeEdges = edges.filter(e => e.type === 'CAUSES');
  const gold = new Set(causeEdges.map(e => key(e.from, e.to)));
  const input = { documentId: 'event-descriptions', configuration: config, scenes };
  metrics.descriptions += scenes.length;
  metrics.goldEdges += gold.size;
  for (const event of events) {
    metrics.annotatedStateAssignments += Object.keys(event.post).length;
    metrics.annotatedPrerequisites += Object.keys(event.pre).length;
  }
  const graph = documentEdges(scenes, extract(scenes));
  for (const { from, to } of causeEdges) {
    metrics.goldEdgesWithBothPredicateScenes += Number(graph.predicateScenes.has(from) && graph.predicateScenes.has(to));
    metrics.goldEdgesWithBothResolvedParticipantScenes += Number(graph.participantScenes.has(from) && graph.participantScenes.has(to));
    metrics.goldEdgesWithCrossSceneBeforeEvidence += Number(graph.before.has(key(from, to)));
  }
  hit(metrics.graphCrossSceneCauseEdges, graph.causes, gold);
  hit(metrics.stockRawEdges, frozenEdges(stock.analyzeManuscript(input).narrative), gold);
  hit(metrics.candidateRawEdges, await measureProjection(input), gold);
  await oracle(input, events, causeEdges, gold);
}
console.log(JSON.stringify({ works: families.size, ...metrics }, null, 2));
