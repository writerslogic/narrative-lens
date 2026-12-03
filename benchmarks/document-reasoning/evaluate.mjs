import { readFileSync } from 'node:fs';
import { digest } from './common.mjs';
import { runTyped } from './typed.mjs';
import { externalQuality, nonlinear, projectionControls } from './graph.mjs';
import { rawEdits, runEdits } from './edits.mjs';
import { checkTemporalCertificates } from './oracle.mjs';
import { evaluateCaters } from './caters.mjs';

const [mode, adapter, externalFile, nonlinearDir, catersDir] = process.argv.slice(2);
const result = {};
if (mode === 'typed') {
  result.typed = await runTyped();
  result.independentTimestampEnumeration = await checkTemporalCertificates();
} else if (mode === 'graph' && adapter) {
  result.adapterSha256 = digest(readFileSync(adapter));
  result.controls = await projectionControls(adapter);
  if (externalFile) result.external = await externalQuality(adapter, externalFile);
  if (nonlinearDir) result.nonlinear = await nonlinear(adapter, nonlinearDir);
  if (catersDir) result.caters = await evaluateCaters(adapter, catersDir);
} else if (mode === 'edits') {
  result.edits = await runEdits();
  if (adapter && externalFile) result.rawEdits = await rawEdits(adapter, externalFile);
} else {
  throw new Error('Use typed, edits, or graph GRAPH_ADAPTER [FLAWED_FICTIONS_JSON [NONLINEAR_DIR [CATERS_DIR]]]');
}
console.log(JSON.stringify(result, null, 2));
