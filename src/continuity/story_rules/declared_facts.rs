//! Facts a writer recorded about a person, checked against what the narration plainly states.
//!
//! The record can be about anything: the field's own label is what the prose is searched for.
//! A finding needs the narrator, not a character, to state a different value for the same named
//! person in wording the reader fully recognizes; everything else is left alone. What cannot be
//! checked comes back in [`FactReport::unassessed`] with the reason, so that silence about a
//! fact is never mistaken for agreement.

use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::ops::Range;

use serde::{Deserialize, Serialize};

use super::{MAX_STORY_FINDINGS, StoryScene};

mod appearance;
mod readers;
mod text;

#[cfg(test)]
mod tests;

use appearance::Feature;
use readers::{Act, Mention, Reader, Shade};
pub(super) use text::{folded, narration};
use text::{number, runs_on, words};

/// Where a fact starts or stops holding.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoryBound {
    /// Story day, as in [`StoryScene::day`].
    pub day: Option<i64>,
    /// Reading position of the scene that sets the bound, as in [`StoryScene::order`]. `None`
    /// for a bound given only as a day.
    pub order: Option<usize>,
}

/// How a recorded value is compared with the prose.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FactKind {
    /// One of a closed list of values that exclude each other.
    Choice {
        alternatives: Vec<String>,
    },
    /// A colour of something the label names: "Eye colour", "Hair", "Cloak colour".
    Colour,
    /// A whole number: an age, or how many of the label there are.
    Number,
    Date,
    /// Another entity. `alternatives` are the names of the other entities it could have been,
    /// without other names of the recorded one.
    Entity {
        alternatives: Vec<String>,
    },
    /// A lasting condition and what it rules out, as plain verb phrases: "run", "speak",
    /// "ride horses", "use left hand". A lost hand or arm and a leg injury rule out their own acts and need no
    /// phrase.
    State {
        forbids: Vec<String>,
    },
    /// Free wording. Never assessed.
    Text,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeclaredFact {
    pub id: String,
    pub subject_id: String,
    /// The names the prose uses for the subject.
    pub subject_names: Vec<String>,
    /// The writer's own label.
    pub attribute: String,
    pub value: String,
    pub kind: FactKind,
    /// The fact holds from the latest of these on.
    #[serde(default)]
    pub valid_from: Vec<StoryBound>,
    /// The fact holds up to and including the earliest of these.
    #[serde(default)]
    pub valid_to: Vec<StoryBound>,
}

/// A sentence that contradicts a recorded fact.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FactFinding {
    pub fact_id: String,
    pub scene_id: String,
    /// Index into the scene's sentences.
    pub sentence: usize,
    /// The sentence, trimmed.
    pub quote: String,
    /// Byte range of the contradicting words in the sentence as given.
    pub span: Range<usize>,
    /// What the prose states.
    pub found: String,
}

/// Why a fact was not checked, or not in full.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UnassessedReason {
    /// No reader for this kind in the prose's language.
    Language,
    /// The value is free wording, or not a value of its kind.
    Unreadable,
    /// The subject has no name, or shares every name with another subject.
    Name,
    /// The story mentions dyed hair or a wig, so a recorded hair colour settles nothing.
    HairChanges,
    /// Some of what a state forbids is worded too loosely to find ("see", "fly"); the rest was
    /// checked.
    PartlyRead,
    /// The value changes through any story and the fact does not say when it holds.
    NeedsBounds,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UnassessedFact {
    pub fact_id: String,
    pub reason: UnassessedReason,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FactReport {
    pub findings: Vec<FactFinding>,
    pub unassessed: Vec<UnassessedFact>,
    /// At least one more contradiction was found beyond the reporting limit.
    #[serde(skip)]
    pub truncated: bool,
}

/// Languages `kind` can be checked in, as primary language subtags.
pub fn supported_languages(kind: &FactKind) -> &'static [&'static str] {
    match kind {
        FactKind::Text => &[],
        _ => &["en"],
    }
}

/// Whether `scene` is before, at or after `bound`. Dates decide when both are known and differ;
/// two scenes on one day are not ordered.
fn compare(scene: &StoryScene, bound: &StoryBound) -> Option<Ordering> {
    if bound.order == Some(scene.order) {
        return Some(Ordering::Equal);
    }
    if let (Some(at), Some(day)) = (scene.day, bound.day) {
        let found = at.cmp(&day);
        return (found.is_ne() || bound.order.is_none()).then_some(found);
    }
    bound.order.map(|order| scene.order.cmp(&order))
}

