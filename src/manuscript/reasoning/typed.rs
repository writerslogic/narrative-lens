use super::{
    document::{FactKey, state_key, state_role},
    order::{Order, PROOF_LIMIT, domain},
    *,
};
use crate::manuscript::{Confidence, Finding, Scope, Severity};
use petgraph::graph::NodeIndex;

pub(super) const ALTERNATIVES: usize = 4;

pub(super) fn keys(o: &NarrativeObservation) -> impl Iterator<Item = FactKey<'_>> {
    let semantics = o.semantics.as_ref();
    std::iter::once(&o.fact)
        .chain(o.premises.iter().map(|p| &p.fact))
        .chain(semantics.and_then(|s| s.replaces.as_ref()))
        .map(state_key)
        .chain(semantics.and_then(|s| epistemic(&s.scope, &o.fact)))
        .chain(semantics.and_then(|s| s.replaces.as_ref().and_then(|old| epistemic(&s.scope, old))))
}

fn epistemic<'a>(scope: &'a AssertionScope, fact: &'a NarrativeFact) -> Option<FactKey<'a>> {
    let (role, holder) = match scope {
        AssertionScope::Believed { holder } => (NarrativeRole::Belief, holder),
        AssertionScope::Known { holder } => (NarrativeRole::Knowledge, holder),
        _ => return None,
    };
    Some((role, &fact.thread, Some(holder), fact.actor.as_deref()))
}

pub(super) fn actual(scope: &AssertionScope) -> bool {
    matches!(
        scope,
        AssertionScope::AuthorConfirmed | AssertionScope::Narrated { .. }
    )
}

#[derive(Clone, Copy)]
struct Assignment {
    at: u32,
    value: bool,
    ended: bool,
}

type Tracks<'a> = BTreeMap<FactKey<'a>, Vec<Assignment>>;

pub(super) fn separate(
    obs: &[Arc<NarrativeObservation>],
    units: &[[usize; 2]],
    a: u32,
    b: u32,
) -> bool {
    let (left, right) = (&obs[a as usize], &obs[b as usize]);
    if left.source.scene_id != right.source.scene_id {
        return true;
    }
    if left.source.range.byte_start < right.source.range.byte_end
        && right.source.range.byte_start < left.source.range.byte_end
    {
        return false;
    }
    let transition = [left, right]
        .into_iter()
        .any(|o| o.semantics.as_ref().is_some_and(|s| s.replaces.is_some()));
    let [a0, a1] = units[a as usize];
    let [b0, b1] = units[b as usize];
    !transition || a0 < a1 && b0 < b1 && (a1 <= b0 || b1 <= a0)
}

pub(super) fn normalize(proof: &mut NarrativeProof, anchor: u32) {
    proof.observations.retain(|&i| i != anchor);
    proof.observations.sort_unstable();
    proof.observations.dedup();
    proof.relations.sort_unstable();
    proof.relations.dedup();
}

fn add(target: &mut NarrativeProof, source: &NarrativeProof) {
    target.observations.extend(&source.observations);
    target.relations.extend(&source.relations);
}

struct Judgment {
    status: SupportStatus,
    proofs: Vec<NarrativeProof>,
    counterproofs: Vec<NarrativeProof>,
    uncertain_sources: Vec<u32>,
}

impl Judgment {
    fn new(status: SupportStatus) -> Self {
        Self {
            status,
            proofs: vec![],
            counterproofs: vec![],
            uncertain_sources: vec![],
        }
    }

    fn decisive(status: SupportStatus, proofs: Vec<NarrativeProof>) -> Self {
        let mut result = Self::new(status);
        if status == SupportStatus::Contradicted {
            result.counterproofs = proofs;
        } else {
            result.proofs = proofs;
        }
        result
    }
}

struct Timed {
    assignment: Assignment,
    proof: NarrativeProof,
    active: bool,
    guaranteed_active: bool,
}

fn guaranteed(o: &NarrativeObservation, ended: bool) -> Option<(&str, &str)> {
    let t = o.interval.as_ref()?;
    if !ended && let Some(end) = &t.valid_through {
        return Some((&t.latest, end));
    }
    (t.earliest == t.latest).then_some((t.latest.as_str(), t.latest.as_str()))
}

