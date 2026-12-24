use super::{
    document::{state_key, state_role},
    order::{Order, PROOF_LIMIT, domain},
    typed::{actual, normalize, separate},
    *,
};
use petgraph::{graph::NodeIndex, unionfind::UnionFind};

const MAX_HISTORIES: usize = 64;
const MAX_WORK: usize = 131_072;

#[derive(Default)]
pub(super) struct Assessment {
    pub(super) choice_members: Vec<bool>,
    pub(super) limited: bool,
    pub(super) inferences: Vec<NarrativeInference>,
}

impl Assessment {
    /// True when the search stopped because it ran out of budget. Omitted
    /// observations or relations also leave the assessment limited, but that is
    /// the candidate limit, which has its own diagnostic.
    pub(super) fn budget_exhausted(&self, reading: &NarrativeReading) -> bool {
        self.limited && reading.omitted_observations == 0 && reading.omitted_relations == 0
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Requirement<'a> {
    anchor: u32,
    role: NarrativeRole,
    thread: &'a str,
    assignment: Option<&'a str>,
    value: bool,
    prerequisite: bool,
}

struct Choices {
    owner: Vec<u32>,
    groups: BTreeMap<u32, Vec<usize>>,
    relations: BTreeMap<u32, Vec<u32>>,
}

impl Choices {
    fn new(n: usize, alternatives: &[(usize, &NarrativeRelation)]) -> Self {
        let mut owner: Vec<_> = (0..n as u32).collect();
        let mut groups = BTreeMap::<_, Vec<_>>::new();
        let mut relations = BTreeMap::<_, Vec<_>>::new();
        if !alternatives.is_empty() {
            let mut connected = UnionFind::new(n);
            for (_, r) in alternatives {
                connected.union(r.from, r.to);
            }
            for i in 0..n {
                let root = connected.find_mut(i as u32);
                groups.entry(root).or_default().push(i);
            }
            groups.retain(|_, members| members.len() > 1);
            for members in groups.values() {
                for &i in members {
                    owner[i] = members[0] as u32;
                }
            }
            for &(i, r) in alternatives {
                relations
                    .entry(owner[r.from as usize])
                    .or_default()
                    .push(i as u32);
            }
        }
        Self {
            owner,
            groups,
            relations,
        }
    }

    fn count(&self) -> Option<usize> {
        self.groups.values().try_fold(1usize, |count, variants| {
            count
                .checked_mul(variants.len())
                .filter(|&n| n <= MAX_HISTORIES)
        })
    }

    fn select(&self, mut branch: usize, selected: &mut [bool]) {
        for choices in self.groups.values() {
            let active = branch % choices.len();
            branch /= choices.len();
            for (j, &i) in choices.iter().enumerate() {
                selected[i] = j == active;
            }
        }
    }

    fn justify(&self, proof: &mut NarrativeProof) {
        for &i in &proof.observations {
            if let Some(relations) = self.relations.get(&self.owner[i as usize]) {
                proof.relations.extend(relations);
            }
        }
    }
}

pub(super) fn relevant(role: NarrativeRole) -> bool {
    matches!(
        role,
        NarrativeRole::Access | NarrativeRole::Custody | NarrativeRole::Presence
    )
}

fn exclusive(a: &NarrativeFact, b: &NarrativeFact) -> bool {
    a.value
        && b.value
        && matches!(a.role, NarrativeRole::Presence | NarrativeRole::Custody)
        && a.role == b.role
        && a.actor == b.actor
        && a.counterpart.is_some()
        && b.counterpart.is_some()
        && a.counterpart != b.counterpart
}

fn requirements(o: &NarrativeObservation) -> impl Iterator<Item = (&NarrativeFact, bool)> {
    std::iter::once((&o.fact, false))
        .chain(o.premises.iter().filter_map(|p| {
            matches!(
                p.relation,
                DependencyKind::Prerequisite | DependencyKind::Enables
            )
            .then_some((&p.fact, true))
        }))
        .filter(|(f, _)| relevant(f.role))
}

struct World<'a> {
    observations: &'a [Arc<NarrativeObservation>],
    units: &'a [[usize; 2]],
    placed: Vec<bool>,
    order: Order<'a>,
    transitions: BTreeMap<document::FactKey<'a>, Vec<Transition>>,
}

#[derive(Clone, Copy)]
struct Transition {
    at: u32,
    value: bool,
    ended: bool,
}

