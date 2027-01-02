//! Compare supplied relation claims in reading order.

use std::collections::HashMap;

use narrative_graph::{ConflictKind, Polarity};

/// A caller-selected aggregate supported by voice-compatible evidence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AcceptedClaim<'a> {
    pub subject: &'a str,
    pub relation: &'a str,
    pub object: &'a str,
    pub polarity: Polarity,
    /// True only when every accepted span explicitly ends the denied state.
    pub ends_state: bool,
}

/// Positions of the earlier and later claims in the supplied sequence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClaimConflict {
    pub left: usize,
    pub right: usize,
    pub kind: ConflictKind,
}

#[derive(Default)]
struct Fillers<'a> {
    total: usize,
    counts: HashMap<&'a str, usize>,
    // Skip a run of identical subjects in one step when emitting competing fillers.
    runs: Vec<(&'a str, Vec<usize>)>,
}

/// Return up to `limit` conflicts and the number omitted. Each new claim is checked
/// for denial first, then for competing subjects in order of appearance.
///
/// # Errors
///
/// Propagates cancellation from `check`, called once per claim even after the limit.
pub fn compare_claims<'a, E>(
    claims: impl IntoIterator<Item = AcceptedClaim<'a>>,
    single_filler_relations: &[&str],
    limit: usize,
    mut check: impl FnMut() -> Result<(), E>,
) -> Result<(Vec<ClaimConflict>, usize), E> {
    let mut last = HashMap::new();
    let mut slots = HashMap::<_, Fillers<'a>>::new();
    let mut found = Vec::new();
    let mut omitted = 0usize;
    for (right, claim) in claims.into_iter().enumerate() {
        check()?;
        let key = (claim.subject, claim.relation, claim.object);
        let previous = last.insert(key, (right, claim.polarity, claim.ends_state));
        if let Some((left, polarity, ends_state)) = previous
            && polarity != claim.polarity
            && !ends_state
            && !claim.ends_state
        {
            if found.len() < limit {
                found.push(ClaimConflict {
                    left,
                    right,
                    kind: ConflictKind::Denial,
                });
            } else {
                omitted = omitted.saturating_add(1);
            }
        }
        let single = single_filler_relations.contains(&claim.relation);
        if claim.polarity != Polarity::Asserted || !single {
            continue;
        }
        let slot = slots.entry((claim.relation, claim.object)).or_default();
        let same = slot.counts.entry(claim.subject).or_default();
        let competing = slot.total - *same;
        let shown = competing.min(limit - found.len());
        omitted = omitted.saturating_add(competing - shown);
        found.extend(
            slot.runs
                .iter()
                .filter(|(subject, _)| *subject != claim.subject)
                .flat_map(|(_, indices)| indices)
                .take(shown)
                .map(|&left| ClaimConflict {
                    left,
                    right,
                    kind: ConflictKind::Cardinality,
                }),
        );
        slot.total += 1;
        *same += 1;
        if found.len() < limit {
            if let Some((subject, indices)) = slot.runs.last_mut()
                && *subject == claim.subject
            {
                indices.push(right);
            } else {
                slot.runs.push((claim.subject, vec![right]));
            }
        }
    }
    Ok((found, omitted))
}

#[cfg(test)]
mod tests {
    use narrative_graph::heuristic::pack::ENGLISH;

    use super::*;

    fn mother(subject: &str) -> AcceptedClaim<'_> {
        AcceptedClaim {
            subject,
            relation: "mother_of",
            object: "marco",
            polarity: Polarity::Asserted,
            ends_state: false,
        }
    }

    #[test]
    fn denial_precedes_competing_fillers_but_an_ending_is_a_change() {
        let denial = AcceptedClaim {
            polarity: Polarity::Denied,
            ..mother("vera")
        };
        let ending = AcceptedClaim {
            polarity: Polarity::Denied,
            ends_state: true,
            ..mother("elena")
        };
        let claims = [mother("elena"), ending, denial, mother("vera")];
        let single = ENGLISH.single_filler_relations;
        let expected = ClaimConflict {
            left: 2,
            right: 3,
            kind: ConflictKind::Denial,
        };
        for (relations, omitted) in [(single, 1), (&[], 0)] {
            let result = compare_claims(claims, relations, 1, || Ok::<_, ()>(()));
            assert_eq!(result, Ok((vec![expected], omitted)));
        }
    }

    #[test]
    fn cardinality_counts_only_other_subjects_past_the_cap() {
        let claims = ["elena", "elena", "vera", "elena", "ada"].map(mother);
        let pairs = [(0, 2), (1, 2), (2, 3), (0, 4), (1, 4), (2, 4), (3, 4)];
        let single = ENGLISH.single_filler_relations;
        let check = || Ok::<_, ()>(());
        for limit in [0, 1, 3, 6, 7, 8] {
            let (found, omitted) = compare_claims(claims, single, limit, check).unwrap();
            assert_eq!(omitted, pairs.len().saturating_sub(limit));
            assert!(found.iter().all(|c| c.kind == ConflictKind::Cardinality));
            let actual: Vec<_> = found.iter().map(|c| (c.left, c.right)).collect();
            assert_eq!(actual, pairs[..limit.min(pairs.len())]);
        }
        let mut checks = [Ok(()), Ok(()), Ok(()), Ok(()), Err("cancelled")].into_iter();
        let result = compare_claims(claims, single, 1, || checks.next().unwrap());
        assert_eq!(result, Err("cancelled"));
    }
}
