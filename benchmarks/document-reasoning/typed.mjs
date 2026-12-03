import { manuscript, fresh, metrics, paired, spanAssertions } from './common.mjs';

const strict = 'before', cause = 'cause', narrative = { kind: 'narrated', viewpoint: null };
const mystery = { kind: 'possible' };
const fact = (thread, role = 'assertion', value = true, actor = null) => ({ thread, role, value, actor, counterpart: null });
const moment = (earliest, latest = earliest, validThrough = null, perspective = null) =>
  ({ lane: 'story', earliest, latest, validThrough, perspective });
const require = (fact, relation = 'prerequisite') => ({ relation, fact });

const settings = [
  ['Ada', 'Nilo', 'the lock', 'available', 'stuck', 'signs the certificate'],
  ['Jo', 'Yuna', 'the lighthouse', 'operating', 'dark', 'sends the signal'],
  ['Mika', 'Luis', 'the pump', 'charged', 'drained', 'tests the hose'],
  ['Eli', 'Iris', 'the bridge', 'usable', 'closed', 'dispatches the truck'],
  ['Rue', 'Lian', 'the reserve', 'full', 'empty', 'makes the withdrawal'],
  ['Zed', 'Noor', 'the instrument', 'calibrated', 'broken', 'records the reading'],
  ['Eve', 'Umi', 'the vault', 'unsealed', 'sealed', 'checks the parcel'],
  ['Ivo', 'Sana', 'the greenhouse', 'warm', 'cold', 'moves the seedlings'],
];

