use super::*;
use std::collections::BTreeMap;
type Order = (usize, usize, String, String, usize);

pub(super) const SPELLING: &str = "NL-GRAMMAR-SPELLING";

/// Unknown words that belong to a character's voice: used three times or more, and only in
/// speech, where a misspelling of the author's would stand in the narration too. `speech` is the
/// share of the manuscript that is speech; the more of it there is, the more uses it takes.
pub(super) fn voiced<'f>(
    scenes: &[Scene],
    data: &[semantic::SceneData<'_>],
    speech: f64,
    findings: impl IntoIterator<Item = &'f Finding>,
) -> BTreeSet<String> {
    const USES: usize = 3;
    const CHANCE: f64 = 0.1;
    let mut uses = BTreeMap::<String, Vec<&Evidence>>::new();
    for finding in findings.into_iter().filter(|f| f.rule_id == SPELLING) {
        if let Some(evidence) = finding.evidence.first() {
            let word = evidence.quote.to_lowercase();
            uses.entry(word).or_default().push(evidence);
        }
    }
    uses.retain(|_, at| at.len() >= USES && speech.powf(at.len() as f64) <= CHANCE);
    if uses.is_empty() {
        return BTreeSet::new();
    }
    let turns = scenes
        .iter()
        .zip(data)
        .map(|(s, (d, _))| (s.id.as_str(), d.speech.as_slice()))
        .collect::<BTreeMap<_, _>>();
    let mut voiced = BTreeSet::new();
    'words: for (word, at) in uses {
        for evidence in at {
            let speech = turns[evidence.scene_id.as_str()];
            let offset = evidence.range.byte_start;
            let i = speech.partition_point(|span| span[1] <= offset);
            if speech.get(i).is_none_or(|span| span[0] > offset) {
                continue 'words;
            }
        }
        voiced.insert(word);
    }
    voiced
}

/// Report each unknown word once, at its first occurrence, with the number of uses.
/// Occurrences in scenes whose spelling findings the author suppressed are merged
/// separately, so they cannot hide the word in other scenes.
pub(super) fn merge_spelling<'f>(
    config: &Configuration,
    findings: impl IntoIterator<Item = &'f Finding>,
) -> Vec<Finding> {
    let suppressed = |scene: &str| {
        config.suppressions.iter().any(|s| {
            s.fingerprint.is_none()
                && s.rule_id.as_ref().is_none_or(|r| r == SPELLING)
                && s.scene_id.as_ref().is_none_or(|id| id == scene)
        })
    };
    let mut merged = Vec::<Finding>::new();
    let mut words = BTreeMap::<(String, bool), (usize, usize)>::new();
    for finding in findings {
        if finding.rule_id == SPELLING
            && let Some(evidence) = finding.evidence.first()
        {
            let key = (
                evidence.quote.to_lowercase(),
                suppressed(&evidence.scene_id),
            );
            let (_, uses) = words.entry(key).or_insert((merged.len(), 0));
            *uses += 1;
            if *uses > 1 {
                continue;
            }
        }
        merged.push(finding.clone());
    }
    for (index, uses) in words.into_values().filter(|(_, uses)| *uses > 1) {
        let message = &mut merged[index].message;
        message.truncate(message.trim_end_matches('.').len());
        message.push_str(&format!(" ({uses} uses)."));
    }
    merged
}

pub(crate) struct Collector<'a> {
    document: &'a str,
    config: &'a Configuration,
    order: BTreeMap<&'a str, usize>,
    active: BTreeMap<Order, Finding>,
    suppressed: BTreeMap<Order, SuppressedFinding>,
    bucket: String,
    ordinals: BTreeMap<String, usize>,
    sequence: usize,
    summary: ReportSummary,
}
impl<'a> Collector<'a> {
    pub fn new(manuscript: &'a Manuscript) -> Self {
        Self::with_order(
            &manuscript.document_id,
            &manuscript.configuration,
            manuscript
                .scenes
                .iter()
                .enumerate()
                .map(|(i, s)| (s.id.as_str(), i))
                .collect(),
        )
    }

