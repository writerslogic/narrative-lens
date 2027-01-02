//! Relationship changes supported by explicit observations in manuscript order.

use std::collections::{BTreeMap, BTreeSet};

/// The coordinates of a citation in the caller's evidence.
pub trait Sighting {
    fn order_pos(&self) -> i64;
    fn scene_id(&self) -> &str;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FactKind {
    Relationship,
    End,
}

/// One directed statement with its sightings in nondecreasing reading order.
#[derive(Debug)]
pub struct Fact<'a, T> {
    pub kind: FactKind,
    pub from: &'a str,
    pub to: &'a str,
    pub label: &'a str,
    pub sightings: &'a [T],
}

/// Indices into the supplied facts and the selected fact's sightings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Citation {
    pub fact: usize,
    pub sighting: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Starts,
    Resumes,
    Active,
    Ends,
    Ended,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct State {
    pub fact: usize,
    /// First and latest sighting indices within this fact.
    pub first: usize,
    pub latest: usize,
    pub ended: Option<Citation>,
    pub phase: Phase,
    /// Distinct scenes stating this relationship through the chosen position.
    pub sightings: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ending {
    pub citation: Citation,
    /// False if the relationship was stated again strictly after this ending.
    pub ended: bool,
}

type Key<'a> = (&'a str, &'a str, &'a str);

impl<'a, T: Sighting> Fact<'a, T> {
    fn directed(&self) -> Key<'a> {
        (self.from, self.to, self.label)
    }

    fn pair(&self) -> Key<'a> {
        (self.from.min(self.to), self.from.max(self.to), self.label)
    }

    fn visible(&self, as_of: i64) -> &[T] {
        &self.sightings[..self.sightings.partition_point(|s| s.order_pos() <= as_of)]
    }
}

fn endings<'a, T: Sighting>(
    facts: &[Fact<'a, T>],
    as_of: i64,
    key: impl Fn(&Fact<'a, T>) -> Key<'a>,
) -> BTreeMap<Key<'a>, (i64, Citation)> {
    let mut ends = BTreeMap::new();
    for (index, fact) in facts.iter().enumerate() {
        if fact.kind != FactKind::End {
            continue;
        }
        let seen = fact.visible(as_of);
        let Some(cite) = seen.last() else {
            continue;
        };
        let citation = Citation {
            fact: index,
            sighting: seen.len() - 1,
        };
        let candidate = (cite.order_pos(), citation);
        let latest = ends.entry(key(fact)).or_insert(candidate);
        if candidate.0 > latest.0 {
            *latest = candidate;
        }
    }
    ends
}

/// Visible relationships in input order. An ending in either direction takes
/// precedence over a statement at the same position for the same label.
pub fn reading<T: Sighting>(facts: &[Fact<'_, T>], as_of: i64) -> Vec<State> {
    let ends = endings(facts, as_of, Fact::pair);
    let mut states = Vec::new();
    for (index, fact) in facts.iter().enumerate() {
        if fact.kind != FactKind::Relationship {
            continue;
        }
        let seen = fact.visible(as_of);
        let (Some(start), Some(last)) = (seen.first(), seen.last()) else {
            continue;
        };
        let ending = ends.get(&fact.pair()).copied();
        let ended = ending.filter(|(pos, _)| *pos >= last.order_pos());
        let resumes = |(pos, _)| {
            seen.get(seen.partition_point(|cite| cite.order_pos() <= pos))
                .is_some_and(|cite| cite.order_pos() == as_of)
        };
        let phase = match ended {
            Some((pos, _)) if pos == as_of => Phase::Ends,
            Some(_) => Phase::Ended,
            None if start.order_pos() == as_of => Phase::Starts,
            None if ending.is_some_and(resumes) => Phase::Resumes,
            None => Phase::Active,
        };
        let scenes: BTreeSet<_> = seen.iter().map(Sighting::scene_id).collect();
        states.push(State {
            fact: index,
            first: 0,
            latest: seen.len() - 1,
            ended: ended.map(|(_, citation)| citation),
            phase,
            sightings: scenes.len(),
        });
    }
    states
}

/// Latest same-direction ending per input fact, including previous endings
/// superseded by a restatement. End facts themselves receive `None`.
pub fn directional_endings<T: Sighting>(facts: &[Fact<'_, T>], as_of: i64) -> Vec<Option<Ending>> {
    let ends = endings(facts, as_of, Fact::directed);
    facts
        .iter()
        .map(|fact| {
            if fact.kind != FactKind::Relationship {
                return None;
            }
            let &(pos, citation) = ends.get(&fact.directed())?;
            let ended = fact
                .visible(as_of)
                .last()
                .is_none_or(|cite| pos >= cite.order_pos());
            Some(Ending { citation, ended })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    impl Sighting for (i64, &str) {
        fn order_pos(&self) -> i64 {
            self.0
        }

        fn scene_id(&self) -> &str {
            self.1
        }
    }

    #[test]
    fn an_ending_wins_a_tie_until_the_first_later_statement() {
        let mut facts = [
            Fact {
                kind: FactKind::End,
                from: "b",
                to: "a",
                label: "friends",
                sightings: &[(2, "trial"), (7, "departure")],
            },
            Fact {
                kind: FactKind::Relationship,
                from: "a",
                to: "b",
                label: "friends",
                sightings: &[(1, "arrival"), (2, "trial"), (2, "trial"), (4, "return")],
            },
        ];
        assert!(reading(&facts, 0).is_empty());
        assert_eq!(reading(&facts, 1)[0].phase, Phase::Starts);
        let end = Citation {
            fact: 0,
            sighting: 0,
        };
        assert_eq!(
            reading(&facts, 2),
            [State {
                fact: 1,
                first: 0,
                latest: 2,
                ended: Some(end),
                phase: Phase::Ends,
                sightings: 2,
            }]
        );
        assert_eq!(reading(&facts, 3)[0].phase, Phase::Ended);
        let resumed = reading(&facts, 4)[0];
        assert_eq!(resumed.phase, Phase::Resumes);
        assert_eq!(resumed.latest, 3);
        assert_eq!(resumed.ended, None);
        assert_eq!(reading(&facts, 5)[0].phase, Phase::Active);
        assert_eq!(directional_endings(&facts, 2), [None, None]);

        facts[0].from = "a";
        facts[0].to = "b";
        for (as_of, ended) in [(2, true), (4, false)] {
            assert_eq!(
                directional_endings(&facts, as_of)[1],
                Some(Ending {
                    citation: end,
                    ended,
                })
            );
        }
    }
}
