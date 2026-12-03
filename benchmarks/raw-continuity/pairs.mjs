import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { parseArgs } from 'node:util';
import { load, words } from './corpus.mjs';
import { sourceLines } from './learned.mjs';

const stop = new Set(('a an and are as at be been being but by can could did do for from got had has ' +
  'have he her here him his how i in is it its may me might my no not of on one or our ' +
  'said she should so some than that the their them then there these they this those to ' +
  'up us very was we were what when where which who will with would you your').split(' '));

export const scopeCue = /\b(?:according to|believ\w*|claimed|dream\w*|guess\w*|hoped|imagin\w*|might|pretend\w*|thought|suppos\w*)\b/i;
const stateCue = /\b(?:absent|alone|already|back|before|carr\w+|came|come|contain\w*|denied|destroy\w*|forgot\w*|given?|gone|handed|held|hidden|hid|kept|kn[eo]w\w*|learn\w*|left|locked|neither|never|no (?:one|longer|way)|not|obtain\w*|only|remember\w*|remain\w*|ret[ur]\w*|revea\w*|same|stayed|still|told|took|until|without)\b/i;

function concepts(line) {
  const term = word => word.length >= 5 && word.endsWith('s') && !word.endsWith('ss') ? word.slice(0, -1) : word;
  const tokens = new Set(words(line.text).filter(word => word.length >= 3 && !stop.has(word)).map(term));
  for (const a of line.anchors) {
    for (const name of a.fact.actor?.split('_') ?? []) {
      if (name.length >= 3 && !stop.has(name)) tokens.add(term(name.toLowerCase()));
    }
  }
  return tokens;
}

export function pairCandidates(lines, budget = 64) {
  const terms = lines.map(concepts);
  const inverted = new Map();
  for (const [i, row] of terms.entries()) {
    for (const token of row) {
      const mentions = inverted.get(token) ?? [];
      mentions.push(i);
      inverted.set(token, mentions);
    }
  }
  const weight = token => Math.log1p(lines.length / (2 + inverted.get(token).length));
  const cues = lines.map(row => stateCue.test(row.text));
  const relative = lines.map(row => /\b(?:while|still|at (?:that|the same) (?:moment|time)|throughout|until|never|only|no longer|all (?:that|the|this) time|already)\b/i.test(row.text));
  const scores = new Map();
  for (const [token, mentions] of inverted) {
    if (mentions.length > 32 || mentions.length > lines.length * 0.5) continue;
    const score = weight(token);
    for (const [j, b] of mentions.entries()) {
      for (let k = 0; k < j; k++) {
        const a = mentions[k];
        if (!(cues[a] || cues[b])) continue;
        const key = a * lines.length + b;
        scores.set(key, (scores.get(key) ?? 0) + score);
      }
    }
  }
  for (let a = 0; a < lines.length; a++) {
    for (let b = a + 1; b < Math.min(a + 3, lines.length); b++) {
      if (relative[a] || relative[b]) {
        const key = a * lines.length + b;
        if (!scores.has(key)) scores.set(key, 0.5);
      }
    }
  }
  return [...scores].map(([key, weightedOverlap]) => {
    const a = Math.floor(key / lines.length), b = key % lines.length;
    const proximity = 1 / Math.log2(1 + b - a);
    const coverage = Number(lines[a].anchors.length > 0) + Number(lines[b].anchors.length > 0);
    const score = weightedOverlap / Math.sqrt(1 + Math.min(terms[a].size, terms[b].size)) *
      (1 + 0.35 * Number(cues[a] && cues[b]) + 0.3 * Number(relative[a] || relative[b])) +
      0.3 * proximity + 0.08 * coverage;
    return { a: a + 1, b: b + 1, score,
      textA: lines[a].text, textB: lines[b].text,
      graph: coverage, fixed: relative[a] || relative[b],
      attributed: scopeCue.test(lines[a].text) || scopeCue.test(lines[b].text) };
  }).sort((a, b) => b.score - a.score || a.a - b.a || a.b - b.b).slice(0, budget);
}

const { values, positionals } = parseArgs({
  allowPositionals: true,
  options: { manifest: { type: 'string' }, id: { type: 'string', multiple: true },
    limit: { type: 'string', default: '64' } },
});
const [corpus, graphBinary] = positionals;
if (corpus && graphBinary) {
  const manifest = values.manifest && JSON.parse(readFileSync(values.manifest)).included;
  const selected = manifest?.map(row => row.id) ?? values.id;
  const budget = Number(values.limit);
  assert.ok(Number.isInteger(budget) && budget > 0 && budget <= 128);
  for (const work of load(corpus).filter(w => !selected || selected.includes(w.id))) {
    const upstream = JSON.parse(execFileSync(graphBinary, {
      input: JSON.stringify({ scenes: work.scenes }) + '\n', encoding: 'utf8', maxBuffer: 16 * 1024 * 1024,
    }));
    assert.ok(!upstream.error, upstream.error);
    const pairs = pairCandidates(sourceLines(work, upstream), budget);
    console.log(JSON.stringify({ id: work.id, pairs }));
  }
}