/// Whether the fact holds in `scene`. One bound that rules the scene out is enough; otherwise a
/// bound that cannot be placed leaves the answer open.
pub(super) fn holds(fact: &DeclaredFact, scene: &StoryScene) -> Option<bool> {
    let from = fact
        .valid_from
        .iter()
        .map(|bound| compare(scene, bound).map(Ordering::is_ge));
    let to = fact
        .valid_to
        .iter()
        .map(|bound| compare(scene, bound).map(Ordering::is_le));
    let mut open = false;
    for within in from.chain(to) {
        match within {
            Some(false) => return Some(false),
            None => open = true,
            Some(true) => {}
        }
    }
    (!open).then_some(true)
}

fn colour_reader(label: &str, value: &str) -> Option<Reader> {
    if let Some(feature) = appearance::field(label) {
        return Some(Reader::Feature(
            feature,
            appearance::recorded(feature, value)?,
        ));
    }
    let noun = label
        .strip_suffix(" color")
        .or_else(|| label.strip_suffix(" colour"))
        .or_else(|| label.strip_prefix("color of "))
        .or_else(|| label.strip_prefix("colour of "))
        .unwrap_or(label);
    // These change colour with a mood or the weather.
    if matches!(
        noun,
        "face"
            | "countenance"
            | "complexion"
            | "brow"
            | "forehead"
            | "cheek"
            | "cheeks"
            | "lips"
            | "nose"
            | "hands"
            | "fingers"
            | "knuckles"
    ) {
        return None;
    }
    let words = words(value);
    let mut shades = words.iter().filter_map(|w| Shade::of(&w.text));
    let shade = shades.next()?;
    let plain = words
        .iter()
        .all(|w| Shade::of(&w.text).is_some() || appearance::PLAIN.contains(&w.text.as_str()));
    (plain && shades.next().is_none()).then(|| Reader::Shade {
        noun: noun.into(),
        shade,
    })
}

fn number_reader(label: &str, value: &str) -> Option<Reader> {
    let words = words(value);
    let (value, taken) = number(&words)?;
    let rest: Vec<&str> = words[taken..].iter().map(|w| w.text.as_str()).collect();
    if label == "age" {
        return matches!(rest.as_slice(), [] | ["years"] | ["years", "old"])
            .then_some(Reader::Age(value));
    }
    rest.is_empty().then(|| Reader::Count {
        label: label.into(),
        value,
    })
}

/// Whether `value` says the limb on `side` is gone: "lost her left hand", "no left arm", "left
/// hand amputated".
fn lost(value: &[&str], side: &str, limb: &str) -> bool {
    const BEFORE: [&str; 5] = ["lost", "missing", "no", "without", "amputated"];
    const AFTER: [&str; 5] = ["lost", "missing", "gone", "amputated", "severed"];
    (0..value.len().saturating_sub(1)).any(|at| {
        if value[at] != side || value[at + 1] != limb {
            return false;
        }
        let possessive = at > 0 && matches!(value[at - 1], "her" | "his" | "their" | "a" | "the");
        at.checked_sub(if possessive { 2 } else { 1 })
            .is_some_and(|lead| BEFORE.contains(&value[lead]))
            || value.get(at + 2).is_some_and(|word| AFTER.contains(word))
    })
}

fn state_reader(value: &str, forbids: &[String]) -> Option<Reader> {
    let value = folded(value);
    let words: Vec<&str> = value.split(' ').collect();
    let mut acts = Vec::new();
    for side in ["left", "right"] {
        for limb in ["arm", "hand"] {
            if lost(&words, side, limb) {
                acts.push(Act::Limb { side, limb });
            }
        }
    }
    if matches!(
        value.as_str(),
        "injured"
            | "injured leg"
            | "injured ankle"
            | "broken leg"
            | "sprained ankle"
            | "unable to run"
            | "cannot run"
            | "can t run"
    ) {
        acts.push(Act::Run);
    }
    acts.extend(forbids.iter().filter_map(|phrase| Act::parse(phrase)));
    (!acts.is_empty()).then_some(Reader::State(acts))
}

