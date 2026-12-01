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
const localization = score(), assistedReveals = score(), revisionLoss = score();
const families = new Set();
const results = { discourse, chronological, assisted, endToEnd, localization, assistedReveals, revisionLoss };
async function complete(session, revision) {
  for (;;) {
    const delta = await session.step(revision, { maxMillis: 30000, maxWorkUnits: 10000 });
    if (delta.priority === 'deep') return;
    if (!delta.workUnits) throw new Error('Analysis did not converge');
  }
}
function satisfied(events, removedPost) {
  const state = new Map(), supported = new Set();
  for (const event of [...events].sort((a,b) => a.story_time-b.story_time)) {
    Object.entries(event.pre).forEach(([flag,value], i) => {
      if (state.get(flag) === value) supported.add('author/'+event.id+'-pre-'+i);
    });
    if (event.id !== removedPost) for (const [flag,value] of Object.entries(event.post)) state.set(flag,value);
  }
  return supported;
}
const prefixes = [];
function ratePrefixes(order, events, scenes, reading) {
  const byScene = new Map();
  for (const inference of reading.inferences) {
    const anchor = reading.observations[inference.anchor];
    if (!anchor.readerVisible) continue;
    if (!byScene.has(anchor.source.sceneId)) byScene.set(anchor.source.sceneId, []);
    byScene.get(anchor.source.sceneId).push([inference, anchor.fact]);
  }
  const open = new Set(), inferred = new Set();
  for (let index = 0; index < scenes.length; index++) {
    const scene = scenes[index], event = events[order[index]-1];
    for (const question of event.raises) open.add(question);
    for (const question of event.resolves) open.delete(question);
    for (const [row, fact] of byScene.get(scene.id) ?? []) {
      const key = JSON.stringify([fact.thread, [fact.actor,fact.counterpart].sort()]);
      if (row.kind === 'curiosity' || row.kind === 'anticipation') inferred.add(key);
      if (row.kind === 'expectation' && ['established','plausible','abandoned'].includes(row.status)) inferred.delete(key);
    }
    prefixes.push({ label:Number(open.size > 0), reasoning:inferred.size,
      position:1 - index / Math.max(1, scenes.length-1),
      lexical:(scene.text.match(/\?|\b(?:why|whether|wonder|wonders|unknown|unanswered)\b/gi) ?? []).length });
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
  const gold = new Set(graph.edges.filter(e => e.type === 'CAUSES').map(e => edge(e.from,e.to)));
  const scenes = order.map(index => ({ id: graph.events[index-1].id, text: prose[index-1] }));
  const base = { documentId: work.story_id, scenes, configuration: { rules } };
  const raw = analyzeManuscript(base).narrative;
  ratePrefixes(order, graph.events, scenes, raw);
  const predicted = new Set();
  for (const row of raw.inferences.filter(r => ['textual_cause','knowledge_source'].includes(r.kind))) {
    for (const s of row.support) {
      const cause = raw.observations[s].source.sceneId, effect = raw.observations[row.anchor].source.sceneId;
      if (cause !== effect) predicted.add(edge(cause,effect));
    }
  }
  record(endToEnd,predicted,gold);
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
    // Flags are independently supplied observations. No labeled causal edge or question link enters Lens.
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
    if (observations.length) rev = (await session.update(rev,{kind:'annotate',sceneId:event.id,textRevision:1,observations})).revision;
  }
  await complete(session, rev);
  const [,report] = await session.currentReport(), reading=report.narrative;
  const linked=new Set();
  for (const row of reading.inferences.filter(r => r.kind==='dependency' && r.status==='established')) {
    for (const i of row.support) linked.add(edge(reading.observations[i].source.sceneId,reading.observations[row.anchor].source.sceneId));
  }
  record(assisted,linked,gold);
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
    const surviving = satisfied(graph.events, remove.id);
    record(revisionLoss, lost, new Set([...satisfied(graph.events)].filter(id => !surviving.has(id))));
  }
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
  const predicted=new Set();
  for (const o of report.narrative.observations.filter(o => o.trigger)) {
    const {utf16Start:a,utf16End:b}=o.trigger;
    const match=gold.find(g=>g.a>=a && g.b<=b && !predicted.has(g.id));
    predicted.add(match?.id ?? 'unmatched-'+a+'-'+b);
  }
  record(localization,predicted,new Set(gold.map(g=>g.id)));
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
  const replay = score(), other = score(), adjacency = score();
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
  }
  return {replay,other,adjacency,alignment};
}
let human;
if (humanPlots) {
  human = await evaluateAnnotators(humanPlots);
  Object.assign(results, { sentenceImpactReplay:human.replay, independentSentenceImpact:human.other, adjacentSentenceImpact:human.adjacency });
}
for (const metric of Object.values(results)) {
  metric.precision=metric.tp+metric.fp ? metric.tp/(metric.tp+metric.fp) : null;
  metric.recall=metric.tp+metric.fn ? metric.tp/(metric.tp+metric.fn) : null;
}
results.openQuestions = { prefixes:prefixes.length, positive:prefixes.reduce((n,p) => n+p.label,0),
  auc:Object.fromEntries(['reasoning','position','lexical'].map(key => [key,prefixAuc(key)])) };
if (human) results.sentenceAlignment = human.alignment;
console.log(JSON.stringify(results,null,2));
