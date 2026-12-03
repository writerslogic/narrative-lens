import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { fresh, manuscript, spanAssertions } from '../document-reasoning/common.mjs';
import { digest, joined, load } from './corpus.mjs';
import { sourceLines } from './learned.mjs';

const [corpus] = process.argv.slice(2);
assert.ok(corpus, 'Pass the controlled development corpus');
const works = new Map(load(corpus).map(work => [work.id, work]));
const checked = JSON.parse(readFileSync(new URL('./controlled-typed.json', import.meta.url)));

async function run(work, evidence) {
  const result = await fresh(manuscript(work.id, work.scenes), evidence, 'checked-prose');
  const { report, ms, retainedBytes } = result;
  spanAssertions(work.scenes, report.narrative);
  const { observations, relations, inferences } = report.narrative;
  return { findings: report.findings, solverStepMs: ms, retainedBytes,
    inferences: inferences.filter(i => i.kind === 'history_conflict' || i.status === 'contradicted').map(i => ({
      ...i, anchorObservation: observations[i.anchor], proofSources: i.counterproofs.map(p => ({
        observations: p.observations.map(n => observations[n]), relations: p.relations.map(n => relations[n]),
      })),
    })) };
}

for (const entry of checked.items) {
  const work = works.get(entry.id);
  assert.ok(work, entry.id);
  const lines = new Map(sourceLines(work).map(line => [line.i, line]));
  const source = Buffer.from(joined(work.scenes));
  const statements = entry.statements.map(({ line, span, ...statement }) => {
    assert.deepEqual(lines.get(line).span, span);
    assert.equal(source.subarray(...span).toString(), lines.get(line).text);
    return { ...statement, span };
  });
  const evidence = { statements, relations: entry.relations ?? [] };
  const prediction = await run(work, evidence);
  const sensitivity = entry.withoutContinuation ? await run(work, { ...evidence,
    statements: statements.map(s => s.id === entry.withoutContinuation ? {
      ...s, interval: { ...s.interval, validThrough: null },
    } : s),
  }) : null;
  console.log(JSON.stringify({ id: work.id, sha256: digest(source), mode: 'typed', checkedInterpretation: entry.review,
    input: evidence, ...prediction, withoutInferredContinuation: sensitivity }));
}
