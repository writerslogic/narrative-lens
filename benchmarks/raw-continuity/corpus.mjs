import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { pathToFileURL } from 'node:url';

export const task = JSON.parse(readFileSync(new URL('./task.json', import.meta.url)));
export const digest = text => createHash('sha256').update(text).digest('hex');
export const joined = scenes => scenes.map(s => s.text).join('\n\n');
const segmenter = new Intl.Segmenter('en', { granularity: 'sentence' });

function plain(text) {
  const entities = { amp: '&', lt: '<', gt: '>', quot: '"', apos: "'", nbsp: ' ', '#39': "'" };
  return text.replace(/<\/?(?:p|li|br|m|em|i|b|strong)(?:\s*\/)?>/gi, ' ')
    .replace(/&(amp|lt|gt|quot|apos|nbsp|#39);/g, (_, name) => entities[name])
    .replace(/\s+/g, ' ').trim();
}

export function words(text) {
  return text.normalize('NFKC').toLowerCase().match(/[\p{L}\p{N}]+/gu) ?? [];
}

export function load(path) {
  return JSON.parse(readFileSync(path)).map(row => {
    assert.ok(row.cont_error === 0 || row.cont_error === 1);
    const scenes = row.story.split(/<\/p>/i).map(plain).filter(Boolean)
      .map((text, i) => ({ id: 'p' + i, text }));
    const paragraphs = [];
    let part = 0;
    let end = 0;
    for (const text of row.story.split(/<\/p>|\n\s*\n/i).map(plain).filter(Boolean)) {
      let scene = scenes[part];
      let start = scene.text.indexOf(text, end);
      if (start < 0) {
        scene = scenes[++part];
        start = scene?.text.indexOf(text) ?? -1;
      }
      assert.ok(start >= 0, `paragraph does not map to source ${row.example_id}`);
      end = start + text.length;
      paragraphs.push({ scene: scene.id, start, end, text });
    }
    return {
      id: row.example_id, scenes, paragraphs, positive: row.cont_error === 1,
      explanation: plain(row.cont_error_expl),
      claim: row.cont_error_lines.split(/<\/li>/i).map(plain).filter(text => text && text !== 'NA'),
      opposition: row.contradicted_lines.split(/<\/li>/i).map(plain).filter(text => text && text !== 'NA'),
    };
  });
}

export function sentences(scenes) {
  return scenes.flatMap(({ id, text }) => [...segmenter.segment(text)].map(({ index, segment }) => ({
    scene: id, start: index, end: index + segment.trimEnd().length, text: segment.trimEnd(),
  })).filter(row => row.text.trim()));
}

function clusters(works) {
  const parent = works.map((_, i) => i);
  const root = i => parent[i] === i ? i : (parent[i] = root(parent[i]));
  const inverted = new Map();
  const size = [];
  for (const [i, work] of works.entries()) {
    const tokens = words(joined(work.scenes));
    const grams = new Set(tokens.slice(4).map((_, j) => tokens.slice(j, j + 5).join(' ')));
    size.push(grams.size);
    const counts = new Map();
    for (const gram of grams) {
      const hits = inverted.get(gram) ?? [];
      for (const j of hits) counts.set(j, (counts.get(j) ?? 0) + 1);
      hits.push(i);
      inverted.set(gram, hits);
    }
    for (const [j, overlap] of counts) {
      if (overlap / (size[i] + size[j] - overlap) >= 0.6 ||
          overlap / Math.min(size[i], size[j]) >= 0.8) parent[root(i)] = root(j);
    }
  }
  return works.map((_, i) => root(i));
}

export function freeze(shortPath, longPath) {
  const short = load(shortPath);
  const long = load(longPath);
  assert.equal(short.length, 414);
  assert.equal(long.length, 200);
  const all = [...short, ...long];
  const groups = clusters(all);
  const known = new Set(task.confirmation.priorLongIds.map(i => 'flawed_fictions_long_' + i));
  const seen = new Set(groups.filter((_, i) => i < short.length || known.has(all[i].id)));
  const included = [];
  const excluded = [];
  for (const [j, work] of long.entries()) {
    const group = groups[short.length + j];
    if (seen.has(group)) {
      excluded.push({
        id: work.id, reason: known.has(work.id) ? 'prior evaluation' : 'development overlap',
        cluster: all[group].id,
      });
    } else {
      included.push({ id: work.id, cluster: all[group].id, sha256: digest(joined(work.scenes)) });
    }
  }
  return { taskVersion: task.version, included, excluded };
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const [shortPath, longPath] = process.argv.slice(2);
  assert.ok(shortPath && longPath, 'Pass the short and long FlawedFictions JSON arrays');
  process.stdout.write(JSON.stringify(freeze(shortPath, longPath), null, 2) + '\n');
}