fn candidates<'a>(
    tracks: &'a Tracks<'_>,
    observations: &'a [Arc<NarrativeObservation>],
    units: &'a [[usize; 2]],
    fact: &'a NarrativeFact,
    anchor: u32,
) -> impl Iterator<Item = Assignment> + 'a {
    let current = &observations[anchor as usize];
    tracks
        .get(&state_key(fact))
        .into_iter()
        .flatten()
        .copied()
        .filter(move |a| {
            let prior = &observations[a.at as usize];
            a.at != anchor
                && domain(prior) == domain(current)
                && separate(observations, units, a.at, anchor)
        })
}

fn prior<'a>(
    tracks: &Tracks<'a>,
    obs: &'a [Arc<NarrativeObservation>],
    units: &[[usize; 2]],
    order: &mut Order<'a>,
    fact: &NarrativeFact,
    anchor: u32,
    concurrent: bool,
) -> Judgment {
    use SupportStatus::*;
    let mut timed = Vec::new();
    let mut unplaced = Vec::new();
    for assignment in candidates(tracks, obs, units, fact, anchor) {
        if !order.visit() {
            break;
        }
        let state = &obs[assignment.at as usize];
        let known = if concurrent {
            order.no_later(
                NodeIndex::new(assignment.at as usize),
                NodeIndex::new(anchor as usize),
            )
        } else {
            order.before(assignment.at, anchor)
        };
        if let Some(mut proof) = known {
            let mut guaranteed_active = false;
            let active = if !assignment.ended
                && let Some(end) = state
                    .interval
                    .as_ref()
                    .and_then(|t| t.valid_through.as_deref())
            {
                let end = order.tick(state, end);
                if let Some(valid) = order.no_later(NodeIndex::new(anchor as usize), end) {
                    add(&mut proof, &valid);
                    guaranteed_active = true;
                    true
                } else {
                    false
                }
            } else if history::relevant(fact.role) {
                if let Some(valid) = order.no_later(
                    NodeIndex::new(anchor as usize),
                    NodeIndex::new(assignment.at as usize),
                ) {
                    add(&mut proof, &valid);
                    guaranteed_active = true;
                }
                guaranteed_active
            } else {
                true
            };
            timed.push(Timed {
                assignment,
                proof,
                active,
                guaranteed_active,
            });
        } else if order.before(anchor, assignment.at).is_none() {
            unplaced.push(assignment);
        }
    }
    let mut latest: Vec<usize> = Vec::new();
    let mut priority = NarrativeProof::default();
    for (i, candidate) in timed.iter().enumerate() {
        if !order.visit() {
            break;
        }
        let at = candidate.assignment.at;
        let mut superseded = false;
        let mut j = 0;
        while j < latest.len() {
            if !order.visit() {
                break;
            }
            let previous = &timed[latest[j]];
            let other = previous.assignment.at;
            let opposite = previous.assignment.value != candidate.assignment.value;
            if !(opposite && candidate.guaranteed_active)
                && let Some(proof) = order.before(at, other)
            {
                if previous.assignment.value != candidate.assignment.value
                    || previous.active != candidate.active
                {
                    add(&mut priority, &proof);
                }
                superseded = true;
                break;
            }
            if !(opposite && previous.guaranteed_active)
                && let Some(proof) = order.before(other, at)
            {
                if previous.assignment.value != candidate.assignment.value
                    || previous.active != candidate.active
                {
                    add(&mut priority, &proof);
                }
                latest.swap_remove(j);
            } else {
                j += 1;
            }
        }
        if priority.observations.len() + priority.relations.len() > PROOF_LIMIT * 2 {
            normalize(&mut priority, anchor);
            if priority.observations.len() + priority.relations.len() > PROOF_LIMIT {
                return Judgment::new(Unassessed);
            }
        }
        if !superseded {
            latest.push(i);
        }
    }
    if order.limited {
        return Judgment::new(Unassessed);
    }
    let decisive = latest
        .first()
        .map(|&i| timed[i].assignment.value)
        .filter(|&value| {
            latest
                .iter()
                .all(|&i| timed[i].active && timed[i].assignment.value == value)
                && unplaced.iter().all(|a| a.value == value)
        });
    let Some(value) = decisive else {
        let mut result = Judgment::new(Unresolved);
        result.uncertain_sources.extend(
            latest
                .iter()
                .map(|&i| timed[i].assignment.at)
                .chain(unplaced.iter().map(|a| a.at))
                .take(8),
        );
        return result;
    };
    let status = if value == fact.value {
        Established
    } else {
        Contradicted
    };
    let proofs = if priority.observations.is_empty() && priority.relations.is_empty() {
        latest
            .into_iter()
            .take(ALTERNATIVES)
            .map(|i| std::mem::take(&mut timed[i].proof))
            .collect()
    } else {
        for i in latest {
            add(&mut priority, &timed[i].proof);
            normalize(&mut priority, anchor);
            if priority.observations.len() + priority.relations.len() > PROOF_LIMIT {
                return Judgment::new(Unassessed);
            }
        }
        vec![priority]
    };
    Judgment::decisive(status, proofs)
}

