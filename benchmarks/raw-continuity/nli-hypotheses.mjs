import assert from 'node:assert/strict';
import { load } from './corpus.mjs';
import { sourceLines } from './learned.mjs';

const [corpus] = process.argv.slice(2);
assert.ok(corpus);
const checks = new Map([
  [42, [
    [[6], 'Schuyler ordered that the doors and windows be barred.', 'entailment', 'authority'],
    [[6], 'The order to bar the doors was carried out.', 'neutral', 'authority'],
    [[4], 'The general’s house was guarded by six soldiers.', 'entailment', 'state'],
    [[4], 'The doors were barred.', 'neutral', 'state'],
  ]],
  [192, [
    [[3], 'Brower acquired a weapon from the jailer.', 'contradiction', 'transition'],
    [[3], 'Brower had no weapon at all while fleeing through the forest.', 'neutral', 'coverage'],
    [[11], 'A pistol was at Brower’s belt.', 'entailment', 'state'],
  ]],
  [196, [
    [[1], 'The Spirit of Creation descended from Heaven.', 'entailment', 'transition'],
    [[1], 'The Spirit of Creation went up into Heaven.', 'contradiction', 'transition'],
    [[4], 'The Spirit of Creation was still in the heavens when the Evil One appeared.', 'entailment', 'scope'],
    [[4], 'The Evil One was not present.', 'contradiction', 'identity'],
  ]],
  [244, [
    [[3], 'The bean lay on the ground beside a straw.', 'entailment', 'identity'],
    [[14, 15], 'The group was on the table just before sliding.', 'entailment', 'precondition'],
    [[14, 15], 'The group was still on the table after sliding off it.', 'contradiction', 'transition'],
  ]],
  [279, [
    [[7], 'The wife placed the wrapped money in the parlour chimney.', 'entailment', 'state'],
    [[27, 28], 'The rag with the ten pounds was inside the iron box.', 'entailment', 'identity'],
    [[7], 'The rag remained in the chimney without interruption until Jack Hannaford left.', 'neutral', 'coverage'],
  ]],
  [322, [
    [[9, 12], 'The rose was plucked in a dream.', 'entailment', 'scope'],
    [[14, 15], 'The rose is near the singer’s grave when it wakes.', 'entailment', 'identity'],
    [[9, 12, 14], 'The rose was plucked in the waking world before the dream ended.', 'neutral', 'scope'],
  ]],
  [342, [
    [[4], 'The old willow stood close to the field of buckwheat and still stands there.', 'entailment', 'state'],
    [[44], 'The willow was far from the buckwheat field itself.', 'neutral', 'correspondence'],
    [[44], 'The willow had a distant view of the events.', 'entailment', 'state'],
  ]],
]);
for (const work of load(corpus)) {
  const key = /^flawed_fictions_(\d+)$/.exec(work.id)?.[1];
  const list = checks.get(Number(key));
  if (!list) continue;
  const lines = sourceLines(work);
  const pairs = list.map(([source, textB, expected, stage]) => ({
    source, textA: source.map(n => lines[n - 1].text).join(' '), textB, expected, stage,
  }));
  console.log(JSON.stringify({ id: work.id, pairs }));
}
