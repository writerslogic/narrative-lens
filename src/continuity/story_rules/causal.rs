//! Checks on the author's causal annotations against story time, reading order and the current
//! prose.
//!
//! - `causal_chain_order`: an effect dated before an ancestor cause that is only reached through
//!   undated links, so no single link is dated at both ends;
//! - `causal_reading_order`: an effect told before its cause when a date is missing, so story
//!   time cannot excuse it;
//! - `causal_cause_cut`: the annotated passage of a cause is in no manuscript scene any more;
//! - `causal_cause_moved`: the annotated passage of a cause now lives in a different scene;
//! - `effect_before_cause`: one link dated at both ends, with the effect first.

use std::collections::{BTreeSet, HashMap, HashSet};

use super::{MAX_STORY_FINDINGS, StoryFinding, StoryLink, StoryScene, has_quote, normalized_quote};

pub const CHAIN_ORDER: &str = "causal_chain_order";
pub const READING_ORDER: &str = "causal_reading_order";
pub const CAUSE_CUT: &str = "causal_cause_cut";
pub const CAUSE_MOVED: &str = "causal_cause_moved";
pub const EFFECT_BEFORE_CAUSE: &str = "effect_before_cause";

/// Most ancestors followed from one effect.
const MAX_ANCESTORS: usize = 2_000;
/// Most causes searched for in other scenes in one run.
const MAX_QUOTE_SEARCHES: usize = 200;

fn finding(detail: &'static str, link: &StoryLink, cause_scene: &str) -> StoryFinding {
    StoryFinding {
        detail,
        key: format!("{}:{}", link.cause, link.effect),
        subjects: vec![link.cause_text.clone(), link.effect_text.clone()],
        evidence: vec![
            (cause_scene.to_string(), link.cause_quote.clone()),
            (link.effect_scene.clone(), link.effect_quote.clone()),
        ],
    }
}

/// Checks `links` against the manuscript and reports everything but a single link dated at both
/// ends, which [`effect_before_cause_findings`] covers.
///
/// Two dated scenes compare by day alone; reading order decides only when a date is missing.
pub fn causal_findings(links: &[StoryLink], scenes: &[StoryScene]) -> Vec<StoryFinding> {
    let order = scenes.iter().map(|s| (s.id.clone(), s.order)).collect();
    let days = scenes
        .iter()
        .filter_map(|s| Some((s.id.clone(), s.day?)))
        .collect();
    let mut found = check(links, scenes, &order, &days);
    found.truncate(MAX_STORY_FINDINGS);
    found
}

/// Links whose effect starts before its cause. `starts` maps a dated scene to its start, in any
/// unit finer than or equal to a day; leave out scenes on another calendar. The key is
/// `effect:cause`.
pub fn effect_before_cause_findings(
    links: &[StoryLink],
    starts: &HashMap<String, i64>,
) -> Vec<StoryFinding> {
    links
        .iter()
        .filter(|link| {
            starts
                .get(&link.cause_scene)
                .zip(starts.get(&link.effect_scene))
                .is_some_and(|(cause, effect)| effect < cause)
        })
        .take(MAX_STORY_FINDINGS)
        .map(|link| StoryFinding {
            detail: EFFECT_BEFORE_CAUSE,
            key: format!("{}:{}", link.effect, link.cause),
            subjects: vec![link.effect_text.clone(), link.cause_text.clone()],
            evidence: vec![
                (link.effect_scene.clone(), link.effect_quote.clone()),
                (link.cause_scene.clone(), link.cause_quote.clone()),
            ],
        })
        .collect()
}

/// Checks `links` against the manuscript. `scenes` are in reading order, `order` maps manuscript
/// scenes to their position and `days` maps dated scenes to their story day.
pub(super) fn check(
    links: &[StoryLink],
    scenes: &[StoryScene],
    order: &HashMap<String, usize>,
    days: &HashMap<String, i64>,
) -> Vec<StoryFinding> {
    let texts: HashMap<&str, String> = scenes
        .iter()
        .map(|scene| {
            (
                scene.id.as_str(),
                normalized_quote(&scene.sentences.join(" ")),
            )
        })
        .collect();
    let mut out = Vec::new();
    let mut searches = 0;
    for link in links.iter().filter(|l| order.contains_key(&l.effect_scene)) {
        let quote = normalized_quote(&link.cause_quote);
        let present = texts
            .get(link.cause_scene.as_str())
            .is_some_and(|text| has_quote(text, &quote));
        if !present {
            if quote.is_empty() || searches >= MAX_QUOTE_SEARCHES {
                continue;
            }
            searches += 1;
            let elsewhere = scenes.iter().find(|scene| {
                scene.id != link.cause_scene
                    && texts
                        .get(scene.id.as_str())
                        .is_some_and(|text| has_quote(text, &quote))
            });
            out.push(match elsewhere {
                Some(scene) => finding(CAUSE_MOVED, link, &scene.id),
                None => finding(CAUSE_CUT, link, &link.cause_scene),
            });
            continue;
        }
        let dated = days.contains_key(&link.cause_scene) && days.contains_key(&link.effect_scene);
        if !dated
            && order
                .get(&link.cause_scene)
                .zip(order.get(&link.effect_scene))
                .is_some_and(|(cause, effect)| effect < cause)
        {
            out.push(finding(READING_ORDER, link, &link.cause_scene));
        }
    }
    chains(links, order, days, &mut out);
    out.sort_by(|a, b| (a.detail, &a.key).cmp(&(b.detail, &b.key)));
    out
}

/// An effect dated before an ancestor that sits behind one or more undated links.
fn chains(
    links: &[StoryLink],
    order: &HashMap<String, usize>,
    days: &HashMap<String, i64>,
    out: &mut Vec<StoryFinding>,
) {
    let mut parents: HashMap<&str, Vec<&StoryLink>> = HashMap::new();
    let mut effects = BTreeSet::new();
    for link in links {
        parents.entry(link.effect.as_str()).or_default().push(link);
        effects.insert(link.effect.as_str());
    }
    for effect in effects {
        let direct = &parents[effect];
        let Some(effect_day) = days.get(&direct[0].effect_scene).copied() else {
            continue;
        };
        if !order.contains_key(&direct[0].effect_scene) {
            continue;
        }
        let mut seen = HashSet::new();
        let mut stack: Vec<(&StoryLink, usize)> = direct.iter().rev().map(|l| (*l, 1)).collect();
        while let Some((link, depth)) = stack.pop() {
            if seen.len() >= MAX_ANCESTORS || !seen.insert(link.cause.as_str()) {
                continue;
            }
            match days.get(&link.cause_scene) {
                Some(&cause_day) => {
                    if depth > 1 && cause_day > effect_day && order.contains_key(&link.cause_scene)
                    {
                        let mut found = finding(CHAIN_ORDER, link, &link.cause_scene);
                        found.key = format!("{}:{}", link.cause, effect);
                        found.evidence[1] = (
                            direct[0].effect_scene.clone(),
                            direct[0].effect_quote.clone(),
                        );
                        found.subjects[1] = direct[0].effect_text.clone();
                        out.push(found);
                    }
                }
                None => {
                    if let Some(above) = parents.get(link.cause.as_str()) {
                        stack.extend(above.iter().rev().map(|l| (*l, depth + 1)));
                    }
                }
            }
        }
    }
}
