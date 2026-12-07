import assert from 'node:assert/strict';

export function recordedProvider(trace, allowUnrecorded = false) {
  const stages = trace.models.map(row => row.stage);
  assert.equal(new Set(stages).size, stages.length, 'Recorded projection must use one source window');
  const category = { presence: 'location', access: 'knowledge', custody: 'possession' };
  const used = new Set();
  const unrecorded = [];
  let i = 0;
  const provider = async request => {
    const stage = request.response_format.json_schema.name.replace('lens_', '');
    if (allowUnrecorded) {
      const index = stages.indexOf(stage);
      if (index === -1) {
        unrecorded.push(stage);
        return { choices: [{ finish_reason: 'unrecorded', message: { content: '' } }] };
      }
      assert.ok(index >= i, 'Recorded model stages must be requested in order');
      i = index;
    } else assert.equal(stage, stages[i], 'Model requests must use the recorded stages in order');
    used.add(stage);
    const { invalid } = trace.models[i++];
    if (invalid) return { choices: [{ finish_reason: 'length', message: { content: '' } }] };
    const value = stage === 'propose' ? { findings: trace.pairs.map(p => ({ claim: p.a, opposition: p.b, category: category[p.domain] })) }
      : stage === 'observe' ? { readings: trace.pairs.flatMap(p => p.interpretations?.map(r => r.raw) ?? []) }
      : { links: trace.pairs.flatMap(p => p.links ?? []) };
    return { choices: [{ finish_reason: 'stop', message: { content: JSON.stringify(value) } }] };
  };
  return { provider,
    checkComplete: () => assert.equal(i, stages.length, 'All recorded model stages should have been applied'),
    coverage: () => ({ unrecorded, unused: stages.filter(stage => !used.has(stage)) }),
  };
}

export function proofSources(trace, report) {
  return trace.inferences.map(i => ({ ...i, anchorObservation: report.narrative.observations[i.anchor],
    proofSources: i.counterproofs?.map(p => ({
      observations: p.observations.map(n => report.narrative.observations[n]),
      relations: p.relations.map(n => report.narrative.relations[n]),
    })) }));
}