function design(family, setting, settingIndex) {
  const [a, b, item, ok, gone, act] = setting;
  const yes = fact(item + ' ' + ok);
  const no = { ...yes, value: false };
  const result = fact(item + ' ' + gone);
  const step = fact(act, 'event');
  const scenes = [];
  const statements = [];
  const relations = [];
  const source = (id, text, fact, interval = null, scope = narrative, replaces = null, premises = []) => {
    scenes.push({ id, text });
    statements.push({ id, quote: text, fact, interval, semantics: { scope, replaces }, premises });
  };
  const link = (id, from, to, kind, cue) => {
    scenes.push({ id, text: cue });
    relations.push({ id, from, to, kind, quote: cue });
  };
  const past = (interval, stance = narrative) => source('past', 'At the first inspection, ' + item + ' was ' + ok + '.', yes, interval, stance);
  const current = (interval, old = null) => source('current', a + ' recorded ' + item + ' change from ' + ok + ' to ' + gone + '.', result, interval, narrative, old);
  const dependent = (interval, needs = yes) => source('use', a + ' ' + act + '. The act requires ' + (needs.role === 'belief' ? 'that belief' : item + ' to be ' + ok) + '.', step, interval, narrative, null, [require(needs)]);
  const threeActs = (start = null, finish = null) => {
    source('use', b + ' leaves on the ferry.', fact('departure', 'event'), finish);
    source('middle', b + ' drops the ticket at the turnstile.', fact('ticket dropped', 'event'));
    source('past', a + ' closes the dock gate.', fact('gate closed', 'event'), start);
    link('am', 'past', 'middle', strict, 'The register puts the closing of the dock gate before the dropped ticket.');
    link('mu', 'middle', 'use', strict, 'The ticket falls before the ferry leaves.');
  };
  let query, gold, proof;
  switch (family) {
    case 'relative-cycle':
      threeActs();
      link('ua', 'use', 'past', strict, 'The same register says the ferry left before the gate closed.');
      query = ['temporal_sequence', 'past', 'ua'];
      gold = 'contradicted'; proof = ['s:middle', 's:use', 'r:am', 'r:mu', 'r:ua'];
      break;
    case 'incompatible-dates':
      threeActs(moment('30'), moment('10'));
      query = ['temporal_sequence', 'use', 'mu'];
      gold = 'contradicted'; proof = ['s:middle', 's:past', 'r:am', 'r:mu'];
      break;
    case 'causal-chain-witness':
      threeActs();
      link('stated-cause', 'past', 'use', cause, 'Closing the dock gate is what made the ferry leave.');
      query = ['textual_cause', 'use', 'stated-cause'];
      gold = 'established'; proof = ['s:middle', 's:past', 'r:am', 'r:mu', 'r:stated-cause'];
      break;
    case 'successive-without-cause':
      threeActs();
      query = ['textual_cause', 'use'];
      gold = 'unresolved'; proof = [];
      break;
    case 'modal-endpoint':
      threeActs();
      statements.find(s => s.id === 'past').semantics.scope = mystery;
      scenes.find(s => s.id === 'past').text = a + ' might have closed the dock gate.';
      statements.find(s => s.id === 'past').quote = scenes.find(s => s.id === 'past').text;
      query = ['temporal_sequence', 'middle', 'am'];
      gold = 'unresolved'; proof = [];
      break;
    case 'testimony-prerequisite':
      dependent(moment('30'));
      source('report', b + ' told ' + a + ' that ' + item + ' was ' + ok + '.', yes, moment('10'), { kind: 'testimony', speaker: b, listener: a });
      query = ['dependency', 'use'];
      gold = 'unresolved'; proof = [];
      break;
    case 'viewpoint-prerequisite':
      dependent(moment('30', '30', null, a));
      past(moment('10'), { kind: 'narrated', viewpoint: b });
      query = ['dependency', 'use'];
      gold = 'unresolved'; proof = [];
      break;
    case 'nonlinear-transition':
      current(moment('20'), yes);
      past(moment('10'));
      query = ['state_change', 'current'];
      gold = 'established'; proof = ['s:past'];
      break;
    case 'same-passage-premise':
      current(moment('20'), yes);
      statements.push({ ...statements[0], id: 'within', owner: 'current', fact: yes, interval: moment('10'), semantics: { scope: narrative, replaces: null } });
      query = ['state_change', 'current'];
      gold = 'unresolved'; proof = [];
      break;
    case 'overlapping-validity':
      past(moment('10', '10', '40'));
      source('current', item + ' was no longer ' + ok + ' at the second inspection.', no, moment('20'));
      query = ['state_consistency', 'current'];
      gold = 'contradicted'; proof = ['s:past'];
      break;
    case 'separable-change':
      past(moment('10'));
      source('current', item + ' was no longer ' + ok + ' at the second inspection.', no, moment('30'));
      query = ['state_consistency', 'current'];
      gold = 'established'; proof = ['s:past'];
      break;
    case 'uncertain-overlap':
      source('past', 'An undated notebook said ' + item + ' was ' + ok + '.', yes, moment('10', '40'));
      source('current', 'Another notebook said ' + item + ' was no longer ' + ok + '.', no, moment('20', '50'));
      query = ['state_consistency', 'current'];
      gold = 'unresolved'; proof = [];
      break;
    case 'transition-defeats-prior':
      dependent(moment('30'));
      current(moment('20'), yes);
      past(moment('10'));
      query = ['dependency', 'use'];
      gold = 'contradicted'; proof = ['s:current', 's:past'];
      break;
    case 'expired-prerequisite':
      dependent(moment('30'));
      past(moment('10', '10', '20'));
      query = ['dependency', 'use'];
      gold = 'unresolved'; proof = [];
      break;
    case 'character-belief':
      past(moment('10'));
      source('belief', b + ' believed ' + item + ' was unavailable.', no, moment('20'), { kind: 'believed', holder: b });
      query = ['misconception', 'belief'];
      gold = 'established'; proof = ['s:past'];
      break;
    default: throw new Error(family);
  }
  const book = manuscript(family + '-' + settingIndex, scenes);
  return { book, data: locate(scenes, statements, relations), query, gold, proof };
}

