import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { words } from './corpus.mjs';

const [shortPath, longPath, archiveDirectory = 'target/raw-continuity/fresh-prose'] = process.argv.slice(2);
assert.ok(shortPath && longPath, 'Pass short and long FlawedFictions JSON and optionally the source directory');
const read = path => JSON.parse(readFileSync(path, 'utf8'));
const archive = read(new URL('./fresh-prose-archive.json', import.meta.url));
const summaries = read(new URL('./fresh-contradoc-manifest.json', import.meta.url));
const normalizedTitle = title => title.normalize('NFKD').toLowerCase().replace(/[^a-z0-9]/g, '').replace(/^the/, '');
const titles = new Map([...summaries.included, ...summaries.excluded]
  .filter(row => row.title).map(row => [normalizedTitle(row.title), row.title]));
const short = read(shortPath);
const long = read(longPath);
assert.equal(short.length, 414);
assert.equal(long.length, 200);
const rows = [...short, ...long].map(row => ({
  id: row.example_id,
  words: words(row.story.replace(/<[^>]*>/g, ' ')),
}));

const names = {
  11: 'cheshire cat|queen of hearts|alice in wonderland|tweedledee',
  16: 'peter pan|wendy darling|tinker bell',
  36: 'horsell common|maybury bridge|martian tripod',
  43: 'jekyll|gabriel utterson|edward hyde',
  46: 'scrooge|bob cratchit|tiny tim',
  55: 'wicked witch of the west|silver shoes|emerald city',
  74: 'tom sawyer|huckleberry finn|muff potter',
  98: 'doctor manette|charles darnay|sydney carton',
  113: 'mary lennox|colin craven|misselthwaite',
  120: 'long john silver|hispaniola|jim hawkins',
  139: 'professor challenger|maple white|edward malone',
  155: 'gabriel betteredge|rachel verinder|ezra jennings',
  158: 'emma woodhouse|hartfield|jane fairfax|frank churchill',
  159: 'doctor moreau|edward prendick|dr moreau',
  271: 'black beauty|ginger the horse|john manly',
  345: 'jonathan harker|abraham van helsing|wilhelmina murray',
  421: 'david balfour|alan breck|ebenezer balfour',
  514: 'albert march|beth march|jo march|amy march|megs wedding',
  550: 'silas marner|dunstan cass|godfrey cass',
  583: 'walter hartright|anne catherick|laura fairlie',
  768: 'heathcliff|wuthering heights|catherine earnshaw',
  829: 'lilliput|lemuel gulliver|brobdingnag',
  1184: 'dant[eè]s|chateau d if|monte cristo',
  1257: 'd artagnan|porthos|aramis',
  1260: 'jane eyre|thornfield hall|mr rochester',
  1342: 'elizabeth bennet|fitzwilliam darcy|wickham|pemberley',
  1400: 'pumblechook|miss havisham|abel magwitch',
  1874: 'roberta waterbury|phyllis waterbury|red flannel petticoat',
  2852: 'baskerville|grimpen|sir henry',
  18857: 'liedenbrock|axel lidenbrock|sneffels',
};
const grams = tokens => new Set(tokens.slice(7).map((_, i) => tokens.slice(i, i + 8).join(' ')));
const byGram = new Map();
for (const row of rows) {
  row.text = row.words.join(' ');
  for (const gram of grams(row.words)) {
    const related = byGram.get(gram) ?? [];
    related.push(row.id);
    byGram.set(gram, related);
  }
}

const audit = { works: archive.length, contraDocTitles: titles.size, flawedFictionsRows: rows.length, candidates: [] };
for (const { ebook, title } of archive) {
  const knownTitle = titles.get(normalizedTitle(title));
  if (knownTitle) audit.candidates.push({ ebook, title, knownTitle });
  assert.ok(names[ebook]);
  const pattern = new RegExp(`\\b(?:${names[ebook]})\\b`, 'i');
  for (const row of rows) {
    const hit = row.text.match(pattern)?.[0];
    if (hit) audit.candidates.push({ ebook, title, id: row.id, name: hit });
  }
  const overlaps = new Map();
  const source = readFileSync(join(archiveDirectory, `${ebook}.txt`), 'utf8');
  for (const gram of grams(words(source))) {
    for (const id of byGram.get(gram) ?? []) {
      const matches = overlaps.get(id) ?? [];
      matches.push(gram);
      overlaps.set(id, matches);
    }
  }
  for (const [id, matches] of overlaps) {
    if (matches.length >= 3) audit.candidates.push({ ebook, title, id, matches });
  }
}
console.log(JSON.stringify(audit, null, 2));
