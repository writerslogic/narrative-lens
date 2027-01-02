use super::super::{Finding, Intention};
use super::*;
use petgraph::unionfind::UnionFind;

#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Thread<'a> {
    Fact(document::FactKey<'a>),
    Account(&'a str, &'a str),
    Shared(NarrativeRole, &'a str),
    Expectation(&'a str, (Option<&'a str>, Option<&'a str>)),
}

impl<'a> From<&'a NarrativeFact> for Thread<'a> {
    fn from(f: &'a NarrativeFact) -> Self {
        use NarrativeRole::*;
        let a = f.actor.as_deref();
        let b = f.counterpart.as_deref();
        match (f.role, a) {
            (Knowledge | Belief | Forget | Intention | Decision | Conceal, Some(actor)) => {
                Self::Account(&f.thread, actor)
            }
            (Tell | Theme, _) => Self::Shared(f.role, &f.thread),
            (
                Relationship | Setup | Question | Signal | Misdirection | Trigger | Payoff
                | Reversal | Abandonment,
                _,
            ) => Self::Expectation(&f.thread, inference::pair(a, b)),
            _ => Self::Fact((f.role, &f.thread, a, b)),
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

#[derive(Clone, Default, Debug)]
pub(crate) struct ReasoningCache {
    components: BTreeMap<String, Arc<Component>>,
    pub(super) budget: usize,
    pub(crate) bytes: usize,
    pub(crate) evaluated: usize,
    pub(in crate::manuscript) elapsed: Option<std::time::Duration>,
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
        local: &[super::super::semantic::SceneData<'_>],
        reading: &mut NarrativeReading,
        contexts: Option<&document::RelationContexts>,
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
        let mut typed_topics = BTreeMap::new();
        let mut pairs = BTreeMap::new();
        let mut previous_occurrence: Option<usize> = None;
        let mut previous_legacy: Option<usize> = None;
        let mut connectives = BTreeMap::new();
        for (i, o) in obs.iter().enumerate() {
            if i % 128 == 0 && stop() {
                return Err(super::super::context::interrupted());
            }
            if o.semantics.is_some() {
                for key in typed::keys(o) {
                    if let Some(j) = typed_topics.insert(key, i) {
                        union.union(i, j);
                    }
                }
                continue;
            }
            if let Some(j) = previous_legacy
                && obs[j].source.scene_id == o.source.scene_id
            {
                union.union(j, i);
            }
            previous_legacy = Some(i);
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
            let mut connect = |thread| {
                if let Some(j) = topics.insert(thread, i) {
                    union.union(i, j);
                }
            };
            for fact in std::iter::once(&o.fact).chain(o.premises.iter().map(|p| &p.fact)) {
                connect(Thread::from(fact));
            }
            if o.fact.role == NarrativeRole::Tell {
                for party in o.fact.actor.iter().chain(&o.fact.counterpart) {
                    connect(Thread::Account(&o.fact.thread, party));
                }
            }
            if o.fact.role == NarrativeRole::Event
                && o.fact.thread == "death"
                && o.fact.value
                && let Some(a) = o.fact.actor.as_deref()
            {
                connect(Thread::Fact((NarrativeRole::Truth, "alive", Some(a), None)));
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
        // A world account can be disclosed after a belief but precede it in story time.
        for (i, o) in obs.iter().enumerate() {
            if o.semantics.is_none()
                && matches!(
                    o.fact.role,
                    NarrativeRole::Knowledge | NarrativeRole::Belief
                )
            {
                for role in [NarrativeRole::Truth, NarrativeRole::Assertion] {
                    let key = Thread::Fact((role, &o.fact.thread, None, None));
                    if let Some(&j) = topics.get(&key) {
                        union.union(i, j);
                    }
                }
            }
        }
        for r in &reading.relations {
            union.union(r.from as usize, r.to as usize);
        }
        let mut groups = BTreeMap::<usize, Vec<usize>>::new();
        let mut local_indices = vec![0; obs.len()];
        for i in 0..obs.len() {
            let group = groups.entry(union.find_mut(i)).or_default();
            local_indices[i] = group.len() as u32;
            group.push(i);
        }
        let mut relations = BTreeMap::<usize, Vec<usize>>::new();
        for (j, row) in reading.relations.iter().enumerate() {
            relations
                .entry(union.find_mut(row.from as usize))
                .or_default()
                .push(j);
        }
        let mut next = BTreeMap::new();
        let mut bytes = 0;
        let open = m
            .scenes
            .last()
            .is_some_and(|s| s.intentions.contains(&Intention::OpenEnding));
        for (component_id, group) in groups {
            if stop() {
                return Err(super::super::context::interrupted());
            }
            let name = &obs[group[0]].id;
            let typed = obs[group[0]].semantics.is_some();
            let relation_indices = relations.get(&component_id).map_or(&[][..], Vec::as_slice);
            let component_relations = relation_indices
                .iter()
                .map(|&j| {
                    let row = &reading.relations[j];
                    NarrativeRelation {
                        from: local_indices[row.from as usize],
                        to: local_indices[row.to as usize],
                        ..row.clone()
                    }
                })
                .collect::<Vec<_>>();
            let mut digest = Sha256::new();
            digest.update([
                u8::from(reading.omitted_observations != 0),
                u8::from(typed && reading.omitted_relations != 0),
            ]);
            if let Some(contexts) = contexts {
                for relation in &component_relations {
                    if obs[group[relation.from as usize]]
                        .id
                        .starts_with("continuity/")
                        && let Some(extra) = contexts.get(&relation.id)
                    {
                        digest.update(relation.id.len().to_le_bytes());
                        digest.update(relation.id.as_bytes());
                        digest.update(extra.len().to_le_bytes());
                        for source in extra {
                            for endpoint in [source.range.byte_start, source.range.byte_end] {
                                digest.update(endpoint.to_le_bytes());
                            }
                            for endpoint in [source.range.utf16_start, source.range.utf16_end] {
                                digest.update(endpoint.to_le_bytes());
                            }
                            let before = source.context.as_ref().map_or("", |c| c.before.as_str());
                            let after = source.context.as_ref().map_or("", |c| c.after.as_str());
                            for text in [source.scene_id.as_str(), &source.quote, before, after] {
                                digest.update(text.len().to_le_bytes());
                                digest.update(text.as_bytes());
                            }
                        }
                    }
                }
            }
            let mut source_units = Vec::new();
            if typed {
                for &i in &group {
                    let source = &obs[i].source;
                    let sentences = &local[scenes[source.scene_id.as_str()]].0.sentences;
                    let range = &source.range;
                    let unit = [
                        sentences.partition_point(|&(_, end)| end <= range.byte_start),
                        sentences.partition_point(|&(start, _)| start < range.byte_end),
                    ];
                    for endpoint in unit {
                        digest.update(endpoint.to_le_bytes());
                    }
                    source_units.push(unit);
                }
            } else {
                for &i in &group {
                    spans[i].identify(&mut digest);
                    let connective = connectives.get(&i).copied().unwrap_or("");
                    digest.update([connective.len() as u8]);
                    digest.update(connective.as_bytes());
                    let o = &obs[i];
                    let intentions = &m.scenes[scenes[o.source.scene_id.as_str()]].intentions;
                    let promise = o.reader_visible
                        && matches!(o.fact.role, NarrativeRole::Setup | NarrativeRole::Question);
                    digest.update([
                        u8::from(promise && (open || intentions.contains(&Intention::OpenEnding))),
                        u8::from(intentions.contains(&Intention::Supernatural)),
                    ]);
                }
            }
            let frame: [u8; 32] = digest.finalize().into();
            let hit = self.components.get(name).is_some_and(|c| {
                c.frame == frame
                    && c.reading.relations == component_relations
                    && c.reading.observations.len() == group.len()
                    && c.reading.observations.iter().zip(&group).all(|(old, &i)| {
                        Arc::ptr_eq(old, &obs[i]) || old.same_input(&obs[i], !c.findings.is_empty())
                    })
            });
            let component = if hit {
                Arc::clone(&self.components[name])
            } else {
                let mut local = NarrativeReading {
                    observations: group.iter().map(|&i| Arc::clone(&obs[i])).collect(),
                    omitted_observations: reading.omitted_observations,
                    omitted_relations: reading.omitted_relations,
                    relations: component_relations,
                    ..Default::default()
                };
                let mut findings = Vec::new();
                if typed {
                    typed::derive(m, &mut local, &source_units, contexts, stop, &mut |f| {
                        findings.push(f)
                    })?;
                } else {
                    inference::derive(
                        m,
                        &mut local,
                        &scenes,
                        group.iter().map(|&i| spans[i]).collect(),
                        stop,
                        &mut |f| findings.push(f),
                    )?;
                }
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
                                + r.proofs
                                    .iter()
                                    .chain(&r.counterproofs)
                                    .map(NarrativeProof::bytes)
                                    .sum::<usize>()
                                + r.connective
                                    .as_ref()
                                    .map_or(0, finding::evidence_heap_bytes)
                        })
                        .sum::<usize>()
                    + local
                        .relations
                        .iter()
                        .map(NarrativeRelation::bytes)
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
                Arc::new(Component {
                    frame,
                    reading: local,
                    findings,
                    bytes: charge,
                })
            };
            for f in &component.findings {
                emit(f.clone());
            }
            reading.reasoning_limited |= component.reading.reasoning_limited;
            reading
                .inferences
                .extend(component.reading.inferences.iter().cloned().map(|mut r| {
                    r.anchor = group[r.anchor as usize] as u32;
                    for i in r.support.iter_mut().chain(&mut r.conflict) {
                        *i = group[*i as usize] as u32;
                    }
                    r.relation = r.relation.map(|i| relation_indices[i as usize] as u32);
                    for proof in r.proofs.iter_mut().chain(&mut r.counterproofs) {
                        for i in &mut proof.observations {
                            *i = group[*i as usize] as u32;
                        }
                        for i in &mut proof.relations {
                            *i = relation_indices[*i as usize] as u32;
                        }
                    }
                    r
                }));
            for (s, v) in &component.reading.progression {
                reading
                    .progression
                    .entry(s.clone())
                    .or_default()
                    .extend(v.iter().map(|&i| group[i as usize] as u32));
            }
            if component.bytes <= self.budget.saturating_sub(bytes) {
                bytes += component.bytes;
                next.insert(name.clone(), component);
            }
        }
        self.components = next;
        self.bytes = bytes;
        inference::retrospectives(obs, &mut reading.inferences, &spans);
        for v in reading.progression.values_mut() {
            v.sort_unstable();
        }
        reading
            .inferences
            .sort_by_key(|r| (r.anchor, r.kind, r.premise, r.relation));
        Ok(())
    }
}
