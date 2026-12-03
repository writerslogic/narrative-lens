import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { pathToFileURL } from 'node:url';
import { analyzeManuscriptContinuity } from '../../index.mjs';
import { spanAssertions } from '../document-reasoning/common.mjs';

const [checkpoint, incumbent] = process.argv.slice(2);
assert.ok(checkpoint && incumbent, 'Pass LIVE_ENCLOSURE_TRACE.JSONL PRIOR_INDEX.MJS');
const previous = await import(pathToFileURL(resolve(incumbent)).href);
const rows = readFileSync(checkpoint, 'utf8').trim().split('\n').map(JSON.parse);
const domain = { presence: 'location', custody: 'possession', access: 'knowledge' };

for (const row of rows) {
  const decisions = {
    lens_propose: { findings: row.trace.pairs.map(p => ({ claim: p.a, opposition: p.b, category: domain[p.domain] })) },
    lens_observe: { readings: row.trace.pairs.flatMap(p => p.interpretations?.map(i => i.raw) ?? []) },
    lens_link: { links: row.trace.pairs.flatMap(p => p.links ?? []) },
  };
  const scenes = [{ id: 'entry', text: row.source }];
  const book = { documentId: 'enclosure-public-development', scenes,
    configuration: { rules: ['NL-NARRATIVE-DEPENDENCY'] } };
  const compare = async analyze => {
    const used = [];
    const result = await analyze(book, async request => {
      const name = request.response_format.json_schema.name;
      assert.ok(Object.hasOwn(decisions, name));
      used.push(name);
      return { choices: [{ finish_reason: 'stop', message: { content: JSON.stringify(decisions[name]) } }] };
    }, { model: 'qwen35-4b' });
    assert.deepEqual(result.trace.observations, row.trace.observations);
    spanAssertions(scenes, result.report.narrative);
    return { receivedStages: used, trace: result.trace };
  };
  const baseline = await compare(previous.analyzeManuscriptContinuity);
  const candidate = await compare(analyzeManuscriptContinuity);
  assert.deepEqual(candidate.trace.pairs.map(p => [p.a, p.b]), row.trace.pairs.map(p => [p.a, p.b]));
  assert.equal(candidate.trace.findings.length, row.trace.findings.length);
  console.log(JSON.stringify({ source: row.source, originalModelMs: row.trace.modelMs, baseline, candidate }));
}
