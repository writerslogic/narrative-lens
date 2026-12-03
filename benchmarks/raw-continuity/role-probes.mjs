import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { analyzeManuscriptContinuity } from '../../index.mjs';
import { recordedProvider } from './replay-provider.mjs';
import { studyProvider } from './study-provider.mjs';

const [endpoint, model, recorded] = process.argv.slice(2);
assert.ok(model, 'Pass PORT|horde|horde-text MODEL_ID [RECORDED_JSONL]');
const live = recorded ? null : studyProvider(endpoint, model);
const prior = recorded ? new Map(readFileSync(recorded, 'utf8').trim().split('\n').map(line => {
  const row = JSON.parse(line);
  return [row.id, row.trace];
})) : null;
const cases = [
  ['knowledge-prerequisite', 'Alia',
    'At noon, Alia still had no knowledge of the vault combination. The officer had deliberately kept the combination secret from her.',
    'At that same moment, Alia recited the vault combination from memory, one number at a time.', 1],
  ['knowledge-after-disclosure', 'Alia',
    'At noon, Alia still had no knowledge of the vault combination. The officer had deliberately kept the combination secret from her.',
    'The following evening, the officer taught Alia the vault combination. Alia recited the vault combination from memory.', 0],
  ['unavailable-item', 'Leon',
    'At noon, the brass key was nowhere in Leon’s possession, and he had no duplicate. He had not acquired it by that time.',
    'At that same moment, Leon was holding the brass key as he turned it in the lock of the tower gate.', 1],
  ['stated-transfer', 'Leon',
    'At noon, the brass key was nowhere in Leon’s possession, and he had no duplicate. He had not acquired it by that time.',
    'At dusk, the keeper put the brass key in Leon’s hand. Leon turned it in the lock of the tower gate.', 0],
];
const run = async ([id, actor, before, after, expected]) => {
  const start = performance.now();
  const { provider, checkComplete } = prior ? recordedProvider(prior.get(id)) : { provider: live };
  const result = await analyzeManuscriptContinuity({ documentId: id, knownCharacters: [actor],
    configuration: { rules: ['NL-NARRATIVE-DEPENDENCY'] }, scenes: [
      { id: 'before', text: before }, { id: 'after', text: after },
    ] }, provider, { model });
  checkComplete?.();
  console.log(JSON.stringify({ id, expected, found: result.trace.findings.length, totalMs: performance.now() - start,
    sourceModel: recorded ? 'recorded upstream outputs' : 'live provider', trace: result.trace }));
};
for (const probe of cases) await run(probe);
