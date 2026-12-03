import assert from 'node:assert/strict';
import { readFileSync, writeFileSync } from 'node:fs';
import { parseArgs } from 'node:util';
import { words } from './corpus.mjs';

const { values, positionals } = parseArgs({ allowPositionals: true, options: { 'ids-file': { type: 'string' } } });
const [predictions, annotations, manifest, output, ...ids] = positionals;
const requested = values['ids-file'] ? JSON.parse(readFileSync(values['ids-file'])) : ids;
assert.ok(output && requested.length, 'Pass PREDICTIONS ANNOTATIONS MANIFEST OUTPUT_PREFIX ID... or --ids-file FILE');
const notes = new Map(JSON.parse(readFileSync(annotations)).items.map(row => [row.id, row]));
const selected = new Set(requested);
const works = readFileSync(predictions, 'utf8').trim().split('\n').map(JSON.parse).filter(r => selected.has(r.id));
assert.equal(works.length, selected.size);
const example = (s, quote) => {
  const text = words(s).join(' ');
  const reference = words(quote).join(' ');
  return (' ' + text + ' ').includes(' ' + reference + ' ') ||
    text.split(' ').length >= Math.max(5, Math.ceil(reference.split(' ').length * .55)) &&
      (' ' + reference + ' ').includes(' ' + text + ' ');
};
const paired = works.map(row => {
  const gold = notes.get(row.id);
  const find = anchors => row.trace.passages.flatMap((p, i) => anchors.some(q => example(p.text, q)) ? [i + 1] : []);
  const witnesses = gold.category === 'negative' ? row.trace.pairs.filter(p => p.a > 0 && p.a < p.b).map(p => [p.a, p.b]) :
    find(gold.claim).flatMap(a => find(gold.opposition).filter(b => a !== b).map(b => [Math.min(a, b), Math.max(a, b)]));
  assert.ok(witnesses.length || gold.category === 'negative', row.id);
  return { id: row.id, witnesses };
});
const frozen = JSON.parse(readFileSync(manifest));
const selectedRows = frozen.included.filter(r => selected.has(r.id));
assert.equal(selectedRows.length, selected.size);
writeFileSync(output + '-locations.json', JSON.stringify({ items: paired }, null, 2) + '\n');
writeFileSync(output + '-manifest.json', JSON.stringify({ domain: 'Development diagnostic, supplied source locations only',
  included: selectedRows }, null, 2) + '\n');
