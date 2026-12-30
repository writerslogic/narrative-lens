use super::*;
use std::collections::VecDeque;

#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InferenceChange {
    Gained,
    Lost,
    Revised,
    Retained,
    Unassessed,
}

#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InferenceImpact {
    pub anchor: String,
    pub kind: InferenceKind,
    pub premise: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relation: Option<String>,
    pub change: InferenceChange,
    pub before: Option<SupportStatus>,
    pub after: Option<SupportStatus>,
    pub before_evidence: Vec<String>,
    pub after_evidence: Vec<String>,
    /// Previous observation on the affected explanation path.
    pub via: Option<String>,
}

pub(in crate::manuscript) fn grounded(s: SupportStatus) -> bool {
    matches!(s, SupportStatus::Established | SupportStatus::Plausible)
}

type Identity<'a> = (
    &'a str,
    InferenceKind,
    Option<&'a NarrativePremise>,
    Option<&'a str>,
);

fn relation<'a>(
    r: &'a NarrativeReading,
    row: &NarrativeInference,
) -> Option<&'a NarrativeRelation> {
    row.relation.and_then(|i| r.relations.get(i as usize))
}

/// Whether every index the row (and the rows it points at) carries is in range.
/// `compare` is reachable with an unvalidated deserialized report, so malformed
/// rows are skipped instead of indexed.
fn well_formed(r: &NarrativeReading, row: &NarrativeInference) -> bool {
    let Some(anchor) = r.observations.get(row.anchor as usize) else {
        return false;
    };
    let observation = |&i: &u32| (i as usize) < r.observations.len();
    let relation = |&i: &u32| {
        r.relations
            .get(i as usize)
            .is_some_and(|link| observation(&link.from) && observation(&link.to))
    };
    let proofs = || row.proofs.iter().chain(&row.counterproofs);
    row.premise
        .is_none_or(|p| usize::from(p) < anchor.premises.len())
        && row.support_groups.first() != Some(&0)
        && row.support_groups.windows(2).all(|w| w[0] < w[1])
        && row
            .support_groups
            .last()
            .is_none_or(|&end| usize::from(end) <= row.support.len())
        && row.support.iter().chain(&row.conflict).all(observation)
        && row.relation.iter().all(relation)
        && proofs()
            .all(|p| p.observations.iter().all(observation) && p.relations.iter().all(relation))
}

fn causal(r: &NarrativeReading, row: &NarrativeInference) -> bool {
    row.carries_consequences(&r.observations[row.anchor as usize])
        || relation(r, row).is_some_and(|link| link.kind == NarrativeRelationKind::Prerequisite)
}

fn determinate(r: &NarrativeReading, row: &NarrativeInference) -> bool {
    grounded(row.status)
        || row.status == SupportStatus::Contradicted
            && r.observations[row.anchor as usize].semantics.is_some()
}

fn identity<'a>(r: &'a NarrativeReading, link: &NarrativeInference, id: &'a str) -> Identity<'a> {
    (
        id,
        link.kind,
        link.premise.and_then(|p| {
            r.observations[link.anchor as usize]
                .premises
                .get(usize::from(p))
        }),
        relation(r, link).map(|r| r.id.as_str()),
    )
}

fn same_passage(before: &Evidence, after: &Evidence) -> bool {
    before.scene_id == after.scene_id && before.quote == after.quote
}

fn unique_graph_passages(r: &NarrativeReading) -> BTreeMap<(&NarrativeFact, &str), Option<&str>> {
    let mut passages = BTreeMap::new();
    for o in &r.observations {
        if o.origin == ObservationOrigin::NarrativeGraph {
            passages
                .entry((&o.fact, o.source.quote.as_str()))
                .and_modify(|id| *id = None)
                .or_insert_with(|| Some(o.id.as_str()));
        }
    }
    passages
}

