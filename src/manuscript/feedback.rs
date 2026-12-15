use super::{
    Assessment, Coverage, Diagnostic, EvidenceRole, Finding, RuleId, RuleMethod, Scope, Severity,
};
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet},
    fmt::Write,
};

const MAX_RECORDS: usize = 2048;
const MAX_NOTES: usize = 100;
const VOTE_WINDOW: usize = 24;

#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DraftStage {
    Development,
    #[default]
    Revision,
    Copyedit,
}

#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FeedbackVerdict {
    Useful,
    TooBroad,
    Incorrect,
    Intentional,
    Defer,
}

#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct FeedbackInput {
    pub fingerprint: String,
    pub stage: DraftStage,
    pub verdict: FeedbackVerdict,
    #[serde(default)]
    pub note: String,
}

#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct RecordedFeedback {
    pub sequence: u32,
    pub source_revision: u32,
    pub rule: RuleId,
    pub evidence_digest: String,
    pub feedback: FeedbackInput,
}

#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct FeedbackSnapshot {
    pub schema_version: u32,
    pub document_id: String,
    pub sequence: u32,
    pub records: Vec<RecordedFeedback>,
}

#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
pub struct EditorialRequest {
    pub stage: DraftStage,
    pub visible_scenes: Vec<String>,
    pub focus_rules: Vec<RuleId>,
    pub max_notes: usize,
}

impl Default for EditorialRequest {
    fn default() -> Self {
        Self {
            stage: DraftStage::Revision,
            visible_scenes: Vec::new(),
            focus_rules: Vec::new(),
            max_notes: 12,
        }
    }
}

#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EditorialNote {
    pub finding: Finding,
    pub method: RuleMethod,
    pub why_it_matters: String,
    pub revision_option: String,
    pub limitation: String,
    pub preference_samples: usize,
    pub priority_adjustment: i32,
}

#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewedDisposition {
    pub fingerprint: String,
    pub sequence: u32,
    pub verdict: FeedbackVerdict,
}

#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EditorialReview {
    pub revision: u32,
    pub feedback_sequence: u32,
    pub stage: DraftStage,
    pub assessment: Assessment,
    pub coverage: Vec<Coverage>,
    pub notes: Vec<EditorialNote>,
    pub eligible_notes: usize,
    pub reviewed: Vec<ReviewedDisposition>,
    pub diagnostics: Vec<Diagnostic>,
}

#[derive(Default)]
pub(super) struct FeedbackMemory {
    sequence: u32,
    records: BTreeMap<(DraftStage, String), RecordedFeedback>,
}

impl FeedbackMemory {
    pub(super) fn record(
        &mut self,
        revision: u32,
        rule: RuleId,
        evidence_digest: String,
        feedback: FeedbackInput,
    ) -> Result<RecordedFeedback> {
        validate_input(&feedback)?;
        let key = (feedback.stage, feedback.fingerprint.clone());
        if let Some(old) = self.records.get(&key)
            && old.feedback == feedback
            && old.evidence_digest == evidence_digest
        {
            return Ok(old.clone());
        }
        let sequence = self.next_sequence()?;
        if self.records.len() == MAX_RECORDS && !self.records.contains_key(&key) {
            let oldest = self
                .records
                .iter()
                .filter(|(_, record)| {
                    !matches!(
                        record.feedback.verdict,
                        FeedbackVerdict::Incorrect | FeedbackVerdict::Intentional
                    )
                })
                .min_by_key(|(_, record)| record.sequence)
                .map(|(key, _)| key.clone())
                .ok_or_else(|| invalid("editorial feedback history is full"))?;
            self.records.remove(&oldest);
        }
        let record = RecordedFeedback {
            sequence,
            source_revision: revision,
            rule,
            evidence_digest,
            feedback,
        };
        self.records.insert(key, record.clone());
        self.sequence = sequence;
        Ok(record)
    }

    pub(super) fn forget(&mut self, record_sequence: u32) -> Result<bool> {
        let Some(key) = self
            .records
            .iter()
            .find_map(|(key, record)| (record.sequence == record_sequence).then(|| key.clone()))
        else {
            return Ok(false);
        };
        let sequence = self.next_sequence()?;
        self.records.remove(&key);
        self.sequence = sequence;
        Ok(true)
    }