impl<'a> World<'a> {
    fn new(
        reading: &'a NarrativeReading,
        units: &'a [[usize; 2]],
        selected: &[bool],
        remaining: usize,
        stop: &'a dyn Fn() -> bool,
    ) -> Self {
        let observations = &reading.observations;
        let mut placed: Vec<_> = observations
            .iter()
            .zip(selected)
            .map(|(o, &enabled)| {
                enabled
                    && o.semantics.as_ref().is_some_and(|s| actual(&s.scope))
                    && (o.fact.value || state_role(o.fact.role))
            })
            .collect();
        for r in &reading.relations {
            if r.kind == NarrativeRelationKind::Content && selected[r.from as usize] {
                placed[r.to as usize] = false;
            }
        }
        let mut transitions = BTreeMap::<_, Vec<_>>::new();
        for (i, o) in observations.iter().enumerate().filter(|(i, _)| placed[*i]) {
            if let Some(old) = o.semantics.as_ref().and_then(|s| s.replaces.as_ref()) {
                let key = state_key(&o.fact);
                if relevant(o.fact.role) {
                    transitions.entry(key).or_default().push(Transition {
                        at: i as u32,
                        value: o.fact.value,
                        ended: false,
                    });
                }
                if relevant(old.role) && state_key(old) != key {
                    transitions
                        .entry(state_key(old))
                        .or_default()
                        .push(Transition {
                            at: i as u32,
                            value: !old.value,
                            ended: true,
                        });
                }
            }
        }
        let order = Order::with_limit(
            observations,
            &reading.relations,
            &placed,
            Some(selected),
            remaining,
            stop,
        );
        Self {
            observations,
            units,
            placed,
            order,
            transitions,
        }
    }

    fn covers(&mut self, source: u32, target: u32) -> bool {
        let a = &self.observations[source as usize];
        let b = &self.observations[target as usize];
        self.placed[source as usize]
            && self.placed[target as usize]
            && relevant(a.fact.role)
            && domain(a) == domain(b)
            && separate(self.observations, self.units, source, target)
            && !self.order.contested(source)
            && !self.order.contested(target)
            && self.order.before(target, source).is_none()
            && (a
                .interval
                .as_ref()
                .is_none_or(|t| t.valid_through.is_none())
                || self.order.ends_before(a, false, source, target).is_none())
    }

    fn restored(&mut self, source: u32, target: u32, need: &NarrativeFact) -> bool {
        let Some(events) = self.transitions.get(&state_key(need)) else {
            return false;
        };
        let target_node = NodeIndex::new(target as usize);
        let lane = domain(&self.observations[source as usize]);
        events.iter().filter(|r| r.value == need.value).any(|r| {
            let changed = &self.observations[r.at as usize];
            self.order.visit()
                && r.at != target
                && domain(changed) == lane
                && self.order.before(source, r.at).is_some()
                && self
                    .order
                    .no_later(NodeIndex::new(r.at as usize), target_node)
                    .is_some()
                && (r.ended
                    || changed
                        .interval
                        .as_ref()
                        .is_none_or(|t| t.valid_through.is_none())
                    || self
                        .order
                        .ends_before(changed, false, r.at, target)
                        .is_none())
                && !events
                    .iter()
                    .filter(|x| x.value != need.value && x.at != target)
                    .any(|x| {
                        self.order.visit()
                            && domain(&self.observations[x.at as usize]) == lane
                            && self.order.before(r.at, x.at).is_some()
                            && self
                                .order
                                .no_later(NodeIndex::new(x.at as usize), target_node)
                                .is_some()
                    })
        })
    }
}

pub(super) fn derive(
    reading: &NarrativeReading,
    units: &[[usize; 2]],
    stop: &dyn Fn() -> bool,
) -> Result<Assessment> {
    derive_bounded(reading, units, MAX_WORK, stop)
}

