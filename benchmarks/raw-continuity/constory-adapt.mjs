import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { digest, joined, load } from './corpus.mjs';

const [corpus, manifest, predictions, completions] = process.argv.slice(2);
assert.ok(corpus && manifest && predictions && completions, 'Pass CORPUS MANIFEST JUDGE_CSV RAW_COMPLETIONS');
const dialect = 'import csv,json,sys; print(json.dumps(list(csv.DictReader(open(sys.argv[1], encoding="utf-8-sig")))))';
const csv = JSON.parse(execFileSync('uv', ['run', '--no-project', '--offline', 'python', '-c', dialect, predictions],
  { encoding: 'utf8', maxBuffer: 16 * 1024 * 1024 }));
const byId = new Map(csv.map(row => [row.id, row]));
const criteria = new Map([
  ['characterization_knowledge_contradictions', 'knowledge'],
  ['characterization_memory_contradictions', 'knowledge'],
  ['timeline_plot_simultaneity_contradictions', 'location'],
]);
const expected = ['characterization', 'factual_detail', 'narrative_style', 'timeline_plot', 'world_building'];
const bySource = new Map();
for (const line of readFileSync(completions, 'utf8').trim().split('\n')) {
  const completion = JSON.parse(line);
  if (!bySource.has(completion.sha256)) bySource.set(completion.sha256, []);
  bySource.get(completion.sha256).push(completion);
}
const revision = digest(Buffer.concat([manifest, predictions, completions].map(file => readFileSync(file)).concat([
  readFileSync(new URL(import.meta.url)),
])));
const works = new Map(load(corpus).map(work => [work.id, work]));

function exactSource(scenes, text, role) {
  if (typeof text !== 'string' || !text.trim()) return null;
  const matches = [];
  for (const scene of scenes) {
    for (let start = scene.text.indexOf(text); start !== -1; start = scene.text.indexOf(text, start + 1)) {
      matches.push({ scene: scene.id, start, end: start + text.length, text, role });
    }
  }
  return matches.length === 1 ? matches[0] : null;
}

function validEnvelope(call) {
  if (!call.success || typeof call.content !== 'string') return false;
  const start = call.content.indexOf('{');
  const end = call.content.lastIndexOf('}');
  if (start < 0 || end < start) return false;
  try {
    const decoded = JSON.parse(call.content.slice(start, end + 1));
    return decoded !== null && typeof decoded === 'object' && !Array.isArray(decoded);
  } catch {
    return false;
  }
}

for (const { id, sha256 } of JSON.parse(readFileSync(manifest)).included) {
  const work = works.get(id);
  const checked = byId.get(id);
  assert.ok(work && checked, `Missing a completed input or judgment for ${id}`);
  assert.equal(checked.text, joined(work.scenes));
  assert.equal(digest(checked.text), sha256);
  const calls = bySource.get(sha256) ?? [];
  assert.deepEqual(calls.map(call => call.criterion).sort(), expected, `Incomplete judge calls for ${id}`);
  const findings = [...criteria].flatMap(([key, category]) => {
    const value = JSON.parse(checked[key]);
    return (Array.isArray(value) ? value : [value]).map(row => {
      const a = exactSource(work.scenes, row?.exact_quote, 'primary');
      const b = exactSource(work.scenes, row?.contradiction_pair, 'conflict');
      return { category, sources: [a, b].filter(Boolean), explanation: row?.context,
        invalid: !a || !b || a.scene === b.scene && a.start === b.start };
    });
  });
  console.log(JSON.stringify({ id, sha256, mode: 'constory', model: checked.judge_model, revision,
    result: { findings }, trace: { models: calls.map(call => ({ criterion: call.criterion, invalid: !validEnvelope(call), ms: call.ms })) },
    ms: Math.max(...calls.map(call => call.ms)), evaluationStatus: checked.evaluation_status }));
}