    pub fn for_scene(document: &'a str, config: &'a Configuration, scene: &'a str) -> Self {
        Self::with_order(document, config, [(scene, 0)].into())
    }

    fn with_order(
        document: &'a str,
        config: &'a Configuration,
        order: BTreeMap<&'a str, usize>,
    ) -> Self {
        Self {
            document,
            config,
            order,
            active: Default::default(),
            suppressed: Default::default(),
            bucket: String::new(),
            ordinals: Default::default(),
            sequence: 0,
            summary: Default::default(),
        }
    }
    pub fn emit(&mut self, mut finding: Finding) {
        let config = self.config;
        if !config.selected(&finding.rule_id) || finding.severity < config.minimum_severity {
            return;
        }
        let scene = match &finding.scope {
            Scope::Scene { scene_id } | Scope::Passage { scene_id } => scene_id.as_str(),
            Scope::Manuscript { .. } => "",
        };
        if scene != self.bucket {
            self.ordinals.clear();
            self.bucket = scene.into();
        }
        let anchor = super::comparison::contextual_anchor(self.document, &finding);
        let ordinal = self.ordinals.entry(anchor.clone()).or_default();
        finding.fingerprint = super::comparison::fingerprint(&anchor, *ordinal);
        *ordinal += 1;
        let key = self.key(&finding);
        self.summary.total_findings += 1;
        let matches_scene = |id: &str| match &finding.scope {
            Scope::Scene { scene_id } | Scope::Passage { scene_id } => scene_id == id,
            Scope::Manuscript { scene_ids } => scene_ids.iter().any(|s| s == id),
        };
        if let Some(s) = config.suppressions.iter().find(|s| {
            s.rule_id.as_ref().is_none_or(|r| r == &finding.rule_id)
                && s.scene_id.as_ref().is_none_or(|id| matches_scene(id))
                && s.fingerprint
                    .as_ref()
                    .is_none_or(|p| p == &finding.fingerprint)
        }) {
            self.summary.suppressed_findings += 1;
            self.suppressed.insert(
                key,
                SuppressedFinding {
                    finding,
                    reason: s.reason.clone(),
                },
            );
            if self.suppressed.len() > config.limits.max_findings {
                self.suppressed.pop_last();
            }
        } else {
            *self
                .summary
                .severity_counts
                .entry(finding.severity)
                .or_default() += 1;
            self.active.insert(key, finding);
            if self.active.len() > config.limits.max_findings {
                self.active.pop_last();
            }
        }
    }
    fn key(&mut self, finding: &Finding) -> Order {
        let index = match &finding.scope {
            Scope::Scene { scene_id } | Scope::Passage { scene_id } => {
                self.order.get(scene_id.as_str()).copied()
            }
            Scope::Manuscript { .. } => None,
        }
        .unwrap_or(usize::MAX);
        let start = finding.evidence.first().map_or(0, |e| e.range.byte_start);
        self.sequence += 1;
        (
            index,
            start,
            finding.rule_id.clone(),
            finding.message.clone(),
            self.sequence,
        )
    }

    pub fn seed(&mut self, report: &mut Report) {
        self.summary = std::mem::take(&mut report.summary);
        for finding in std::mem::take(&mut report.findings) {
            let key = self.key(&finding);
            self.active.insert(key, finding);
        }
        for suppressed in std::mem::take(&mut report.suppressed) {
            let key = self.key(&suppressed.finding);
            self.suppressed.insert(key, suppressed);
        }
    }

    pub fn finish(mut self) -> (Vec<Finding>, Vec<SuppressedFinding>, ReportSummary) {
        self.summary.returned_findings = self.active.len();
        self.summary.omitted_findings =
            self.summary.total_findings - self.summary.suppressed_findings - self.active.len();
        self.summary.omitted_suppressed = self.summary.suppressed_findings - self.suppressed.len();
        (
            self.active.into_values().collect(),
            self.suppressed.into_values().collect(),
            self.summary,
        )
    }
}
