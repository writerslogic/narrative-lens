use super::{Finding, Report};
use std::collections::BTreeMap;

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
