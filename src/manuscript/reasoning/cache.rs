use super::super::{Finding, Intention};
use super::*;
use petgraph::unionfind::UnionFind;

#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Thread<'a> {
    Shared(&'a str),
    State(&'a str, &'a str, Option<&'a str>),
    Event(&'a str, Option<&'a str>, Option<&'a str>),
    Expectation(&'a str, (Option<&'a str>, Option<&'a str>)),
}

impl<'a> From<&'a NarrativeFact> for Thread<'a> {
    fn from(f: &'a NarrativeFact) -> Self {
        use NarrativeRole::*;
        let a = f.actor.as_deref();
        let b = f.counterpart.as_deref();
        match (f.role, a) {
            (Truth, Some(actor)) => Self::State(&f.thread, actor, b),
            (Event, _) => Self::Event(&f.thread, a, b),
            (
                Relationship | Setup | Question | Signal | Misdirection | Trigger | Payoff
                | Reversal | Abandonment,
                _,
            ) => Self::Expectation(&f.thread, inference::pair(a, b)),
            _ => Self::Shared(&f.thread),
        }
    }
}

#[derive(Debug)]
struct Component {
    frame: [u8; 32],
    reading: NarrativeReading,
    findings: Vec<Finding>,
    bytes: usize,
}

#[derive(Default, Debug)]
pub(crate) struct ReasoningCache {
    components: BTreeMap<String, Component>,
    pub(super) budget: usize,
    pub(crate) bytes: usize,
    pub(crate) evaluated: usize,
}

impl ReasoningCache {
    pub(crate) fn budget(&mut self, bytes: usize) {
        self.budget = bytes;
        while self.bytes > bytes {
            self.bytes -= self
                .components
                .pop_first()
                .expect("charged inference component")
                .1
                .bytes;
        }
    }

    pub(super) fn analyze(
        &mut self,
        m: &Manuscript,
        reading: &mut NarrativeReading,
        stop: &dyn Fn() -> bool,
        emit: &mut dyn FnMut(Finding),
    ) -> Result<()> {
        self.evaluated = 0;
        let obs = &reading.observations;
        if obs.is_empty() {
            self.components.clear();
            self.bytes = 0;
            return Ok(());
        }
        let scenes = m
            .scenes
            .iter()
            .enumerate()
            .map(|(i, s)| (s.id.as_str(), i))
            .collect::<BTreeMap<_, _>>();
        let spans = inference::clocks(m, obs, &scenes);
        let mut union = UnionFind::new(obs.len());
        let mut topics = BTreeMap::new();
        let mut pairs = BTreeMap::new();
        let mut previous_occurrence: Option<usize> = None;
        let mut connectives = BTreeMap::new();
        for (i, o) in obs.iter().enumerate() {
            if i % 128 == 0 && stop() {
                return Err(super::super::context::interrupted());
            }
            if i > 0 && obs[i - 1].source.scene_id == o.source.scene_id {
                union.union(i - 1, i);
            }
            if inference::occurrence(o) {
                if let Some(j) = previous_occurrence {
                    let prior: &NarrativeObservation = &obs[j];
                    if let Some(link) = inference::connective(m, &scenes, prior, o) {
                        connectives.insert(i, link.text);
                        union.union(j, i);
                    }
                }
                previous_occurrence = Some(i);
            }
            for fact in std::iter::once(&o.fact).chain(o.premises.iter().map(|p| &p.fact)) {
                if let Some(j) = topics.insert(Thread::from(fact), i) {
                    union.union(i, j);
                }
            }
            if o.fact.role == NarrativeRole::Event
                && o.fact.thread == "death"
                && o.fact.value
                && let Some(a) = o.fact.actor.as_deref()
                && let Some(j) = topics.insert(Thread::State("alive", a, None), i)
            {
                union.union(i, j);
            }
            if o.fact.role == NarrativeRole::Relationship
                || o.fact.role == NarrativeRole::Event && o.fact.thread == "duel"
            {
                let a = &o.fact.actor;
                let b = &o.fact.counterpart;
                if let Some(j) = pairs.insert((a.min(b), a.max(b)), i) {
                    union.union(i, j);
                }
            }
        }
        let mut groups = BTreeMap::<usize, Vec<usize>>::new();
        for i in 0..obs.len() {
            groups.entry(union.find_mut(i)).or_default().push(i);
        }
        let mut next = BTreeMap::new();
        let mut bytes = 0;
        let open = m
            .scenes
            .last()
            .is_some_and(|s| s.intentions.contains(&Intention::OpenEnding));
        for group in groups.into_values() {
            if stop() {
                return Err(super::super::context::interrupted());
            }
            let name = &obs[group[0]].id;
            let mut digest = Sha256::new();
            digest.update([u8::from(open), u8::from(reading.omitted_observations != 0)]);
            for &i in &group {
                spans[i].identify(&mut digest);
                let connective = connectives.get(&i).copied().unwrap_or("");
                digest.update([connective.len() as u8]);
                digest.update(connective.as_bytes());
                let intentions = &m.scenes[scenes[obs[i].source.scene_id.as_str()]].intentions;
                digest.update([
                    u8::from(intentions.contains(&Intention::OpenEnding)),
                    u8::from(intentions.contains(&Intention::Supernatural)),
                ]);
            }
            let frame: [u8; 32] = digest.finalize().into();
            let hit = self.components.get(name).is_some_and(|c| {
                c.frame == frame
                    && c.reading.observations.len() == group.len()
                    && c.reading.observations.iter().zip(&group).all(|(old, &i)| {
                        Arc::ptr_eq(old, &obs[i]) || old.same_input(&obs[i], !c.findings.is_empty())
                    })
            });
            let component = if hit {
                let c = self
                    .components
                    .remove(name)
                    .expect("located inference component");
                self.bytes -= c.bytes;
                c
            } else {
                let mut local = NarrativeReading {
                    observations: group.iter().map(|&i| Arc::clone(&obs[i])).collect(),
                    omitted_observations: reading.omitted_observations,
                    ..Default::default()
                };
                let mut findings = Vec::new();
                inference::derive(
                    m,
                    &mut local,
                    &scenes,
                    group.iter().map(|&i| spans[i]).collect(),
                    stop,
                    &mut |f| findings.push(f),
                )?;
                self.evaluated += group.len();
                let charge = local
                    .observations
                    .iter()
                    .map(|o| o.heap_bytes() + size_of::<Arc<NarrativeObservation>>())
                    .sum::<usize>()
                    + local
                        .inferences
                        .iter()
                        .map(|r| {
                            size_of::<NarrativeInference>()
                                + r.explanation.capacity()
                                + r.support_groups.capacity()
                                + (r.support.capacity() + r.conflict.capacity()) * 4
                                + r.connective
                                    .as_ref()
                                    .map_or(0, finding::evidence_heap_bytes)
                        })
                        .sum::<usize>()
                    + local
                        .progression
                        .iter()
                        .map(|(s, v)| s.len() + v.capacity() * 4 + 96)
                        .sum::<usize>()
                    + findings
                        .iter()
                        .map(|f| size_of::<Finding>() + finding::finding_heap_bytes(f))
                        .sum::<usize>()
                    + 256;
                Component {
                    frame,
                    reading: local,
                    findings,
                    bytes: charge,
                }
            };
            for f in &component.findings {
                emit(f.clone());
            }
            reading
                .inferences
                .extend(component.reading.inferences.iter().cloned().map(|mut r| {
                    r.anchor = group[r.anchor as usize] as u32;
                    for i in r.support.iter_mut().chain(&mut r.conflict) {
                        *i = group[*i as usize] as u32;
                    }
                    r
                }));
            for (s, v) in &component.reading.progression {
                reading.progression.insert(
                    s.clone(),
                    v.iter().map(|&i| group[i as usize] as u32).collect(),
                );
            }
            if component.bytes <= self.budget.saturating_sub(bytes) {
                bytes += component.bytes;
                next.insert(name.clone(), component);
            }
        }
        self.components = next;
        self.bytes = bytes;
        inference::retrospectives(obs, &mut reading.inferences, &spans);
        reading
            .inferences
            .sort_by_key(|r| (r.anchor, r.kind, r.premise));
        Ok(())
    }
}