    pub(super) fn snapshot(&self, document_id: &str) -> FeedbackSnapshot {
        let mut records = self.records.values().cloned().collect::<Vec<_>>();
        records.sort_unstable_by_key(|r| r.sequence);
        FeedbackSnapshot {
            schema_version: 1,
            document_id: document_id.into(),
            sequence: self.sequence,
            records,
        }
    }

    pub(super) fn restore(&mut self, document_id: &str, snapshot: FeedbackSnapshot) -> Result<()> {
        if snapshot.schema_version != 1
            || snapshot.document_id != document_id
            || snapshot.records.len() > MAX_RECORDS
            || snapshot.sequence < self.sequence
        {
            return Err(invalid("invalid or obsolete editorial feedback snapshot"));
        }
        let mut records = BTreeMap::new();
        let mut sequences = BTreeSet::new();
        for record in snapshot.records {
            validate_input(&record.feedback)?;
            if record.sequence == 0
                || record.sequence > snapshot.sequence
                || record.source_revision == 0
                || !sequences.insert(record.sequence)
                || record.evidence_digest.len() != 64
                || !record
                    .evidence_digest
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            {
                return Err(invalid("invalid editorial feedback record"));
            }
            let key = (record.feedback.stage, record.feedback.fingerprint.clone());
            if records.insert(key, record).is_some() {
                return Err(invalid("duplicate editorial feedback target"));
            }
        }
        if snapshot.sequence == self.sequence && records != self.records {
            return Err(invalid("conflicting editorial feedback snapshot sequence"));
        }
        self.records = records;
        self.sequence = snapshot.sequence;
        Ok(())
    }

