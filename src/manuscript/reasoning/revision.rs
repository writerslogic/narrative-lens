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
    pub change: InferenceChange,
    pub before: Option<SupportStatus>,
    pub after: Option<SupportStatus>,
    pub before_evidence: Vec<String>,
    pub after_evidence: Vec<String>,
    /// Previous observation on the affected explanation path.
    pub via: Option<String>,
}

fn grounded(s: SupportStatus) -> bool {
    matches!(s, SupportStatus::Established | SupportStatus::Plausible)
}

type Identity<'a> = (&'a str, InferenceKind, Option<&'a NarrativePremise>);

fn identity<'a>(r: &'a NarrativeReading, link: &NarrativeInference, id: &'a str) -> Identity<'a> {
    (
        id,
        link.kind,
        link.premise.and_then(|p| {
            r.observations[link.anchor as usize]
                .premises
                .get(usize::from(p))
        }),
    )
}

pub(in crate::manuscript) fn compare(
    before: &NarrativeReading,
    after: &NarrativeReading,
) -> Vec<InferenceImpact> {
    let mut aliases = BTreeMap::new();
    // A single occurrence of the same upstream fact can survive a move between scenes.
    let unique = |r: &NarrativeReading| {
        let mut facts = BTreeMap::new();
        for o in &r.observations {
            if o.origin == ObservationOrigin::NarrativeGraph {
                facts
                    .entry(o.fact.clone())
                    .and_modify(|id| *id = None)
                    .or_insert_with(|| Some(o.id.clone()));
            }
        }
        facts
    };
    let old_names = unique(before);
    for (fact, new) in unique(after) {
        if let (Some(old), Some(new)) = (old_names.get(&fact).and_then(Option::as_ref), new)
            && old != &new
        {
            aliases.insert(new, old.clone());
        }
    }
    let mut prev = BTreeMap::<_, VecDeque<_>>::new();
    for link in &before.inferences {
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
        row.support
            .iter()
            .chain(&row.conflict)
            .filter_map(|&i| r.observations.get(i as usize).map(|o| o.id.clone()))
            .collect::<Vec<_>>()
    };
    for (i, link) in after.inferences.iter().enumerate() {
        let Some(o) = after.observations.get(link.anchor as usize) else {
            continue;
        };
        let name = aliases.get(&o.id).unwrap_or(&o.id);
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
            let all = [link.support.len() as u8];
            let ends = if link.support_groups.is_empty() {
                &all[..]
            } else {
                &link.support_groups
            };
            let mut start = 0;
            for &end in ends {
                let end = usize::from(end);
                let group = remaining.len();
                remaining.push(end - start);
                for &s in &link.support[start..end] {
                    downstream.entry(s).or_default().push((i, Some(group)));
                }
                start = end;
            }
            for &s in &link.support[start..] {
                downstream.entry(s).or_default().push((i, None));
            }
        }
        let old_ids = old.map_or_else(Vec::new, |r| ids(before, r));
        let new_ids = ids(after, link);
        let change = if old.is_some_and(|r| grounded(r.status))
            && link.status == SupportStatus::Unassessed
        {
            InferenceChange::Unassessed
        } else if old.is_some_and(|r| grounded(r.status)) && !grounded(link.status) {
            if link.kind == InferenceKind::Dependency
                && link.premise.is_some_and(|p| {
                    matches!(
                        o.premises[usize::from(p)].relation,
                        DependencyKind::Prerequisite
                            | DependencyKind::ExplicitCause
                            | DependencyKind::Enables
                    )
                })
            {
                weakened.insert(link.anchor);
            }
            InferenceChange::Lost
        } else if grounded(link.status) && old.is_none_or(|r| !grounded(r.status)) {
            InferenceChange::Gained
        } else if old.is_none_or(|r| r.status != link.status) {
            InferenceChange::Revised
        } else {
            let old_anchor = &before.observations[old.expect("matched row").anchor as usize];
            let same_witnesses = old_ids
                .iter()
                .eq(new_ids.iter().map(|id| aliases.get(id).unwrap_or(id)));
            let sources_equal = old_anchor.source == o.source
                && old.is_some_and(|prior| {
                    prior
                        .support
                        .iter()
                        .chain(&prior.conflict)
                        .zip(link.support.iter().chain(&link.conflict))
                        .all(|(&a, &b)| {
                            before
                                .observations
                                .get(a as usize)
                                .zip(after.observations.get(b as usize))
                                .is_some_and(|(x, y)| {
                                    x.source == y.source
                                        && x.fact == y.fact
                                        && x.interval == y.interval
                                })
                        })
                });
            if same_witnesses
                && old.is_some_and(|r| {
                    r.connective == link.connective && r.support_groups == link.support_groups
                })
                && sources_equal
                && old_anchor.fact == o.fact
                && old_anchor.interval == o.interval
            {
                continue;
            }
            InferenceChange::Retained
        };
        impacts.push(InferenceImpact {
            anchor: o.id.clone(),
            kind: link.kind,
            premise: link.premise,
            change,
            before: old.map(|r| r.status),
            after: Some(link.status),
            before_evidence: old_ids,
            after_evidence: new_ids,
            via: None,
        });
    }
    for ((id, kind, _), r) in prev
        .into_iter()
        .flat_map(|(k, rows)| rows.into_iter().map(move |r| (k, r)))
    {
        impacts.push(InferenceImpact {
            anchor: id.into(),
            kind,
            premise: r.premise,
            change: if after.omitted_observations != 0 {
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
            let lost = group.is_some_and(|g| {
                remaining[g] -= 1;
                remaining[g] == 0
            });
            let entry = affected.entry(row).or_insert((parent, false));
            if lost && !entry.1 {
                *entry = (parent, true);
                if weakened.insert(after.inferences[row].anchor) {
                    queue.push_back(after.inferences[row].anchor);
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
