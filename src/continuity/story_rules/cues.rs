//! Two English rules that read cue words in the prose. Both are table-driven: a row is a cue the
//! rule understands, and adding a row needs one fixture in `tests.rs`.
//!
//! - `disclosure_after_assertion`: a scene says a secret was told "for the first time", and an
//!   earlier scene already has someone state the same thing as fact.
//! - `obstacle_then_use`: a needed item (the key that would unlock a door) is reported out of
//!   reach, and within two scenes it is used with no recovery shown.

use std::collections::HashSet;

use super::{MAX_STORY_FINDINGS, StoryFinding, StoryScene};

pub const DISCLOSURE_AFTER_ASSERTION: &str = "disclosure_after_assertion";
pub const OBSTACLE_THEN_USE: &str = "obstacle_then_use";

/// Verbs that make "the first time ..." a disclosure.
const DISCLOSURE_VERBS: &[&str] = &[
    "revealed",
    "disclosed",
    "confessed",
    "admitted",
    "told",
    "shown",
    "shared",
];

/// A claim that carries one of these is a guess or a worry, not an assertion.
pub(super) const HEDGES: &[&str] = &[
    "might", "maybe", "perhaps", "think", "thought", "guess", "suppose", "suspect", "wonder",
    "probably", "possibly", "if",
];

/// Words that never make a shared phrase distinctive.
const COMMON: &[&str] = &[
    "the", "a", "an", "of", "to", "in", "on", "under", "over", "at", "by", "for", "and", "or",
    "is", "was", "were", "are", "be", "been", "i", "you", "he", "she", "it", "we", "they", "my",
    "your", "his", "her", "their", "our", "that", "this", "with", "from", "as", "had", "has",
    "have", "did", "do", "not", "no", "so", "but", "there", "here", "know", "said", "told", "now",
    "s", "t",
];

/// A tool and the item that must be in hand to use it.
struct Instrument {
    uses: &'static [&'static str],
    items: &'static [&'static str],
}

const INSTRUMENTS: &[Instrument] = &[
    Instrument {
        uses: &["unlock", "unlocked", "unlocks", "unlocking"],
        items: &["key", "keys"],
    },
    Instrument {
        uses: &["lit", "ignited", "kindled"],
        items: &["match", "matches", "lighter", "flint", "tinder"],
    },
];

/// Word sequences that put an item out of reach. Contractions split at the apostrophe.
const OBSTACLES: &[&[&str]] = &[
    &["could", "not", "reach"],
    &["couldn", "t", "reach"],
    &["could", "not", "find"],
    &["couldn", "t", "find"],
    &["had", "lost"],
    &["has", "lost"],
    &["had", "fallen", "through"],
    &["had", "misplaced"],
    &["was", "missing"],
    &["were", "missing"],
    &["was", "gone"],
    &["was", "stolen"],
    &["was", "broken"],
];

/// Verbs that show an item coming back into reach, when the item is named with them.
const RECOVERIES: &[&str] = &[
    "found",
    "reached",
    "retrieved",
    "recovered",
    "fished",
    "produced",
    "handed",
    "passed",
    "supplied",
    "fetched",
    "brought",
    "pulled",
    "slipped",
    "picked",
    "located",
    "borrowed",
    "returned",
    "tossed",
    "threw",
    "gave",
    "took",
    "mended",
    "repaired",
];

/// Words before a use verb that make it a state, not an act ("the door was unlocked").
const PASSIVE: &[&str] = &[
    "was", "were", "been", "be", "remained", "stayed", "already", "never",
];

/// How many scenes after the obstacle the item may be used without a shown recovery.
const SCENE_WINDOW: usize = 2;

fn words(sentence: &str) -> Vec<String> {
    sentence
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
        .collect()
}

fn has_phrase(haystack: &[String], phrase: &[&str]) -> bool {
    haystack
        .windows(phrase.len())
        .any(|window| window.iter().zip(phrase).all(|(a, b)| a.as_str() == *b))
}

fn distinctive(word: &str) -> bool {
    word.len() >= 3 && !COMMON.contains(&word)
}

fn is_spoken(sentence: &str) -> bool {
    sentence.contains(['"', '“', '”', '«'])
}

fn is_hedged(sentence: &str, words: &[String]) -> bool {
    sentence.contains('?') || words.iter().any(|word| HEDGES.contains(&word.as_str()))
}

/// Where `a` is placed before `b` in the story: by day when both are dated and differ, else by
/// reading order.
fn precedes(a: &StoryScene, b: &StoryScene) -> bool {
    match (a.day, b.day) {
        (Some(x), Some(y)) if x != y => x < y,
        _ => a.order < b.order,
    }
}

/// The longest run of words both sentences share, with at least three words of which two are
/// distinctive.
fn shared_phrase(a: &[String], b: &[String]) -> Option<String> {
    let mut best = (0usize, 0usize, 0usize);
    for i in 0..a.len() {
        for j in 0..b.len() {
            let mut run = 0;
            while i + run < a.len() && j + run < b.len() && a[i + run] == b[j + run] {
                run += 1;
                if run >= 3 {
                    let distinct = a[i..i + run].iter().filter(|w| distinctive(w)).count();
                    if distinct >= 2 && (distinct, run) > (best.0, best.1) {
                        best = (distinct, run, i);
                    }
                }
            }
        }
    }
    (best.0 >= 2).then(|| a[best.2..best.2 + best.1].join(" "))
}