    pub(super) fn review<'a>(
        &self,
        revision: u32,
        request: &EditorialRequest,
        findings: impl Iterator<Item = &'a Finding> + Clone,
        assessment: Assessment,
        coverage: Vec<Coverage>,
        scene_order: impl Fn(&str) -> Option<usize>,
        evidence: impl Fn(&Finding) -> String,
    ) -> Result<EditorialReview> {
        if !(1..=MAX_NOTES).contains(&request.max_notes)
            || request.visible_scenes.len() > 1024
            || request.focus_rules.len() > RuleId::ALL.len()
        {
            return Err(invalid("editorial review request exceeds supported bounds"));
        }
        for scene in &request.visible_scenes {
            super::config::validate_id(scene)?;
        }
        let visible = request
            .visible_scenes
            .iter()
            .map(String::as_str)
            .collect::<BTreeSet<_>>();
        let focus = request.focus_rules.iter().copied().collect::<BTreeSet<_>>();
        let preferences = self.preferences(request.stage);
        let mut dispositions = BTreeMap::<&str, Vec<&RecordedFeedback>>::new();
        for record in self.records.values() {
            let feedback = &record.feedback;
            if matches!(
                feedback.verdict,
                FeedbackVerdict::Incorrect | FeedbackVerdict::Intentional
            ) || (feedback.stage == request.stage && feedback.verdict == FeedbackVerdict::Defer)
            {
                dispositions
                    .entry(&feedback.fingerprint)
                    .or_default()
                    .push(record);
            }
        }

        let mut review = EditorialReview {
            revision,
            feedback_sequence: self.sequence,
            stage: request.stage,
            assessment,
            coverage,
            notes: Vec::new(),
            eligible_notes: 0,
            reviewed: Vec::new(),
            diagnostics: Vec::new(),
        };
        let matched = |finding: &Finding, rule| {
            let records = dispositions.get(finding.fingerprint.as_str())?;
            let digest = evidence(finding);
            records
                .iter()
                .copied()
                .filter(|r| r.rule == rule && r.evidence_digest == digest)
                .max_by_key(|r| r.sequence)
        };
        let corroborated_pairs = if focus.contains(&RuleId::ContinuityNli) {
            BTreeSet::new()
        } else {
            findings
                .clone()
                .filter_map(|finding| {
                    let rule = finding.rule_id.parse::<RuleId>().ok()?;
                    (rule.definition().method == RuleMethod::ExplicitStateMachine
                        && matched(finding, rule).is_none())
                    .then(|| evidence_pair(finding))
                    .flatten()
                })
                .collect()
        };
        let mut ranked = BTreeMap::new();
        let mut recheck = BTreeSet::new();
        for finding in findings {
            let Ok(rule) = finding.rule_id.parse::<RuleId>() else {
                continue;
            };
            if let Some(record) = matched(finding, rule) {
                review.reviewed.push(ReviewedDisposition {
                    fingerprint: finding.fingerprint.clone(),
                    sequence: record.sequence,
                    verdict: record.feedback.verdict,
                });
                continue;
            }
            if dispositions.contains_key(finding.fingerprint.as_str()) {
                recheck.insert(scene_id(finding).unwrap_or_default());
            }
            if rule == RuleId::ContinuityNli
                && evidence_pair(finding).is_some_and(|pair| corroborated_pairs.contains(&pair))
            {
                continue;
            }

            let scene = scene_id(finding);
            let in_view = scene.is_some_and(|id| visible.contains(id));
            let critical = rule == RuleId::NarrativeDependency
                || finding.severity == Severity::Error
                || (rule.definition().method == RuleMethod::ExplicitStateMachine
                    && finding.severity >= Severity::Warning
                    && finding
                        .evidence
                        .iter()
                        .any(|e| e.role == EvidenceRole::Conflict));
            let (samples, adjustment) = preferences.get(&rule).copied().unwrap_or_default();
            let key = (
                Reverse(critical),
                Reverse(focus.contains(&rule)),
                Reverse(in_view),
                Reverse(stage_weight(rule, request.stage) + adjustment),
                Reverse(finding.severity),
                scene.and_then(&scene_order).unwrap_or(usize::MAX),
                finding.fingerprint.as_str(),
            );
            review.eligible_notes += 1;
            ranked.insert(key, (rule, finding, samples, adjustment));
            if ranked.len() > request.max_notes {
                ranked.pop_last();
            }
        }
        if !recheck.is_empty() {
            review.diagnostics.push(Diagnostic {
                code: "editorial_feedback_recheck".into(),
                message: "Earlier review decisions need another look because their supporting source changed.".into(),
                scene_ids: recheck.into_iter().filter(|id| !id.is_empty()).map(str::to_owned).collect(),
            });
        }
        review.notes = ranked.into_values().map(|(rule, finding, samples, adjustment)| {
            let (why, option) = editorial_guidance(rule);
            let definition = rule.definition();
            EditorialNote {
                finding: finding.clone(), method: definition.method, why_it_matters: if rule == RuleId::NarrativeDependency { finding.message.clone() } else { why.into() },
                revision_option: option.unwrap_or_else(|| {
                    if finding.suggestion.trim().is_empty() {
                        "Check the spelling against the intended name or word. Keep intentional dialect or coined terms."
                    } else {
                        &finding.suggestion
                    }
                }).into(),
                limitation: definition.limitation.into(), preference_samples: samples,
                priority_adjustment: adjustment,
            }
        }).collect();
        Ok(review)
    }

    fn next_sequence(&self) -> Result<u32> {
        self.sequence
            .checked_add(1)
            .ok_or_else(|| invalid("editorial feedback sequence exhausted"))
    }

    fn preferences(&self, stage: DraftStage) -> BTreeMap<RuleId, (usize, i32)> {
        let mut records = self
            .records
            .values()
            .filter(|r| {
                r.feedback.stage == stage
                    && matches!(
                        r.feedback.verdict,
                        FeedbackVerdict::Useful | FeedbackVerdict::TooBroad
                    )
            })
            .collect::<Vec<_>>();
        records.sort_unstable_by_key(|r| Reverse(r.sequence));
        let mut tally = BTreeMap::<RuleId, (usize, i32)>::new();
        for record in records {
            let (count, score) = tally.entry(record.rule).or_default();
            if *count < VOTE_WINDOW {
                *count += 1;
                *score += if record.feedback.verdict == FeedbackVerdict::Useful {
                    1
                } else {
                    -1
                };
            }
        }
        tally
            .into_iter()
            .map(|(rule, (count, score))| (rule, (count, 12 * score / (count as i32 + 4))))
            .collect()
    }
}

fn validate_input(input: &FeedbackInput) -> Result<()> {
    super::config::validate_id(&input.fingerprint)?;
    if input.fingerprint.len() > 128
        || input.note.len() > 1024
        || input
            .note
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\n' | '\t' | '\r'))
    {
        return Err(invalid("invalid editorial feedback fingerprint or note"));
    }
    Ok(())
}

