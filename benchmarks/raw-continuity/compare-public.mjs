import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { mkdirSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { parseArgs } from 'node:util';

const { values, positionals } = parseArgs({ allowPositionals: true, options: {
  manifest: { type: 'string' }, annotations: { type: 'string' }, direct: { type: 'string' },
  'direct-stronger': { type: 'string' },
  pagegod: { type: 'string', multiple: true },
} });
const [corpus, graph, candidate, frozen, predictions, out] = positionals;
assert.ok(out && values.manifest && values.annotations && values.direct,
  'Pass CORPUS GRAPH_ADAPTER CANDIDATE_ADDON FROZEN_ADDON PUBLIC_PREDICTIONS OUTPUT_DIR --manifest FILE --annotations FILE --direct FILE');
mkdirSync(out, { recursive: true });
const scorer = fileURLToPath(new URL('./score.mjs', import.meta.url));
const execute = (addon, args) => execFileSync(process.execPath, [scorer, ...args], {
  env: { ...process.env, NAPI_RS_NATIVE_LIBRARY_PATH: resolve(addon) },
  maxBuffer: 64 * 1024 * 1024, encoding: 'utf8',
});
const selection = [corpus, graph, '--manifest', values.manifest, '--annotations', values.annotations];
const profiles = [
  ['public', candidate, '--predictions', predictions],
  ['registry', candidate],
  ['registry', frozen, '--incumbent'],
  ['public', frozen, '--incumbent', '--predictions', predictions],
  ['direct', candidate, '--predictions', values.direct],
  ...['identity', 'no_alignment', 'no_time'].map(ablation =>
    ['public', candidate, '--predictions', predictions, '--projection-ablation', ablation]),
  ...(values.pagegod ?? []).map((path, i) => [`pagegod_${i + 1}`, candidate, '--pagegod', path]),
];
const files = [];
const arms = {};
const byMode = {};
for (const [mode, addon, ...options] of profiles) {
  const response = execute(addon, [...selection, '--mode', mode, ...options]);
  const { rows, ...scored } = JSON.parse(response);
  const path = join(out, scored.mode.replace('/', '-') + '.json');
  writeFileSync(path, response);
  files.push(path);
  byMode[scored.mode] = path;
  arms[scored.mode] = scored;
}
if (values['direct-stronger']) {
  const response = JSON.parse(execute(candidate, [...selection, '--mode', 'direct',
    '--predictions', values['direct-stronger']]));
  const mode = 'direct_stronger';
  const path = join(out, `${mode}.json`);
  response.mode = mode;
  writeFileSync(path, JSON.stringify(response, null, 2) + '\n');
  files.push(path);
  const { rows, ...scored } = response;
  arms[mode] = scored;
}
const paired = JSON.parse(execute(candidate, files.flatMap(path => ['--compare', path])));
const sameEvidence = JSON.parse(execute(candidate, [
  '--compare', byMode['public/identity'], '--compare', byMode.frozen_public,
]));
const strongest = Object.keys(arms).filter(k => k.startsWith('direct') || k.startsWith('pagegod_'))
  .sort((a, b) => arms[b].f1 - arms[a].f1)[0];
const summary = { arms, paired, strongest,
  sameProjectedEvidence: { candidate: 'public/identity', incumbent: 'frozen_public',
    comparison: sameEvidence.frozen_public,
    compatibility: 'Frozen statement role and relation compatibility lowering as required by the incumbent schema' },
  gate: {
  precision: arms.public.precision >= 0.9,
  recall: arms.public.recall >= 0.5,
  frozenLens: paired.frozen_registry.interval95[0] > 0 && sameEvidence.frozen_public.interval95[0] > 0,
  strongest: paired[strongest].interval95[0] > 0,
} };
const output = JSON.stringify(summary, null, 2) + '\n';
writeFileSync(join(out, 'summary.json'), output);
process.stdout.write(output);
