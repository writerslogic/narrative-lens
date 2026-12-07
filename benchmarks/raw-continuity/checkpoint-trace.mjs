import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { ManuscriptSession } from '../../index.mjs';
import { attach, drain, manuscript, spanAssertions } from '../document-reasoning/common.mjs';
import { digest, joined, load } from './corpus.mjs';
import { projectReadings, sourceLines } from './learned.mjs';

const [corpus, adapter, ...predictions] = process.argv.slice(2);
assert.ok(predictions.length, 'Pass CORPUS GRAPH_ADAPTER WITNESS_CHECKPOINT_JSONL...');
const rows = new Map(predictions.flatMap(file => readFileSync(file, 'utf8').trim().split('\n').map(line => {
  const row = JSON.parse(line);
  return [row.id, row];
})));
const checked = JSON.parse(readFileSync(new URL('./checked-observations.json', import.meta.url))).items;
const byId = new Map(checked.map(entry => [entry.id, entry]));
const observed = load(corpus).filter(w => rows.has(w.id));

const world = { kind: 'narrated', viewpoint: null };
function independentlyTyped(work, lines, entry) {
  const statements = entry.facts.map(([id, line, role, actor, thread, value, qualifier = {}]) => {
    const fact = { role, actor, thread, value, ...(qualifier.assignment ? { counterpart: qualifier.assignment } : {}) };
    return { id, span: lines[line - 1].span, fact, semantics: { scope: qualifier.scope ?? world,
      ...(qualifier.transition ? { replaces: { ...fact, value: !value } } : {}) } };
  });
  const relations = (entry.links ?? []).map(([kind, from, to, line], i) => ({
    id: `witness/${i}`, kind, from, to, cue: lines[line - 1].span,
  }));
  return { statements, relations, sha256: digest(joined(work.scenes)) };
}

async function run(work, evidence) {
  const session = new ManuscriptSession();
  const submitted = await session.submit(manuscript(work.id, work.scenes));
  const revision = await attach(session, submitted, work.scenes, evidence, 'development-checkpoint');
  const { report, ms, retainedBytes, evaluated } = await drain(session, revision);
  spanAssertions(work.scenes, report.narrative);
  const root = report.narrative;
  return { findings: report.findings, inferences: root.inferences.filter(i =>
    i.kind === 'history_conflict' || i.status === 'contradicted').map(i => ({ ...i, observation: root.observations[i.anchor].id })),
  solverStepMs: ms, retainedBytes, evaluated };
}

for (const work of observed) {
  const row = rows.get(work.id);
  const review = byId.get(work.id);
  assert.equal(row.sha256, digest(joined(work.scenes)));
  assert.ok(review, work.id);
  const graphStarted = performance.now();
  const graph = JSON.parse(execFileSync(adapter, [], {
    input: JSON.stringify({ scenes: work.scenes }) + '\n', encoding: 'utf8', maxBuffer: 16 * 1024 * 1024,
  }));
  const adapterMs = performance.now() - graphStarted;
  assert.ok(!graph.error, graph.error);
  const lines = sourceLines(work, graph);
  const bytes = Buffer.from(joined(work.scenes));
  const quote = ([a, b]) => {
    assert.ok(Number.isInteger(a) && Number.isInteger(b) && a >= 0 && a < b && b <= bytes.length);
    const raw = bytes.subarray(a, b);
    const text = new TextDecoder('utf-8', { fatal: true }).decode(raw);
    assert.deepEqual(Buffer.from(text), raw);
    return text;
  };
  for (const line of lines) assert.equal(quote(line.span), line.text);
  const observations = graph.statements.map(s => ({ ...s, quote: quote(s.span),
    ...(s.trigger ? { triggerQuote: quote(s.trigger) } : {}) }));
  const results = {};
  for (const condition of ['predicted', 'witness']) {
    const { pairs, result, ms, finish } = row[condition];
    const start = performance.now();
    const evidence = projectReadings(work, lines, graph, result);
    const pairTrace = pairs.map(pair => {
      const readings = result?.candidates?.filter(r => [pair.a, pair.b].some(a => Math.abs(a - r.claim) <= 1) &&
        [pair.a, pair.b].some(b => Math.abs(b - r.opposition) <= 1)) ?? [];
      return { ...pair, readings: readings.map(reading => {
        const output = projectReadings(work, lines, { statements: [], relations: [] }, { candidates: [reading] });
        return { reading, states: output.statements, assumptions: output.relations, removedBy: output.rejected };
      }) };
    });
    const projectionMs = performance.now() - start;
    const solved = await run(work, evidence);
    const projectedCount = evidence.statements.length - graph.statements.length;
    const relations = evidence.relations.slice(graph.relations.length);
    const outcome = solved.findings.length ? 'finding_emitted'
      : !pairs.length ? observations.length ? 'no_eligible_pairs' : 'no_observations'
      : !projectedCount ? 'interpretation_failed'
      : !relations.some(x => x.kind === 'during') ? 'unsupported_assumptions' : 'reasoner_found_no_conflict';
    results[condition] = { outcome, pairs: pairTrace, removedBy: evidence.rejected, modelMs: finish === 'no_pairs' ? null : ms,
      finish, projectionMs, admitted: { statements: evidence.statements, relations: evidence.relations }, ...solved };
  }
  const typed = independentlyTyped(work, lines, review);
  results.typed = { admitted: typed, ...await run(work, typed) };
  console.log(JSON.stringify({ id: work.id, sha256: row.sha256, promptSource: row.prompts, model: row.model,
    source: lines.map(({ anchors, ...line }) => ({ ...line, groundedObservationIds: anchors.map(a => a.id) })),
    observations, proposal: row.proposal, review: review.review, adapterMs, ...results }));
}