pub(in crate::manuscript) fn compare(
    before: &NarrativeReading,
    after: &NarrativeReading,
) -> Vec<InferenceImpact> {
    let mut aliases = BTreeMap::new();
    let old_names = unique_graph_passages(before);
    for (passage, new) in unique_graph_passages(after) {
        if let (Some(Some(old)), Some(new)) = (old_names.get(&passage), new)
            && *old != new
        {
            aliases.insert(new, *old);
        }
    }
    let old_name = |id: &str| aliases.get(id).copied();
    let after_names: BTreeMap<_, _> = after
        .observations
        .iter()
        .enumerate()
        .map(|(i, o)| (old_name(&o.id).unwrap_or(&o.id), i as u32))
        .collect();
    let mut prev = BTreeMap::<_, VecDeque<_>>::new();
    for link in before.inferences.iter().filter(|l| well_formed(before, l)) {
        if let Some(o) = before.observations.get(link.anchor as usize) {
            prev.entry(identity(before, link, &o.id))
                .or_default()
                .push_back(link);
        }
    }
    let mut impacts = Vec::new();
    let mut weakened = BTreeSet::new();
    let mut downstream = BTreeMap::<u32, Vec<(usize, Option<usize>)>>::new();
    let mut remaining = Vec::new();
    let ids = |r: &NarrativeReading, row: &NarrativeInference| {
        let mut seen = BTreeSet::new();
        row.support
            .iter()
            .chain(&row.conflict)
            .chain(
                row.proofs
                    .iter()
                    .chain(&row.counterproofs)
                    .flat_map(|p| &p.observations),
            )
            .map(|&i| r.observations[i as usize].id.clone())
            .chain(
                row.relation
                    .into_iter()
                    .chain(
                        row.proofs
                            .iter()
                            .chain(&row.counterproofs)
                            .flat_map(|p| p.relations.iter().copied()),
                    )
                    .map(|i| format!("relation/{}", r.relations[i as usize].id)),
            )
            .filter(|id| seen.insert(id.clone()))
            .collect::<Vec<_>>()
    };
    for (i, link) in after.inferences.iter().enumerate() {
        if !well_formed(after, link) {
            continue;
        }
        let Some(o) = after.observations.get(link.anchor as usize) else {
            continue;
        };
        let name = old_name(&o.id).unwrap_or(&o.id);
        let old = prev
            .get_mut(&identity(after, link, name))
            .and_then(VecDeque::pop_front);
        if matches!(
            link.kind,
            InferenceKind::Dependency
                | InferenceKind::TextualCause
                | InferenceKind::ThematicDevelopment
                | InferenceKind::Expectation
                | InferenceKind::KnowledgeSource
                | InferenceKind::Trajectory
        ) && grounded(link.status)
        {
            if link.proofs.is_empty() {
                let mut required = 0;
                for alternatives in link.required_support() {
                    let group = remaining.len();
                    remaining.push(alternatives.len());
                    for &s in alternatives {
                        downstream.entry(s).or_default().push((i, Some(group)));
                    }
                    required += alternatives.len();
                }
                for &s in &link.support[required..] {
                    downstream.entry(s).or_default().push((i, None));
                }
            } else {
                let witnesses: BTreeSet<_> = link
                    .proofs
                    .iter()
                    .flat_map(|p| p.observations.iter().copied())
                    .collect();
                for s in witnesses {
                    downstream.entry(s).or_default().push((i, None));
                }
            }
        }
        let change = if old.is_some_and(|r| determinate(before, r))
            && link.status == SupportStatus::Unassessed
        {
            InferenceChange::Unassessed
        } else if old.is_some_and(|r| determinate(before, r)) && !determinate(after, link) {
            if old.is_some_and(|r| grounded(r.status)) && causal(after, link) {
                weakened.insert(link.anchor);
            }
            InferenceChange::Lost
        } else if determinate(after, link) && old.is_none_or(|r| !determinate(before, r)) {
            InferenceChange::Gained
        } else if old.is_none_or(|r| r.status != link.status) {
            if old.is_some_and(|r| grounded(r.status))
                && !grounded(link.status)
                && causal(after, link)
            {
                weakened.insert(link.anchor);
            }
            InferenceChange::Revised
        } else {
            let prior = old.expect("matched row");
            let old_anchor = &before.observations[prior.anchor as usize];
            let same_witnesses = |a: &[u32], b: &[u32]| {
                a.len() == b.len()
                    && a.iter().zip(b).all(|(&a, &b)| {
                        let x = &before.observations[a as usize];
                        let y = &after.observations[b as usize];
                        x.id == old_name(&y.id).unwrap_or(&y.id)
                            && same_passage(&x.source, &y.source)
                            && x.fact == y.fact
                            && x.interval == y.interval
                            && x.semantics == y.semantics
                    })
            };
            let same_connective = match (&prior.connective, &link.connective) {
                (Some(a), Some(b)) => same_passage(a, b),
                (None, None) => true,
                _ => false,
            };
            let same_relations = |a: &[u32], b: &[u32]| {
                a.len() == b.len()
                    && a.iter().zip(b).all(|(&a, &b)| {
                        let x = &before.relations[a as usize];
                        let y = &after.relations[b as usize];
                        x.id == y.id
                            && x.kind == y.kind
                            && same_passage(&x.cue, &y.cue)
                            && same_witnesses(&[x.from], &[y.from])
                            && same_witnesses(&[x.to], &[y.to])
                    })
            };
            let same_proofs = |a: &[NarrativeProof], b: &[NarrativeProof]| {
                a.len() == b.len()
                    && a.iter().zip(b).all(|(a, b)| {
                        same_witnesses(&a.observations, &b.observations)
                            && same_relations(&a.relations, &b.relations)
                    })
            };
            if same_witnesses(&prior.support, &link.support)
                && same_witnesses(&prior.conflict, &link.conflict)
                && same_connective
                && prior.support_groups == link.support_groups
                && same_passage(&old_anchor.source, &o.source)
                && old_anchor.fact == o.fact
                && old_anchor.interval == o.interval
                && old_anchor.semantics == o.semantics
                && same_relations(prior.relation.as_slice(), link.relation.as_slice())
                && same_proofs(&prior.proofs, &link.proofs)
                && same_proofs(&prior.counterproofs, &link.counterproofs)
            {
                continue;
            }
            InferenceChange::Retained
        };
        impacts.push(InferenceImpact {
            anchor: o.id.clone(),
            kind: link.kind,
            premise: link.premise,
            relation: relation(after, link).map(|r| r.id.clone()),
            change,
            before: old.map(|r| r.status),
            after: Some(link.status),
            before_evidence: old.map_or_else(Vec::new, |r| ids(before, r)),
            after_evidence: ids(after, link),
            via: None,
        });
    }
    for ((id, kind, _, relation), r) in prev
        .into_iter()
        .flat_map(|(k, rows)| rows.into_iter().map(move |r| (k, r)))
    {
        if !determinate(before, r) {
            continue;
        }
        if grounded(r.status)
            && causal(before, r)
            && let Some(&i) = after_names.get(id)
        {
            weakened.insert(i);
        }
        impacts.push(InferenceImpact {
            anchor: id.into(),
            kind,
            premise: r.premise,
            relation: relation.map(str::to_owned),
            change: if after.omitted_observations != 0
                || after.omitted_relations != 0
                || after.reasoning_limited
            {
                InferenceChange::Unassessed
            } else {
                InferenceChange::Lost
            },
            before: Some(r.status),
            after: None,
            before_evidence: ids(before, r),
            after_evidence: vec![],
            via: None,
        });
    }
    let mut queue: VecDeque<_> = weakened.iter().copied().collect();
    let mut affected = BTreeMap::new();
    while let Some(parent) = queue.pop_front() {
        for &(row, group) in downstream.get(&parent).into_iter().flatten() {
            let dependent = &after.inferences[row];
            let lost = group.is_some_and(|g| {
                remaining[g] -= 1;
                remaining[g] == 0
            }) || !dependent.proofs.is_empty()
                && dependent
                    .proofs
                    .iter()
                    .all(|proof| proof.observations.iter().any(|i| weakened.contains(i)));
            let entry = affected.entry(row).or_insert((parent, false));
            if lost && !entry.1 {
                *entry = (parent, true);
                if causal(after, dependent) && weakened.insert(dependent.anchor) {
                    queue.push_back(dependent.anchor);
                }
            }
        }
    }
    for (row, (via, lost)) in affected {
        let link = &after.inferences[row];
        impacts.push(InferenceImpact {
            anchor: after.observations[link.anchor as usize].id.clone(),
            kind: link.kind,
            premise: link.premise,
            relation: relation(after, link).map(|r| r.id.clone()),
            change: if lost {
                InferenceChange::Revised
            } else {
                InferenceChange::Retained
            },
            before: Some(link.status),
            after: Some(link.status),
            before_evidence: vec![],
            after_evidence: ids(after, link),
            via: Some(after.observations[via as usize].id.clone()),
        });
    }
    impacts
}
