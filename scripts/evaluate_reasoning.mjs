// Offline evaluation. Corpus files and per-work output stay with the evaluator.
import { readFileSync, readdirSync } from 'node:fs';
import { join } from 'node:path';
import { ManuscriptSession, analyzeManuscript } from '../index.mjs';

const [nonlinear, litbank, humanPlots] = process.argv.slice(2);
if (!nonlinear || !litbank) throw new Error('Supply the anonymized nonlinear JSON directory and a LitBank BRAT event holdout directory');
const score = () => ({ tp: 0, fp: 0, fn: 0, works: 0, worksWithHit: 0, worstRecall: null });
function record(metric, predicted, gold) {
  const hits = [...predicted].filter(p => gold.has(p)).length;
  metric.tp += hits;
  metric.fp += predicted.size - hits;
  metric.fn += gold.size - hits;
  metric.works++;
  metric.worksWithHit += Number(hits > 0);
  if (gold.size) metric.worstRecall = Math.min(metric.worstRecall ?? 1, hits / gold.size);
}
const edge = (a, b) => JSON.stringify([a, b]);
const rules = ['NL-NARRATIVE-DEPENDENCY'];
const discourse = score(), chronological = score(), assisted = score(), endToEnd = score();
const stateOnly = score(), localization = score(), occurrences = score(), assistedReveals = score(), revisionLoss = score();
const families = new Set();
const results = { discourse, chronological, endToEnd, stateOnly,
  annotatedPrerequisiteEdgeAgreement: assisted, annotatedResolutionEdgeAgreement: assistedReveals,
  crossOntologyTriggerOverlap: localization, occurrenceTriggerOverlap: occurrences, revisionLoss };
const alignment = { descriptionPassages: 0, labeledEndpoints: 0, alignedEndpoints: 0 };
const premises = { queries: 0, withOracleWitness: 0, mappedQueries: 0, mappedOracleWitnesses: 0,
  retrievedQueries: 0, establishedAfterRetrieval: 0, establishedWithoutOracleWitness: 0 };
