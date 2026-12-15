import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';

import { words } from './corpus.mjs';

const [fresh2Corpus = '/Volumes/C/narrative-continuity/fresh2-corpus.json', fresh3Corpus = '/Volumes/C/narrative-continuity/fresh3-corpus.json'] =
  process.argv.slice(2);
const read = path => JSON.parse(readFileSync(path));
const here = name => read(new URL(name, import.meta.url));
const catalog = here('./fresh3-sources.json');
const normalizeTitle = title => words(title.replace(/\([^)]*\)/g, ''))
  .filter((token, i) => i !== 0 || !['a', 'an', 'the'].includes(token)).join('');

const used = new Map();
const note = (ebook, packet) => used.set(Number(ebook), [...(used.get(Number(ebook)) ?? []), packet]);
const titles = new Map();
for (const name of ['fresh-prose-sources', 'fresh2-sources']) {
  for (const work of here(`./${name}.json`).works) {
    // Reserves of the second packet were never used for cases and are the intended first picks here.
    if (name === 'fresh2-sources' && catalog.works.some(w => w.ebook === work.ebook && w.origin === 'fresh2-reserve')) continue;
    note(work.ebook, name);
    titles.set(normalizeTitle(work.title), work.title);
  }
}
for (const name of ['fresh-prose-manifest', 'fresh2-manifest', 'fresh-contradoc-manifest', 'confirmation-manifest']) {
  const manifest = here(`./${name}.json`);
  for (const row of [...manifest.included, ...manifest.excluded]) {
    const match = /^gutenberg-(\d+)$/.exec(row.cluster ?? '');
    if (match && !catalog.works.some(w => w.ebook === Number(match[1]) && w.origin === 'fresh2-reserve')) note(match[1], name);
    if (row.title) titles.set(normalizeTitle(row.title), row.title);
  }
}
const hits = [];
for (const { ebook, title } of catalog.works) {
  if (used.has(ebook)) hits.push({ ebook, title, packets: used.get(ebook) });
  const known = titles.get(normalizeTitle(title));
  if (known) hits.push({ ebook, title, knownTitle: known });
}
assert.equal(new Set(catalog.works.map(w => w.ebook)).size, catalog.works.length);

const shingles = tokens => new Set(tokens.slice(7).map((_, i) => tokens.slice(i, i + 8).join(' ')));
const previous = new Set(read(fresh2Corpus).flatMap(row => [...shingles(words(row.story))]));
const shared = [];
for (const row of read(fresh3Corpus)) {
  const count = [...shingles(words(row.story))].filter(gram => previous.has(gram)).length;
  if (count) shared.push({ id: row.example_id, count });
}
console.log(JSON.stringify({ checkedWorks: catalog.works.length, checkedPriorIds: used.size, checkedPriorTitles: titles.size,
  candidates: hits, sharedEightWordShinglesWithFresh2: shared }, null, 2));