fn row(
    kind: InferenceKind,
    anchor: u32,
    mut judgment: Judgment,
    explanation: String,
) -> NarrativeInference {
    for proof in judgment
        .proofs
        .iter_mut()
        .chain(&mut judgment.counterproofs)
    {
        normalize(proof, anchor);
    }
    if judgment
        .proofs
        .iter()
        .chain(&judgment.counterproofs)
        .any(|p| p.observations.len() + p.relations.len() > PROOF_LIMIT)
    {
        judgment = Judgment::new(SupportStatus::Unassessed);
    }
    let evidence = |proofs: &[NarrativeProof]| {
        proofs
            .iter()
            .flat_map(|p| p.observations.iter().copied())
            .collect::<BTreeSet<_>>()
    };
    let mut support = evidence(&judgment.proofs);
    support.extend(judgment.uncertain_sources);
    let conflict = evidence(&judgment.counterproofs);
    // The exact conjunctions remain in the proof table; these are the legacy display indices.
    let support = support.into_iter().take(32).collect();
    let conflict = conflict.into_iter().take(32).collect();
    let explanation = if judgment.status == SupportStatus::Unassessed {
        "The evidence or proof exceeds the assessment budget for this conclusion.".into()
    } else {
        fit_explanation(explanation)
    };
    NarrativeInference {
        kind,
        anchor,
        status: judgment.status,
        support,
        conflict,
        explanation,
        premise: None,
        support_groups: vec![],
        connective: None,
        relation: None,
        proofs: judgment.proofs,
        counterproofs: judgment.counterproofs,
    }
}

