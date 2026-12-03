import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { pathToFileURL } from 'node:url';
import { digest, load, words } from './corpus.mjs';

const memory = /\b(?:access|aware|disclos\w*|discover\w*|forget\w*|forgot\w*|heard|knew|know\w*|learn\w*|memor\w*|recall\w*|remember\w*|reveal\w*|secret\w*|told)\b/i;
const custody = /\b(?:acquir\w*|belong\w*|brought|carr\w*|gave|hand(?:ed|s)?|held|hid\w*|hold\w*|kept|locked|obtain\w*|pocket\w*|put|retriev\w*|stol\w*|took)\b/i;
const location = /\b(?:absent|afar|alongside|arriv\w*|back|beside|came|close to|depart\w*|distant|down from|entered|far|home|inside|lay|left|near|outside|plac\w*|reach\w*|return\w*|stand\w*|stayed|stood|travell?\w*|went|within)\b/i;
const boundary = /\b(?:all along|already|always|at first|at once|ever|first|immediately|never|no longer|no one|only|remained|same|still|throughout|until|without)\b/i;
const denial = /\b(?:cannot|could not|lacked|never|neither|no|not|unable|without)\b/i;
const quoted = /["“”]/u;

function features(pair) {
  const flag = re => Number(re.test(pair.textA)) + Number(re.test(pair.textB));
  const distance = pair.b - pair.a;
  return [
    Math.min(pair.score, 8) / 4, pair.graph / 2, Number(pair.fixed), Number(pair.attributed),
    Math.log2(1 + distance) / 6, 1 / Math.log2(1 + distance),
    flag(memory) / 2, flag(custody) / 2, flag(location) / 2,
    Number(flag(memory) === 2), Number(flag(custody) === 2), Number(flag(location) === 2),
    flag(boundary) / 2, Number(flag(denial) === 1), flag(quoted) / 2,
  ];
}

const dot = (a, b) => a.reduce((sum, x, i) => sum + x * b[i], 0);

export function rankPairs(row, weights, budget = 6, useNli = true) {
  if (!row) return [];
  const score = p => dot(weights, features(p)) +
    (useNli ? 0.2 * Math.max(p.nliA ?? 0, p.nliB ?? 0) : 0);
  return [...row.pairs].sort((a, b) => score(b) - score(a) || a.a - b.a || a.b - b.b).slice(0, budget);
}

function related(text, refs) {
  const parts = words(text);
  const quote = ' ' + parts.join(' ') + ' ';
  return refs.some(ref => {
    const tokens = words(ref);
    const target = ' ' + tokens.join(' ') + ' ';
    return tokens.length > 0 && (quote.includes(target) ||
      parts.length >= Math.max(5, Math.ceil(tokens.length * 0.55)) && target.includes(quote));
  });
}

function evidencePair(pair, work) {
  const a = related(pair.textA, work.claim) && related(pair.textB, work.opposition);
  const b = related(pair.textB, work.claim) && related(pair.textA, work.opposition);
  return a || b;
}

function fit(corpus) {
  const coefficients = features(corpus[0].row.pairs[0]).map(() => 0);
  const examples = corpus.flatMap(({ source, row, weight }) => {
    const supporting = row.pairs.filter(p => evidencePair(p, source)).map(features);
    const other = row.pairs.filter(p => !evidencePair(p, source)).slice(0, 32).map(features);
    return supporting.flatMap(p => other.map(n => ({
      direction: p.map((value, i) => value - n[i]),
      weight: weight / (supporting.length * other.length),
    })));
  });
  for (let pass = 0; pass < 120; pass++) {
    const gradient = coefficients.map(x => x * -0.012);
    for (const { direction, weight } of examples) {
      const error = weight / (1 + Math.exp(dot(coefficients, direction))) / corpus.length;
      for (const [i, feature] of direction.entries()) gradient[i] += feature * error;
    }
    for (const [i, value] of gradient.entries()) coefficients[i] += 1.8 * value;
  }
  return coefficients;
}

function compare(rows) {
  return Object.fromEntries([1, 4, 6, 12].map(k => [
    k, {
      lexical: rows.filter(r => r.lexical > 0 && r.lexical <= k).length,
      learned: rows.filter(r => r.learned > 0 && r.learned <= k).length,
    },
  ]));
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const [file, pairFile, labels] = process.argv.slice(2);
  assert.ok(file && pairFile && labels, 'Pass development corpus, candidate pairs and development annotations');
  const sources = new Map(load(file).map(w => [w.id, w]));
  assert.ok([...sources.keys()].every(id => /^flawed_fictions_\d+$/.test(id)),
    'Train on the FlawedFictions short development split');
  const taskLabels = new Set(JSON.parse(readFileSync(labels)).items.filter(item =>
    ['knowledge', 'possession', 'location'].includes(item.category)).map(item => item.id));
  const rows = readFileSync(pairFile, 'utf8').trim().split('\n').map(line => JSON.parse(line));
  const all = rows.flatMap(row => {
    const source = sources.get(row.id);
    assert.ok(source);
    return source.positive && row.pairs.length
      ? [{ source, row, weight: taskLabels.has(row.id) ? 2 : 1 }] : [];
  });
  const folded = [];
  for (let fold = 0; fold < 5; fold++) {
    const group = x => parseInt(digest(x.row.id).slice(0, 8), 16) % 5;
    const coefficients = fit(all.filter(x => group(x) !== fold));
    for (const { source, row } of all.filter(x => group(x) === fold)) {
      const lexical = row.pairs.findIndex(p => evidencePair(p, source)) + 1;
      const learned = rankPairs(row, coefficients, row.pairs.length, false).findIndex(p => evidencePair(p, source)) + 1;
      folded.push({ id: row.id, lexical, learned });
    }
  }
  console.log(JSON.stringify({
    objective: 'Pairwise ranking of published development evidence pairs ahead of other pairs from the same story',
    coefficients: fit(all),
    development: { works: all.length, scopeWorks: taskLabels.size,
      coverage: folded.filter(row => row.lexical).length,
      all: compare(folded),
      scope: compare(folded.filter(r => taskLabels.has(r.id))),
    },
  }, null, 2));
}
