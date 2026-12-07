const actual = p => p.factuality === 'asserted' && p.modality === 'actual' && !p.utterance && !p.speaker;
const positive = p => actual(p) && p.polarity === 'asserted';
const key = span => span.join('-');
const normalize = text => text.trim().toLowerCase().replace(/\s+/g, ' ');
const possess = /^(?:have|has|had|own(?:s|ed)?)$/;
const acquire = /^(?:receive[ds]?|receiving|obtain(?:s|ed|ing)?|acquire[ds]?|acquiring|buy|buys|bought)$/;
const carry = /^(?:carry|carries|carried|carrying|possess|possesses|possessed|possessing)$/;
const relinquish = /^(?:give[sn]?|gave|giving|hand(?:s|ed|ing)?)$/;
const use = /^(?:use[ds]?|using)$/;
const open = /^(?:re)?open(?:s|ed|ing)?$/;
const close = /^(?:close[ds]?|closing|shut|shuts|shutting)$/;
const arrive = /^(?:arrive[ds]?|come[sn]?|came|go|goes|went|move[ds]?|return(?:s|ed)?)$/;
const depart = /^(?:depart(?:s|ed)?|leaves?|left|flees?|fled|escape[ds]?)$/;
const detain = /^(?:arrest(?:s|ed)?|detain(?:s|ed)?|imprison(?:s|ed)?|jail(?:s|ed)?)$/;
const release = /^(?:release[ds]?|free[ds]?|escape[ds]?|discharge[ds]?)$/;
const custody = /^(?:(?:a|the|his|her|their) )?(?:prison|jail|detention|custody|captivity|confinement)$/;

function citedState(value) {
  return value === 'shut' ? 'closed' : value;
}

