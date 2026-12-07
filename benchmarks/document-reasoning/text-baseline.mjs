import assert from 'node:assert/strict';
import { performance } from 'node:perf_hooks';
import { digest, fresh, joined, metrics, paired, quantiles } from './common.mjs';
import { measuredRow, typedWorks } from './typed.mjs';
import { pairedSpanMatch, project, publishedClusters, publishedWorks } from './graph.mjs';

const [mode, port, corpus, graph, count = '16'] = process.argv.slice(2);
const number = Number(port);
assert.ok(Number.isInteger(number) && number >= 1024 && number <= 65535, 'Supply a local llama-server port');
const base = 'http://127.0.0.1:' + number;
const temperature = 0, maxTokens = 192, seed = 20261201;
const latencies = [], tokenCounts = [];

async function ask(system, input, fields) {
  const started = performance.now();
  const statusField = { type: 'string', enum: ['established', 'contradicted', 'unresolved'] };
  const properties = fields.warrant ? { warrant: fields.warrant, status: statusField, ...fields }
    : { status: statusField, ...fields };
  const response = await fetch(base + '/v1/chat/completions', {
    method: 'POST', headers: { 'content-type': 'application/json' },
    body: JSON.stringify({
      temperature, max_tokens: maxTokens, seed, stream: false,
      response_format: { type: 'json_schema', json_schema: { name: 'verdict', strict: true, schema: {
        type: 'object', additionalProperties: false,
        properties, required: Object.keys(properties),
      } } },
      messages: [{ role: 'system', content: system }, { role: 'user', content: JSON.stringify(input) }],
    }),
    signal: AbortSignal.timeout(300000),
  });
  assert.ok(response.ok, 'Local model HTTP ' + response.status);
  const output = await response.json();
  latencies.push(performance.now() - started);
  tokenCounts.push(output.usage?.prompt_tokens ?? 0);
  try {
    return JSON.parse(output.choices[0].message.content);
  } catch {
    return null;
  }
}

const groundRules = 'Distinguish story time from telling order. Treat attributed claims, beliefs, and possibilities as scoped. '
  + 'Use only independent passage evidence for a prerequisite. A change between times can explain different states. '
  + 'Use unresolved when the evidence permits more than one answer. Respond in JSON.';
