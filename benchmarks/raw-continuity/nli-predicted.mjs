import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';

const [predictions] = process.argv.slice(2);
assert.ok(predictions);
for (const line of readFileSync(predictions, 'utf8').trim().split('\n')) {
  const row = JSON.parse(line);
  const probes = [];
  for (const pair of row.trace.pairs) {
    for (const reading of pair.interpretations ?? []) {
      const a = reading.a;
      const b = reading.b;
      if (a?.role !== 'presence' || b?.role !== 'presence') continue;
      for (const [side, entry, other] of [['a', a, b], ['b', b, a]]) {
        const subject = /^(?:he|she|it|they)$/iu.test(entry.actor) && entry.entities.some(id => other.entities.includes(id))
          ? other.actor : entry.actor;
        const place = entry.value.replace(/^(?:in|at|on|inside|outside) /iu, '');
        const textA = row.trace.passages[entry.source.passage - 1].text;
        if (!subject || !place || !textA) continue;
        const candidates = {
          holds: `${subject} was at ${place}.`, denies: `${subject} was not at ${place}.`,
          starts: `${subject} arrived at ${place}.`, ends: `${subject} left ${place}.`,
        };
        for (const [effect, textB] of Object.entries(candidates)) {
          probes.push({ pair: [pair.a, pair.b], side, textA, textB, effect,
            inferred: entry.effect, observedSource: entry.source.quote });
        }
      }
    }
  }
  if (probes.length) console.log(JSON.stringify({ id: row.id, pairs: probes }));
}
