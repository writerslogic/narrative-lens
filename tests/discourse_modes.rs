//! Accuracy of the discourse-mode classifier against the labelled corpus in
//! `fixtures/discourse-modes.json`, and against the frozen emathy original.
//!
//! Labels are agent-authored by one annotator (see the fixture header), so the
//! figures are engineering evidence, not a measure of literary judgment.

use std::collections::BTreeMap;

use narrative_lens::craft::discourse_mode::{DiscourseMode, TemporalMode, classify_paragraph};
use serde::Deserialize;

#[derive(Deserialize)]
struct Corpus {
    cases: Vec<Case>,
}
#[derive(Deserialize)]
struct Case {
    id: String,
    split: String,
    tier: String,
    mode: String,
    temporal: String,
    text: String,
}
#[derive(Deserialize)]
struct Baseline {
    predictions: BTreeMap<String, Pred>,
}
#[derive(Deserialize)]
struct Pred {
    mode: String,
    temporal: String,
}

const MODES: [&str; 6] = [
    "action",
    "dialogue",
    "description",
    "interiority",
    "exposition",
    "free_indirect",
];

fn mode_name(m: DiscourseMode) -> &'static str {
    match m {
        DiscourseMode::Action => "action",
        DiscourseMode::Dialogue => "dialogue",
        DiscourseMode::Description => "description",
        DiscourseMode::Interiority => "interiority",
        DiscourseMode::Exposition => "exposition",
        DiscourseMode::FreeIndirect => "free_indirect",
    }
}
fn temporal_name(t: TemporalMode) -> &'static str {
    match t {
        TemporalMode::Scenic => "scenic",
        TemporalMode::Summary => "summary",
        TemporalMode::Pause => "pause",
        TemporalMode::Ellipsis => "ellipsis",
    }
}

#[derive(Debug)]
struct Report {
    cases: usize,
    assessed: usize,
    correct: usize,
    temporal_correct: usize,
    macro_f1: f64,
    per_class_f1: Vec<f64>,
    confusion: BTreeMap<(String, String), usize>,
}

/// `predict` returns `(mode, temporal)`; `None` mode means abstained.
fn score<'a>(
    cases: impl Iterator<Item = &'a Case>,
    predict: impl Fn(&Case) -> (Option<String>, Option<String>),
) -> Report {
    let mut r = Report {
        cases: 0,
        assessed: 0,
        correct: 0,
        temporal_correct: 0,
        macro_f1: 0.0,
        per_class_f1: vec![],
        confusion: BTreeMap::new(),
    };
    for c in cases {
        r.cases += 1;
        let (mode, temporal) = predict(c);
        if mode.is_some() {
            r.assessed += 1;
        }
        let shown = mode.clone().unwrap_or_else(|| "unassessed".into());
        if mode.as_deref() == Some(c.mode.as_str()) {
            r.correct += 1;
        }
        if temporal.as_deref() == Some(c.temporal.as_str()) {
            r.temporal_correct += 1;
        }
        *r.confusion.entry((c.mode.clone(), shown)).or_default() += 1;
    }
    for m in MODES {
        let count = |truth: bool, pred: bool| {
            r.confusion
                .iter()
                .filter(|((t, p), _)| (t == m) == truth && (p == m) == pred)
                .map(|(_, n)| *n)
                .sum::<usize>() as f64
        };
        let (tp, fp, fn_) = (count(true, true), count(false, true), count(true, false));
        r.per_class_f1.push(if tp == 0.0 {
            0.0
        } else {
            2.0 * tp / (2.0 * tp + fp + fn_)
        });
    }
    r.macro_f1 = r.per_class_f1.iter().sum::<f64>() / MODES.len() as f64;
    r
}

fn corpus() -> Corpus {
    serde_json::from_str(include_str!("fixtures/discourse-modes.json")).unwrap()
}

fn ours(c: &Case) -> (Option<String>, Option<String>) {
    let p = classify_paragraph(&c.text).unwrap();
    (
        p.primary.map(|m| mode_name(m).to_string()),
        p.temporal.map(|t| temporal_name(t).to_string()),
    )
}

fn print(label: &str, r: &Report) {
    eprintln!(
        "{label}: n={} accuracy={:.3} macroF1={:.3} temporal={:.3} coverage={:.3} f1={:?}",
        r.cases,
        r.correct as f64 / r.cases as f64,
        r.macro_f1,
        r.temporal_correct as f64 / r.cases as f64,
        r.assessed as f64 / r.cases as f64,
        r.per_class_f1
            .iter()
            .map(|x| (x * 100.0).round() / 100.0)
            .collect::<Vec<_>>()
    );
}

#[test]
fn beats_frozen_baseline_on_every_split() {
    let corpus = corpus();
    let baseline: Baseline =
        serde_json::from_str(include_str!("fixtures/discourse-modes-baseline.json")).unwrap();
    for split in ["dev", "seen_holdout", "blind"] {
        let sel = || corpus.cases.iter().filter(|c| c.split == split);
        let o = score(sel(), ours);
        let b = score(sel(), |c| {
            let p = &baseline.predictions[&c.id];
            (Some(p.mode.clone()), Some(p.temporal.clone()))
        });
        print(&format!("{split} new     "), &o);
        print(&format!("{split} baseline"), &b);
        assert!(
            o.macro_f1 >= b.macro_f1 + 0.15,
            "{split}: macro-F1 {:.3} no longer clears the frozen baseline {:.3} by 0.15",
            o.macro_f1,
            b.macro_f1
        );
        if split == "blind" {
            // Floors sit below the measured 0.806 accuracy / 0.889 coverage so a
            // small lexicon change is not a failure; a collapse is.
            assert!(
                o.correct as f64 / o.cases as f64 >= 0.72,
                "blind accuracy fell"
            );
            assert!(
                o.assessed as f64 / o.cases as f64 >= 0.8,
                "blind coverage fell"
            );
        }
        if std::env::var("DM_CONFUSION").is_ok() {
            for m in MODES {
                let row: Vec<usize> = MODES
                    .iter()
                    .chain(["unassessed"].iter())
                    .map(|p| {
                        *o.confusion
                            .get(&(m.to_string(), p.to_string()))
                            .unwrap_or(&0)
                    })
                    .collect();
                eprintln!("  {m:<14}{row:?}");
            }
            for c in sel() {
                let (m, t) = ours(c);
                if m.as_deref() != Some(c.mode.as_str()) {
                    eprintln!(
                        "  MISS {} [{}] want {} got {:?} / {} got {:?}",
                        c.id, c.tier, c.mode, m, c.temporal, t
                    );
                }
            }
        }
    }
}
