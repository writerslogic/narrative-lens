import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { parseArgs } from 'node:util';
import { digest, joined, load, task, words } from './corpus.mjs';
import { directFindings, projectReadings, sourceLines } from './learned.mjs';
import { graphStateReadings } from './graph-states.mjs';
import { attach, drain, manuscript, quantiles } from '../document-reasoning/common.mjs';
import { ManuscriptSession } from '../../index.mjs';

const kinds = new Set(['knowledge', 'possession', 'location']);
const roles = { access: 'knowledge', custody: 'possession', presence: 'location' };

export function citationMatch(quote, references, complete = false) {
  const q = words(quote);
  const text = ' ' + q.join(' ') + ' ';
  return references.some(value => {
    const target = words(value);
    const expected = ' ' + target.join(' ') + ' ';
    return target.length > 0 && (text.includes(expected) ||
      !complete && q.length >= Math.max(5, Math.ceil(target.length * 0.55)) && expected.includes(text));
  });
}

function covered(finding, gold) {
  if (!kinds.has(gold.category) || finding.category !== gold.category || finding.invalid) return false;
  const sources = finding.sources;
  return sources.some((a, i) => citationMatch(a.text, gold.claim) &&
    sources.some((b, j) => j !== i && a.role !== 'context' &&
      b.role !== 'context' && (a.scene !== b.scene || a.start !== b.start) &&
      citationMatch(b.text, gold.opposition))) &&
    gold.additional.every(ref => sources.some(s => citationMatch(s.text, [ref], true)));
}

function witnessPair(a, b, gold) {
  if (!kinds.has(gold.category) || !a || !b) return false;
  return citationMatch(a, gold.claim) && citationMatch(b, gold.opposition) ||
    citationMatch(b, gold.claim) && citationMatch(a, gold.opposition);
}

function validate(scanned, work) {
  const scenes = new Map(work.scenes.map(s => [s.id, s.text]));
  for (const finding of scanned) {
    for (const source of finding.sources) {
      assert.equal(scenes.get(source.scene)?.slice(source.start, source.end), source.text);
    }
  }
  const unique = new Map();
  for (const finding of scanned) {
    const sources = [...new Set(finding.sources.filter(s => s.role !== 'context')
      .map(s => JSON.stringify([s.scene, s.start, s.end])))].sort();
    const key = JSON.stringify([finding.category, sources]);
    if (!unique.has(key)) unique.set(key, finding);
  }
  return [...unique.values()];
}

function score(findings, gold) {
  const truth = kinds.has(gold.category);
  const index = findings.findIndex(finding => covered(finding, gold));
  const tp = Number(index !== -1);
  return {
    tp, fp: findings.length - tp, fn: Number(truth) - tp,
    tn: Number(!truth && !findings.length), matched: index,
  };
}

function interval(success, total) {
  if (!total) return null;
  const z = 1.95996398454;
  const p = success / total, den = 1 + z ** 2 / total;
  const center = (p + z ** 2 / (2 * total)) / den;
  const range = z * Math.sqrt(p * (1 - p) / total + z ** 2 / (4 * total ** 2)) / den;
  return [Math.max(0, center - range), Math.min(1, center + range)];
}

function counts(rows) {
  const sum = key => rows.reduce((a, b) => a + b[key], 0);
  const tp = sum('tp'), fp = sum('fp'), fn = sum('fn'), tn = sum('tn');
  return { works: rows.length, tp, fp, fn, tn,
    precision: tp + fp ? tp / (tp + fp) : null,
    recall: tp + fn ? tp / (tp + fn) : null,
    f1: tp + fp + fn ? 2 * tp / (2 * tp + fp + fn) : 0,
    precision95: interval(tp, tp + fp), recall95: interval(tp, tp + fn),
  };
}

