import assert from 'node:assert/strict';
import { appendFileSync, existsSync, readFileSync } from 'node:fs';
import { parseArgs } from 'node:util';
import { analyzeManuscriptContinuity, ManuscriptSession } from '../../index.mjs';
import { digest, joined, load } from './corpus.mjs';
import { ask, sourceLines } from './learned.mjs';
import { localModelTimeout, studyProvider } from './study-provider.mjs';

const { positionals, values } = parseArgs({ allowPositionals: true, options: {
  model: { type: 'string' }, id: { type: 'string', multiple: true }, manifest: { type: 'string' },
  jobs: { type: 'string', default: '1' }, witnesses: { type: 'string' },
  direct: { type: 'boolean' }, strategy: { type: 'string' }, completions: { type: 'string' }, threshold: { type: 'string' },
} });
const [endpoint, corpus, output] = positionals;
assert.ok(endpoint && corpus && output && (['graph', 'retrieval'].includes(endpoint) || values.model),
  'Pass graph|retrieval|PORT|horde CORPUS OUTPUT --model MODEL_ID [--manifest FILE|--id ID]');
const localGraph = ['graph', 'retrieval'].includes(endpoint);
if (localGraph) {
  assert.ok(!values.model && !values.direct && !values.completions && !values.strategy && !values.witnesses)
  values.model = 'registry-' + endpoint;
}
const anonymous = ['horde', 'horde-text'].includes(endpoint);
const port = Number(endpoint);
const jobs = Number(values.jobs);
assert.ok(localGraph || (anonymous ? values.model === 'Qwen/Qwen3.8-Flash-Next' : Number.isInteger(port) && port > 1023 && port < 65536));
assert.ok(Number.isInteger(jobs) && jobs >= 1 && jobs <= (anonymous ? 2 : 8));
const manifest = values.manifest && JSON.parse(readFileSync(values.manifest)).included;
const selected = new Set(manifest?.map(row => row.id) ?? values.id);
const oracle = values.witnesses && new Map(JSON.parse(readFileSync(values.witnesses)).items.map(x => [x.id, x.witnesses]));
assert.ok(!values.direct || !oracle);
assert.ok(!values.strategy || !values.direct && ['paired', 'observations', 'screened'].includes(values.strategy));
assert.ok(values.threshold === undefined || values.strategy === 'screened' && Number.isFinite(Number(values.threshold)));
assert.ok(!values.completions || !values.direct && values.completions !== output);
assert.ok(endpoint !== 'horde-text' || !values.direct, 'The frozen direct comparator requires its original structured response mode');
const native = process.env.NAPI_RS_NATIVE_LIBRARY_PATH;
assert.ok(values.direct || native, 'Point NAPI_RS_NATIVE_LIBRARY_PATH at the exact evaluated addon');
const addonSha256 = values.direct ? null : digest(readFileSync(native));
const sources = (values.direct ? ['./learned.mjs', './corpus.mjs', './public-predict.mjs', './study-provider.mjs'] :
  ['../../semantic-projection.cjs', '../../index.js', './public-predict.mjs', './study-provider.mjs']).map(path => readFileSync(new URL(path, import.meta.url)));
sources.push(Buffer.from(endpoint), Buffer.from(addonSha256 ?? ''), Buffer.from(values.strategy ?? ''), Buffer.from(values.threshold ?? ''),
  values.witnesses ? readFileSync(values.witnesses) : Buffer.alloc(0));
if (!anonymous && !localGraph) sources.push(Buffer.from(String(localModelTimeout())));
const revision = digest(Buffer.concat(sources));
const current = new Map(existsSync(output) ? readFileSync(output, 'utf8').trim().split('\n').filter(Boolean).map(line => {
  const row = JSON.parse(line);
  assert.equal(row.model, values.model);
  assert.equal(row.revision, revision);
  if (!values.direct) assert.equal(row.addonSha256, addonSha256);
  return [row.id, row.sha256];
}) : []);
const input = load(corpus).filter(w => !selected.size || selected.has(w.id));
if (selected.size) assert.equal(input.length, selected.size);
if (anonymous) assert.ok(input.every(w => /^(?:flawed_fictions_(?:long_)?\d+|contradoc_[\w-]+|prose-[0-9a-f]{24})$/.test(w.id)),
  'Anonymous remote model calls are for the published study corpora only');
