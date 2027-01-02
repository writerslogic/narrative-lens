//! Compare supplied direct speech with the speaker's recorded beliefs in story time.

use std::collections::{BTreeMap, HashMap, HashSet};

use super::cues::HEDGES;
use super::declared_facts::{folded, holds, narration};
use super::{DeclaredFact, MAX_STORY_FINDINGS, StoryScene, declared_fact_findings};

/// One supplied line, without surrounding quotation marks or attribution tags.
#[derive(Clone, Copy, Debug)]
pub struct DialogueLine<'a> {
    pub scene_id: &'a str,
    /// Reading position, as in [`StoryScene::order`].
    pub order: usize,
    /// Story day, when known.
    pub day: Option<i64>,
    /// A supported direct attribution. Supply `None` for guesses or unsupported turns.
    pub speaker: Option<&'a str>,
    pub text: &'a str,
}

/// The speaker's position on a proposition, independent of its actual truth.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stance {
    Know(bool),
    Believe(bool),
    Uncertain,
    Unknown,
}

/// A recorded change in the speaker's position.
#[derive(Clone, Copy, Debug)]
pub struct BeliefChange {
    pub day: Option<i64>,
    /// Author sequence orders changes on the same day.
    pub sequence: u32,
    pub stance: Stance,
}

/// One character's history for one proposition.
#[derive(Clone, Copy, Debug)]
pub struct BeliefTrack<'a> {
    pub speaker: &'a str,
    pub proposition: &'a str,
    pub changes: &'a [BeliefChange],
}

/// Why the line conflicts with the speaker's history.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DialogueReason {
    AgainstBelief,
    BeforeLearned,
}

impl DialogueReason {
    /// Stable identifier for this rule.
    pub fn detail(self) -> &'static str {
        match self {
            Self::AgainstBelief => "dialogue_against_belief",
            Self::BeforeLearned => "dialogue_before_learned",
        }
    }
}

/// Original input indices. `change` indexes `tracks[track].changes`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DialogueFinding {
    pub line: usize,
    pub fact: usize,
    pub track: usize,
    pub change: usize,
    pub reason: DialogueReason,
}

/// Dialogue findings in reading order.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct DialogueReport {
    pub findings: Vec<DialogueFinding>,
    /// The fact or dialogue reader reached its limit with additional findings.
    pub truncated: bool,
}

fn sentence(text: &str) -> String {
    let body = text
        .trim()
        .trim_end_matches([',', ';', ':', '-', '–', '—'])
        .trim_end();
    if body.ends_with(['.', '!', '?', '…']) {
        body.to_owned()
    } else {
        format!("{body}.")
    }
}

fn phrase(text: &str) -> String {
    // Include both word boundaries even for names at the ends of the statement.
    format!(" {} ", folded(text))
}

fn assertion(text: &str) -> Option<String> {
    let statement = phrase(text);
    let uncertain = text.contains(['?', '…'])
        || text.contains("n't")
        || text.contains("n’t")
        || statement.split_whitespace().any(|word| {
            HEDGES.contains(&word) || matches!(word, "not" | "never" | "cannot" | "no")
        });
    (!uncertain).then_some(statement)
}

struct Terms {
    value: String,
    names: Vec<String>,
}

impl Terms {
    fn matches(&self, statement: &str) -> bool {
        statement.contains(&self.value) && self.names.iter().any(|name| statement.contains(name))
    }
}

type SpeakerTracks = BTreeMap<usize, Vec<usize>>;

