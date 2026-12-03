import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { parseArgs } from 'node:util';

const { values, positionals } = parseArgs({
  allowPositionals: true,
  options: {
    direct: { type: 'string' },
    'pair-direct': { type: 'string' },
    pagegod: { type: 'string', multiple: true },
    manifest: { type: 'string' },
    annotations: { type: 'string' },
  },
});
const [corpus, upstream, candidate, incumbent, predictions, output] = positionals;
assert.ok(corpus && upstream && candidate && incumbent && predictions && output,
  'Pass CORPUS GRAPH_ADAPTER CANDIDATE_ADDON FROZEN_ADDON PREDICTIONS OUTPUT_DIRECTORY');
const here = path => fileURLToPath(new URL(path, import.meta.url));
const manifest = values.manifest ?? here('./confirmation-manifest.json');
const annotations = values.annotations ?? here('./confirmation-annotations.json');
mkdirSync(output, { recursive: true });
const scorer = here('./score.mjs');
const outputs = new Map();
const run = (addon, parameters) => execFileSync(process.execPath, [scorer, ...parameters], {
  env: { ...process.env, NAPI_RS_NATIVE_LIBRARY_PATH: resolve(addon) },
  maxBuffer: 64 * 1024 * 1024, encoding: 'utf8',
});

function score(mode, addon, extra = []) {
  const parameters = [corpus, upstream, '--manifest', manifest, '--annotations', annotations, '--mode', mode];
  const result = run(addon, [...parameters, ...extra]);
  const { rows, mode: name, ...counts } = JSON.parse(result);
  const path = join(output, name + '.json');
  writeFileSync(path, result);
  outputs.set(name, { path, counts, findings: rows.reduce((sum, row) => sum + row.findings.length, 0) });
}

score('full', candidate, ['--predictions', predictions]);
score('graph', candidate);
score('graph', incumbent, ['--incumbent']);
score('full', incumbent, ['--predictions', predictions, '--incumbent']);
score('registry', incumbent, ['--incumbent']);
for (const ablation of ['no_alignment', 'no_time', 'no_scope', 'single_reading']) {
  score(ablation, candidate, ['--predictions', predictions]);
}
for (const [i, scanner] of (values.pagegod ?? []).entries()) {
  score('pagegod_' + (i + 1), candidate, ['--pagegod', scanner]);
}
if (values.direct) score('direct', candidate, ['--predictions', values.direct]);
if (values['pair-direct']) score('pair-direct', candidate, ['--predictions', values['pair-direct']]);

const paired = JSON.parse(run(candidate, [...outputs.values()].flatMap(({ path }) => ['--compare', path])));
const summary = Object.fromEntries([...outputs.entries()].map(([name, value]) => [name, value.counts]));
const comparisons = [...outputs.entries()].filter(([name]) =>
  name.startsWith('pagegod_') || name === 'direct' || name === 'pair-direct');
comparisons.sort((a, b) => b[1].counts.f1 - a[1].counts.f1);
const strongest = comparisons[0]?.[0];
const full = summary.full;
const works = JSON.parse(readFileSync(manifest)).included.length;
assert.ok(Object.values(summary).every(row => row.works === works));
const result = {
  results: summary, paired, strongest,
  gate: {
    precision: full.precision >= 0.9, recall: full.recall >= 0.5,
    frozen: paired.frozen_full.interval95[0] > 0,
    comparator: !!strongest && paired[strongest].interval95[0] > 0,
    invalidPredictions: full.invalid,
  },
};
writeFileSync(join(output, 'summary.json'), JSON.stringify(result, null, 2) + '\n');
process.stdout.write(JSON.stringify(result, null, 2) + '\n');
