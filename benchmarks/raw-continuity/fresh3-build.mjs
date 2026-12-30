import assert from 'node:assert/strict';
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { parseArgs } from 'node:util';

import { digest, joined, load, sentences, task, words } from './corpus.mjs';
import { knowledge } from './fresh3-knowledge.mjs';
import { location } from './fresh3-location.mjs';
import { possession } from './fresh3-possession.mjs';

const { values } = parseArgs({ options: {
  sources: { type: 'string', default: '/Volumes/C/narrative-continuity/fresh3-sources' },
  output: { type: 'string', default: '/Volumes/C/narrative-continuity/fresh3-corpus.json' },
  freeze: { type: 'boolean' },
} });
const file = name => new URL(`./fresh3-${name}.json`, import.meta.url);
const json = value => JSON.stringify(value, null, 2) + '\n';
const catalog = JSON.parse(readFileSync(file('sources'), 'utf8'));
const specs = { knowledge, possession, location };
assert.equal(catalog.taskVersion, task.version);
assert.equal(new Set(catalog.works.map(work => work.ebook)).size, catalog.works.length);
for (const [domain, cases] of Object.entries(specs)) {
  const selected = catalog.works.filter(work => work.domain === domain).slice(0, 12);
  assert.equal(selected.length, 12);
  assert.deepEqual(cases.map(spec => spec.ebook), selected.map(work => work.ebook));
}

const quotations = text => text.replace(/[‘’]/g, "'").replace(/[“”]/g, '"');
const compact = text => text.replace(/\s+/g, ' ').trim();
const tokens = text => ' ' + words(text).join(' ') + ' ';

function range(text, expected) {
  const source = quotations(text);
  const query = quotations(expected);
  const start = source.indexOf(query);
  assert.ok(start >= 0, `missing source span: ${expected}`);
  assert.equal(source.indexOf(query, start + 1), -1, `ambiguous source span: ${expected}`);
  return [start, start + expected.length];
}

function exact(text, expected) {
  return text.slice(...range(text, expected));
}

function excerpt(original, [first, last]) {
  const lines = original.split(/\r?\n/);
  assert.ok(first > 0 && first < last && last < lines.length);
  let start = first - 1;
  let end = last;
  while (start > 0 && lines[start].trim() && lines[start - 1].trim()) start--;
  while (end < lines.length && lines[end].trim() && lines[end - 1].trim()) end++;
  const text = lines.slice(start, end).join('\n').trim().split(/\n\s*\n/).map(compact).join('\n\n');
  return { text, lines: [start + 1, end] };
}

function edit(text, spec, addition) {
  const [start, end] = range(text, spec.anchor);
  if (spec.position === 'before') return text.slice(0, start) + addition + ' ' + text.slice(start);
  assert.equal(spec.position, undefined);
  return text.slice(0, end) + ' ' + addition + text.slice(end);
}

const corpus = [];
const archive = [];
const included = [];
const annotations = {
  provenance: 'Project Gutenberg works fixed before their prose was read and scoped against the unchanged task. A model author independent of detector development wrote the single local edits, checked each positive adversarially for a reading in which both statements hold, and checked each original control for accidental contradiction, all before any prediction on these excerpts. These author-checked judgments have no separate human adjudication.',
  items: [],
};

function record(ebook, text, category, reason, spec) {
  const id = `prose-${digest(text).slice(0, 24)}`;
  const source = compact(text);
  const positive = category !== 'negative';
  const claim = positive ? [exact(source, spec.change)] : [];
  const opposition = positive ? [exact(source, spec.opposition)] : [];
  const additional = positive && spec.context ? [exact(source, spec.context)] : [];
  const numbered = sentences([{ id: 'p0', text: source }]).map(row => tokens(row.text));
  if (positive) {
    assert.ok(numbered.some((line, i) => line.includes(tokens(claim[0])) &&
      numbered.some((other, j) => i !== j && other.includes(tokens(opposition[0])))),
    'claim and opposition require different numbered lines');
    for (const span of additional) {
      assert.ok(numbered.some(line => line.includes(tokens(span))), `additional span crosses numbered lines: ${span}`);
    }
  }
  corpus.push({
    example_id: id, story: text, cont_error: Number(positive), cont_error_expl: reason,
    cont_error_lines: claim.join('</li>'), contradicted_lines: opposition.join('</li>'),
  });
  included.push({ id, cluster: `gutenberg-${ebook}`, sha256: digest(source) });
  annotations.items.push({ id, category, reason, claim, opposition, additional });
}

const errors = [];
for (const work of catalog.works) {
  const { ebook, domain } = work;
  const bytes = readFileSync(join(values.sources, `${ebook}.txt`));
  const url = readFileSync(join(values.sources, `${ebook}.url`), 'utf8').trim();
  const origin = { ...work, url, sha256: digest(bytes) };
  const spec = specs[domain].find(candidate => candidate.ebook === ebook);
  assert.ok(spec, `no case for work ${ebook}`);
  try {
    const original = new TextDecoder('utf-8', { fatal: true }).decode(bytes);
    const { text, lines } = excerpt(original, spec.lines);
    const length = words(text).length;
    assert.ok(length >= 235 && length <= 1080, `excerpt length ${length} outside 235-1080 words`);
    assert.ok(text.includes('\n\n'), 'excerpt must retain paragraph boundaries');
    const changed = edit(text, spec, spec.change);
    assert.equal(changed.split('\n\n').length, text.split('\n\n').length);
    record(ebook, text, 'negative', spec.control);
    record(ebook, changed, domain, spec.why, spec);
    if (spec.near) record(ebook, edit(text, spec, spec.near[0]), 'negative', spec.near[1]);
    archive.push({ ...origin, status: 'included', lines, reason: spec.why });
  } catch (error) {
    errors.push(`${ebook} ${domain}: ${error.message}`);
  }
}
assert.equal(errors.length, 0, errors.join('\n'));

corpus.sort((a, b) => a.example_id.localeCompare(b.example_id, 'en'));
annotations.items.sort((a, b) => a.id.localeCompare(b.id, 'en'));
included.sort((a, b) => a.id.localeCompare(b.id, 'en'));
assert.equal(new Set(included.map(row => row.id)).size, included.length);
const manifest = { taskVersion: task.version, domain: catalog.domain, included, excluded: [] };
mkdirSync(dirname(values.output), { recursive: true });
writeFileSync(values.output, json(corpus));
const loaded = new Map(load(values.output).map(work => [work.id, work]));
assert.equal(loaded.size, manifest.included.length);
for (const [{ id, sha256 }, notes] of manifest.included.map((row, i) => [row, annotations.items[i]])) {
  const work = loaded.get(id);
  assert.equal(digest(joined(work.scenes)), sha256, `harness normalization changed ${id}`);
  for (const span of [...notes.claim, ...notes.opposition, ...notes.additional]) {
    assert.ok(work.paragraphs.some(paragraph => paragraph.text.includes(span)), `unmapped source span in ${id}: ${span}`);
  }
}
for (const [name, value] of Object.entries({ archive, annotations, manifest })) {
  const serialized = json(value);
  if (values.freeze) writeFileSync(file(name), serialized);
  else assert.equal(readFileSync(file(name), 'utf8'), serialized, `${name} differs from the frozen packet`);
}
console.log(JSON.stringify({ excerpts: corpus.length, works: archive.filter(work => work.status === 'included').length,
  positives: annotations.items.filter(item => item.category !== 'negative').length}));