fn index_tracks(terms: &[Terms], tracks: &[BeliefTrack<'_>]) -> HashMap<String, SpeakerTracks> {
    let mut speakers = HashMap::<String, SpeakerTracks>::new();
    for (index, track) in tracks.iter().enumerate() {
        let speaker = folded(track.speaker);
        if speaker.is_empty()
            || track.changes.is_empty()
            || track.changes.iter().any(|change| change.day.is_none())
        {
            continue;
        }
        let Some(proposition) = assertion(track.proposition) else {
            continue;
        };
        let by_fact = speakers.entry(speaker).or_default();
        for (fact, terms) in terms.iter().enumerate() {
            if terms.matches(&proposition) {
                by_fact.entry(fact).or_default().push(index);
            }
        }
    }
    speakers.retain(|_, facts| !facts.is_empty());
    speakers
}

fn judge(
    history: &[(usize, &BeliefChange)],
    day: i64,
    affirms: bool,
) -> Option<(usize, DialogueReason)> {
    let earlier = history.partition_point(|(_, change)| change.day < Some(day));
    if history
        .get(earlier)
        .is_some_and(|(_, change)| change.day == Some(day))
    {
        return None;
    }
    let &(index, change) = history.get(earlier.saturating_sub(1))?;
    let value = match change.stance {
        Stance::Know(value) | Stance::Believe(value) => value,
        Stance::Uncertain | Stance::Unknown => return None,
    };
    if earlier == 0 {
        (affirms && value).then_some((index, DialogueReason::BeforeLearned))
    } else {
        (affirms != value).then_some((index, DialogueReason::AgainstBelief))
    }
}

/// Checks attributed statements against dated beliefs. A line cannot be ordered against a
/// change on its own day or a change with no date. The English fact reader identifies denials.
/// An affirmation requires both a subject name and the recorded value in the line and proposition.
/// Supply unique fact IDs, unambiguous subject names and a consistent date and order per scene.
pub fn dialogue_beliefs(
    facts: &[DeclaredFact],
    lines: &[DialogueLine<'_>],
    tracks: &[BeliefTrack<'_>],
    language: &str,
) -> DialogueReport {
    let mut report = DialogueReport::default();
    if facts.is_empty() || lines.is_empty() || tracks.is_empty() {
        return report;
    }
    let terms: Vec<_> = facts
        .iter()
        .map(|fact| Terms {
            value: phrase(&fact.value),
            names: fact.subject_names.iter().map(|name| phrase(name)).collect(),
        })
        .collect();
    let speakers = index_tracks(&terms, tracks);
    let mut groups = BTreeMap::<_, Vec<_>>::new();
    let mut seen = HashSet::new();
    for (index, line) in lines.iter().enumerate() {
        let (Some(speaker), Some(day)) = (line.speaker, line.day) else {
            continue;
        };
        let Some((speaker, by_fact)) = speakers.get_key_value(&folded(speaker)) else {
            continue;
        };
        if !line.scene_id.is_empty() && seen.insert((line.scene_id, speaker, line.text.trim())) {
            groups
                .entry((line.order, line.scene_id, day))
                .or_default()
                .push((index, by_fact));
        }
    }
    if groups.is_empty() {
        return report;
    }
    let scenes: Vec<_> = groups
        .iter()
        .map(|(&(order, id, day), group)| StoryScene {
            id: id.into(),
            order,
            day: Some(day),
            sentences: group
                .iter()
                .map(|&(i, _)| sentence(lines[i].text))
                .collect(),
        })
        .collect();
    let read = declared_fact_findings(facts, &scenes, language);
    report.truncated = read.truncated;
    let unsupported: HashSet<_> = read.unassessed.iter().map(|u| u.fact_id.as_str()).collect();
    let mut denials = HashMap::<_, HashSet<_>>::new();
    for hit in &read.findings {
        denials
            .entry((hit.scene_id.as_str(), hit.sentence))
            .or_default()
            .insert(hit.fact_id.as_str());
    }
    let histories: Vec<_> = tracks
        .iter()
        .map(|track| {
            let mut ordered: Vec<_> = track.changes.iter().enumerate().collect();
            ordered.sort_by_key(|(_, change)| (change.day, change.sequence));
            ordered
        })
        .collect();
    for (scene, ((_, id, day), group)) in scenes.iter().zip(groups) {
        for (sentence, _, quote) in narration(&scene.sentences) {
            let (line, by_fact) = group[sentence];
            let denied = denials.get(&(id, sentence));
            let statement = denied.is_none().then(|| assertion(quote)).flatten();
            for (&fact, candidates) in by_fact {
                let record = &facts[fact];
                if let Some(denied) = denied {
                    if !denied.contains(record.id.as_str()) {
                        continue;
                    }
                } else if unsupported.contains(record.id.as_str())
                    || !statement
                        .as_ref()
                        .is_some_and(|text| terms[fact].matches(text))
                    || holds(record, scene) != Some(true)
                {
                    continue;
                }
                for &track in candidates {
                    let Some((change, reason)) = judge(&histories[track], day, denied.is_none())
                    else {
                        continue;
                    };
                    if report.findings.len() == MAX_STORY_FINDINGS {
                        report.truncated = true;
                        return report;
                    }
                    report.findings.push(DialogueFinding {
                        line,
                        fact,
                        track,
                        change,
                        reason,
                    });
                }
            }
            // After the last covered line a missing denial can no longer support an affirmation.
            if read.truncated
                && read
                    .findings
                    .last()
                    .is_some_and(|last| last.scene_id == id && last.sentence == sentence)
            {
                return report;
            }
        }
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::continuity::story_rules::{FactKind, declared_facts::StoryBound};

    const AGREES: &str = "Mara was 29 years old,";
    const DENIES: &str = "Mara was 31 years old,";

    fn age() -> DeclaredFact {
        DeclaredFact {
            id: "age".into(),
            subject_id: "mara".into(),
            subject_names: vec!["Mara".into()],
            attribute: "Age".into(),
            value: "29".into(),
            kind: FactKind::Number,
            valid_from: vec![],
            valid_to: vec![],
        }
    }

    fn line<'a>(scene_id: &'a str, order: usize, day: i64, text: &'a str) -> DialogueLine<'a> {
        DialogueLine {
            scene_id,
            order,
            day: Some(day),
            speaker: Some("Len"),
            text,
        }
    }

    fn change(day: i64, sequence: u32, stance: Stance) -> BeliefChange {
        BeliefChange {
            day: Some(day),
            sequence,
            stance,
        }
    }

    fn track(changes: &[BeliefChange]) -> BeliefTrack<'_> {
        BeliefTrack {
            speaker: "LEN",
            proposition: "Mara was 29 years old",
            changes,
        }
    }

    #[test]
    fn follows_the_speaker_even_when_their_belief_is_wrong() {
        let changes = [
            change(5, 3, Stance::Know(true)),
            change(1, 2, Stance::Believe(false)),
            change(1, 1, Stance::Know(true)),
        ];
        let lines = [
            line("later", 1, 6, DENIES),
            line("earlier", 0, 2, DENIES),
            line("earlier", 0, 2, AGREES),
            line("later", 1, 6, DENIES),
        ];
        let other = BeliefTrack {
            speaker: "Lenny",
            ..track(&changes)
        };
        let found = dialogue_beliefs(&[age()], &lines, &[other, track(&changes)], "en-US");
        assert_eq!(
            found.findings,
            [
                DialogueFinding {
                    line: 2,
                    fact: 0,
                    track: 1,
                    change: 1,
                    reason: DialogueReason::AgainstBelief,
                },
                DialogueFinding {
                    line: 0,
                    fact: 0,
                    track: 1,
                    change: 0,
                    reason: DialogueReason::AgainstBelief,
                },
            ]
        );
    }

    #[test]
    fn learning_in_a_flashback_requires_a_dated_unambiguous_change() {
        let early = line("early", 1, 2, AGREES);
        let lines = [
            line("late", 0, 6, AGREES),
            early,
            line("same", 2, 3, AGREES),
            DialogueLine { day: None, ..early },
            DialogueLine {
                speaker: None,
                ..early
            },
        ];
        let learns = change(3, 1, Stance::Know(true));
        let dated = [change(5, 2, Stance::Know(true)), learns];
        let unclear = [
            learns,
            BeliefChange {
                day: None,
                ..learns
            },
        ];
        let uncertain = [change(3, 1, Stance::Uncertain)];
        let forgets = [change(3, 1, Stance::Unknown)];
        let tracks = [
            track(&dated),
            track(&unclear),
            track(&uncertain),
            track(&forgets),
        ];
        assert_eq!(
            dialogue_beliefs(&[age()], &lines, &tracks, "en").findings,
            [DialogueFinding {
                line: 1,
                fact: 0,
                track: 0,
                change: 1,
                reason: DialogueReason::BeforeLearned,
            }]
        );
    }

    #[test]
    fn affirmations_respect_fact_bounds_and_unsupported_claims() {
        let mut fact = age();
        fact.valid_from.push(StoryBound {
            day: Some(4),
            order: Some(2),
        });
        let lines = [
            line("earlier", 0, 3, AGREES),
            line("same-day", 1, 4, AGREES),
            line("bound", 2, 4, AGREES),
            line("bound", 2, 4, "Was Mara 29 years old?"),
            line("bound", 2, 4, "Perhaps Mara was 29 years old."),
            line("bound", 2, 4, "Mara was not 29 years old."),
            line("bound", 2, 4, "Marabelle was 29 years old."),
        ];
        let changes = [change(1, 1, Stance::Believe(false))];
        let check = |language| {
            dialogue_beliefs(
                std::slice::from_ref(&fact),
                &lines,
                &[track(&changes)],
                language,
            )
        };
        assert!(check("fr").findings.is_empty());
        let found = check("en").findings;
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].line, 2);
    }

    #[test]
    fn either_reader_signals_only_real_overflow() {
        let ids: Vec<_> = (0..=MAX_STORY_FINDINGS).map(|n| n.to_string()).collect();
        for (text, stance) in [
            (DENIES, Stance::Know(true)),
            (AGREES, Stance::Believe(false)),
        ] {
            let changes = [change(1, 1, stance)];
            let lines: Vec<_> = ids
                .iter()
                .enumerate()
                .map(|(i, id)| line(id, i, 2, text))
                .collect();
            for n in MAX_STORY_FINDINGS - 1..=MAX_STORY_FINDINGS + 1 {
                let found = dialogue_beliefs(&[age()], &lines[..n], &[track(&changes)], "en");
                assert_eq!(found.findings.len(), n.min(MAX_STORY_FINDINGS));
                assert_eq!(found.truncated, n > MAX_STORY_FINDINGS);
            }
        }
    }
}
