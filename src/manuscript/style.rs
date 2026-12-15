//! Judges a scene's sentence length and grade against the rest of the manuscript. A book written
//! in long sentences is reported once; only scenes that depart from it are listed one by one.
//! A limit the author set is kept as it is, and so are the limits of a short manuscript.

use std::collections::BTreeMap;

use super::{Configuration, Finding, SceneMetrics, Scope, Severity};

pub(super) const GRADE: &str = "NL-READABILITY-COMPLEX";
pub(super) const SENTENCES: &str = "NL-PACING-LONG";

/// Scenes needed before one of them can be judged against the others.
const MIN_SCENES: usize = 8;
/// Standard deviations above the median, estimated from the median absolute deviation.
const DEVIATIONS: f64 = 3.0;
const NORMAL_MAD: f64 = 1.4826;
/// Least spread assumed, as a share of the median, for manuscripts whose scenes hardly differ.
const MIN_SPREAD: f64 = 0.1;

/// Whether `rule` is judged against a manuscript of `scenes` scenes rather than a fixed limit.
pub(super) fn compared(config: &Configuration, rule: &str, scenes: usize) -> bool {
    scenes >= MIN_SCENES
        && match rule {
            GRADE => config.thresholds.max_grade.is_none(),
            SENTENCES => config.thresholds.max_sentence_words.is_none(),
            _ => false,
        }
}

fn value(rule: &str, metrics: &SceneMetrics) -> f64 {
    if rule == GRADE {
        metrics.grade
    } else {
        metrics.sentence_words
    }
}

fn median(values: &mut [f64]) -> f64 {
    values.sort_unstable_by(f64::total_cmp);
    let middle = values.len() / 2;
    if values.len().is_multiple_of(2) {
        (values[middle - 1] + values[middle]) / 2.0
    } else {
        values[middle]
    }
}

/// Keep the findings of scenes that stand apart from the manuscript, and replace the others with
/// one finding when most scenes exceed the limit.
pub(super) fn judge(
    document: &str,
    config: &Configuration,
    metrics: &[&SceneMetrics],
    findings: &mut Vec<Finding>,
) {
    let sampled = metrics
        .iter()
        .filter(|m| m.word_count >= config.min_scene_words())
        .map(|m| (m.scene_id.as_str(), *m))
        .collect::<BTreeMap<_, _>>();
    for rule in [GRADE, SENTENCES] {
        if !compared(config, rule, sampled.len()) {
            continue;
        }
        let mut values = sampled.values().map(|m| value(rule, m)).collect::<Vec<_>>();
        let usual = median(&mut values);
        values.iter_mut().for_each(|v| *v = (*v - usual).abs());
        let spread = (median(&mut values) * NORMAL_MAD).max(usual * MIN_SPREAD);
        let highest = usual + DEVIATIONS * spread;
        let mut above = Vec::new();
        findings.retain_mut(|finding| {
            let Scope::Scene { scene_id } = &finding.scope else {
                return true;
            };
            if finding.rule_id != rule {
                return true;
            }
            above.push(scene_id.clone());
            let stands_out = value(rule, sampled[scene_id.as_str()]) > highest;
            if stands_out {
                // No figure for the manuscript: the message is part of what a dismissal is
                // matched on, and it must not change when another scene is edited.
                finding
                    .message
                    .push_str(" Most of the manuscript is well below this.");
            }
            stands_out
        });
        if above.len() * 2 > sampled.len() {
            let (analyzer, message, suggestion) = if rule == GRADE {
                (
                    "readability",
                    format!("Most scenes exceed grade {:.1}.", config.max_grade()),
                    "Set the maximum grade to suit the book, or simplify throughout.",
                )
            } else {
                (
                    "pacing",
                    format!(
                        "Most scenes average more than {:.1} words per sentence.",
                        config.max_sentence_words()
                    ),
                    "Set the sentence length to suit the book, or shorten sentences throughout.",
                )
            };
            findings.push(super::context::finding(
                document,
                rule,
                analyzer,
                Severity::Suggestion,
                message,
                suggestion,
                0.8,
                Scope::Manuscript { scene_ids: above },
                Vec::new(),
            ));
        }
    }
}