function locate(scenes, statements, relations) {
  const offsets = new Map();
  let at = 0;
  for (const { id, text } of scenes) {
    offsets.set(id, at);
    at += Buffer.byteLength(text) + 2;
  }
  const span = (owner, quote) => {
    const start = offsets.get(owner);
    if (start === undefined) throw new Error('Missing scene owner ' + owner);
    return [start, start + Buffer.byteLength(quote)];
  };
  return {
    statements: statements.map(({ quote, owner, ...s }) => ({ ...s, span: span(owner ?? s.id, quote) })),
    relations: relations.map(({ quote, ...r }) => ({ ...r, cue: span(r.id, quote) })),
  };
}

export function typedWorks() {
  const families = ['relative-cycle', 'incompatible-dates', 'causal-chain-witness', 'successive-without-cause',
    'modal-endpoint', 'testimony-prerequisite', 'viewpoint-prerequisite', 'nonlinear-transition', 'same-passage-premise',
    'overlapping-validity', 'separable-change', 'uncertain-overlap', 'transition-defeats-prior', 'expired-prerequisite', 'character-belief'];
  return settings.flatMap((setting, i) => families.map(family => design(family, setting, i)));
}

export function measuredRow(work, row, evidence = []) {
  const predicted = row ?? 'unresolved';
  const exact = predicted === 'unresolved' ? work.gold === predicted : [...new Set(evidence)].sort().join('|') === [...work.proof].sort().join('|');
  return { gold: work.gold, predicted, exact };
}

function lens(work, reading) {
  const [kind, anchor, relation] = work.query;
  const row = reading.inferences.find(r => r.kind === kind && reading.observations[r.anchor].id === 'document/' + anchor
    && (relation === undefined || reading.relations[r.relation]?.id === relation));
  const proof = (row?.status === 'contradicted' ? row.counterproofs : row?.proofs)?.[0];
  return measuredRow(work, row?.status, proof ? [
    ...proof.observations.map(i => 's:' + reading.observations[i].id.replace('document/', '')),
    ...proof.relations.map(i => 'r:' + reading.relations[i].id),
  ] : []);
}

function baseline(work, graph) {
  const { statements, relations } = work.data;
  const [kind, anchor, id] = work.query;
  const o = statements.find(s => s.id === anchor);
  const relation = relations.find(r => r.id === id);
  const actual = s => ['author_confirmed', 'narrated'].includes(s.semantics.scope.kind);
  const domain = s => [s.interval?.lane ?? 'story', s.interval?.perspective ?? s.semantics.scope.viewpoint ?? null].join('/');
  const prior = (a, b) => a.interval && b.interval && a.interval.latest < b.interval.earliest;
  const nodes = new Map(statements.map(s => [s.id, s]));
  const order = (a, b, fallback) => domain(a) === domain(b) && (
    prior(a, b) || (graph && path(a, b)?.length > 0) ||
    (fallback && !graph && !a.interval && !b.interval && a.span[0] < b.span[0])
  );
  const path = (a, b) => {
    if (domain(a) !== domain(b)) return null;
    const queue = [[a, []]], seen = new Set([a.id]);
    for (const [s, witness] of queue) {
      if (s.id === b.id) return witness;
      for (const t of statements.filter(r => actual(r) && actual(s) && r !== s && domain(r) === domain(s))) {
        const edge = relations.find(r => r.kind === strict && r.from === s.id && r.to === t.id);
        if (!seen.has(t.id) && (edge || prior(s, t))) {
          queue.push([t, [...witness, ...(edge ? ['r:' + edge.id] : []), 's:' + t.id]]);
          seen.add(t.id);
        }
      }
    }
    return null;
  };
  const score = (s, evidence) => measuredRow(work, s, evidence);
  if (relation) {
    const a = nodes.get(relation.from);
    if (!actual(a) || !actual(o) || domain(a) !== domain(o)) return score();
    const backwards = graph ? path(o, a) : prior(o, a) ? [] : null;
    const evidence = ['s:' + a.id, 'r:' + relation.id];
    if (backwards) return score('contradicted', [...evidence, ...backwards]);
    if (kind === 'temporal_sequence') return score('established', evidence);
    if (graph) {
      const forwards = path(a, o);
      return forwards && score('established', [...evidence, ...forwards.filter(i => i !== 's:' + o.id)]) || score();
    }
    return order(a, o, true) ? score('established', evidence) : score();
  }
  const requirement = kind === 'state_change' ? o.semantics.replaces : o.premises[0]?.fact ?? o.fact;
  const possibilities = statements.filter(s => actual(s) && s.id !== o.id && s.fact.thread === requirement.thread
    && domain(o) === domain(s));
  if (kind === 'state_consistency') {
    const overlaps = (a, b) => a && b
      && (a.earliest === a.latest || a.validThrough)
      && (b.earliest === b.latest || b.validThrough)
      && a.latest <= (b.validThrough ?? b.latest) && b.latest <= (a.validThrough ?? a.latest);
    const opposite = possibilities.find(s => s.fact.value !== o.fact.value);
    if (!opposite) return score();
    if (overlaps(opposite.interval, o.interval)) return score('contradicted', ['s:' + opposite.id]);
    return order(opposite, o, false) || order(o, opposite, false) ? score('established', ['s:' + opposite.id]) : score();
  }
  if (!['dependency', 'misconception', 'state_change'].includes(kind)) return score();
  const compatible = possibilities.filter(s => order(s, o, true)).map(s => ({ s, value: s.fact.value }));
  if (!graph && kind !== 'misconception') {
    for (const s of statements) {
      if (actual(s) && s.semantics.replaces?.thread === requirement.thread && s.id !== o.id && order(s, o, true)) {
        compatible.push({ s, value: !s.semantics.replaces.value });
      }
    }
  }
  compatible.sort((a, b) => (a.s.interval?.latest ?? '').localeCompare(b.s.interval?.latest ?? '') || a.s.span[0] - b.s.span[0]);
  const chosen = graph ? compatible.find(a => a.value === requirement.value) ?? compatible[0] : compatible.at(-1);
  if (!chosen || !graph && chosen.s.interval?.validThrough < o.interval?.latest) return score();
  const agrees = chosen.value === requirement.value;
  if (kind === 'misconception') return agrees ? score() : score('established', ['s:' + chosen.s.id]);
  return score(agrees ? 'established' : 'contradicted', ['s:' + chosen.s.id]);
}