fn derive_bounded(
    reading: &NarrativeReading,
    units: &[[usize; 2]],
    work_limit: usize,
    stop: &dyn Fn() -> bool,
) -> Result<Assessment> {
    use NarrativeRelationKind::*;
    let mut alternatives = Vec::new();
    let mut durations = Vec::new();
    let mut correspondences = BTreeMap::new();
    let mut exclusivities = BTreeMap::new();
    for (i, r) in reading.relations.iter().enumerate() {
        match r.kind {
            Alternative => alternatives.push((i, r)),
            During => durations.push((i, r)),
            Correspondence => {
                correspondences.entry((r.from, r.to)).or_insert(i as u32);
            }
            Exclusive => {
                exclusivities.entry((r.from, r.to)).or_insert(i as u32);
            }
            Before | Overlap | Cause | Enables | Prevents | Prerequisite | Condition | Content
            | Purpose => {}
        }
    }
    let mut assessment = Assessment::default();
    if !alternatives.is_empty() {
        assessment.choice_members = vec![false; reading.observations.len()];
        for (_, r) in &alternatives {
            assessment.choice_members[r.from as usize] = true;
            assessment.choice_members[r.to as usize] = true;
        }
    }
    if durations.is_empty() {
        return Ok(assessment);
    }
    let obs = &reading.observations;
    let choices = Choices::new(obs.len(), &alternatives);
    let targets = durations
        .iter()
        .map(|(_, r)| choices.owner[r.to as usize])
        .collect::<BTreeSet<_>>();
    if reading.omitted_observations != 0 || reading.omitted_relations != 0 {
        assessment.limited = true;
    }
    let mut common = BTreeMap::<Requirement<'_>, NarrativeProof>::new();
    if let Some(count) = choices.count().filter(|_| !assessment.limited) {
        let mut selected = vec![true; obs.len()];
        let mut remaining = work_limit;
        let setup_cost = obs.len() + reading.relations.len();
        for branch in 0..count {
            if stop() {
                return Err(super::super::context::interrupted());
            }
            if remaining <= setup_cost {
                assessment.limited = true;
                break;
            }
            remaining -= setup_cost;
            choices.select(branch, &mut selected);
            let mut world = World::new(reading, units, &selected, remaining, stop);
            let mut witnessed = BTreeMap::new();
            for &(i, r) in &durations {
                if !world.order.visit() {
                    break;
                }
                let prior = &obs[r.from as usize].fact;
                let action = &obs[r.to as usize];
                let correspondence = correspondences
                    .get(&(r.from, r.to))
                    .filter(|_| requirements(action).count() == 1);
                let exclusion = exclusivities
                    .get(&(r.from, r.to))
                    .filter(|_| requirements(action).count() == 1);
                for (need, prerequisite) in requirements(action) {
                    let requirement = Requirement {
                        anchor: choices.owner[r.to as usize],
                        role: need.role,
                        thread: &need.thread,
                        assignment: need.counterpart.as_deref(),
                        value: need.value,
                        prerequisite,
                    };
                    let opposite = (state_key(prior) == state_key(need)
                        || (prior.role == need.role && correspondence.is_some()))
                        && prior.value != need.value;
                    let disjoint = exclusion.is_some() && exclusive(prior, need);
                    if (branch == 0 || common.contains_key(&requirement))
                        && !witnessed.contains_key(&requirement)
                        && (opposite || disjoint)
                        && world.covers(r.from, r.to)
                        && !world.restored(r.from, r.to, need)
                    {
                        witnessed.insert(
                            requirement,
                            NarrativeProof {
                                observations: vec![r.from, r.to],
                                relations: std::iter::once(i as u32)
                                    .chain(
                                        if disjoint { exclusion } else { correspondence }.copied(),
                                    )
                                    .collect(),
                            },
                        );
                    }
                }
            }
            if world.order.limited {
                assessment.limited = true;
                break;
            }
            remaining -= world.order.work();
            if branch == 0 {
                common = witnessed;
            } else {
                common.retain(|key, proof| {
                    if let Some(other) = witnessed.remove(key) {
                        proof.observations.extend(other.observations);
                        proof.relations.extend(other.relations);
                        normalize(proof, key.anchor);
                        true
                    } else {
                        false
                    }
                });
            }
            if common.is_empty() {
                break;
            }
        }
    } else {
        assessment.limited = true;
    }
    if stop() {
        return Err(super::super::context::interrupted());
    }
    if !assessment.limited {
        for (key, mut proof) in common {
            proof.observations.push(key.anchor);
            choices.justify(&mut proof);
            normalize(&mut proof, key.anchor);
            if proof.observations.len() + proof.relations.len() > PROOF_LIMIT {
                assessment.limited = true;
                break;
            }
            let condition = if key.value { "to hold" } else { "to be false" };
            let mut explanation = if key.prerequisite {
                format!(
                    "The action requires “{}” {condition}. The cited state rules out that prerequisite at the point of use in every recorded reading.",
                    key.thread
                )
            } else {
                let condition = if key.value { "holds" } else { "is false" };
                format!(
                    "The passage asserts that “{}” {condition}. The cited state makes the opposite commitment at the same story time in every recorded reading.",
                    key.thread
                )
            };
            if proof
                .relations
                .iter()
                .any(|&i| reading.relations[i as usize].kind == Correspondence)
            {
                explanation.push_str(
                    " This depends on the inferred correspondence between the cited descriptions.",
                );
            }
            if proof
                .relations
                .iter()
                .any(|&i| reading.relations[i as usize].kind == Exclusive)
            {
                explanation.push_str(
                    " The cited assignments are mutually exclusive for the same referent.",
                );
            }
            assessment.inferences.push(inference(
                key.anchor,
                SupportStatus::Contradicted,
                explanation,
                Some(proof),
            ));
        }
    }
    if assessment.limited {
        assessment.inferences.clear();
    }
    let decided: BTreeSet<_> = assessment.inferences.iter().map(|r| r.anchor).collect();
    for anchor in targets.difference(&decided) {
        let (status, explanation) = if assessment.limited {
            (
                SupportStatus::Unassessed,
                if reading.omitted_observations != 0 || reading.omitted_relations != 0 {
                    "Observations or relations beyond the candidate limit were omitted, so this was not assessed."
                } else {
                    "The number of readings or the supporting evidence exceeds the assessment budget."
                },
            )
        } else {
            (
                SupportStatus::Unresolved,
                "At least one recorded reading leaves the state or prerequisite compatible with the available evidence.",
            )
        };
        assessment
            .inferences
            .push(inference(*anchor, status, explanation.into(), None));
    }
    Ok(assessment)
}