fn temporal_or_causal(
    order: &mut Order<'_>,
    obs: &[Arc<NarrativeObservation>],
    units: &[[usize; 2]],
    actual: &[bool],
    n: u32,
    r: &NarrativeRelation,
) -> Option<NarrativeInference> {
    use NarrativeRelationKind::*;
    use SupportStatus::*;
    let (a, b) = (r.from, r.to);
    let (before, after) = (&obs[a as usize], &obs[b as usize]);
    let endpoints = actual[a as usize] && actual[b as usize] && domain(before) == domain(after);
    let endpoint_proof = || NarrativeProof {
        observations: vec![a, b],
        relations: vec![n],
    };
    let (kind, label, mut result) = match r.kind {
        Content | Purpose | During | Alternative | Correspondence | Exclusive | Enables
        | Prevents => {
            return None;
        }
        Before => {
            let judgment = order.direct(n, r).map_or_else(
                || Judgment::new(Unresolved),
                |(bad, proof)| {
                    Judgment::decisive(if bad { Contradicted } else { Established }, vec![proof])
                },
            );
            (
                InferenceKind::TemporalSequence,
                "stated story order",
                judgment,
            )
        }
        Overlap => {
            let mut judgment = Judgment::new(Unresolved);
            if endpoints
                && let (Some((a0, a1)), Some((b0, b1))) =
                    (guaranteed(before, false), guaranteed(after, false))
                && a0 <= b1
                && b0 <= a1
            {
                judgment = Judgment::decisive(Established, vec![endpoint_proof()]);
            }
            (
                InferenceKind::TemporalConstraint,
                "stated overlap",
                judgment,
            )
        }
        Condition => (
            InferenceKind::Dependency,
            "stated condition",
            Judgment::new(Unresolved),
        ),
        Cause | Prerequisite => {
            let mut status = Unresolved;
            let mut proof = endpoint_proof();
            if endpoints && separate(obs, units, a, b) {
                if let Some(earlier) = order.before(a, b) {
                    add(&mut proof, &earlier);
                    status = Established;
                } else if let Some(later) = order.before(b, a) {
                    add(&mut proof, &later);
                    status = Contradicted;
                }
            }
            let kind = if r.kind == Cause {
                InferenceKind::TextualCause
            } else {
                InferenceKind::Dependency
            };
            let label = if r.kind == Cause {
                "stated cause"
            } else {
                "stated prerequisite"
            };
            (
                kind,
                label,
                Judgment::decisive(
                    status,
                    if status == Unresolved {
                        vec![]
                    } else {
                        vec![proof]
                    },
                ),
            )
        }
    };
    if order.limited {
        result = Judgment::new(Unassessed);
    }
    if result.status == Unresolved {
        result.uncertain_sources.push(a);
    }
    let detail = match (r.kind, result.status) {
        (Before, Established) => {
            "is licensed by the mapped relation and its two established endpoints"
        }
        (Before, Contradicted) => {
            "conflicts with another constraint that places the purported later passage at or before the earlier one"
        }
        (Overlap, Established) => "agrees with the independently placed intervals",
        (Condition, _) => "is conditional and leaves the occurrence and its cause unsettled",
        (_, Established) => "has independent support for the proposed antecedent and its timing",
        (_, Contradicted) => "places its antecedent after the event that depends on it",
        _ if !endpoints => "needs two established endpoints in the same story context",
        _ => "lacks comparable independent evidence for its timing",
    };
    let mut inference = row(
        kind,
        b,
        result,
        format!(
            "The {label} from “{}” to “{}” {detail}.",
            before.fact.thread, after.fact.thread
        ),
    );
    inference.relation = Some(n);
    inference.connective.replace(r.cue.clone());
    Some(inference)
}

fn change_detail(status: SupportStatus) -> &'static str {
    match status {
        SupportStatus::Established => "An independent earlier passage supports that prior state.",
        SupportStatus::Contradicted => {
            "An independently established state at that point opposes the claimed prior state."
        }
        _ => "The prior state still needs an independent passage with comparable story timing.",
    }
}

fn compare_states<'a>(
    tracks: &Tracks<'a>,
    obs: &'a [Arc<NarrativeObservation>],
    units: &[[usize; 2]],
    order: &mut Order<'a>,
    at: u32,
    fact: &NarrativeFact,
    ended: bool,
) -> Option<NarrativeInference> {
    use SupportStatus::*;
    let current = &obs[at as usize];
    let interval = guaranteed(current, ended);
    let mut conflicts = Vec::new();
    let mut compatible = None;
    let mut uncertain = Vec::new();
    for earlier in candidates(tracks, obs, units, fact, at) {
        if !order.visit() {
            break;
        }
        if earlier.at >= at || earlier.value == (fact.value != ended) {
            continue;
        }
        let other = &obs[earlier.at as usize];
        if let (Some((a0, a1)), Some((b0, b1))) = (interval, guaranteed(other, earlier.ended))
            && a0 <= b1
            && b0 <= a1
        {
            conflicts.push(NarrativeProof {
                observations: vec![earlier.at],
                relations: vec![],
            });
            if conflicts.len() == ALTERNATIVES {
                break;
            }
        } else if let Some(proof) = order
            .ends_before(other, earlier.ended, earlier.at, at)
            .or_else(|| order.ends_before(current, ended, at, earlier.at))
        {
            compatible.get_or_insert(proof);
        } else if uncertain.len() < ALTERNATIVES {
            uncertain.push(earlier.at);
        }
    }
    let (result, detail) = if !conflicts.is_empty() {
        (
            Judgment::decisive(Contradicted, conflicts),
            "is asserted both ways at overlapping times in the same story context",
        )
    } else if !uncertain.is_empty() {
        let mut result = Judgment::new(Unresolved);
        result.uncertain_sources = uncertain;
        (
            result,
            "has opposing assertions whose story times do not establish whether a change separates them",
        )
    } else {
        let proof = compatible?;
        (
            Judgment::decisive(Established, vec![proof]),
            "has different values at separable story times, so these passages allow a change between them",
        )
    };
    Some(row(
        InferenceKind::StateConsistency,
        at,
        result,
        format!("“{}” {detail}.", fact.thread),
    ))
}

