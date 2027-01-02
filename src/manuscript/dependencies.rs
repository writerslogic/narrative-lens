use super::{Configuration, Finding, ModelPolicy, Report};
use std::collections::BTreeMap;

/// Edits to settings that preserve extraction, rule selection and the evidence window.
pub(super) struct RuleChanges {
    grammar: bool,
    grade: bool,
    pacing: bool,
    lexicon: bool,
    structure: bool,
    model: bool,
}

impl RuleChanges {
    pub fn between(old: &Configuration, new: &Configuration) -> Option<Self> {
        if old.rules != new.rules
            || old.minimum_severity != new.minimum_severity
            || old.suppressions != new.suppressions
            || old.chronology != new.chronology
            || (old.nli == ModelPolicy::Disabled) != (new.nli == ModelPolicy::Disabled)
            || old.limits != new.limits
        {
            return None;
        }
        let sample = old.min_scene_words() != new.min_scene_words();
        Some(Self {
            grammar: old.dictionary != new.dictionary && new.selected(super::collector::SPELLING),
            grade: new.selected("NL-READABILITY-COMPLEX")
                && (sample
                    || old.genre != new.genre
                    || old.thresholds.max_grade != new.thresholds.max_grade),
            pacing: new.selected("NL-PACING-LONG")
                && (sample
                    || old.genre != new.genre
                    || old.thresholds.max_sentence_words != new.thresholds.max_sentence_words),
            lexicon: old.lexicon != new.lexicon && new.selected("NL-PROSE-LEXICON"),
            structure: old.structure_template != new.structure_template
                || old.thresholds.min_structure_scenes != new.thresholds.min_structure_scenes,
            model: old.model_revision != new.model_revision
                || old.nli != new.nli
                || old.thresholds.nli_contradiction != new.thresholds.nli_contradiction,
        })
    }

    pub fn local(&self) -> bool {
        self.grammar || self.grade || self.pacing || self.lexicon
    }
    pub fn affects(&self, f: &Finding) -> bool {
        match f.rule_id.as_str() {
            super::collector::SPELLING => self.grammar,
            "NL-READABILITY-COMPLEX" => self.grade,
            "NL-PACING-LONG" => self.pacing,
            "NL-PROSE-LEXICON" => self.lexicon,
            "NL-STRUCTURE-MISSING-BEAT" => self.structure,
            "NL-CONTINUITY-NLI" => self.model,
            _ => false,
        }
    }
}

struct Interval {
    start: usize,
    end: usize,
    max_end: usize,
    finding: Option<String>,
}

#[derive(Default)]
pub(super) struct PhysicalDependencies {
    ranks: BTreeMap<String, usize>,
    intervals: Vec<Interval>,
}

impl PhysicalDependencies {
    pub fn from_report(report: &Report) -> Self {
        if !report.findings.iter().any(is_physical) {
            return Self::default();
        }
        let ranks = report
            .chronology
            .lanes
            .values()
            .flatten()
            .enumerate()
            .map(|(i, id)| (id.clone(), i))
            .collect::<BTreeMap<_, _>>();
        let mut intervals = report
            .findings
            .iter()
            .filter(|f| is_physical(f))
            .filter_map(|f| {
                let mut ranks = f.evidence.iter().map(|e| ranks[&e.scene_id]);
                let i = ranks.next()?;
                let (start, end) =
                    ranks.fold((i, i), |(lo, hi), rank| (lo.min(rank), hi.max(rank)));
                Some(Interval {
                    start,
                    end,
                    max_end: end,
                    finding: Some(f.fingerprint.clone()),
                })
            })
            .collect::<Vec<_>>();
        intervals.sort_unstable_by_key(|v| (v.start, v.end));
        Self::annotate(&mut intervals);
        Self { ranks, intervals }
    }

    pub fn affected(&mut self, scene: &str) -> Vec<String> {
        let Some(&rank) = self.ranks.get(scene) else {
            return Vec::new();
        };
        let mut findings = Vec::new();
        Self::take_at(&mut self.intervals, rank, &mut findings);
        findings
    }

    pub fn drain(&mut self) -> impl Iterator<Item = String> {
        self.ranks.clear();
        std::mem::take(&mut self.intervals)
            .into_iter()
            .filter_map(|entry| entry.finding)
    }

    fn annotate(entries: &mut [Interval]) -> usize {
        if entries.is_empty() {
            return 0;
        }
        let (left, top, right) = divide(entries);
        top.max_end = top.end.max(Self::annotate(left)).max(Self::annotate(right));
        top.max_end
    }

    fn take_at(entries: &mut [Interval], rank: usize, output: &mut Vec<String>) {
        if entries.is_empty() {
            return;
        }
        let (left, top, right) = divide(entries);
        if top.max_end < rank {
            return;
        }
        Self::take_at(left, rank, output);
        if rank < top.start {
            return;
        }
        if rank <= top.end
            && let Some(id) = top.finding.take()
        {
            output.push(id);
        }
        Self::take_at(right, rank, output);
    }
}

fn divide(entries: &mut [Interval]) -> (&mut [Interval], &mut Interval, &mut [Interval]) {
    let (left, tail) = entries.split_at_mut(entries.len() / 2);
    let (top, right) = tail
        .split_first_mut()
        .expect("nonempty dependency interval");
    (left, top, right)
}

pub(super) fn is_physical(f: &Finding) -> bool {
    matches!(
        f.rule_id.as_str(),
        "NL-CONTINUITY-LOCKED" | "NL-CONTINUITY-ATTRIBUTE" | "NL-CONTINUITY-OBJECT"
    )
}