const status = answer => ['established', 'contradicted', 'unresolved'].includes(answer?.status) ? answer.status : 'invalid';
const rank = (a, b) => digest(a.book.documentId).localeCompare(digest(b.book.documentId));
let results;
if (mode === 'typed' || mode === 'typed-guided') {
  const guided = mode === 'typed-guided';
  const grouped = Map.groupBy(typedWorks(), w => w.book.documentId.replace(/-\d+$/, ''));
  const works = [...grouped.values()].flatMap(rows => rows.sort(rank).slice(guided ? 2 : 0, guided ? 3 : 2));
  const lens = [], model = [];
  const system = 'Resolve the specified continuity question from the complete prose and typed evidence. ' + groundRules
    + 'Narrative state with a validity endpoint is guaranteed until that endpoint. Missing prerequisites are unresolved. '
    + 'Output status, observations (array of required statement IDs other than the anchor), and relations (array of required relation IDs).'
    + (guided ? ' Give a brief warrant before the verdict. The input links are assertions. A reverse path contradicts a strict before link. '
      + 'Dates can also make a path impossible. An actual before link remains established when its endpoints can be placed in that order. '
      + 'For a stated cause, first verify the causal link and then verify earlier timing through any path. '
      + 'State consistency is contradicted by opposite values guaranteed at the same time and established when different values have separable times. '
      + 'A state-change query asks if an independent earlier passage supports the old value. '
      + 'A misconception query is established if the world evidence opposes the named character belief.' : '');
  const listOfIds = { type: 'array', maxItems: 8, items: { type: 'string' } };
  for (const work of works) {
    const answer = await ask(system, { scenes: work.book.scenes, evidence: work.data, question: {
      inference: work.query[0], anchor: work.query[1], relation: work.query[2],
    } }, { ...(guided ? { warrant: { type: 'string', maxLength: 160 } } : {}),
      observations: listOfIds, relations: listOfIds });
    const list = (key, prefix) => Array.isArray(answer?.[key])
      ? answer[key].filter(s => typeof s === 'string').map(s => prefix + s) : [];
    model.push(measuredRow(work, status(answer), [...list('observations', 's:'), ...list('relations', 'r:')]));
    const { report } = await fresh(work.book, work.data);
    const r = report.narrative;
    const row = r.inferences.find(i => i.kind === work.query[0] && r.observations[i.anchor].id === 'document/' + work.query[1]
      && (work.query[2] === undefined || r.relations[i.relation]?.id === work.query[2]));
    const p = (row?.status === 'contradicted' ? row.counterproofs : row?.proofs)?.[0];
    lens.push(measuredRow(work, row?.status, p ? [
      ...p.observations.map(i => 's:' + r.observations[i].id.replace('document/', '')),
      ...p.relations.map(i => 'r:' + r.relations[i].id),
    ] : []));
  }
  results = {
    setup: guided
      ? 'Identical typed input with explicit decision rules and a warrant, third hash-ranked setting per family'
      : 'Identical typed claims and constraints, two hash-selected surface settings per family',
    lens: metrics(lens), model: metrics(model),
    pairedAccuracy: paired(lens, model, undefined, works.map(w => w.book.documentId.replace(/-\d+$/, ''))),
    items: works.map((w, i) => ({ id: w.book.documentId, ...model[i] })),
  };
} else if (mode === 'raw' && corpus && graph) {
  const perClass = Number(count);
  assert.ok(Number.isInteger(perClass) && perClass > 0 && perClass <= 64);
  const all = publishedWorks(corpus);
  const clusters = publishedClusters(all);
  const cluster = new Map(all.map((w, i) => [w.book.documentId, clusters[i]]));
  const works = ['contradicted', 'established'].flatMap(gold => {
    const taken = new Set();
    return all.filter(w => w.gold === gold).sort(rank).filter(w => {
      const group = cluster.get(w.book.documentId);
      if (taken.has(group)) return false;
      taken.add(group);
      return true;
    }).slice(0, perClass);
  });
  const lens = [], model = [];
  const system = 'Read the entire fiction excerpt and check internal plot consistency. ' + groundRules
    + 'Use contradicted only for an actual plot hole. Use established for a compatible account and unresolved for uncertainty. '
    + 'If contradicted, provide error and opposing as two short verbatim excerpts that together establish the issue.';
  for (const work of works) {
    const answer = await ask(system, { story: joined(work.book.scenes) },
      { error: { type: 'string' }, opposing: { type: 'string' } });
    const exact = typeof answer?.error === 'string' && typeof answer?.opposing === 'string'
      && pairedSpanMatch(work, answer.error, answer.opposing);
    model.push({ gold: work.gold, predicted: status(answer), exact });
    const data = project(graph, work.book.scenes);
    const { report } = await fresh(work.book, data, 'graph-candidate');
    const predicted = report.findings.length ? 'contradicted' : 'unresolved';
    lens.push({ gold: work.gold, predicted, exact: report.findings.some(f =>
      f.evidence.some(a => a.role === 'primary' && f.evidence.some(b =>
        b.role === 'conflict' && pairedSpanMatch(work, a.quote, b.quote)))) });
  }
  results = { setup: 'Public raw prose, stratified hash sample, up to one member per label per near-duplicate cluster', perClass,
    lens: metrics(lens), model: metrics(model),
    pairedBinaryAccuracy: paired(lens, model, rows => metrics(rows).binaryAccuracy,
      works.map(w => cluster.get(w.book.documentId))),
    items: works.map((w, i) => ({ id: w.book.documentId, ...model[i] })),
  };
} else {
  throw new Error('Use typed PORT, typed-guided PORT, or raw PORT FLAWED_FICTIONS_JSON GRAPH_ADAPTER');
}
console.log(JSON.stringify({ mode, temperature, maxTokens, seed, promptTokens: quantiles(tokenCounts),
  wallMs: quantiles(latencies), ...results }, null, 2));