pub(super) fn derive(
    m: &Manuscript,
    reading: &mut NarrativeReading,
    units: &[[usize; 2]],
    contexts: Option<&document::RelationContexts>,
    stop: &dyn Fn() -> bool,
    emit: &mut dyn FnMut(Finding),
) -> Result<()> {
    use SupportStatus::*;
    let history = history::derive(reading, units, stop)?;
    let obs = &reading.observations;
    let relations = &reading.relations;
    let scope = |i: usize| &obs[i].semantics.as_ref().expect("typed component").scope;
    let chosen = |i: usize| !history.choice_members.get(i).copied().unwrap_or_default();
    let guarded: BTreeSet<_> = if history.choice_members.is_empty() {
        BTreeSet::new()
    } else {
        obs.iter()
            .enumerate()
            .filter(|(i, _)| !chosen(*i))
            .flat_map(|(_, o)| keys(o))
            .collect()
    };
    let mut embedded = vec![false; obs.len()];
    for r in relations
        .iter()
        .filter(|r| r.kind == NarrativeRelationKind::Content)
    {
        embedded[r.to as usize] = true;
    }
    let world: Vec<_> = (0..obs.len())
        .map(|i| chosen(i) && !embedded[i] && actual(scope(i)))
        .collect();
    let placed: Vec<_> = world
        .iter()
        .zip(obs)
        .map(|(&a, o)| a && (o.fact.value || state_role(o.fact.role)))
        .collect();
    let mut order = if history.choice_members.is_empty() {
        Order::new(obs, relations, &placed, stop)
    } else {
        Order::with_selection(
            obs,
            relations,
            &placed,
            &((0..obs.len()).map(chosen).collect::<Vec<_>>()),
            stop,
        )
    };
    let mut tracks = Tracks::new();
    let mut testimony = Tracks::new();
    for (i, o) in obs.iter().enumerate() {
        if !chosen(i) {
            continue;
        }
        let at = i as u32;
        let assignment = Assignment {
            at,
            value: o.fact.value,
            ended: false,
        };
        if world[i] {
            tracks
                .entry(state_key(&o.fact))
                .or_default()
                .push(assignment);
            if let Some(old) = o.semantics.as_ref().and_then(|s| s.replaces.as_ref())
                && state_key(old) != state_key(&o.fact)
            {
                tracks.entry(state_key(old)).or_default().push(Assignment {
                    at,
                    value: !old.value,
                    ended: true,
                });
            }
        } else if !embedded[i]
            && let Some(key) = epistemic(scope(i), &o.fact)
        {
            tracks.entry(key).or_default().push(assignment);
            if let Some(old) = o.semantics.as_ref().and_then(|s| s.replaces.as_ref())
                && let Some(old_key) = epistemic(scope(i), old)
                && old_key != key
            {
                tracks.entry(old_key).or_default().push(Assignment {
                    at,
                    value: !old.value,
                    ended: true,
                });
            }
        }
        if matches!(
            scope(i),
            AssertionScope::Testimony {
                speaker: Some(_),
                listener: Some(_)
            }
        ) {
            testimony
                .entry(state_key(&o.fact))
                .or_default()
                .push(assignment);
        }
    }
    let mut output = Vec::new();
    for (n, relation) in relations.iter().enumerate() {
        if n % 64 == 0 && stop() {
            return Err(super::super::context::interrupted());
        }
        if let Some(inference) =
            temporal_or_causal(&mut order, obs, units, &placed, n as u32, relation)
        {
            output.push(inference);
        }
    }
    for (i, o) in obs.iter().enumerate() {
        if i % 64 == 0 && stop() {
            return Err(super::super::context::interrupted());
        }
        let at = i as u32;
        if !chosen(i) {
            continue;
        }
        let semantics = o.semantics.as_ref().expect("typed component");
        if placed[i] {
            for (j, need) in o.premises.iter().enumerate() {
                let concurrent = state_role(need.fact.role)
                    && matches!(
                        need.relation,
                        DependencyKind::Prerequisite | DependencyKind::Enables
                    );
                let mut result = if guarded.contains(&state_key(&need.fact)) {
                    Judgment::new(Unresolved)
                } else {
                    prior(&tracks, obs, units, &mut order, &need.fact, at, concurrent)
                };
                if result.status == Established
                    && matches!(
                        need.relation,
                        DependencyKind::Interpretation | DependencyKind::Motivation
                    )
                {
                    result.status = Plausible;
                }
                let detail = match result.status {
                    Established | Plausible => "has an independent, still applicable antecedent",
                    Contradicted => "is opposed by the evidence applicable at the point of use",
                    _ => "has no unambiguous, still applicable antecedent",
                };
                let mut inference = row(
                    InferenceKind::Dependency,
                    at,
                    result,
                    format!(
                        "The declared requirement “{}” for “{}” {detail}.",
                        need.fact.thread, o.fact.thread
                    ),
                );
                inference.premise = Some(j as u8);
                output.push(inference);
            }
            if let Some(before) = &semantics.replaces {
                let result = if guarded.contains(&state_key(before)) {
                    Judgment::new(Unresolved)
                } else {
                    prior(&tracks, obs, units, &mut order, before, at, false)
                };
                let detail = change_detail(result.status);
                output.push(row(
                    InferenceKind::StateChange,
                    at,
                    result,
                    format!(
                        "This passage asserts a transition from “{}” ({}) to “{}” ({}). {detail}",
                        before.thread, before.value, o.fact.thread, o.fact.value
                    ),
                ));
            }
            let mut consistency = None;
            for (fact, ended) in std::iter::once((&o.fact, false)).chain(
                semantics
                    .replaces
                    .as_ref()
                    .filter(|old| state_key(old) != state_key(&o.fact))
                    .map(|old| (old, true)),
            ) {
                if state_role(fact.role)
                    && !guarded.contains(&state_key(fact))
                    && let Some(row) =
                        compare_states(&tracks, obs, units, &mut order, at, fact, ended)
                {
                    let priority = |s| match s {
                        Contradicted => 3,
                        Unresolved => 2,
                        Established => 1,
                        _ => 0,
                    };
                    if consistency
                        .as_ref()
                        .is_none_or(|prior: &NarrativeInference| {
                            priority(row.status) > priority(prior.status)
                        })
                    {
                        consistency = Some(row);
                    }
                }
            }
            output.extend(consistency);
        }
        if !embedded[i]
            && !guarded.contains(&state_key(&o.fact))
            && let AssertionScope::Believed { holder } | AssertionScope::Known { holder } =
                &semantics.scope
        {
            let mut outside = prior(&tracks, obs, units, &mut order, &o.fact, at, true);
            if outside.status == Contradicted {
                outside.status = Established;
                std::mem::swap(&mut outside.proofs, &mut outside.counterproofs);
                output.push(row(InferenceKind::Misconception, at, outside, format!(
                    "{holder} takes a position on “{}” that conflicts with the world evidence at this story time. The difference may reflect deliberate misdirection or incomplete access.", o.fact.thread
                )));
            } else if matches!(outside.status, Unresolved | Unassessed) {
                output.push(row(InferenceKind::Misconception, at, outside, format!(
                    "The available world evidence does not settle whether {holder}'s belief about “{}” is mistaken.", o.fact.thread
                )));
            }
            let mut proofs = Vec::new();
            for earlier in candidates(&testimony, obs, units, &o.fact, at) {
                if !order.visit() {
                    break;
                }
                if earlier.value == o.fact.value
                    && matches!(scope(earlier.at as usize), AssertionScope::Testimony { listener: Some(listener), .. } if listener == holder)
                    && let Some(proof) = order.before(earlier.at, at)
                {
                    proofs.push(proof);
                    if proofs.len() == ALTERNATIVES {
                        break;
                    }
                }
            }
            if !proofs.is_empty() {
                output.push(row(InferenceKind::KnowledgeSource, at, Judgment::decisive(Established, proofs), format!(
                    "{holder} had access to the attributed claim about “{}” before this passage. The attribution establishes access to the claim.", o.fact.thread
                )));
            }
        }
        if placed[i] && (inference::occurrence(o) || semantics.replaces.is_some()) {
            reading
                .progression
                .entry(o.source.scene_id.clone())
                .or_default()
                .push(at);
        }
    }
    if stop() {
        return Err(super::super::context::interrupted());
    }
    if order.limited || reading.omitted_observations > 0 || reading.omitted_relations > 0 {
        for r in &mut output {
            if !(r.kind == InferenceKind::StateConsistency && r.status == Contradicted)
                && r.status != Unassessed
            {
                let (relation, premise, connective) = (r.relation, r.premise, r.connective.take());
                *r = row(r.kind, r.anchor, Judgment::new(Unassessed), String::new());
                (r.relation, r.premise, r.connective) = (relation, premise, connective);
            }
        }
    }
    reading.reasoning_limited = order.limited
        || output.iter().any(|r| {
            r.status == Unassessed
                && reading.omitted_observations == 0
                && reading.omitted_relations == 0
        });
    let history_exhausted = history.budget_exhausted(reading);
    output.extend(history.inferences);
    reading.reasoning_limited |= history_exhausted;
    for r in &output {
        if r.status == Contradicted
            && r.premise.is_none_or(|i| {
                obs[r.anchor as usize].premises[usize::from(i)]
                    .relation
                    .carries_consequences()
            })
        {
            emit(conflict_finding(m, obs, relations, contexts, r));
        }
    }
    reading.inferences = output;
    Ok(())
}

