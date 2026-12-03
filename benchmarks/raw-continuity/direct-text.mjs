import assert from 'node:assert/strict';
import { appendFileSync, existsSync, readFileSync } from 'node:fs';
import { digest, joined, load } from './corpus.mjs';
import { sourceLines } from './learned.mjs';
import { studyProvider } from './study-provider.mjs';

const [corpus, manifest, output] = process.argv.slice(2);
assert.ok(output, 'Pass CORPUS MANIFEST OUTPUT');
const model = 'Qwen/Qwen3.8-Flash-Next';
const provider = studyProvider('horde-text', model);
const prompt = JSON.parse(readFileSync(new URL('../evidence/raw-continuity-generative.json', import.meta.url))).effectivePrompt.text;
const request = { model, max_tokens: 1280, messages: [{ role: 'system', content: prompt }], response_format: { json_schema: {
  schema: { type: 'object', required: ['findings'], properties: { findings: { type: 'array', maxItems: 4,
    items: { type: 'object', required: ['category', 'claim', 'opposition', 'clock', 'explanation'], properties: {
      category: { enum: ['possession', 'location', 'knowledge'] }, claim: { type: 'integer' }, opposition: { type: 'integer' },
      clock: { type: 'integer' }, explanation: { type: 'string', maxLength: 96 },
    } } } } },
} } };
const revision = digest(Buffer.concat([readFileSync(new URL('./direct-text.mjs', import.meta.url)),
  readFileSync(new URL('./study-provider.mjs', import.meta.url)), Buffer.from(JSON.stringify(request))]));
const selected = new Map(JSON.parse(readFileSync(manifest)).included.map(r => [r.id, r.sha256]));
assert.ok([...selected.keys()].every(id => /^prose-[0-9a-f]{24}$/.test(id)));
const completed = existsSync(output) ? new Map(readFileSync(output, 'utf8').trim().split('\n').filter(Boolean).map(line => {
  const row = JSON.parse(line);
  assert.equal(row.revision, revision);
  return [row.id, row.sha256];
})) : new Map();
const works = load(corpus).filter(w => selected.has(w.id));
assert.equal(works.length, selected.size);
const pending = works.values();
await Promise.all(Array.from({ length: 2 }, async () => {
  for (const work of pending) {
    const sha256 = digest(joined(work.scenes));
    assert.equal(sha256, selected.get(work.id));
    if (completed.has(work.id)) {
      assert.equal(completed.get(work.id), sha256);
      continue;
    }
    const content = sourceLines(work).map(p => `${p.i} ${p.text}`).join('\n');
    const start = performance.now();
    let result = null;
    let finish = 'invalid_output';
    try {
      const response = await provider({ ...request, messages: [...request.messages, { role: 'user', content }] },
        { signal: AbortSignal.timeout(240000) });
      const completion = response.choices?.[0];
      if (completion?.finish_reason === 'stop') {
        const data = JSON.parse(completion.message.content);
        if (Array.isArray(data?.findings) && data.findings.length <= 4 && data.findings.every(r =>
          ['location', 'possession', 'knowledge'].includes(r?.category) && [r.claim, r.opposition, r.clock].every(Number.isInteger))) {
          result = data;
          finish = 'stop';
        }
      }
    } catch (error) {
      if (/^Model endpoint HTTP \d{3}|^The operation was aborted/u.test(error.message)) finish = 'provider_rejected';
      else if (!(error instanceof SyntaxError)) throw error;
    }
    appendFileSync(output, JSON.stringify({ id: work.id, sha256, revision, mode: 'direct', model,
      transport: 'anonymous chat, JSON schema supplied as text', result, finish, ms: performance.now() - start }) + '\n');
  }
}));