function pairedF1(a, b) {
  assert.equal(a.length, b.length);
  const byWork = new Map();
  for (const [i, row] of a.entries()) {
    assert.equal(row.id, b[i].id);
    assert.equal(row.cluster, b[i].cluster);
    const rows = byWork.get(row.cluster) ?? [];
    rows.push(i);
    byWork.set(row.cluster, rows);
  }
  const groups = [...byWork.values()];
  let seed = 108129581;
  const points = Array.from({ length: 2000 }, () => {
    const ids = groups.flatMap(() => {
      seed = (Math.imul(1664525, seed) + 1013904223) >>> 0;
      return groups[Math.floor(seed * groups.length / 2 ** 32)];
    });
    return counts(ids.map(i => a[i])).f1 - counts(ids.map(i => b[i])).f1;
  }).sort((x, y) => x - y);
  return { clusters: groups.length, delta: counts(a).f1 - counts(b).f1, interval95: [points[50], points[1949]] };
}

function execJson(command, args, options) {
  return JSON.parse(execFileSync(command, args, { encoding: 'utf8', maxBuffer: 32 * 1024 * 1024, ...options }));
}

function extracted(work, binary) {
  const graph = execJson(binary, [], { input: JSON.stringify({ scenes: work.scenes }) + '\n' });
  assert.ok(!graph.error, graph.error);
  return graph;
}

function evidenceSource(e) {
  return { scene: e.sceneId, start: e.range.utf16Start, end: e.range.utf16End, text: e.quote, role: e.role };
}

function projectionContext(scenes, [start, end]) {
  assert.ok(Number.isSafeInteger(start) && Number.isSafeInteger(end) && 0 <= start && start < end);
  let base = 0;
  for (const scene of scenes) {
    const limit = base + Buffer.byteLength(scene.text);
    if (base <= start && end <= limit) {
      const bytes = Buffer.from(scene.text);
      const from = start - base, to = end - base;
      assert.ok((bytes[from] & 0xc0) !== 0x80 && (bytes[to] & 0xc0) !== 0x80);
      const utf16 = bytes.subarray(0, from).toString().length;
      const text = bytes.subarray(from, to).toString();
      return { scene: scene.id, start: utf16, end: utf16 + text.length, text, role: 'context' };
    }
    base = limit + 2;
  }
  throw new RangeError('Projected context lies outside a source scene');
}

function publicFindings(model) {
  return model.reportFindings.filter(f => f.ruleId === 'NL-NARRATIVE-DEPENDENCY').map(finding => {
    const anchor = finding.evidence.find(e => e.role === 'primary');
    const row = model.trace.inferences.find(i => i.status === 'contradicted' && i.explanation === finding.message &&
      i.anchorObservation.source.sceneId === anchor?.sceneId &&
      i.anchorObservation.source.range.byteStart === anchor.range.byteStart);
    const observation = row?.anchorObservation;
    const fact = observation?.premises[row.premise]?.fact ?? observation?.premises[0]?.fact ?? observation?.fact;
    return { category: roles[fact?.role] ?? 'unclassified', sources: finding.evidence.map(evidenceSource),
      explanation: finding.message };
  });
}

