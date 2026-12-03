import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { joined, load, words } from './corpus.mjs';

function matches(quote, references) {
  const normalized = ' ' + words(quote).join(' ') + ' ';
  return references.some(reference => {
    const text = ' ' + words(reference).join(' ') + ' ';
    return text.trim() && (normalized.includes(text) || text.includes(normalized));
  });
}

const [file, adapter, ...ids] = process.argv.slice(2);
assert.ok(file && adapter, 'Pass the development JSON, Graph adapter and optional example IDs');
const rows = [];
for (const work of load(file).filter(w => w.positive && (!ids.length || ids.includes(w.id)))) {
  const projection = JSON.parse(execFileSync(adapter, {
    input: JSON.stringify({ scenes: work.scenes }) + '\n', encoding: 'utf8', maxBuffer: 4 * 1024 * 1024,
  }));
  assert.ok(!projection.error, projection.error);
  const raw = Buffer.from(joined(work.scenes));
  const candidates = references => projection.statements
    .filter(s => matches(raw.subarray(...s.span).toString(), references));
  const claim = candidates(work.claim);
  const opposition = candidates(work.opposition);
  const otherIds = new Set(opposition.map(s => s.id));
  const claimIds = new Set(claim.map(s => s.id));
  const rowsLink = projection.relations.filter(r =>
    claimIds.has(r.from) && otherIds.has(r.to) || otherIds.has(r.from) && claimIds.has(r.to));
  const state = s => s.fact.role === 'assertion' && s.semantics.scope.kind === 'narrated';
  const pairs = claim.flatMap(a => opposition.filter(b => a.id !== b.id && state(a) && state(b)
    && a.fact.actor === b.fact.actor && a.fact.thread === b.fact.thread && a.fact.value !== b.fact.value)
    .map(b => [a, b]));
  rows.push({
    id: work.id,
    claim: claim.length,
    opposition: opposition.length,
    worldClaim: claim.filter(state).length,
    worldOpposition: opposition.filter(state).length,
    alignedOpposition: pairs.length,
    ordered: pairs.some(([a, b]) => a.interval && b.interval ||
      rowsLink.some(r => ['before', 'overlap'].includes(r.kind))),
    sourceLink: rowsLink.length,
    transitions: projection.statements.filter(s => s.semantics.replaces).length,
    ...(ids.length ? {
      publishedClaim: work.claim, publishedOpposition: work.opposition,
      graph: [...claim, ...opposition].map(s => [raw.subarray(...s.span).toString(), s.fact, s.semantics.scope]),
    } : {}),
  });
}
console.log(JSON.stringify({
  works: rows.length,
  missingObservation: rows.filter(r => !r.claim || !r.opposition).length,
  presentWithoutAlignment: rows.filter(r => r.claim && r.opposition && !r.alignedOpposition).length,
  alignedWithoutOrder: rows.filter(r => r.alignedOpposition && !r.ordered).length,
  withTypedLink: rows.filter(r => r.sourceLink).length,
  withTransitions: rows.filter(r => r.transitions).length,
  rows,
}, null, 2));