export async function runTyped() {
  const rows = { lens: [], flat: [], graph: [], noRelativeOrder: [], noAssertionScope: [], noStateLifetime: [] };
  const byFamily = {};
  const clusters = [];
  for (const work of typedWorks()) {
    const { report } = await fresh(work.book, work.data);
    spanAssertions(work.book.scenes, report.narrative);
    const result = lens(work, report.narrative);
    rows.lens.push(result);
    rows.flat.push(baseline(work, false));
    rows.graph.push(baseline(work, true));
    const family = work.book.documentId.replace(/-\d+$/, '');
    clusters.push(family);
    (byFamily[family] ??= []).push(result);
    for (const [name, transform] of [
      ['noRelativeOrder', data => { data.relations = data.relations.filter(r => r.kind !== 'before'); }],
      ['noAssertionScope', data => { for (const s of data.statements) {
        s.semantics.scope = narrative;
        if (s.interval) s.interval.perspective = null;
      }
        data.relations = data.relations.filter(r => r.kind !== 'content'); }],
      ['noStateLifetime', data => { for (const s of data.statements) {
        s.semantics.replaces = null;
        if (s.interval) s.interval.validThrough = null;
      } }],
    ]) {
      const ablation = structuredClone(work.data);
      transform(ablation);
      const { report: changed } = await fresh(work.book, ablation);
      rows[name].push(lens(work, changed.narrative));
    }
  }
  return {
    design: '15 synthetic families, eight surface settings per family; no extraction credit',
    metrics: Object.fromEntries(Object.entries(rows).map(([k, v]) => [k, metrics(v)])),
    pairedAccuracy: Object.fromEntries(Object.entries(rows).filter(([k]) => k !== 'lens').map(([k, v]) => [k, paired(rows.lens, v, undefined, clusters)])),
    byFamily: Object.fromEntries(Object.entries(byFamily).map(([k, v]) => [k, metrics(v)])),
  };
}