/// The reader for one fact, or why it has none.
fn reader(fact: &DeclaredFact) -> Result<Reader, UnassessedReason> {
    let label = folded(&fact.attribute);
    let bare = |name: &str| {
        let name = folded(name);
        ["the ", "a ", "an "]
            .iter()
            .find_map(|article| name.strip_prefix(article))
            .map_or_else(|| name.clone(), str::to_owned)
    };
    let value = bare(&fact.value);
    let others = |names: &[String]| {
        let mut names: Vec<String> = names.iter().map(|name| bare(name)).collect();
        names.retain(|name| !name.is_empty() && *name != value);
        names
    };
    if label.is_empty() || value.is_empty() {
        return Err(UnassessedReason::Unreadable);
    }
    match &fact.kind {
        FactKind::Text => None,
        FactKind::Colour => colour_reader(&label, &fact.value),
        FactKind::Number => number_reader(&label, &fact.value),
        FactKind::Date => readers::date(&words(&fact.value)).map(|date| Reader::Date {
            label: label.clone(),
            date,
        }),
        FactKind::State { forbids } => state_reader(&fact.value, forbids),
        FactKind::Choice { alternatives } => Some(Reader::Choice {
            others: others(alternatives),
            label: label.clone(),
            value: value.clone(),
        }),
        FactKind::Entity { alternatives } => {
            let moves = matches!(label.as_str(), "location" | "current location");
            if moves && fact.valid_from.is_empty() && fact.valid_to.is_empty() {
                return Err(UnassessedReason::NeedsBounds);
            }
            Some(Reader::Entity {
                others: others(alternatives),
                label: label.clone(),
                value: value.clone(),
            })
        }
    }
    .ok_or(UnassessedReason::Unreadable)
}

/// The facts about one attribute of one subject. They are read together: a value is a
/// contradiction only when every fact that holds in the scene rules it out.
struct Group<'a> {
    facts: Vec<(&'a DeclaredFact, Option<Reader>)>,
}

impl<'a> Group<'a> {
    fn contradicted(
        &self,
        scene: &StoryScene,
        mention: &Mention<'_>,
    ) -> Option<(&'a DeclaredFact, readers::Stated)> {
        let mut first = None;
        for (fact, reader) in &self.facts {
            if let Some(reader) = reader {
                let stated = reader.contradicted(mention);
                match (holds(fact, scene), stated) {
                    (Some(false), _) => {}
                    (Some(true), Some(stated)) => first = first.or(Some((*fact, stated))),
                    _ => return None,
                }
            } else if holds(fact, scene) != Some(false) {
                return None;
            }
        }
        first
    }
}

/// Names as words, by their first word.
struct Names {
    by_first: HashMap<String, Vec<(Vec<String>, usize)>>,
}

impl Names {
    /// Every place a subject is named in `quote`, longest name first at each place.
    fn find(&self, quote: &str) -> Vec<(usize, Range<usize>)> {
        let words = words(quote);
        let mut out = Vec::new();
        let mut at = 0;
        while at < words.len() {
            let hit = self.by_first.get(&words[at].text).and_then(|names| {
                names.iter().find(|(name, _)| {
                    words.get(at..at + name.len()).is_some_and(|part| {
                        part.iter().zip(name).all(|(w, n)| w.text == *n)
                            && part.iter().skip(1).all(|w| runs_on(w.gap))
                            && quote[part[0].range.clone()].starts_with(char::is_uppercase)
                    })
                })
            });
            let Some((name, subject)) = hit else {
                at += 1;
                continue;
            };
            let range = words[at].range.start..words[at + name.len() - 1].range.end;
            if !surname(quote, &words, at) {
                out.push((*subject, range));
            }
            at += name.len();
        }
        out
    }
}

