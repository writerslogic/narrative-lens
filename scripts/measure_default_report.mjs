// Findings the default configuration reports on published prose, and planted
// misspellings it finds. Novels are assumed clean, so spelling findings there are
// false unless the word is dialect, foreign or invented.
// Usage: node scripts/measure_default_report.mjs NOVEL.txt...
import { readFile } from 'node:fs/promises';
import { basename } from 'node:path';
import { analyzeManuscriptAsync } from '../index.mjs';

const TYPOS = ['recieved', 'definately', 'seperate', 'occured', 'untill', 'wierd', 'beleive',
  'tommorow', 'accross', 'thier', 'freind', 'becuase', 'wich', 'alot', 'begining', 'adress',
  'neccessary', 'suprise', 'remeber', 'dissapear'];

if (process.argv.length < 3) {
  console.error('usage: node scripts/measure_default_report.mjs NOVEL.txt...');
  process.exit(2);
}

const analyze = (documentId, texts) => analyzeManuscriptAsync({
  documentId, scenes: texts.map((text, i) => ({ id: `scene-${i}`, text })),
});
const spelling = (report) => report.findings.filter((f) => f.ruleId === 'NL-GRAMMAR-SPELLING');

for (const file of process.argv.slice(2)) {
  let text = (await readFile(file, 'utf8')).replace(/\r\n/g, '\n');
  const start = text.search(/^\*\*\* ?START OF/m);
  if (start >= 0) text = text.slice(text.indexOf('\n', start) + 1);
  const end = text.search(/^\*\*\* ?END OF/m);
  if (end >= 0) text = text.slice(0, end);
  const scenes = text.split(/\n(?=\s*CHAPTER [IVXLC\d]+)/i).filter((s) => s.trim().length > 1500);
  const words = scenes.join(' ').split(/\s+/).length;
  const report = await analyze(basename(file), scenes);
  const rules = {};
  for (const f of report.findings) rules[f.ruleId] = (rules[f.ruleId] ?? 0) + 1;

  // One typo per scene, cycling through the list, after the scene's first paragraph break.
  const planted = scenes.slice(0, TYPOS.length).map((scene, i) => {
    const at = scene.indexOf('\n\n', scene.length / 2);
    return `${scene.slice(0, at)}\n\nThey ${TYPOS[i]} then.${scene.slice(at)}`;
  });
  const found = new Set(spelling(await analyze(basename(file), planted)).map((f) => f.evidence[0].quote));
  const caught = TYPOS.slice(0, planted.length).filter((t) => found.has(t)).length;
  console.log(JSON.stringify({
    file: basename(file), words, scenes: scenes.length, findings: report.findings.length,
    spellingPer1000Words: Number((1000 * spelling(report).length / words).toFixed(2)),
    plantedTyposFound: `${caught}/${planted.length}`, rules,
  }));
}