const emptyGraph = {
  analysis: { candidates: [], aggregates: [], conflicts: [] }, characters: [], mentions: [], timeline: [],
  events: [], knowledge: [], dialogue: { lines: [], unattributed: 0 },
};
async function complete(session, revision) {
  for (;;) {
    const delta = await session.step(revision, { maxMillis: 30000, maxWorkUnits: 10000 });
    if (delta.priority === 'deep') return;
    if (!delta.workUnits) throw new Error('Analysis did not converge');
  }
}
function replayPrerequisites(events, removedPost) {
  const state = new Map(), expected = new Map();
  for (const event of [...events].sort((a,b) => a.story_time-b.story_time)) {
    Object.entries(event.pre).forEach(([flag,value], i) => {
      const current = state.get(flag);
      expected.set(`author/${event.id}-pre-${i}`, current && current.value === value ? [...current.witnesses] : []);
    });
    if (event.id === removedPost) continue;
    Object.entries(event.post).forEach(([flag,value], i) => {
      const current = state.get(flag);
      const witness = `author/${event.id}-post-${i}`;
      if (current && current.value === value) current.witnesses.push(witness);
      else state.set(flag, { value, witnesses: [witness] });
    });
  }
  return expected;
}
const prefixes = [];
function ratePrefixes(order, events, input, fullReading) {
  const { scenes } = input;
  const open = new Set();
  let prefixCues = 0;
  for (let index = 0; index < scenes.length; index++) {
    const scene = scenes[index], event = events[order[index]-1];
    for (const question of event.raises) open.add(question);
    for (const question of event.resolves) open.delete(question);
    const reading = index + 1 === scenes.length ? fullReading
      : analyzeManuscript({ ...input, scenes: scenes.slice(0, index + 1) }).narrative;
    const reasoning = reading.inferences.filter(r => r.kind === 'expectation' &&
      ['unresolved', 'deliberately_open'].includes(r.status) && reading.observations[r.anchor].readerVisible).length;
    const lexical = (scene.text.match(/\?|\b(?:why|whether|wonder|wonders|unknown|unanswered)\b/gi) ?? []).length;
    prefixCues += lexical;
    prefixes.push({ label:Number(open.size > 0), reasoning,
      position:1 - index / Math.max(1, scenes.length-1),
      absolutePosition:-index, lexical, prefixLexical:prefixCues / (index + 1) });
  }
}
function prefixAuc(key) {
  const sorted = [...prefixes].sort((a,b) => a[key]-b[key]);
  let positive = 0, negative = 0, favorable = 0;
  for (let i=0; i<sorted.length;) {
    let positives = 0, end = i;
    while (end < sorted.length && sorted[end][key] === sorted[i][key]) positives += sorted[end++].label;
    const negatives = end-i-positives;
    favorable += positives*(negative + negatives/2);
    positive += positives;
    negative += negatives;
    i = end;
  }
  return positive && negative ? favorable/(positive*negative) : null;
}
for (const name of readdirSync(nonlinear).filter(n => n.endsWith('.json')).sort()) {
  const work = JSON.parse(readFileSync(join(nonlinear, name)));
  if (work.story_id === 'S01' || work.source_index === 1) continue;
  if (families.has(work.source_index)) throw new Error('Repeated source work');
  families.add(work.source_index);
  const { story_graph: graph, syuzhet_order: order, events_chronological: prose } = work;
  if (prose.length !== graph.events.length || order.length !== prose.length || new Set(order).size !== order.length ||
      new Set(graph.events.map(e => e.id)).size !== prose.length ||
      graph.events.some((e, i) => e.story_time !== i + 1 || typeof prose[i] !== 'string' || !prose[i].trim()) ||
      order.some(i => !Number.isInteger(i) || i < 1 || i > prose.length)) {
    throw new Error('Invalid event-description alignment');
  }
  const scenes = order.map(index => ({ id: graph.events[index-1].id, text: prose[index-1] }));
  const sceneIds = new Set(scenes.map(s => s.id));
  alignment.descriptionPassages += scenes.length;
  for (const e of graph.edges.filter(e => e.type === 'CAUSES' || e.type === 'REVEALS')) {
    alignment.labeledEndpoints += 2;
    alignment.alignedEndpoints += Number(sceneIds.has(e.from)) + Number(sceneIds.has(e.to));
  }
  if (alignment.labeledEndpoints !== alignment.alignedEndpoints) throw new Error('Unaligned labeled edge endpoint');
  const gold = new Set(graph.edges.filter(e => e.type === 'CAUSES').map(e => edge(e.from,e.to)));
  const base = { documentId: work.story_id, scenes, configuration: { rules } };
  const raw = analyzeManuscript(base).narrative;
  ratePrefixes(order, graph.events, base, raw);
  record(endToEnd,causalEdges(raw, ['textual_cause']),gold);
  const adjacent = list => new Set(list.slice(1).map((item,i) => edge(list[i].id,item.id)));
  record(discourse,adjacent(scenes),gold);
  record(chronological,adjacent(graph.events),gold);
  const input = { ...base, scenes: scenes.map((s,i) => ({...s, chronology: { lane: 'main', key: String(order[i]).padStart(5,'0') }})) };
  const session = new ManuscriptSession();
  let rev = await session.submit(input);
  const byEvent = new Map();
  for (const event of graph.events) {
    const text = prose[event.story_time-1];
    const source = { sceneId:event.id,utf16Start:0,utf16End:text.length,quote:text };
    const state = ([thread,value]) => ({role:'truth',thread,value});
    const observations = Object.entries(event.post).map((flag,i) => ({
      id:event.id+'-post-'+i,source,fact:state(flag)
    }));
    Object.entries(event.pre).forEach((flag,i) => observations.push({
      id:event.id+'-pre-'+i, source, fact:{role:'event',thread:event.id},
      premises:[{relation:'prerequisite',fact:state(flag)}]
    }));
    for (const [field,role] of [['raises','question'],['resolves','payoff']]) {
      event[field].forEach((thread,i) => observations.push({ id:event.id+'-'+field+'-'+i, source, fact:{role,thread} }));
    }
    byEvent.set(event.id, observations);
    rev = (await session.setUpstream(rev, {sceneId:event.id,textRevision:1,narrative:emptyGraph})).revision;
    const preconditionFree = observations.filter(o => !o.premises?.length);
    if (preconditionFree.length) rev = (await session.update(rev,{kind:'annotate',sceneId:event.id,textRevision:1,observations:preconditionFree})).revision;
  }
  await complete(session, rev);
  const [,states] = await session.currentReport();
  record(stateOnly,causalEdges(states.narrative, ['textual_cause', 'dependency']),gold);
  for (const [sceneId, observations] of byEvent) {
    if (observations.some(o => o.premises?.length)) {
      rev = (await session.update(rev,{kind:'annotate',sceneId,textRevision:1,observations})).revision;
    }
  }
  await complete(session, rev);
  const [,report] = await session.currentReport(), reading=report.narrative;
  record(assisted,causalEdges(reading, ['dependency']),gold);
  const oracle = replayPrerequisites(graph.events);
  const mapped = new Set(reading.observations.map(o => o.id));
  const judged = new Map(reading.inferences.filter(r => r.kind === 'dependency')
    .map(r => [reading.observations[r.anchor].id, r]));
  for (const [id, witnesses] of oracle) {
    const row = judged.get(id);
    const hasWitness = row?.support.some(i => witnesses.includes(reading.observations[i].id));
    premises.queries++;
    premises.withOracleWitness += Number(witnesses.length > 0);
    premises.mappedQueries += Number(mapped.has(id));
    premises.mappedOracleWitnesses += Number(witnesses.some(w => mapped.has(w)));
    premises.retrievedQueries += Number(!!hasWitness);
    premises.establishedAfterRetrieval += Number(hasWitness === true && row.status === 'established');
    premises.establishedWithoutOracleWitness += Number(!hasWitness && row?.status === 'established');
  }
  const times = new Map(graph.events.map(e => [e.id, e.story_time]));
  const reveals = new Set();
  for (const row of reading.inferences.filter(r => r.kind === 'expectation' && r.status === 'established')) {
    const anchor = reading.observations[row.anchor];
    for (const i of row.support) {
      const setup = reading.observations[i];
      if (setup.fact.role === 'question' && times.get(anchor.source.sceneId) < times.get(setup.source.sceneId)) {
        reveals.add(edge(anchor.source.sceneId, setup.source.sceneId));
      }
    }
  }
  record(assistedReveals, reveals, new Set(graph.edges.filter(e => e.type === 'REVEALS').map(e => edge(e.from,e.to))));
  const remove = graph.events.find(e => Object.keys(e.post).length);
  if (remove) {
    rev = (await session.update(rev, {kind:'annotate', sceneId:remove.id, textRevision:1,
      observations:byEvent.get(remove.id).filter(o => o.fact.role !== 'truth')})).revision;
    await complete(session, rev);
    const [,comparison] = await session.compareCurrent(report);
    const lost = new Set(comparison.narrativeImpacts
      .filter(i => i.kind === 'dependency' && i.change === 'lost' && !i.via)
      .map(i => i.anchor));
    const surviving = replayPrerequisites(graph.events, remove.id);
    record(revisionLoss, lost, new Set([...oracle].filter(([id, witnesses]) =>
      witnesses.length && !surviving.get(id).length).map(([id]) => id)));
  }
}
function causalEdges(reading, kinds) {
  const predicted = new Set();
  for (const row of reading.inferences.filter(r => kinds.includes(r.kind) &&
      (r.kind !== 'dependency' || r.status === 'established'))) {
    const effect = reading.observations[row.anchor].source.sceneId;
    for (const i of row.support) {
      const cause = reading.observations[i].source.sceneId;
      if (cause !== effect) predicted.add(edge(cause,effect));
    }
  }
  return predicted;
}
function scoreTriggers(metric, observations, gold) {
  const spans = new Map();
  for (const { trigger } of observations) {
    if (trigger) spans.set(edge(trigger.utf16Start, trigger.utf16End), trigger);
  }
  const predicted = new Set();
  for (const [key, { utf16Start, utf16End }] of [...spans].sort((a, b) => a[1].utf16End - b[1].utf16End)) {
    const match = gold.find(g => g.a >= utf16Start && g.b <= utf16End && !predicted.has(g.id));
    predicted.add(match?.id ?? key);
  }
  record(metric, predicted, new Set(gold.map(g => g.id)));
}
for (const filename of readdirSync(litbank).filter(n => n.endsWith('.ann')).sort()) {
  const text = readFileSync(join(litbank,filename.replace(/\.ann$/,'.txt')),'utf8');
  const labels = readFileSync(join(litbank,filename),'utf8').split(/\r?\n/).filter(l => /^T\d+\t/.test(l));
  const starts = [0];
  for (const ch of text) starts.push(starts.at(-1) + ch.length);
  const gold = labels.map(line => {
    const [id, region,quote] = line.split('\t'), match = /^EVENT (\d+) (\d+)$/i.exec(region);
    if (!match) throw new Error('Unsupported BRAT event annotation');
    const a=starts[+match[1]], b=starts[+match[2]];
    if (text.slice(a,b)!==quote) throw new Error('Gold event span mismatch');
    return {id,a,b};
  });
  const report = analyzeManuscript({documentId:'held-out',scenes:[{id:'excerpt',text}],configuration:{rules}});
  const { observations } = report.narrative;
  scoreTriggers(localization, observations, gold);
  scoreTriggers(occurrences, observations.filter(o => o.fact.role === 'event' || o.fact.role === 'setup'), gold);
}
async function evaluateAnnotators(directory) {
  const load = number => {
    const groups = new Map();
    for (const row of JSON.parse(readFileSync(join(directory, 'annotator'+number+'.json')))) {
      const key = JSON.stringify([row.DATE,row['CLASS SEAT'],row.EXERCISE]);
      if (!groups.has(key)) groups.set(key, []);
      groups.get(key).push(row);
    }
    return groups;
  };
  const normalize = value => value.normalize('NFC').trim().replace(/\s+/g, ' ');
  const indexed = (rows, counts) => {
    const byText = new Map();
    rows.forEach((r,i) => {
      const key = normalize(r.SENTENCE);
      byText.set(key, byText.has(key) ? null : i);
    });
    const causes = rows.map(row => {
      const found = new Set();
      for (const column of ['DEPENDENCY 1','DEPENDENCY 2','DEPENDENCY 3']) {
        const cite = normalize(String(row[column] ?? ''));
        if (!cite || cite.toLowerCase() === 'none') continue;
        counts.citations++;
        const source = byText.get(cite);
        if (source != null) { counts.localized++; found.add(source); }
      }
      return [...found];
    });
    const descendants = rows.map(() => []);
    causes.forEach((sources, i) => sources.forEach(source => descendants[source].push(i)));
    return { rows, byText, causes, descendants };
  };
  const reachable = (graph, source) => {
    const seen = new Set([source]);
    for (const node of seen) for (const target of graph.descendants[node]) seen.add(target);
    seen.delete(source);
    return seen;
  };
  const primary = load(1), independent = load(2);
  const schemaStory = primary.keys().next().value;
  const alignment = { primarySentences:0, independentSentences:0, aligned:0,
    primary:{citations:0,localized:0}, independent:{citations:0,localized:0} };
  const replay = score(), other = score(), adjacency = score(), annotationAgreement = score();
  for (const [key,rows] of primary) {
    if (key === schemaStory || !independent.has(key)) continue;
    const a = indexed(rows,alignment.primary), b = indexed(independent.get(key),alignment.independent);
    alignment.primarySentences += a.rows.length;
    alignment.independentSentences += b.rows.length;
    const aligned = new Map();
    for (const [text,i] of a.byText) {
      const j = b.byText.get(text);
      if (i != null && j != null) aligned.set(i,j);
    }
    alignment.aligned += aligned.size;
    const reverse = new Map([...aligned].map(([i,j]) => [j,i]));
    const scenes = rows.map((r,i) => ({id:'s'+i, text:r.SENTENCE}));
    const session = new ManuscriptSession();
    let rev = await session.submit({documentId:'human-plots',scenes,configuration:{rules}});
    const statement = i => ({role:'assertion',thread:'s'+i});
    const annotations = scenes.map((scene,i) => ({
      id:scene.id, source:{sceneId:scene.id,utf16Start:0,utf16End:scene.text.length,quote:scene.text},
      fact:statement(i), premises:a.causes[i].map(j => ({relation:'explicit_cause',fact:statement(j)}))
    }));
    const set = async (i,observations) => {
      rev = (await session.update(rev,{kind:'annotate',sceneId:scenes[i].id,textRevision:1,observations})).revision;
    };
    for (let i=0;i<annotations.length;i++) await set(i,[annotations[i]]);
    await complete(session,rev);
    const [,baseline] = await session.currentReport();
    const inferred = new Set(), firstGold = new Set(), secondGold = new Set(), near = new Set();
    for (const [i,j] of aligned) {
      for (const target of reachable(a,i)) if (aligned.has(target)) firstGold.add(edge(i,target));
      for (const target of reachable(b,j)) if (reverse.has(target)) secondGold.add(edge(i,reverse.get(target)));
      if (aligned.has(i+1)) near.add(edge(i,i+1));
      await set(i,[]);
      await complete(session,rev);
      const [,comparison] = await session.compareCurrent(baseline);
      for (const impact of comparison.narrativeImpacts) {
        if (impact.kind !== 'dependency' || !impact.anchor.startsWith('author/s')) continue;
        const target = Number(impact.anchor.slice('author/s'.length));
        if (target !== i && aligned.has(target) && (impact.change === 'lost' || (impact.via && impact.change === 'revised'))) {
          inferred.add(edge(i,target));
        }
      }
      await set(i,[annotations[i]]);
    }
    record(replay,inferred,firstGold);
    record(other,inferred,secondGold);
    record(adjacency,near,secondGold);
    record(annotationAgreement,firstGold,secondGold);
  }
  return {replay,other,adjacency,annotationAgreement,alignment};
}
let human;
if (humanPlots) {
  human = await evaluateAnnotators(humanPlots);
  Object.assign(results, { sentenceImpactReplay:human.replay, independentSentenceImpact:human.other,
    adjacentSentenceImpact:human.adjacency, annotatorReachabilityAgreement:human.annotationAgreement });
}
for (const metric of Object.values(results)) {
  metric.precision=metric.tp+metric.fp ? metric.tp/(metric.tp+metric.fp) : null;
  metric.recall=metric.tp+metric.fn ? metric.tp/(metric.tp+metric.fn) : null;
}
results.openQuestions = { prefixes:prefixes.length, positive:prefixes.reduce((n,p) => n+p.label,0),
  auc:Object.fromEntries(['reasoning','position','absolutePosition','lexical','prefixLexical'].map(key => [key,prefixAuc(key)])) };
results.eventDescriptionAlignment = alignment;
results.prerequisiteWitnesses = premises;
if (human) results.sentenceAlignment = human.alignment;
console.log(JSON.stringify(results,null,2));