function place(argument, surface) {
  const text = argument && surface(argument.span);
  const name = text?.replace(/^(?:in|at|on|to|into|from|out of)\s+/i, '');
  if (name && /^(?:the\s|\p{Lu})[\p{L}\p{N} '’-]+$/u.test(name)) return normalize(name);
}

function observedState(proposition, surface, places) {
  const unique = (...roles) => {
    const args = proposition.arguments.filter(a => roles.includes(a.role));
    return args.length === 1 ? args[0] : undefined;
  };
  const lexical = a => a && normalize(surface(a.span) ?? '');
  const entity = a => {
    if (a?.entity) return ['entity', a.entity];
    const name = lexical(a);
    // Link a repeated definite description within one document.
    if (name?.startsWith('the ') && /^the [\p{L}\p{N}][\p{L}\p{N} '\u2019-]*$/u.test(name)) {
      return ['description', name.slice(4)];
    }
  };
  const fact = (kind, holder, value, polarity = true) => {
    if (!holder || !value) return;
    const thread = JSON.stringify([kind, holder, value]);
    if (Buffer.byteLength(thread) <= 256) return { role: 'truth', thread, value: polarity };
  };
  const state = a => citedState(lexical(a));
  const subject = entity(unique('subject', 'agent'));
  const verb = normalize(surface(proposition.predicate) ?? '');
  const prior = [], inferred = [], results = [];
  const location = place(unique('location'), surface);
  const destination = place(unique('destination'), surface);
  const released = release.test(verb) && custody.test(lexical(unique('source')) ?? '');
  const encodedState = proposition.kind === 'state_change' && (detain.test(verb) || released);
  const held = unique('patient') ?? unique('subject', 'agent');
  if (encodedState && held?.entity && positive(proposition)) {
    if (detain.test(verb)) results.push(fact('custody', ['entity', held.entity], 'held'));
    if (released) {
      inferred.push(fact('custody', ['entity', held.entity], 'held'));
      results.push(fact('custody', ['entity', held.entity], 'held', false));
    }
  }
  if (proposition.kind === 'state') {
    const value = proposition.polarity === 'asserted';
    if (possess.test(verb)) {
      if (value) results.push(fact('access', subject, entity(unique('state', 'theme', 'patient'))));
    } else {
      const adjective = state(unique('state')) ||
        (proposition.rule === 'auxiliary' && ['open', 'closed', 'shut'].includes(verb) ? citedState(verb) : undefined);
      results.push(fact('state', subject ?? entity(unique('patient')), adjective, value));
      if (!adjective) results.push(fact('place', subject, location, value));
    }
  } else if (positive(proposition) && proposition.kind === 'state_change' && !encodedState) {
    const affected = unique('patient');
    const holder = affected ? entity(affected) : subject;
    const before = state(unique('source'));
    const after = state(unique('state'));
    prior.push(fact('state', holder, before));
    if (after) results.push(fact('state', holder, after));
    if (before && before !== after) results.push(fact('state', holder, before, false));
  } else if (positive(proposition) && proposition.kind === 'action') {
    const object = entity(unique('theme', 'patient'));
    if (acquire.test(verb) || carry.test(verb)) {
      results.push(fact('access', subject, object));
    } else if (relinquish.test(verb)) {
      // Native Graph labels the to-phrase as Destination when the head is a person.
      const recipient = unique('recipient', 'destination')?.entity;
      if (recipient && subject && recipient !== subject[1] && object) {
        inferred.push(fact('access', subject, object));
        results.push(fact('access', ['entity', recipient], object));
      }
    } else if (use.test(verb)) {
      inferred.push(fact('access', subject, object));
    } else if (open.test(verb) || close.test(verb)) {
      const result = open.test(verb) ? 'open' : 'closed';
      const former = result === 'open' ? 'closed' : 'open';
      if (verb.startsWith('reopen')) inferred.push(fact('state', object, former));
      results.push(fact('state', object, result), fact('state', object, former, false));
    } else if (arrive.test(verb)) {
      const origin = place(unique('source'), surface);
      const endpoint = destination ?? location;
      if (origin && endpoint && origin !== endpoint) prior.push(fact('place', subject, origin));
      results.push(fact('place', subject, endpoint));
    } else if (depart.test(verb)) {
      const described = place(unique('theme'), surface);
      const origin = place(unique('source'), surface);
      const provenPlace = origin ?? (places?.has(described) ? described : undefined);
      if (origin) prior.push(fact('place', subject, origin));
      else inferred.push(fact('place', subject, provenPlace));
      results.push(fact('place', subject, provenPlace, false));
    }
  }
  if (positive(proposition)) {
    const instrument = unique('instrument');
    if (instrument && /\busing$/i.test((surface([proposition.predicate[1], instrument.span[0]]) ?? '').trimEnd())) {
      inferred.push(fact('access', subject, entity(instrument)));
    }
  }
  return [prior.filter(Boolean), inferred.filter(Boolean), results.filter(Boolean)];
}

export function eventObservations(scenes, document, baseline) {
  const rows = new Map(scenes.map(scene => [scene.id, [...baseline.get(scene.id)]]));
  const counts = { priorFacts: 0, inferredPriorFacts: 0, explicitRequirements: 0, resultFacts: 0, predicatesWithBoth: 0 };
  const embedded = new Set(document.proposition_links.filter(link => link.kind === 'content').map(link => key(link.to)));
  const byByte = Buffer.from(scenes.map(s => s.text).join('\n\n'));
  const places = new Set();
  for (const p of document.propositions.filter(positive)) {
    if (embedded.has(key(p.predicate))) continue;
    const verb = normalize(byByte.subarray(...p.predicate).toString('utf8'));
    for (const a of p.arguments) {
      if (a.role !== 'location' && !(arrive.test(verb) && a.role === 'destination')) continue;
      const name = place(a, ([a, b]) => byByte.subarray(a, b).toString('utf8'));
      if (name) places.add(name);
    }
  }
  const byPredicate = new Map(document.propositions.map(p => [key(p.predicate), p]));
  const requirements = new Map();
  for (const link of document.proposition_links) {
    if (link.kind !== 'prerequisite') continue;
    const target = key(link.to), condition = byPredicate.get(key(link.from));
    if (condition?.kind !== 'state' || condition.utterance || condition.speaker ||
        !['actual', 'conditional'].includes(condition.modality) ||
        !['hypothetical', 'asserted'].includes(condition.factuality) || embedded.has(key(link.from))) continue;
    if (!requirements.has(target)) requirements.set(target, []);
    requirements.get(target).push({ condition, cue: link.cue });
  }
  for (const p of document.propositions.filter(actual)) {
    if (embedded.has(key(p.predicate))) continue;
    const scene = scenes.find(s => p.span[0] >= s.start && p.span[1] <= s.end);
    if (!scene) continue;
    const range = span => span.map(byte => scene.offsets.get(byte - scene.start));
    const surface = span => {
      const [a, b] = range(span);
      if (a != null && b != null && a < b) return scene.text.slice(a, b);
    };
    if (!surface(p.predicate) || p.arguments.some(a => !surface(a.span))) continue;
    const [stated, inferred, results] = observedState(p, surface, places);
    const cited = [p.span, ...p.arguments.map(a => a.span)];
    const required = [];
    for (const { condition, cue } of requirements.get(key(p.predicate)) ?? []) {
      const source = [cue, condition.span, ...condition.arguments.map(a => a.span)];
      if (source.some(span => !surface(span))) continue;
      const [, , facts] = observedState(condition, surface);
      if (!facts.length) continue;
      required.push(...facts);
      cited.push(...source);
    }
    const prior = [...stated, ...required, ...inferred];
    if (!prior.length && !results.length) continue;
    const span = cited.reduce(([start, end], [a, b]) => [Math.min(start, a), Math.max(end, b)], p.span);
    const quote = surface(span);
    if (!quote?.trim() || Buffer.byteLength(quote) > 8192) continue;
    const [utf16Start, utf16End] = range(span);
    const source = { sceneId: scene.id, utf16Start, utf16End, quote };
    const id = `predicate-${key(p.predicate)}`;
    if (prior.length) {
      const annotations = rows.get(scene.id);
      const index = annotations.findIndex(row => row.id === id);
      if (index < 0) continue;
      const base = annotations[index];
      if (base.premises.length + prior.length > 8) continue;
      annotations[index] = { ...base, source, premises: [
        ...base.premises, ...prior.map(fact => ({ relation: 'prerequisite', fact })),
      ] };
    }
    for (const [index, fact] of results.entries()) {
      rows.get(scene.id).push({ id: `${id}-result-${index}`, source, fact });
    }
    counts.priorFacts += prior.length;
    counts.inferredPriorFacts += inferred.length;
    counts.explicitRequirements += required.length;
    counts.resultFacts += results.length;
    counts.predicatesWithBoth += Number(prior.length > 0 && results.length > 0);
  }
  return { rows, counts };
}

// Lens accepts time intervals. Use only strict order guaranteed by the graph:
// positions range over every linear extension of the connected component.
export function eventIntervals(document, scenes) {
  const anchors = new Set(document.propositions.filter(positive).map(p => key(p.predicate)));
  const next = new Map(), previous = new Map(), overlaps = [];
  const connect = (map, from, to) => {
    if (!map.has(from)) map.set(from, new Set());
    map.get(from).add(to);
  };
  for (const link of document.proposition_links) {
    const from = key(link.from), to = key(link.to);
    if (!anchors.has(from) || !anchors.has(to)) continue;
    if (link.kind === 'overlap') overlaps.push([from, to]);
    if (link.kind !== 'before' || !scenes.some(scene => link.cue.every(n => scene.offsets.has(n - scene.start)))) continue;
    connect(next, from, to);
    connect(previous, to, from);
  }
  const reach = (head, links) => {
    const found = new Set();
    const todo = [head];
    while (todo.length) {
      for (const other of links.get(todo.pop()) ?? []) {
        if (!found.has(other)) {
          found.add(other);
          todo.push(other);
        }
      }
    }
    return found;
  };
  const handled = new Set(), intervals = new Map();
  for (const head of anchors) {
    if (handled.has(head) || (!next.has(head) && !previous.has(head))) continue;
    const component = new Set([head]);
    for (const anchor of component) {
      for (const neighbors of [next, previous]) {
        for (const other of neighbors.get(anchor) ?? []) component.add(other);
      }
    }
    const successors = new Map();
    for (const anchor of component) {
      handled.add(anchor);
      successors.set(anchor, reach(anchor, next));
    }
    if ([...component].some(anchor => successors.get(anchor).has(anchor)) ||
        overlaps.some(([left, right]) => successors.get(left)?.has(right) || successors.get(right)?.has(left))) continue;
    const tick = value => String(value).padStart(8, '0');
    for (const anchor of component) {
      intervals.set(`predicate-${anchor}`, {
        lane: `source-order/${head}`,
        earliest: tick(reach(anchor, previous).size + 1),
        latest: tick(component.size - successors.get(anchor).size),
      });
    }
  }
  return intervals;
}

export function withEventIntervals(rows, intervals) {
  return new Map([...rows].map(([scene, annotations]) => [scene, annotations.map(row => {
    const interval = intervals.get(row.id.replace(/-result-\d+$/, ''));
    return interval ? { ...row, interval } : row;
  })]));
}