const provider = localGraph ? undefined : studyProvider(endpoint, values.model);

const pending = input.values();
await Promise.all(Array.from({ length: jobs }, async () => {
  for (const work of pending) {
    const sha256 = digest(joined(work.scenes));
    const expected = manifest?.find(row => row.id === work.id)?.sha256;
    if (expected) assert.equal(expected, sha256);
    if (current.has(work.id)) {
      assert.equal(current.get(work.id), sha256);
      continue;
    }
    if (values.direct) {
      const prediction = await ask(anonymous ? endpoint : port, work, sourceLines(work), 'direct', [], values.model, !anonymous);
      appendFileSync(output, JSON.stringify({ id: work.id, sha256, model: values.model, mode: 'direct', revision,
        ...prediction }) + '\n');
      continue;
    }
    if (endpoint === 'retrieval') {
      const session = new ManuscriptSession();
      const begin = performance.now();
      const expected = await session.submit({ documentId: work.id, scenes: work.scenes });
      const trace = await session.continuityCandidates(expected);
      trace.outcome = 'retrieval_only';
      appendFileSync(output, JSON.stringify({ id: work.id, sha256, model: values.model, mode: 'retrieval',
        revision, addonSha256, totalMs: performance.now() - begin, trace }) + '\n');
      continue;
    }
    const options = localGraph ? { strategy: 'graph' } : { model: values.model, strategy: values.strategy,
      ...(values.threshold !== undefined && { threshold: Number(values.threshold) }) };
    if (oracle) {
      const locations = oracle.get(work.id);
      assert.ok(locations);
      options.witnessPairs = locations.map(([a, b]) => ({ a: Math.min(a, b), b: Math.max(a, b) }));
    }
    const begin = performance.now();
    let sequence = 0;
    const completionProvider = !values.completions ? provider : async (request, settings) => {
      const started = performance.now();
      const meta = { id: work.id, sha256, revision, sequence: ++sequence, stage: request.response_format?.json_schema.name ?? 'screened',
        request: digest(JSON.stringify(request)) };
      let result;
      try {
        result = await provider(request, settings);
      } catch (error) {
        const status = /Model endpoint HTTP (\d{3})/u.exec(error.message)?.[1];
        const cause = error.cause?.code;
        appendFileSync(values.completions, JSON.stringify({ ...meta, ms: performance.now() - started,
          status: status ? Number(status) : null, error: error.name,
          transportCode: typeof cause === 'string' && /^\w{1,64}$/u.test(cause) ? cause : null }) + '\n');
        throw error;
      }
      const choice = result?.choices?.[0];
      appendFileSync(values.completions, JSON.stringify({ ...meta, ms: performance.now() - started,
        finish: choice?.finish_reason ?? null, content: choice?.message?.content ?? null, tokens: result?.usage ?? null }) + '\n');
      return result;
    };
    const result = await analyzeManuscriptContinuity({ documentId: work.id, scenes: work.scenes,
      configuration: { rules: ['NL-NARRATIVE-DEPENDENCY'], nli: 'disabled' } }, completionProvider, options);
    const { trace, report } = result;
    const inferences = trace.inferences.map(i => {
      const anchor = report.narrative.observations[i.anchor];
      return { ...i, anchorObservation: anchor, proofSources: i.counterproofs?.map(p => ({
        observations: p.observations.map(n => report.narrative.observations[n]),
        relations: p.relations.map(n => report.narrative.relations[n]),
      })) };
    });
    appendFileSync(output, JSON.stringify({ id: work.id, sha256, model: values.model, mode: oracle ? 'witness' : 'public',
      revision, addonSha256, totalMs: performance.now() - begin, classification: trace.outcome,
      reportFindings: report?.findings ?? [], trace: { ...trace, inferences } }) + '\n');
  }
}));