async function runLens(work, data, incumbent) {
  const session = new ManuscriptSession();
  const begin = performance.now();
  const initial = await session.submit(manuscript(work.id, work.scenes));
  const submitMs = performance.now() - begin;
  let revision = initial;
  if (data) {
    const compatible = incumbent ? {
      statements: data.statements.map(s => {
        const lower = f => roles[f.role] ? { ...f, role: 'assertion' } : f;
        return { ...s, fact: lower(s.fact),
          semantics: { ...s.semantics, ...(s.semantics.replaces && { replaces: lower(s.semantics.replaces) }) },
          premises: s.premises?.map(p => ({ ...p, fact: lower(p.fact) })) };
      }),
      relations: data.relations.filter(r => !['alternative', 'correspondence', 'exclusive'].includes(r.kind))
        .map(r => r.kind === 'during' ? { ...r, kind: 'overlap' } : r),
    } : data;
    revision = await attach(session, initial, work.scenes, compatible, 'raw-continuity-v1');
  }
  const { report, ms, evaluated, retainedBytes } = await drain(session, revision);
  const r = report.narrative;
  const contexts = new Map();
  for (const { relationId, span } of data?.contexts ?? []) {
    if (!contexts.has(relationId)) contexts.set(relationId, []);
    contexts.get(relationId).push(projectionContext(work.scenes, span));
  }
  const findings = [];
  const contradictions = r.inferences.filter(x => x.status === 'contradicted');
  const sameSource = (a, b) => a.sceneId === b.sceneId &&
    a.range.byteStart === b.range.byteStart && a.range.byteEnd === b.range.byteEnd;
  for (const finding of report.findings.filter(f => f.ruleId === 'NL-NARRATIVE-DEPENDENCY')) {
    const anchor = finding.evidence.find(e => e.role === 'primary');
    const row = anchor && contradictions.find(x => x.explanation === finding.message &&
      sameSource(anchor, r.observations[x.anchor].source));
    const observation = row && r.observations[row.anchor];
    const id = observation?.id.replace(/^document\//, '').replace(/\/alternative$/, '');
    const fact = observation && (observation.premises[row.premise]?.fact ?? observation.fact);
    const category = data?.candidates?.[id]?.category ?? roles[fact?.role] ??
      (['knowledge', 'tell'].includes(fact?.role) || row?.kind === 'knowledge_source' ? 'knowledge' :
        ['journey'].includes(fact?.thread) ? 'location' : 'unclassified');
    const proof = row?.counterproofs?.[0];
    const sources = proof
      ? [{ ...evidenceSource(observation.source), role: 'primary' },
        ...proof.observations.map(i => ({ ...evidenceSource(r.observations[i].source), role: 'conflict' })),
        ...proof.relations.flatMap(i => [{ ...evidenceSource(r.relations[i].cue), role: 'context' },
          ...(contexts.get(r.relations[i].id) ?? [])])]
      : finding.evidence.map(evidenceSource);
    findings.push({ category, sources, explanation: finding.message });
  }
  return { findings, ms, submitMs, evaluated, retainedBytes, limited: !!r.reasoningLimited };
}

function scanPageGod(work, path) {
  const text = work.paragraphs.map((s, i) => `[P${i + 1}] ${s.text}`).join('\n');
  const output = execJson('uv', ['run', '--no-project', '--offline', 'python', path, '--text', text]);
  const families = {
    knowledge_route_or_leak: 'knowledge', object_custody: 'possession',
    presence_path: 'location', barrier_or_layout: 'location',
    vehicle_position_or_orientation: 'location',
  };
  return output.findings.flatMap(f => {
    const category = families[f.canonical_family];
    if (!category) return [];
    const sources = f.paragraphs.flatMap(id => {
      const s = work.paragraphs[Number(id.slice(1)) - 1];
      return s ? [s] : [];
    });
    return [{ category, sources, explanation: f.why }];
  });
}

function modelRows(file) {
  const pairs = readFileSync(file, 'utf8').trim().split('\n').map(line => {
    const row = JSON.parse(line);
    return [row.id, row];
  });
  const data = new Map(pairs);
  assert.equal(data.size, pairs.length);
  assert.equal(new Set(pairs.map(([, r]) => [r.mode, r.model, r.revision].join('/'))).size, 1);
  return data;
}

const { values, positionals } = parseArgs({
  allowPositionals: true,
  options: {
    manifest: { type: 'string' },
    annotations: { type: 'string' },
    predictions: { type: 'string' },
    pagegod: { type: 'string' },
    mode: { type: 'string', default: 'full' },
    compare: { type: 'string', multiple: true },
    incumbent: { type: 'boolean' },
    'projection-ablation': { type: 'string' },
  },
});

if (values.compare) {
  assert.ok(values.compare.length >= 2);
  const [main, ...others] = values.compare.map(file => JSON.parse(readFileSync(file, 'utf8')));
  console.log(JSON.stringify(Object.fromEntries(others.map(other => [
    other.mode, pairedF1(main.rows, other.rows),
  ])), null, 2));
} else {
  const [corpus, graphBinary] = positionals;
  assert.ok(corpus && graphBinary && values.annotations, 'Pass CORPUS GRAPH_ADAPTER --annotations FILE');
  const works = load(corpus);
  const notes = JSON.parse(readFileSync(values.annotations, 'utf8'));
  const labels = new Map(notes.items.map(row => [row.id, row]));
  const selection = values.manifest ? JSON.parse(readFileSync(values.manifest, 'utf8')).included
    : notes.items.map(x => ({ id: x.id, cluster: x.cluster ?? x.id }));
  const byId = new Map(works.map(work => [work.id, work]));
  const revisions = values.predictions && modelRows(values.predictions);
  const traced = ['public', 'witness', 'retrieval'].includes(values.mode);
  const ablation = values['projection-ablation'];
  assert.ok(!ablation || traced && ['identity', 'no_alignment', 'no_time'].includes(ablation));
  const addonSha256 = traced && !values.incumbent
    ? digest(readFileSync(process.env.NAPI_RS_NATIVE_LIBRARY_PATH)) : null;
  const rows = [];
  const times = [], submissions = [], retained = [];
  const stages = { graphMs: [], sourceMs: [], modelMs: [], originalModelMs: [], projectionMs: [], solverMs: [], retainedStepMs: [], totalMs: [] };
  const failures = {};
  let invalidFindings = 0;
  let invalid = 0;
  let limited = 0;
  for (const { id, cluster, sha256 } of selection) {
    const work = byId.get(id);
    const annotation = labels.get(id);
    assert.ok(work && (annotation || !work.positive));
    const source = digest(joined(work.scenes));
    if (sha256) assert.equal(source, sha256);
    const gold = {
      category: annotation?.category ?? 'negative',
      claim: annotation?.claim ?? work.claim,
      opposition: annotation?.opposition ?? work.opposition,
      additional: annotation?.additional ?? [],
    };
    const model = revisions?.get(id);
    if (revisions) {
      assert.equal(model?.sha256, source, id);
      invalid += Number(model.result === null || model.trace?.models?.some(m => m.invalid) === true);
    }
    let findings;
    let diagnostics;
    if (values.pagegod) {
      findings = scanPageGod(work, values.pagegod);
    } else if (values.mode === 'direct' || values.mode === 'pair-direct') {
      assert.equal(model?.mode, values.mode);
      findings = directFindings(sourceLines(work), model.result);
      if (model.ms > 0) stages.modelMs.push(model.ms);
    } else if (values.mode === 'constory') {
      assert.equal(model?.mode, values.mode);
      findings = model.result.findings;
      if (model.ms > 0) stages.modelMs.push(model.ms);
    } else if (values.mode === 'typed') {
      assert.equal(model?.mode, 'typed');
      findings = publicFindings({ reportFindings: model.findings, trace: { inferences: model.inferences } });
      times.push(model.solverStepMs);
      retained.push(model.retainedBytes);
    } else if (traced) {
      assert.equal(model?.mode, values.mode);
      if (addonSha256) assert.equal(model.addonSha256, addonSha256, 'The saved decisions belong to the evaluated native addon');
      if (values.incumbent || ablation) {
        const admitted = model.trace.admitted;
        const relations = admitted.relations.filter(r => ablation === 'no_alignment' ?
          !['exclusive', 'correspondence'].includes(r.kind) : ablation === 'no_time' ? r.kind !== 'during' : true);
        const projected = { ...admitted, relations };
        const result = await runLens(work, projected, !!values.incumbent);
        findings = result.findings;
        times.push(result.ms);
        submissions.push(result.submitMs);
        retained.push(result.retainedBytes);
      } else if (values.mode === 'retrieval') {
        assert.equal(model.trace.outcome, 'retrieval_only');
        const passage = n => model.trace.passages[n - 1]?.text;
        const proposed = model.trace.pairs.some(p => witnessPair(passage(p.a), passage(p.b), gold));
        rows.push({ id, category: gold.category, pairs: model.trace.pairs.length, proposed });
        continue;
      } else {
        findings = publicFindings(model);
        limited += Number(model.trace.outcome === 'solver_incomplete');
        retained.push(model.trace.retainedBytes);
        for (const k of Object.keys(stages)) {
          const time = k === 'totalMs' || k === 'originalModelMs' ? model[k] : model.trace[k];
          if (Number.isFinite(time)) stages[k].push(time);
        }
      }
      const outcome = model.trace.outcome;
      failures[outcome] = (failures[outcome] ?? 0) + 1;
      const passage = i => model.trace.passages[i - 1]?.text;
      const proposed = model.trace.pairs.some(p => witnessPair(passage(p.a), passage(p.b), gold));
      const interpreted = model.trace.pairs.some(p => p.interpretations?.some(r =>
        witnessPair(r.a?.source?.quote, r.b?.source?.quote, gold)));
      const admitted = model.trace.pairs.some(p => p.admitted && witnessPair(passage(p.a), passage(p.b), gold));
      diagnostics = { outcome, passages: model.trace.passages.length, pairs: model.trace.pairs.length,
        grounded: model.trace.pairs.filter(p => p.interpretations?.some(r => r.a && r.b)).length,
        admitted: model.trace.pairs.filter(p => p.admitted).length, filters: model.trace.filters,
        referenceWitnesses: { proposed, interpreted, admitted } };
    } else {
      const graph = values.mode === 'registry' ? null : extracted(work, graphBinary);
      const lines = sourceLines(work, graph);
      const features = model?.result ?? (values.mode === 'graph_states'
        ? graphStateReadings(lines, Buffer.from(joined(work.scenes))) : null);
      const applied = features ? projectReadings(work, lines, graph, features, values.mode) : graph;
      const result = await runLens(work, applied, values.incumbent);
      findings = result.findings;
      times.push(result.ms);
      submissions.push(result.submitMs);
      retained.push(result.retainedBytes);
      limited += Number(result.limited);
      diagnostics = applied && { model: Object.keys(applied.candidates ?? {}).length,
        rejected: applied.rejected, graphStatements: graph.statements.length };
    }
    invalidFindings += findings.filter(f => f.invalid).length;
    const accepted = validate(findings, work);
    const scored = score(accepted, gold);
    rows.push({ id, cluster, category: gold.category, ...scored, diagnostics, findings: accepted });
  }
  const totals = counts(rows);
  if (values.mode === 'retrieval') {
    const selected = rows.filter(row => kinds.has(row.category));
    console.log(JSON.stringify({ mode: values.mode, manuscripts: rows.length, issues: selected.length,
      proposed: selected.filter(row => row.proposed).length,
      pairs: rows.reduce((n, row) => n + row.pairs, 0), rows }, null, 2));
    process.exit(0);
  }
  console.log(JSON.stringify({
    taskVersion: task.version, mode: (values.incumbent ? 'frozen_' : '') + values.mode + (ablation ? '/' + ablation : ''),
    ...totals, invalid, limited, falseWarningWorks: rows.filter(r => r.fp).length,
    ...(revisions ? { invalidFindings, stages: Object.fromEntries(Object.entries(stages).filter(([, v]) => v.length)
      .map(([k, v]) => [k, { n: v.length, ...quantiles(v) }])), ...(traced && { failures,
        referenceWitnesses: Object.fromEntries(['proposed', 'interpreted', 'admitted'].map(stage =>
          [stage, rows.filter(r => r.diagnostics?.referenceWitnesses?.[stage]).length])) }) } : {}),
    ambiguitySensitivity: counts(rows.filter(r => r.category !== 'ambiguous')),
    byCategory: Object.fromEntries([...kinds].map(k => {
      const positives = rows.filter(r => r.category === k);
      const tp = positives.reduce((n, r) => n + r.tp, 0);
      const predicted = rows.reduce((n, r) => n + r.findings.filter(f => f.category === k).length, 0);
      return [k, { tp, fp: predicted - tp, fn: positives.length - tp,
        precision: predicted ? tp / predicted : null, recall: positives.length ? tp / positives.length : null,
        precision95: interval(tp, predicted), recall95: interval(tp, positives.length) }];
    })),
    submitMs: quantiles(submissions), stepMs: quantiles(times), retainedBytes: quantiles(retained),
    rows,
  }, null, 2));
}
