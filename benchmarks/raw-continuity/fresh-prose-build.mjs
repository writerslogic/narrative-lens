import assert from 'node:assert/strict';
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { parseArgs } from 'node:util';

import { cases } from './fresh-prose-cases.mjs';
import { digest, joined, load, sentences, task, words } from './corpus.mjs';

const { values } = parseArgs({ options: {
  sources: { type: 'string', default: 'target/raw-continuity/fresh-prose' },
  output: { type: 'string', default: 'target/raw-continuity/fresh-prose-corpus.json' },
  freeze: { type: 'boolean' },
} });
const file = name => new URL(`./fresh-prose-${name}.json`, import.meta.url);
const read = name => JSON.parse(readFileSync(file(name), 'utf8'));
const json = value => JSON.stringify(value, null, 2) + '\n';
const catalog = read('sources');
assert.equal(catalog.taskVersion, task.version);

const quotations = text => text.replace(/[‘’]/g, "'").replace(/[“”]/g, '"');
const compact = text => text.replace(/\s+/g, ' ').trim();

function locate(text, expected, label) {
  const corpus = quotations(text);
  const query = quotations(expected);
  const start = corpus.indexOf(query);
  assert.ok(start >= 0, `${label} missing ${expected}`);
  assert.equal(corpus.indexOf(query, start + 1), -1, `${label} duplicates ${expected}`);
  return [start, start + expected.length];
}

function excerpt(text, [first, last]) {
  const source = text.split(/\r?\n/);
  assert.ok(first > 0 && first < last && last < source.length);
  let start = first - 1;
  let end = last;
  while (start > 0 && source[start].trim() && source[start - 1].trim()) start--;
  while (end < source.length && source[end].trim() && source[end - 1].trim()) end++;
  return source.slice(start, end).join('\n').trim().split(/\n\s*\n/).map(compact).join('\n\n');
}

function edit(source, spec) {
  const [start, end] = locate(source, spec.from, `${spec.ebook} edit`);
  const patched = source.slice(0, start) + spec.to + source.slice(end);
  assert.notEqual(patched, source);
  assert.equal(patched.split('\n\n').length, source.split('\n\n').length);
  return patched;
}

function exact(text, notes, label) {
  return notes.map(note => {
    const [start, end] = locate(text, note, label);
    return text.slice(start, end);
  });
}

const corpus = [];
const archive = [];
const study = [];
const annotations = {
  provenance: 'Prospectively selected Project Gutenberg works. A model reviewer independent of solver development authored the local edits and checked their labels and opposing source passages before seeing any predictions. The labels are author-checked and have no separate human adjudication.',
  items: [],
};

function record(ebook, text, category, reason, gold = {}) {
  const id = `prose-${digest(text).slice(0, 24)}`;
  const { claim = [], opposition = [], additional = [] } = gold;
  const positive = category !== 'negative';
  const source = compact(text);
  const anchors = {
    claim: exact(source, claim, `${ebook} ${category} claim`),
    opposition: exact(source, opposition, `${ebook} ${category} opposition`),
    additional: exact(source, additional, `${ebook} ${category} additional`),
  };
  assert.equal(Boolean(claim.length && opposition.length), positive);
  corpus.push({
    example_id: id, story: text, cont_error: Number(positive), cont_error_expl: reason,
    cont_error_lines: anchors.claim.join('</li>'), contradicted_lines: anchors.opposition.join('</li>'),
  });
  const cluster = `gutenberg-${ebook}`;
  study.push({ id, cluster, sha256: digest(source) });
  annotations.items.push({ id, category, reason, ...anchors });
}

assert.equal(new Set(cases.map(c => c.ebook)).size, catalog.works.length);
for (const work of catalog.works) {
  const { ebook, domain } = work;
  const bytes = readFileSync(join(values.sources, `${ebook}.txt`));
  const url = readFileSync(join(values.sources, `${ebook}.url`), 'utf8').trim();
  archive.push({ ...work, url, sha256: digest(bytes) });
  const original = new TextDecoder('utf-8', { fatal: true }).decode(bytes);
  const spec = cases.find(c => c.ebook === ebook);
  const control = excerpt(original, spec.lines);
  assert.ok(compact(control).split(' ').length > 80, `insufficient context ${ebook}`);
  record(ebook, control, 'negative', spec.control);
  record(ebook, edit(control, spec), domain, spec.reason, spec);
  if (spec.nearMiss) {
    record(ebook, edit(control, { ...spec, ...spec.nearMiss }), 'negative', spec.nearMiss.reason);
  }
}

corpus.sort((a, b) => a.example_id.localeCompare(b.example_id, 'en'));
annotations.items.sort((a, b) => a.id.localeCompare(b.id, 'en'));
study.sort((a, b) => a.id.localeCompare(b.id, 'en'));
const manifest = { taskVersion: task.version, domain: catalog.domain, included: study, excluded: [] };
const frozen = { archive, annotations, manifest };
mkdirSync(dirname(values.output), { recursive: true });
writeFileSync(values.output, json(corpus));
const loaded = new Map(load(values.output).map(work => [work.id, work]));
assert.equal(loaded.size, study.length);
const normalized = text => ' ' + words(text).join(' ') + ' ';
for (const { id, sha256 } of study) {
  const work = loaded.get(id);
  assert.equal(digest(joined(work.scenes)), sha256, `harness source normalization differs for ${id}`);
  const notes = annotations.items.find(row => row.id === id);
  for (const span of [...notes.claim, ...notes.opposition, ...notes.additional]) {
    assert.ok(work.paragraphs.some(paragraph => paragraph.text.includes(span)), `unmapped source span for ${id}: ${span}`);
  }
  if (work.positive) {
    const source = sentences(work.scenes).map(line => normalized(line.text));
    const claim = notes.claim.map(normalized);
    const opposition = notes.opposition.map(normalized);
    const additional = notes.additional.map(normalized);
    assert.ok(source.some((a, i) => claim.some(span => a.includes(span)) &&
      source.some((b, j) => i !== j && opposition.some(span => b.includes(span)))),
    `no separate numbered claim and opposition for ${id}`);
    assert.ok(additional.length <= 1 && additional.every(span => source.some(line => line.includes(span))),
      `additional context is not representable by one numbered line for ${id}`);
  }
}
for (const [name, value] of Object.entries(frozen)) {
  const serialized = json(value);
  if (values.freeze) writeFileSync(file(name), serialized);
  else assert.equal(readFileSync(file(name), 'utf8'), serialized, `${name} differs from frozen packet`);
}
console.log(`Verified ${loaded.size} variants from ${archive.length} original works`);