fn invalid(message: &str) -> Error {
    Error::InvalidInput(message.into())
}

fn scene_id(finding: &Finding) -> Option<&str> {
    match &finding.scope {
        Scope::Passage { scene_id } | Scope::Scene { scene_id } => Some(scene_id),
        Scope::Manuscript { .. } => None,
    }
}

type PassageKey<'a> = (&'a str, usize, usize);

fn evidence_pair(finding: &Finding) -> Option<(PassageKey<'_>, PassageKey<'_>)> {
    let mut spans = finding
        .evidence
        .iter()
        .filter(|e| matches!(e.role, EvidenceRole::Primary | EvidenceRole::Conflict))
        .map(|e| (e.scene_id.as_str(), e.range.byte_start, e.range.byte_end));
    let first = spans.next()?;
    let second = spans.next()?;
    if spans.next().is_some() {
        return None;
    }
    Some((first.min(second), first.max(second)))
}

fn stage_weight(rule: RuleId, stage: DraftStage) -> i32 {
    use RuleId::*;
    match (stage, rule) {
        (DraftStage::Development | DraftStage::Revision, NarrativeDependency) => 14,
        (DraftStage::Development, StructureMissingBeat) => 10,
        (DraftStage::Development | DraftStage::Revision, ContinuityNli) => 8,
        (DraftStage::Revision, PacingLong | ReadabilityComplex | VoiceNarrator) => 8,
        (
            DraftStage::Copyedit,
            GrammarRepetition | GrammarSpelling | GrammarWhitespace | ProseLexicon,
        ) => 10,
        _ => 4,
    }
}

fn editorial_guidance(rule: RuleId) -> (&'static str, Option<&'static str>) {
    use RuleId::*;
    match rule {
        NarrativeDependency => (
            "This passage supplies a premise for later story developments.",
            None,
        ),
        ContinuityLocked => (
            "Readers need a way to reconcile the earlier constraint with the later movement.",
            Some(
                "If the movement is intentional, establish a release or way out before it. Otherwise revisit the later location.",
            ),
        ),
        ContinuityAttribute => (
            "The two passages give the reader different descriptions of the same character.",
            Some(
                "Choose a consistent description, or cue the cause or viewpoint of the change where it first becomes apparent.",
            ),
        ),
        ContinuityObject => (
            "The object appears in two places without a supported transfer between them.",
            Some(
                "If the new location matters to the scene, show who moved the object or leave a trace the reader can follow.",
            ),
        ),
        ContinuityNli => (
            "The two passages may conflict if they describe the same subject, time and viewpoint.",
            Some(
                "Check whose account each passage gives and when it applies. Clarify the time or viewpoint if both accounts are intentional.",
            ),
        ),
        StructureMissingBeat => (
            "A missing template match can indicate an unstated scene purpose.",
            Some(
                "Identify the scene that carries this function. If the function suits the story and is absent, strengthen it in an existing scene before adding one.",
            ),
        ),
        PacingLong => (
            "Several long sentences can slow the action at a point where the reader needs a clear sequence.",
            Some(
                "Check the quoted sentence against the intended pace. Try a shorter sentence at the action or decision that should stand out.",
            ),
        ),
        ReadabilityComplex => (
            "Dense syntax and vocabulary can make the scene's main action or decision harder to follow.",
            Some(
                "Find the main action in the quoted sentence. Bring it earlier or divide the sentence if clarity is the goal.",
            ),
        ),
        VoiceNarrator => (
            "Readers settle into one narrator. A single scene told by another can read as a slip.",
            Some(
                "Check who tells this scene. If the change is meant, let the opening lines show it.",
            ),
        ),
        GrammarRepetition => (
            "A repeated word can interrupt the intended cadence.",
            Some(
                "Read the highlighted words aloud. If the echo is accidental, remove one occurrence.",
            ),
        ),
        GrammarSpelling => (
            "An unfamiliar spelling can make the reader pause or search for a meaning.",
            None,
        ),
        GrammarWhitespace => (
            "Extra interior spacing can make copyediting inconsistent.",
            Some(
                "Use a single space here if the extra spacing has no intended typographic effect.",
            ),
        ),
        GrammarCapitalization => (
            "Inconsistent capitalization can make a name or term harder to recognize.",
            Some(
                "Match the capitalization used for the same name or term elsewhere in the manuscript.",
            ),
        ),
        ProseLexicon => (
            "This passage uses a term the author selected for review.",
            Some(
                "Check this use against the reason you added the term to your lexicon. Keep it if the wording serves this passage.",
            ),
        ),
    }
}