fn conflict_finding(
    m: &Manuscript,
    obs: &[Arc<NarrativeObservation>],
    relations: &[NarrativeRelation],
    contexts: Option<&document::RelationContexts>,
    row: &NarrativeInference,
) -> Finding {
    let anchor = &obs[row.anchor as usize];
    let mut evidence = vec![anchor.source.clone()];
    let inferred_correspondence = row.counterproofs.first().is_some_and(|proof| {
        proof
            .relations
            .iter()
            .any(|&i| relations[i as usize].kind == NarrativeRelationKind::Correspondence)
    });
    if let Some(proof) = row.counterproofs.first() {
        for mut source in proof
            .observations
            .iter()
            .map(|&i| obs[i as usize].source.clone())
            .chain(
                proof
                    .relations
                    .iter()
                    .map(|&i| relations[i as usize].cue.clone()),
            )
        {
            if evidence
                .iter()
                .any(|e| e.scene_id == source.scene_id && e.range == source.range)
            {
                continue;
            }
            source.role = EvidenceRole::Conflict;
            evidence.push(source);
        }
        if let Some(contexts) = contexts {
            for source in proof
                .relations
                .iter()
                .filter_map(|&i| {
                    let relation = &relations[i as usize];
                    obs[relation.from as usize]
                        .id
                        .starts_with("continuity/")
                        .then(|| contexts.get(&relation.id))
                        .flatten()
                })
                .flatten()
            {
                if !evidence
                    .iter()
                    .any(|e| e.scene_id == source.scene_id && e.range == source.range)
                {
                    evidence.push(source.clone());
                }
            }
        }
    }
    let suggestion = match row.kind {
        InferenceKind::TemporalSequence => {
            "Revise one of the cited placements or clarify that the accounts belong to different story contexts."
        }
        InferenceKind::StateConsistency => {
            "Clarify when the prior value ends, show the intervening change, or identify whose account each passage represents."
        }
        InferenceKind::HistoryConflict => {
            "Revise the conflicting passage, establish the necessary access or state at this story time, or clarify which reading applies."
        }
        _ => {
            "Establish the required antecedent before this passage, change the sequence, or revise the dependency."
        }
    };
    Finding {
        document_id: m.document_id.clone(),
        rule_id: RULE.into(),
        analyzer: "narrative".into(),
        severity: Severity::Warning,
        message: row.explanation.clone(),
        suggestion: suggestion.into(),
        confidence: Confidence::heuristic(
            1.0,
            if inferred_correspondence {
                "The cited typed evidence violates a declared story constraint, relying on an inferred correspondence between states. Score measures rule satisfaction only."
            } else {
                "The cited typed evidence violates a declared story constraint. Score measures rule satisfaction only."
            },
        ),
        scope: Scope::Passage {
            scene_id: anchor.source.scene_id.clone(),
        },
        evidence,
        fingerprint: String::new(),
    }
}