fn is_disclosure(words: &[String]) -> bool {
    has_phrase(words, &["first", "time"])
        && words
            .iter()
            .any(|word| DISCLOSURE_VERBS.contains(&word.as_str()))
}

/// A claim stated as fact in one scene, then disclosed "for the first time" in a later one.
fn disclosure_after_assertion(scenes: &[StoryScene], out: &mut Vec<StoryFinding>) {
    let tokens: Vec<Vec<Vec<String>>> = scenes
        .iter()
        .map(|scene| scene.sentences.iter().map(|s| words(s)).collect())
        .collect();
    let mut seen = HashSet::new();
    for (b, later) in scenes.iter().enumerate() {
        for (r, reveal) in later.sentences.iter().enumerate() {
            if !is_disclosure(&tokens[b][r]) {
                continue;
            }
            let statements = &tokens[b][r.saturating_sub(3)..=r];
            let first = r.saturating_sub(3);
            'earlier: for (a, earlier) in scenes.iter().enumerate() {
                if a == b || !precedes(earlier, later) {
                    continue;
                }
                for (t, claim) in earlier.sentences.iter().enumerate() {
                    if !is_spoken(claim) || is_hedged(claim, &tokens[a][t]) {
                        continue;
                    }
                    let phrase = statements
                        .iter()
                        .enumerate()
                        .filter(|(n, _)| !is_hedged(&later.sentences[first + n], &statements[*n]))
                        .find_map(|(_, spoken)| shared_phrase(&tokens[a][t], spoken));
                    let Some(phrase) = phrase else { continue };
                    if seen.insert((phrase.clone(), a, b)) {
                        out.push(StoryFinding {
                            detail: DISCLOSURE_AFTER_ASSERTION,
                            key: format!("{phrase}:{}:{}", earlier.id, later.id),
                            subjects: vec![phrase],
                            evidence: vec![
                                (earlier.id.clone(), claim.clone()),
                                (later.id.clone(), reveal.clone()),
                            ],
                        });
                    }
                    break 'earlier;
                }
            }
        }
    }
}

/// The item of `instrument` named in sentence `at` or the one before it.
fn named_item(instrument: &Instrument, tokens: &[Vec<String>], at: usize) -> Option<&'static str> {
    let from = at.saturating_sub(1);
    instrument.items.iter().copied().find(|item| {
        tokens[from..=at]
            .iter()
            .any(|sentence| sentence.iter().any(|word| word.as_str() == *item))
    })
}

/// An item reported out of reach, then used with no recovery between.
fn obstacle_then_use(scenes: &[StoryScene], out: &mut Vec<StoryFinding>) {
    for (a, scene) in scenes.iter().enumerate() {
        let tokens: Vec<Vec<String>> = scene.sentences.iter().map(|s| words(s)).collect();
        for (i, sentence) in tokens.iter().enumerate() {
            if !OBSTACLES.iter().any(|cue| has_phrase(sentence, cue)) {
                continue;
            }
            for instrument in INSTRUMENTS {
                let Some(item) = named_item(instrument, &tokens, i) else {
                    continue;
                };
                if let Some(finding) = first_use(scenes, a, i, instrument, item) {
                    out.push(finding);
                }
            }
        }
    }
}

/// Walks the sentences after the obstacle. A sentence that names the item with a recovery verb,
/// or uses the tool with the item named, ends the search with no finding.
fn first_use(
    scenes: &[StoryScene],
    scene: usize,
    sentence: usize,
    instrument: &Instrument,
    item: &'static str,
) -> Option<StoryFinding> {
    let origin = &scenes[scene];
    for later in scenes.iter().skip(scene).take(SCENE_WINDOW + 1) {
        if later.id != origin.id && !precedes(origin, later) {
            continue;
        }
        let skip = if later.id == origin.id {
            sentence + 1
        } else {
            0
        };
        for (n, text) in later.sentences.iter().enumerate().skip(skip) {
            let tokens = words(text);
            let names_item = instrument
                .items
                .iter()
                .any(|name| tokens.iter().any(|word| word.as_str() == *name));
            if names_item && tokens.iter().any(|w| RECOVERIES.contains(&w.as_str())) {
                return None;
            }
            let used = tokens.iter().enumerate().find(|(at, word)| {
                instrument.uses.contains(&word.as_str())
                    && !(*at > 0 && PASSIVE.contains(&tokens[*at - 1].as_str()))
            });
            let Some((_, verb)) = used else { continue };
            if names_item {
                return None;
            }
            return Some(StoryFinding {
                detail: OBSTACLE_THEN_USE,
                key: format!("{item}:{}:{}:{n}", origin.id, later.id),
                subjects: vec![item.into(), verb.clone()],
                evidence: vec![
                    (origin.id.clone(), origin.sentences[sentence].clone()),
                    (later.id.clone(), text.clone()),
                ],
            });
        }
    }
    None
}

/// Reads `scenes`, given in reading order, for both cue rules. English only.
///
/// Two dated scenes on different days compare by day; every other pair by reading order.
pub fn cue_findings(scenes: &[StoryScene]) -> Vec<StoryFinding> {
    let mut found = check(scenes);
    found.truncate(MAX_STORY_FINDINGS);
    found
}

pub(super) fn check(scenes: &[StoryScene]) -> Vec<StoryFinding> {
    let mut out = Vec::new();
    disclosure_after_assertion(scenes, &mut out);
    obstacle_then_use(scenes, &mut out);
    out
}