pub(super) fn digest(finding: &Finding, mut source: impl FnMut(&str) -> [u8; 32]) -> String {
    let mut hash = Sha256::new();
    for part in [
        "narrative-lens-editorial-v2",
        finding.document_id.as_str(),
        finding.rule_id.as_str(),
        finding.message.as_str(),
        finding.suggestion.as_str(),
        finding.confidence.method.as_str(),
    ] {
        field(&mut hash, part);
    }
    if let Some(scene) = scene_id(finding) {
        hash.update([0]);
        field(&mut hash, scene);
        hash.update(source(scene));
    } else if let Scope::Manuscript { scene_ids } = &finding.scope {
        hash.update([1]);
        hash.update((scene_ids.len() as u64).to_le_bytes());
        for scene in scene_ids {
            field(&mut hash, scene);
            hash.update(source(scene));
        }
    }
    hash.update((finding.evidence.len() as u64).to_le_bytes());
    for evidence in &finding.evidence {
        hash.update([match evidence.role {
            EvidenceRole::Primary => 0,
            EvidenceRole::Conflict => 1,
            EvidenceRole::Context => 2,
        }]);
        field(&mut hash, &evidence.scene_id);
        hash.update(source(&evidence.scene_id));
        hash.update((evidence.range.byte_start as u64).to_le_bytes());
        hash.update((evidence.range.byte_end as u64).to_le_bytes());
        field(&mut hash, &evidence.quote);
        if let Some(context) = &evidence.context {
            hash.update([1]);
            field(&mut hash, &context.before);
            field(&mut hash, &context.after);
        } else {
            hash.update([0]);
        }
    }
    let mut encoded = String::with_capacity(64);
    for byte in hash.finalize() {
        write!(encoded, "{byte:02x}").expect("write digest to string");
    }
    encoded
}

pub(super) fn scene_digest(scene: &super::Scene) -> [u8; 32] {
    let mut hash = Sha256::new();
    field(&mut hash, &scene.text);
    if let Some(chronology) = &scene.chronology {
        hash.update([1]);
        field(&mut hash, &chronology.key);
        field(&mut hash, &chronology.lane);
    } else {
        hash.update([0]);
        field(
            &mut hash,
            scene.chronology_lane.as_deref().unwrap_or_default(),
        );
    }
    field(&mut hash, &scene.purpose);
    // Hash stable names in sorted, deduplicated order: declaration order and the
    // order the caller lists intentions in must not change a persisted digest.
    let names: std::collections::BTreeSet<&str> = scene
        .intentions
        .iter()
        .map(|intention| match intention {
            super::Intention::Repetition => "repetition",
            super::Intention::Dialect => "dialect",
            super::Intention::ComplexProse => "complex_prose",
            super::Intention::LongSentences => "long_sentences",
            super::Intention::Nonlinear => "nonlinear",
            super::Intention::OpenEnding => "open_ending",
            super::Intention::Supernatural => "supernatural",
        })
        .collect();
    hash.update((names.len() as u64).to_le_bytes());
    for name in names {
        field(&mut hash, name);
    }
    hash.finalize().into()
}

fn field(hash: &mut Sha256, value: &str) {
    hash.update((value.len() as u64).to_le_bytes());
    hash.update(value.as_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manuscript::{Intention, Scene};

    fn hex(bytes: [u8; 32]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    #[test]
    fn scene_digest_ignores_intention_order_and_duplicates_and_is_pinned() {
        let mut scene = Scene::new("s1", "Zoe waited.");
        scene.intentions = vec![Intention::Repetition, Intention::OpenEnding];
        let forward = scene_digest(&scene);
        scene.intentions = vec![
            Intention::OpenEnding,
            Intention::Repetition,
            Intention::OpenEnding,
        ];
        assert_eq!(forward, scene_digest(&scene));
        scene.intentions = vec![Intention::Repetition];
        assert_ne!(forward, scene_digest(&scene));
        assert_eq!(
            hex(forward),
            "e50ab224c125d27ef763fe69c2804537ccdb0b562646841eadcb365cd9dc96d1"
        );
    }
}
