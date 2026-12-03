import { words } from './corpus.mjs';

function argument(key, name) {
  const row = Buffer.from(key);
  if (!key.startsWith('predicate ')) return null;
  for (let i = 'predicate '.length; i < row.length;) {
    const split = row.indexOf(32, i);
    const colon = row.indexOf(58, split + 1);
    if (split < i || colon < split) return null;
    const size = Number(row.subarray(split + 1, colon).toString());
    if (!Number.isSafeInteger(size) || size <= 0 || colon + 1 + size > row.length) return null;
    if (row.subarray(i, split).toString() === name) return row.subarray(colon + 1, colon + 1 + size).toString();
    i = colon + size + 2;
  }
  return null;
}

const world = statement => ['narrated', 'author_confirmed'].includes(statement.semantics.scope.kind);
const locationWords = text => words(text).filter(x => !['from', 'the', 'of', 'in', 'at'].includes(x))
  .map(w => w.length > 4 && w.endsWith('s') ? w.slice(0, -1) : w);
const clean = raw => words(raw).join(' ');

function namesSubject(text, subject) {
  return (' ' + clean(text)).endsWith(' ' + clean(subject));
}

function enduringProximity(lines, raw) {
  const candidates = [];
  for (const [i, earlier] of lines.entries()) {
    const stated = /\b(\p{L}+)\s+(?:which|who)\s+(?:stood|lay|rested)\W+(?:and\s+)?still\s+(?:stands|lies|rests)\b[^.]{0,80}?\b(?:near|close to|beside)\s+([^.;!?]+)/iu.exec(earlier.text);
    if (!stated || !earlier.anchors.some(world)) continue;
    const subject = stated[1];
    const reference = locationWords(stated[2]).at(-1);
    if (!reference) continue;
    for (const current of lines.slice(i + 1)) {
      const qualified = current.anchors.some(a => world(a) && a.fact.value &&
        /\b(?:stood|was|lay|rested)\s+(?:afar|far away|at a distance)\b/i.test(raw.subarray(...a.span).toString()));
      const currentWords = words(current.text);
      const sameReference = currentWords.includes(subject.toLowerCase()) &&
        locationWords(current.text).includes(reference) &&
        /\b(?:watched|saw|witness\w*)\s+[^.]{0,28}\s+from a distance\b/i.test(current.text);
      if (!qualified || !sameReference || /^\s*[“"']/u.test(current.text)) continue;
      candidates.push({
        category: 'location', claim: current.i, opposition: earlier.i, clock: earlier.i,
        subject, otherSubject: subject, condition: subject + ' is near ' + stated[2].trim(),
        otherCondition: subject + ' stands close to ' + stated[2].trim(),
        claimReading: 'denies', priorReading: 'affirms',
        claimScope: 'actual', priorScope: 'actual', identity: 'same', timing: 'covers', alternative: 'none',
      });
    }
  }
  return candidates;
}

export function graphStateReadings(lines, raw) {
  const candidates = [];
  for (const [i, earlier] of lines.entries()) {
    const departing = earlier.anchors.filter(s => s.fact.role === 'event' && s.fact.actor &&
      s.fact.value && world(s) && /\b(?:came down from|departed from|went out of|walked out of|stepped out of)\b/i
        .test(raw.subarray(...s.span).toString()));
    for (const departure of departing) {
      const source = argument(departure.fact.thread, 'source');
      if (!source) continue;
      const origin = locationWords(source);
      if (!origin.length || origin.length > 6) continue;
      const subject = departure.fact.actor.replaceAll('_', ' ');
      for (const current of lines.slice(i + 1, i + 5)) {
        if (!/^then\b/i.test(current.text) || !current.anchors.some(s => s.fact.role === 'assertion' &&
            s.fact.value && world(s))) continue;
        const still = /\b(?:who|which)\s+(?:was|were)\s+still\s+(?:in|at)\s+([^,.;!?]+)/i.exec(current.text);
        if (!still || !namesSubject(current.text.slice(0, still.index), subject)) continue;
        const place = locationWords(still[1]);
        if (place.join(' ') !== origin.join(' ')) continue;
        const between = lines.slice(i + 1, current.i - 1).map(l => l.text).join(' ');
        if (/\b(?:return\w*|back|later|day|night|dawn|dream|woke|month|year)\b/i.test(between)) continue;
        candidates.push({
          category: 'location', claim: earlier.i, opposition: current.i, clock: current.i,
          subject, otherSubject: subject, condition: subject + ' is in ' + source.replace(/^[@~]/, ''),
          otherCondition: subject + ' remains in ' + still[1].trim(),
          claimReading: 'denies', priorReading: 'affirms',
          claimScope: 'actual', priorScope: 'actual', identity: 'same', timing: 'covers', alternative: 'none',
        });
      }
    }
  }
  return { candidates: [...candidates, ...enduringProximity(lines, raw)] };
}