/// Whether the name at word `at` follows another capitalized word that may belong to the same
/// name or make it someone else's: "Tom Mara", "Mrs. Vale".
fn surname(quote: &str, words: &[text::Word<'_>], at: usize) -> bool {
    let Some(before) = at.checked_sub(1).map(|n| &words[n]) else {
        return false;
    };
    matches!(words[at].gap, " " | ". ")
        && quote[before.range.clone()].starts_with(char::is_uppercase)
        && !(at == 1 && OPENERS.contains(&before.text.as_str()))
}

/// Words that open a sentence before a name without being part of it.
const OPENERS: &[&str] = &[
    "and", "as", "at", "but", "for", "if", "in", "now", "on", "so", "still", "the", "then",
    "though", "to", "when", "while", "with", "yet",
];

/// Checks every fact against the narration of `scenes`, which are in reading order. `language`
/// is the prose's BCP 47 tag; only English is read today.
///
/// Sentences with quoted speech in them and questions are skipped. Facts with the same subject
/// and attribute are read together, so a second recorded value that agrees with the prose ends
/// the matter.
pub fn declared_fact_findings(
    facts: &[DeclaredFact],
    scenes: &[StoryScene],
    language: &str,
) -> FactReport {
    let mut report = FactReport::default();
    let primary = language
        .split(['-', '_'])
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    let mut owners: HashMap<Vec<String>, HashSet<&str>> = HashMap::new();
    let split = |name: &str| -> Vec<String> { words(name).into_iter().map(|w| w.text).collect() };
    for fact in facts {
        for name in &fact.subject_names {
            owners
                .entry(split(name))
                .or_default()
                .insert(&fact.subject_id);
        }
    }
    let usable = |name: &str| {
        let name = split(name);
        !name.is_empty() && owners[&name].len() == 1
    };
    let mut hair_changes = None;
    let mut subjects: Vec<&str> = Vec::new();
    let mut names = Names {
        by_first: HashMap::new(),
    };
    let mut groups: Vec<BTreeMap<String, Group<'_>>> = Vec::new();
    for fact in facts {
        let reason = if !supported_languages(&fact.kind).contains(&primary.as_str()) {
            Err(match fact.kind {
                FactKind::Text => UnassessedReason::Unreadable,
                _ => UnassessedReason::Language,
            })
        } else if !fact.subject_names.iter().any(|name| usable(name)) {
            Err(UnassessedReason::Name)
        } else {
            reader(fact).and_then(|reader| {
                let hair = matches!(reader, Reader::Feature(Feature::Hair, _));
                if hair
                    && *hair_changes.get_or_insert_with(|| {
                        scenes
                            .iter()
                            .flat_map(|scene| &scene.sentences)
                            .any(|sentence| appearance::changes_hair(sentence))
                    })
                {
                    return Err(UnassessedReason::HairChanges);
                }
                Ok(reader)
            })
        };
        let reader = match reason {
            Ok(reader) => {
                if let FactKind::State { forbids } = &fact.kind
                    && forbids.iter().any(|phrase| Act::parse(phrase).is_none())
                {
                    report.unassessed.push(UnassessedFact {
                        fact_id: fact.id.clone(),
                        reason: UnassessedReason::PartlyRead,
                    });
                }
                Some(reader)
            }
            Err(reason) => {
                report.unassessed.push(UnassessedFact {
                    fact_id: fact.id.clone(),
                    reason,
                });
                None
            }
        };
        let subject = subjects
            .iter()
            .position(|id| *id == fact.subject_id)
            .unwrap_or_else(|| {
                subjects.push(&fact.subject_id);
                groups.push(BTreeMap::new());
                subjects.len() - 1
            });
        for name in fact.subject_names.iter().filter(|name| usable(name)) {
            let name = split(name);
            let same_first = names.by_first.entry(name[0].clone()).or_default();
            if !same_first.iter().any(|(known, _)| *known == name) {
                same_first.push((name, subject));
            }
        }
        // States are independent of each other: each forbids its own acts.
        let key = match fact.kind {
            FactKind::State { .. } => format!("{}\u{0}{}", folded(&fact.attribute), fact.id),
            _ => folded(&fact.attribute),
        };
        groups[subject]
            .entry(key)
            .or_insert_with(|| Group { facts: Vec::new() })
            .facts
            .push((fact, reader));
    }
    for names in names.by_first.values_mut() {
        names.sort_by_key(|(name, _)| std::cmp::Reverse(name.len()));
    }
    for groups in &mut groups {
        groups.retain(|_, group| group.facts.iter().any(|(_, reader)| reader.is_some()));
    }

    for scene in scenes {
        for (sentence, offset, quote) in narration(&scene.sentences) {
            let found = names.find(quote);
            for (subject, range) in &found {
                let mention = Mention {
                    quote,
                    name: range.clone(),
                    alone: range.start == 0 && found.iter().all(|(other, _)| other == subject),
                };
                for group in groups[*subject].values() {
                    let Some((fact, stated)) = group.contradicted(scene, &mention) else {
                        continue;
                    };
                    if report.findings.len() >= MAX_STORY_FINDINGS {
                        report.truncated = true;
                        return report;
                    }
                    report.findings.push(FactFinding {
                        fact_id: fact.id.clone(),
                        scene_id: scene.id.clone(),
                        sentence,
                        quote: quote.into(),
                        span: stated.range.start + offset..stated.range.end + offset,
                        found: stated.value,
                    });
                }
            }
        }
    }
    report
}
