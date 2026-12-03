import assert from 'node:assert/strict';
import { fresh, manuscript } from './common.mjs';

const bound = n => String(n).padStart(2, '0');
const full = [0, 12];

function feasible(bounds, edges) {
  for (let a = bounds[0][0]; a <= bounds[0][1]; a++) {
    for (let b = bounds[1][0]; b <= bounds[1][1]; b++) {
      for (let c = bounds[2][0]; c <= bounds[2][1]; c++) {
        const assignment = [a, b, c];
        if (edges.every(([from, to]) => assignment[from] < assignment[to])) return true;
      }
    }
  }
  return false;
}

export async function checkTemporalCertificates() {
  const ids = ['zero', 'one', 'two'];
  const possible = [[0, 1], [0, 2], [1, 0], [1, 2], [2, 0], [2, 1]];
  const windows = [full, [0, 0], [4, 4], [8, 8], [12, 12], [4, 12], [0, 8]];
  const cases = { feasible: 0, infeasible: 0, validatedConflictWitnesses: 0, acceptedAssertions: 0 };
  let seed = 737291;
  const draw = n => {
    seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0;
    return Math.floor(seed / 2 ** 32 * n);
  };
  for (let j = 0; j < 128; j++) {
    const bounds = ids.map(() => windows[draw(windows.length)]);
    const mask = draw(63) + 1;
    const links = possible.filter((_, i) => mask & (1 << i));
    const scenes = ids.map((id, i) => ({ id, text: 'Register entry number ' + i + '.' }));
    let at = 0;
    const spans = scenes.map(s => {
      const a = at;
      at += Buffer.byteLength(s.text) + 2;
      return [a, at - 2];
    });
    const statements = ids.map((id, i) => ({
      id, span: spans[i],
      semantics: { scope: { kind: 'narrated', viewpoint: null } },
      fact: { role: 'event', thread: 'Entry ' + id },
      interval: { lane: 'story', earliest: bound(bounds[i][0]), latest: bound(bounds[i][1]) },
    }));
    const relations = links.map(([from, to], i) => ({ kind: 'before', from: ids[from], to: ids[to],
      id: 'register-' + i, cue: spans[from] }));
    const { report } = await fresh(manuscript('time-model-' + j, scenes), { statements, relations });
    const reading = report.narrative;
    const fit = feasible(bounds, links);
    cases[fit ? 'feasible' : 'infeasible']++;
    assert.equal(reading.inferences.some(i => i.status === 'contradicted'), !fit);
    if (fit) assert.ok(reading.inferences.every(i => i.status === 'established'));
    for (const row of reading.inferences) {
      if (row.status === 'established') cases.acceptedAssertions++;
      if (row.status !== 'contradicted') continue;
      for (const proof of row.counterproofs) {
        const names = new Set([...proof.observations, row.anchor].map(i => reading.observations[i].id.replace('document/', '')));
        const witnessBounds = bounds.map((w, i) => names.has(ids[i]) ? w : full);
        const witnessLinks = proof.relations.map(i => reading.relations[i]).map(r => [
          ids.indexOf(reading.observations[r.from].id.replace('document/', '')),
          ids.indexOf(reading.observations[r.to].id.replace('document/', '')),
        ]);
        assert.equal(feasible(witnessBounds, witnessLinks), false);
        cases.validatedConflictWitnesses++;
      }
    }
  }
  return cases;
}
