import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';

import { words } from './corpus.mjs';

const [short, long, directory = 'target/raw-continuity/fresh2-sources'] = process.argv.slice(2);
assert.ok(short && long, 'Pass the short and long FlawedFictions JSON arrays.');
const read = path => JSON.parse(readFileSync(path));
const here = name => read(new URL(name, import.meta.url));
const catalog = here('./fresh2-sources.json');
const previous = here('./fresh-prose-sources.json');
const summaries = here('./fresh-contradoc-manifest.json');
const normalizeTitle = title => words(title.replace(/\([^)]*\)/g, ''))
  .filter((token, i) => i !== 0 || !['a', 'an', 'the'].includes(token)).join('');
const titles = new Map([...summaries.included, ...summaries.excluded, ...previous.works]
  .filter(row => row.title).map(row => [normalizeTitle(row.title), row.title]));

const names = {
  863: 'arthur hastings|cynthia murdoch|styles court|alfred inglethorp',
  1155: 'tommy beresford|prudence cowley|julius hersheimmer|jane finn',
  161: 'marianne dashwood|elinor dashwood|willoughby|mrs jennings',
  141: 'fanny price|mansfield park|mary crawford|thomas bertram',
  121: 'catherine morland|catherine and eleanor|henry tilney|northanger',
  284: 'lily bart|simon rosedale|gus trenor|lawrence selden',
  541: 'newland archer|ellen olenska|may welland|mr letterblair',
  29452: 'merton densher|kate croy|milly theale|maud lowder',
  974: 'adolf verloc|winnie verloc|comrade ossipon|greenwich observatory',
  209: 'peter quint|miss jessel|mrs grose|miles and flora',
  174: 'dorian gray|basil hallward|lord henry wotton|sibyl vane',
  2641: 'lucy honeychurch|charlotte bartlett|george emerson|mr beebe',
  64317: 'jay gatsby|nick carraway|jordan baker|daisy buchanan',
  4517: 'ethan frome|mattie silver|zeena frome|starkfield',
  558: 'richard hannay|franklin scudder|sir harry|black stone',
  2948: 'lilia herriton|caroline abbott|philip herriton|gino carella',
  3797: 'willie leadford|nettie stuart|edward verrall',
  84: 'victor frankenstein|robert walton|elizabeth lavenza|henry clerval',
  730: 'oliver twist|artful dodger|mr bumble|bill sikes',
  521: 'robinson crusoe|man friday|robinson and friday',
  11703: 'swiss family robinson|fritz and ernest|ernest and jack|fritz and jack',
  164: 'captain nemo|pierre aronnax|ned land|nautilus',
  103: 'phileas fogg|passepartout|princess aouda|detective fix',
  83: 'impey barbicane|j t maston|michel ardan|gun club',
  646: 'ralph rover|peterkin gay|jack martin',
  73: 'henry fleming|jim conklin|red badge of courage',
  1074: 'wolf larsen|humphrey van weyden|maud brewster',
  1837: 'tom canty|edward tudor|miles hendon',
  864: 'james durie|henry durie|ballantrae|ephraim mackellar',
  848: 'dick shelton|joanna sedley|daniel brackley|ellis duckworth',
  146: 'sara crewe|miss minchin|ermengarde|ralph crewe',
  2360: 'carruthers and davies|arthur davies|dollmann|dulcibella',
  965: 'cornelius van baerle|isaac boxtel|rosa gryphus|van systens',
  3608: 'frank owen|rushton and co|ragged trousered philanthropists',
  394: 'cranford|miss matty jenkyns|mary smith|miss pole',
  1695: 'gabriel syme|lucian gregory|professor de worms|gogol',
  1013: 'mr cavor|cavorite|selenites',
  5230: 'mr griffin|the invisible man|ipping|doctor kemp|mrs hall',
  60: 'scarlet pimpernel|percy blakeney|marguerite blakeney|citizen chauvelin',
  95: 'rudolf rassendyll|rupert of hentzau|flavia|strelsau',
  2610: 'claude frollo|quasimodo|la esmeralda|pierre gringoire',
  1023: 'esther summerson|lady dedlock|john jarndyce|mister tulkinghorn',
  963: 'amy dorrit|arthur clennam|marshalsea|fanny dorrit',
  766: 'david copperfield|betsey trotwood|uriah heep|edward murdstone',
  1952: 'yellow wallpaper|jennie and john|john and jennie',
  62: 'dejah thoris|john carter|tars tarkas|tal hajus',
  123: 'david innes|abner perry|pellucidar|dian the beautiful',
  219: 'marlow|kurtz|central station|the manager s uncle',
  5658: 'marlow|patusan|the patna|gentleman brown|tuan jim',
  220: 'leggatt|archbold|koh ring',
  86: 'hank morgan|sandy alisande|boss in king arthur|the connecticut yankee',
  786: 'thomas gradgrind|josiah bounderby|sissy jupe|coketown',
  2554: 'raskolnikov|razumikhin|marmeladov|svidrigailov',
  696: 'manfred and hippolita|castle of otranto|jerome and isabella',
};

const shingles = tokens => new Set(tokens.slice(7).map((_, i) => tokens.slice(i, i + 8).join(' ')));
const byGram = new Map();
const parsed = [read(short), read(long)];
assert.deepEqual(parsed.map(rows => rows.length), [414, 200]);
const rows = parsed.flat().map(row => ({ id: row.example_id, tokens: words(row.story.replace(/<[^>]*>/g, ' ')) }));
for (const row of rows) {
  for (const gram of shingles(row.tokens)) {
    const ids = byGram.get(gram) ?? [];
    ids.push(row.id);
    byGram.set(gram, ids);
  }
  row.text = row.tokens.join(' ');
}

const candidates = [];
for (const { ebook, title } of catalog.works) {
  const knownTitle = titles.get(normalizeTitle(title));
  if (knownTitle) candidates.push({ ebook, title, knownTitle });
  assert.ok(names[ebook]);
  const pattern = new RegExp(`\\b(?:${names[ebook]})\\b`, 'i');
  for (const row of rows) {
    const hit = row.text.match(pattern)?.[0];
    if (hit) candidates.push({ ebook, title, id: row.id, name: hit });
  }
  const shared = new Map();
  const source = readFileSync(join(directory, `${ebook}.txt`), 'utf8');
  for (const gram of shingles(words(source))) {
    for (const id of byGram.get(gram) ?? []) {
      const matches = shared.get(id) ?? [];
      matches.push(gram);
      shared.set(id, matches);
    }
  }
  for (const [id, matches] of shared) {
    if (matches.length >= 3) candidates.push({ ebook, title, id, matches });
  }
}
console.log(JSON.stringify({ checkedWorks: catalog.works.length, checkedPriorTitles: titles.size,
  checkedFlawedFictionsRows: rows.length, candidates }, null, 2));