fn inference(
    anchor: u32,
    status: SupportStatus,
    explanation: String,
    proof: Option<NarrativeProof>,
) -> NarrativeInference {
    NarrativeInference {
        kind: InferenceKind::HistoryConflict,
        anchor,
        status,
        support: Vec::new(),
        support_groups: Vec::new(),
        conflict: proof
            .as_ref()
            .map_or_else(Vec::new, |p| p.observations.clone()),
        explanation: fit_explanation(explanation),
        premise: None,
        connective: None,
        relation: None,
        proofs: Vec::new(),
        counterproofs: proof.into_iter().collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manuscript::{Evidence, EvidenceRole};
    use std::cell::Cell;

    #[test]
    fn history_limit_requires_every_choice() {
        for (size, expected) in [
            (MAX_HISTORIES - 1, Some(MAX_HISTORIES - 1)),
            (MAX_HISTORIES, Some(MAX_HISTORIES)),
            (MAX_HISTORIES + 1, None),
        ] {
            let choices = Choices {
                owner: vec![0; size],
                groups: BTreeMap::from([(0, (0..size).collect())]),
                relations: BTreeMap::new(),
            };
            assert_eq!(choices.count(), expected);
        }
    }

    #[test]
    fn disjoint_choices_form_a_product_and_incomplete_search_cannot_certify_conflict() {
        let mut reading = NarrativeReading::default();
        let mut add_state = |scene: &str, value: bool, scope: AssertionScope| {
            reading.observations.push(Arc::new(NarrativeObservation {
                id: format!("witness {}", reading.observations.len()),
                origin: ObservationOrigin::Document,
                trigger: None,
                reader_visible: true,
                source: Evidence::new("book", scene, "source", 0, 6, EvidenceRole::Primary)
                    .unwrap(),
                fact: NarrativeFact {
                    role: NarrativeRole::Presence,
                    thread: "at the harbor".into(),
                    actor: Some("marisol".into()),
                    counterpart: None,
                    value,
                },
                interval: None,
                premises: vec![],
                semantics: Some(Box::new(StatementSemantics {
                    scope,
                    replaces: None,
                })),
            }));
        };
        let actual = AssertionScope::Narrated { viewpoint: None };
        add_state("port", false, actual.clone());
        add_state("port", false, actual.clone());
        add_state("mainland", false, actual.clone());
        add_state("mainland", false, AssertionScope::Possible);
        add_state("arrival", true, actual);
        let mut relation = |from, to, kind| {
            reading.relations.push(NarrativeRelation {
                id: format!("{from}/{to}"),
                from,
                to,
                kind,
                cue: Evidence::new("book", "arrival", "clock", 0, 5, EvidenceRole::Context)
                    .unwrap(),
            });
        };
        use NarrativeRelationKind::{Alternative, During};
        relation(0, 1, Alternative);
        relation(2, 3, Alternative);
        for from in 0..4 {
            relation(from, 4, During);
        }
        let units = [[0, 6]; 5];
        let status = |assessment: Assessment| assessment.inferences[0].status;
        assert_eq!(
            status(derive(&reading, &units, &|| false).unwrap()),
            SupportStatus::Contradicted
        );
        let probes = Cell::new(0);
        let stop = || {
            probes.set(probes.get() + 1);
            probes.get() == 2
        };
        assert!(derive(&reading, &units, &stop).is_err());
        assert_eq!(
            status(derive_bounded(&reading, &units, 30, &|| false).unwrap()),
            SupportStatus::Unassessed
        );
        assert!(
            derive_bounded(&reading, &units, 30, &|| false)
                .unwrap()
                .budget_exhausted(&reading)
        );

        reading.omitted_observations = 1;
        let omitted = derive(&reading, &units, &|| false).unwrap();
        assert!(omitted.limited);
        assert!(!omitted.budget_exhausted(&reading));
        reading.omitted_observations = 0;

        Arc::make_mut(&mut reading.observations[1])
            .semantics
            .as_mut()
            .unwrap()
            .scope = AssertionScope::Possible;
        assert_eq!(
            status(derive(&reading, &units, &|| false).unwrap()),
            SupportStatus::Unresolved
        );
    }
}
