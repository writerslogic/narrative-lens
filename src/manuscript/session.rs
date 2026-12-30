use super::{
    collector::Collector,
    context::{Intermediate, Prepared, build_report, compute_scenes, deepen_report},
    dependencies::{PhysicalDependencies, is_physical},
    feedback::{self, FeedbackMemory},
    *,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum ManuscriptEdit {
    Text {
        scene_id: String,
        start: u32,
        end: u32,
        replacement: String,
    },
    Annotate {
        scene_id: String,
        text_revision: u32,
        observations: Vec<NarrativeAnnotation>,
    },
    Replace {
        scene: Scene,
    },
    Insert {
        index: usize,
        scene: Scene,
    },
    Remove {
        scene_id: String,
    },
    Move {
        scene_id: String,
        index: usize,
    },
    Controls {
        configuration: Configuration,
        known_characters: Vec<String>,
    },
}

#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnalysisPriority {
    Immediate,
    Local,
    Global,
    Deep,
}

#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Assessment {
    Unassessed,
    Provisional,
    Incomplete,
    Corroborated,
    Cancelled,
    Superseded,
}

#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
pub struct AnalysisRequest {
    pub priority: AnalysisPriority,
    pub visible_scenes: Vec<String>,
    pub visible_only: bool,
    pub max_work_units: usize,
    pub max_millis: u32,
    pub retained_bytes: usize,
}

impl Default for AnalysisRequest {
    fn default() -> Self {
        Self {
            priority: AnalysisPriority::Deep,
            visible_scenes: Vec::new(),
            visible_only: false,
            max_work_units: 32,
            max_millis: 50,
            retained_bytes: 128 * 1024 * 1024,
        }
    }
}

#[derive(Clone, Default)]
pub struct Cancellation(Arc<AtomicBool>);
impl Cancellation {
    /// Share the cancellation flag of a caller-owned background job.
    pub fn from_flag(flag: Arc<AtomicBool>) -> Self {
        Self(flag)
    }

    pub fn cancel(&self) {
        self.0.store(true, Ordering::Release);
    }
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnalysisDelta {
    pub revision: u32,
    pub priority: AnalysisPriority,
    pub assessment: Assessment,
    pub removed: Vec<String>,
    pub upserted: Vec<Finding>,
    pub metrics: Vec<SceneMetrics>,
    pub pending_scenes: usize,
    pub work_units: usize,
    pub semantic_scenes_refreshed: usize,
    pub narrative_observations_evaluated: usize,
    pub retained_bytes: usize,
    pub coverage: Vec<Coverage>,
    pub diagnostics: Vec<Diagnostic>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ChapterSummary {
    pub scenes: usize,
    pub assessed_scenes: usize,
    pub words: usize,
    pub sentences: usize,
    pub transitions: usize,
    pub tension_sum: f64,
}

impl std::ops::AddAssign for ChapterSummary {
    fn add_assign(&mut self, other: Self) {
        self.scenes += other.scenes;
        self.assessed_scenes += other.assessed_scenes;
        self.words += other.words;
        self.sentences += other.sentences;
        self.transitions += other.transitions;
        self.tension_sum += other.tension_sum;
    }
}

struct Slot {
    version: SceneVersion,
    upstream: UpstreamScene,
    upstream_bytes: usize,
    editorial_digest: OnceLock<[u8; 32]>,
    data: Option<Intermediate>,
    charge: usize,
}

impl Slot {
    fn new(key: u32, revision: u32) -> Self {
        Self {
            version: SceneVersion {
                key: SceneKey(key),
                text_revision: revision,
                evidence_revision: revision,
            },
            upstream: UpstreamScene::default(),
            upstream_bytes: 0,
            editorial_digest: OnceLock::new(),
            data: None,
            charge: 0,
        }
    }
}

#[derive(Default)]
struct CurrentFindings {
    report: BTreeMap<String, usize>,
    local: BTreeMap<String, Finding>,
}

impl CurrentFindings {
    fn len(&self) -> usize {
        self.report.len() + self.local.len()
    }

    fn remove(&mut self, id: &str) -> bool {
        self.report.remove(id).is_some() || self.local.remove(id).is_some()
    }

    fn get<'a>(&'a self, id: &str, report: Option<&'a Report>) -> Option<&'a Finding> {
        if let Some(&index) = self.report.get(id) {
            Some(
                &report
                    .expect("finding references a retained report")
                    .findings[index],
            )
        } else {
            self.local.get(id)
        }
    }
}

/// Caller-owned, single-writer state. Revision numbers are scoped to this session.
pub struct ManuscriptSession {
    manuscript: Manuscript,
    slots: Vec<Slot>,
    lookup: BTreeMap<String, usize>,
    pending: BTreeSet<usize>,
    recent: Option<usize>,
    prepared: Option<Prepared>,
    checkpoints: continuity::Checkpoints,
    reasoning: reasoning::ReasoningCache,
    model: semantic::ModelCache,
    feedback: FeedbackMemory,
    annotations: reasoning::Annotations,
    document_evidence: Option<reasoning::ProjectedDocument>,
    continuity_evidence: Option<reasoning::ProjectedDocument>,
    annotation_ids: BTreeSet<String>,
    annotation_bytes: usize,
    semantic_index: semantic::EvidenceIndex,
    generation: u64,
    backend_revision: Option<u64>,
    report: Option<Report>,
    /// The global report, kept while `report` holds the findings of some model pairs.
    baseline: Option<Report>,
    stage: AnalysisPriority,
    findings: CurrentFindings,
    local_findings: BTreeMap<usize, Vec<String>>,
    global_findings: BTreeSet<String>,
    physical_findings: PhysicalDependencies,
    bytes: usize,
    upstream_bytes: usize,
    text_bytes: usize,
    next_key: u32,
    revision: u32,
}

#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RevisionPreview {
    pub revision: u32,
    pub impacts: Vec<InferenceImpact>,
    /// Map surviving anchors to passages where a missing premise or affected consequence needs review.
    pub repair_scenes: BTreeMap<String, String>,
    pub suggestions: BTreeMap<String, String>,
    pub requires_extraction: bool,
    pub reasoning_limited: bool,
}

impl ManuscriptSession {
    /// Explain decisions against the current reading, using its observation and inference indices.
    pub fn decisions(&self, expected: u32) -> Result<Vec<DecisionExplanation>> {
        Ok(self.reading(expected)?.decisions())
    }

    fn reading(&self, expected: u32) -> Result<&NarrativeReading> {
        self.require_revision(expected)?;
        self.report()
            .and_then(|report| report.narrative.as_ref())
            .ok_or_else(|| invalid("a current narrative report is required"))
    }

    /// Assess a cut or move in an isolated session sharing immutable scene data and proofs.
    pub fn preview_edit(
        &self,
        expected: u32,
        edit: ManuscriptEdit,
        cancellation: &Cancellation,
    ) -> Result<RevisionPreview> {
        self.preview_with_evidence(expected, edit, None, cancellation)
    }

    /// Supply revision-bound, post-edit evidence when the current reading uses document extraction.
    pub fn preview_with_evidence(
        &self,
        expected: u32,
        edit: ManuscriptEdit,
        evidence: Option<NarrativeDocumentEvidence>,
        cancellation: &Cancellation,
    ) -> Result<RevisionPreview> {
        let before = self.reading(expected)?;
        if !matches!(
            edit,
            ManuscriptEdit::Remove { .. } | ManuscriptEdit::Move { .. }
        ) {
            return Err(invalid("preview requires a scene removal or move"));
        }
        if cancellation.is_cancelled() {
            return Err(super::context::interrupted());
        }
        let mut branch = Self::from_validated(self.manuscript.clone());
        branch.revision = expected;
        for (copy, slot) in branch.slots.iter_mut().zip(&self.slots) {
            copy.version = slot.version;
        }
        branch.annotations.clone_from(&self.annotations);
        branch.annotation_ids.clone_from(&self.annotation_ids);
        branch.annotation_bytes = self.annotation_bytes;
        branch.reasoning.clone_from(&self.reasoning);
        let revision = branch.update(expected, edit)?.revision;
        let missing = revision != expected
            && evidence.is_none()
            && (self.document_evidence.is_some() || self.continuity_evidence.is_some());

        if revision == expected || missing {
            return Ok(RevisionPreview {
                revision: expected,
                impacts: vec![],
                repair_scenes: BTreeMap::new(),
                suggestions: BTreeMap::new(),
                requires_extraction: missing,
                reasoning_limited: missing || before.incomplete_evidence(),
            });
        }
        if let Some(replacement) = evidence {
            branch.set_narrative_evidence(revision, Some(replacement))?;
        }
        // Moving or removing a scene preserves the text and upstream inputs of each survivor.
        let local = branch
            .manuscript
            .scenes
            .iter()
            .map(|scene| Self::scene_data(&self.slots[self.lookup[&scene.id]]))
            .collect::<Vec<_>>();
        let (after, _) = reasoning::analyze(
            &branch.manuscript,
            &local,
            &branch.annotations,
            reasoning::DocumentProjections {
                supplied: branch.document_evidence.as_ref(),
                continuity: branch.continuity_evidence.as_ref(),
            },
            &mut branch.reasoning,
            &|| cancellation.is_cancelled(),
            &mut |_| {},
        )?;
        let after = &after;
        if cancellation.is_cancelled() {
            return Err(super::context::interrupted());
        }
        let mut impacts = reasoning::compare(before, after);
        let mut repair_scenes = BTreeMap::new();
        let mut suggestions = BTreeMap::new();
        let reasoning_limited = before.incomplete_evidence() || after.incomplete_evidence();
        let locations: BTreeMap<_, _> = after
            .observations
            .iter()
            .map(|o| (o.id.as_str(), o))
            .collect();
        for impact in &mut impacts {
            if cancellation.is_cancelled() {
                return Err(super::context::interrupted());
            }
            if reasoning_limited {
                impact.change = InferenceChange::Unassessed;
                impact.after = None;
                impact.after_evidence.clear();
            } else if (impact.change == InferenceChange::Lost
                || impact.change == InferenceChange::Revised
                    && (impact.via.is_some()
                        || impact.before.is_some_and(reasoning::grounded)
                            && !impact.after.is_some_and(reasoning::grounded)))
                && !suggestions.contains_key(&impact.anchor)
                && let Some(entry) = locations.get(impact.anchor.as_str())
            {
                repair_scenes.insert(impact.anchor.clone(), entry.source.scene_id.clone());
                let advice = if let Some(via) =
                    impact.via.as_deref().and_then(|via| locations.get(via))
                {
                    format!(
                        "Check whether “{}” can still follow from “{}” after its support changed.",
                        entry.source.quote, via.source.quote
                    )
                } else if let Some(need) = impact
                    .premise
                    .and_then(|p| entry.premises.get(usize::from(p)))
                {
                    format!(
                        "Establish “{}” before “{}”, or revise the dependency.",
                        need.fact.thread, entry.source.quote
                    )
                } else {
                    match entry.fact.role {
                        NarrativeRole::Payoff | NarrativeRole::Reversal => {
                            "Check where the reader first encounters the setup for this passage."
                        }
                        NarrativeRole::Knowledge | NarrativeRole::Tell => {
                            "Check when this information becomes available and to whom."
                        }
                        NarrativeRole::Decision => {
                            "Check the character’s motive and available choices here."
                        }
                        _ => "Review the earlier evidence this passage relies on.",
                    }
                    .to_owned()
                };
                suggestions.insert(impact.anchor.clone(), advice);
            }
        }
        Ok(RevisionPreview {
            revision: expected,
            impacts,
            repair_scenes,
            suggestions,
            requires_extraction: false,
            reasoning_limited,
        })
    }

    pub fn new(manuscript: Manuscript) -> Result<Self> {
        manuscript.validate()?;
        Ok(Self::from_validated(manuscript))
    }

    fn from_validated(manuscript: Manuscript) -> Self {
        let count = manuscript.scenes.len();
        let mut session = Self {
            text_bytes: manuscript.scenes.iter().map(|s| s.text.len()).sum(),
            manuscript,
            slots: (0..count).map(|i| Slot::new(i as u32, 1)).collect(),
            lookup: BTreeMap::new(),
            pending: (0..count).collect(),
            recent: None,
            prepared: None,
            checkpoints: Default::default(),
            reasoning: Default::default(),
            model: Default::default(),
            feedback: FeedbackMemory::default(),
            annotations: Default::default(),
            document_evidence: None,
            continuity_evidence: None,
            annotation_ids: Default::default(),
            annotation_bytes: 0,
            semantic_index: Default::default(),
            generation: crate::onnx::model_generation(),
            backend_revision: None,
            report: None,
            baseline: None,
            stage: AnalysisPriority::Immediate,
            findings: CurrentFindings::default(),
            local_findings: BTreeMap::new(),
            global_findings: BTreeSet::new(),
            physical_findings: PhysicalDependencies::default(),
            bytes: 0,
            upstream_bytes: 0,
            next_key: count as u32,
            revision: 1,
        };
        session.reindex();
        session
    }

    pub fn revision(&self) -> u32 {
        self.revision
    }
    pub fn manuscript(&self) -> &Manuscript {
        &self.manuscript
    }
    fn scene_data(slot: &Slot) -> super::semantic::SceneData<'_> {
        let data = slot.data.as_ref().expect("all local work complete");
        (data, slot.upstream.narrative.as_deref())
    }

    pub fn report(&self) -> Option<&Report> {
        (self.stage >= AnalysisPriority::Global
            && self.generation == crate::onnx::model_generation())
        .then_some(self.report.as_ref())
        .flatten()
    }
    pub fn findings(&self) -> impl Iterator<Item = &Finding> + Clone {
        let current_model = self.generation == crate::onnx::model_generation();
        self.findings
            .report
            .values()
            .map(|&i| &self.report.as_ref().expect("retained report").findings[i])
            .chain(self.findings.local.values())
            .filter(move |f| current_model || f.confidence.source != ConfidenceSource::Model)
    }

    pub fn editorial_review(
        &self,
        expected: u32,
        request: &EditorialRequest,
    ) -> Result<EditorialReview> {
        self.require_revision(expected)?;
        let generation = crate::onnx::model_generation();
        let coverage = self.report().map_or_else(Vec::new, |r| r.coverage.clone());
        let review = self.feedback.review(
            self.revision,
            request,
            self.findings(),
            self.assessment(),
            coverage,
            |id| self.lookup.get(id).copied(),
            |finding| self.editorial_digest(finding),
        )?;
        if generation != crate::onnx::model_generation() {
            return Err(invalid("model changed during editorial review"));
        }
        Ok(review)
    }

    pub fn record_feedback(
        &mut self,
        expected: u32,
        input: FeedbackInput,
    ) -> Result<RecordedFeedback> {
        self.require_revision(expected)?;
        let finding = self
            .finding(&input.fingerprint)
            .ok_or_else(|| invalid("finding is not current"))?;
        let rule = finding.rule_id.parse()?;
        let digest = self.editorial_digest(finding);
        if finding.confidence.source == ConfidenceSource::Model
            && self.generation != crate::onnx::model_generation()
        {
            return Err(invalid("finding is not current"));
        }
        self.feedback.record(expected, rule, digest, input)
    }

    pub fn feedback_snapshot(&self) -> FeedbackSnapshot {
        self.feedback.snapshot(&self.manuscript.document_id)
    }

    pub fn restore_feedback(&mut self, expected: u32, snapshot: FeedbackSnapshot) -> Result<()> {
        self.require_revision(expected)?;
        self.feedback
            .restore(&self.manuscript.document_id, snapshot)
    }

    pub fn forget_feedback(&mut self, expected: u32, sequence: u32) -> Result<bool> {
        self.require_revision(expected)?;
        self.feedback.forget(sequence)
    }

    fn require_revision(&self, expected: u32) -> Result<()> {
        if expected != self.revision {
            return Err(invalid("manuscript revision has changed"));
        }
        Ok(())
    }

    fn editorial_digest(&self, finding: &Finding) -> String {
        feedback::digest(finding, |id| {
            let index = self.lookup[id];
            *self.slots[index]
                .editorial_digest
                .get_or_init(|| feedback::scene_digest(&self.manuscript.scenes[index]))
        })
    }

    pub fn scene(&self, id: &str) -> Option<NarrativeScene<'_>> {
        let &i = self.lookup.get(id)?;
        let slot = &self.slots[i];
        let data = slot.data.as_ref().filter(|_| !self.pending.contains(&i));
        Some(NarrativeScene {
            version: slot.version,
            discourse_index: i,
            scene: &self.manuscript.scenes[i],
            upstream: slot
                .upstream
                .narrative
                .as_deref()
                .or_else(|| data.and_then(Intermediate::graph)),
            metrics: data.map(Intermediate::metrics),
            events: data.map_or(&[], |d| d.world.events.as_slice()),
        })
    }

    pub fn summarize<'a>(&self, ids: impl IntoIterator<Item = &'a str>) -> Result<ChapterSummary> {
        let mut summary = ChapterSummary::default();
        for id in ids {
            let scene = self.scene(id).ok_or_else(|| invalid("unknown scene ID"))?;
            summary.scenes += 1;
            if let Some(metrics) = scene.metrics {
                summary.assessed_scenes += 1;
                summary.words += metrics.word_count;
                summary.sentences += metrics.sentence_count;
                summary.tension_sum += metrics.tension;
                summary.transitions += scene.events.len();
            }
        }
        Ok(summary)
    }

    pub fn update(&mut self, expected: u32, edit: ManuscriptEdit) -> Result<AnalysisDelta> {
        let next = self.next_revision(expected)?;
        let mut delta = self.delta(Assessment::Unassessed);
        let mut impact = None;
        let mut invalidate_document = false;
        let mut invalidate_continuity = false;
        match edit {
            ManuscriptEdit::Annotate {
                scene_id,
                text_revision,
                observations,
            } => {
                let i = self.position(&scene_id)?;
                if self.slots[i].version.text_revision != text_revision {
                    return Err(invalid("annotation source revision has changed"));
                }
                let rows = reasoning::annotated(
                    &self.manuscript.document_id,
                    &self.manuscript.scenes[i],
                    observations,
                )?;
                let old = self
                    .annotations
                    .get(&scene_id)
                    .map_or(&[][..], Vec::as_slice);
                if rows == old {
                    return Ok(self.delta(self.assessment()));
                }
                let old_ids = old.iter().map(|o| &o.id).collect::<BTreeSet<_>>();
                if rows
                    .iter()
                    .any(|o| self.annotation_ids.contains(&o.id) && !old_ids.contains(&o.id))
                {
                    return Err(invalid(
                        "annotation IDs must be unique within the manuscript",
                    ));
                }
                let bytes = self.annotation_bytes
                    + rows.iter().map(|o| o.heap_bytes()).sum::<usize>()
                    - old.iter().map(|o| o.heap_bytes()).sum::<usize>();
                if bytes > 16 * 1024 * 1024
                    || self.annotation_ids.len() - old.len() + rows.len()
                        > reasoning::MAX_OBSERVATIONS
                {
                    return Err(invalid("manuscript annotation limit exceeded"));
                }
                self.drop_annotations(&scene_id);
                self.annotation_bytes = bytes;
                self.annotation_ids
                    .extend(rows.iter().map(|o| o.id.clone()));
                if !rows.is_empty() {
                    self.annotations.insert(scene_id, rows);
                }
                self.slots[i].version.evidence_revision = next;
                impact = Some(i);
            }
            ManuscriptEdit::Text {
                scene_id,
                start,
                end,
                replacement,
            } => {
                let i = self.position(&scene_id)?;
                let text = &mut self.manuscript.scenes[i].text;
                let span = TextRange::from_utf16(text, start, end)?;
                if text[span.byte_start..span.byte_end] == replacement {
                    return Ok(self.delta(self.assessment()));
                }
                let len = text.len() - (span.byte_end - span.byte_start) + replacement.len();
                check_length(self.text_bytes - text.len(), len)?;
                self.text_bytes = self.text_bytes - text.len() + len;
                text.replace_range(span.byte_start..span.byte_end, &replacement);
                // The parse described the old text; the scene goes unparsed until a new one comes.
                self.manuscript.scenes[i].words.clear();
                invalidate_document = true;
                if self.annotations.contains_key(&scene_id) {
                    self.rebase_annotations(
                        i,
                        &span,
                        replacement.len(),
                        replacement.encode_utf16().count() as u32,
                    );
                }
                impact = Some(i);
                self.dirty(i, next, true);
                self.invalidate_local(i, &mut delta);
            }
            ManuscriptEdit::Replace { scene } => {
                let i = self.position(&scene.id)?;
                let before = &self.manuscript.scenes[i];
                if *before == scene {
                    return Ok(self.delta(self.assessment()));
                }
                scene.validate()?;
                check_length(self.text_bytes - before.text.len(), scene.text.len())?;
                let text_changed = before.text != scene.text;
                let chronology_changed = before.chronology != scene.chronology
                    || before.chronology_lane != scene.chronology_lane;
                invalidate_document = text_changed;
                invalidate_continuity = chronology_changed;
                let local_changed = text_changed || before.intentions != scene.intentions;
                if !chronology_changed {
                    impact = Some(i);
                }
                let splice = if text_changed && self.annotations.contains_key(&scene.id) {
                    Some(replacement_span(&before.text, &scene.text)?)
                } else {
                    None
                };
                self.text_bytes = self.text_bytes - before.text.len() + scene.text.len();
                self.slots[i].editorial_digest.take();
                self.manuscript.scenes[i] = scene;
                if let Some((span, bytes, units)) = splice {
                    self.rebase_annotations(i, &span, bytes, units);
                }
                if local_changed {
                    self.dirty(i, next, text_changed);
                    self.invalidate_local(i, &mut delta);
                }
            }
            ManuscriptEdit::Insert { index, scene } => {
                scene.validate()?;
                if self.lookup.contains_key(&scene.id)
                    || index > self.slots.len()
                    || self.slots.len() == 10_000
                {
                    return Err(invalid("invalid scene insertion"));
                }
                check_length(self.text_bytes, scene.text.len())?;
                let next_key = self
                    .next_key
                    .checked_add(1)
                    .ok_or_else(|| invalid("scene key space exhausted"))?;
                self.text_bytes += scene.text.len();
                self.manuscript.scenes.insert(index, scene);
                self.slots.insert(index, Slot::new(self.next_key, next));
                self.next_key = next_key;
                self.remap(|i| Some(i + usize::from(i >= index)));
                self.pending.insert(index);
                self.recent = Some(index);
                invalidate_document = true;
            }
            ManuscriptEdit::Remove { scene_id } => {
                let i = self.position(&scene_id)?;
                if self
                    .manuscript
                    .configuration
                    .suppressions
                    .iter()
                    .any(|s| s.scene_id.as_deref() == Some(&scene_id))
                {
                    return Err(invalid(
                        "remove the scene's suppressions before removing the scene",
                    ));
                }
                self.invalidate_local(i, &mut delta);
                self.drop_annotations(&scene_id);
                let slot = self.slots.remove(i);
                if let Some(data) = slot.data.as_ref() {
                    self.model.invalidate(data.identity);
                }
                self.bytes -= slot.charge + slot.upstream_bytes;
                self.upstream_bytes -= slot.upstream_bytes;
                self.text_bytes -= self.manuscript.scenes.remove(i).text.len();
                self.remap(|j| (j != i).then(|| j - usize::from(j > i)));
                invalidate_document = true;
            }
            ManuscriptEdit::Move { scene_id, index } => {
                let from = self.position(&scene_id)?;
                if index >= self.slots.len() {
                    return Err(invalid("invalid scene destination"));
                }
                if from == index {
                    return Ok(self.delta(self.assessment()));
                }
                let scene = self.manuscript.scenes.remove(from);
                self.manuscript.scenes.insert(index, scene);
                let slot = self.slots.remove(from);
                self.slots.insert(index, slot);
                self.remap(|i| {
                    Some(if i == from {
                        index
                    } else if from < i && i <= index {
                        i - 1
                    } else if index <= i && i < from {
                        i + 1
                    } else {
                        i
                    })
                });
                invalidate_document = true;
            }
            ManuscriptEdit::Controls {
                configuration,
                known_characters,
            } => {
                if self.manuscript.configuration == configuration
                    && self.manuscript.known_characters == known_characters
                {
                    return Ok(self.delta(self.assessment()));
                }
                validate_controls(&configuration, &known_characters, |id| {
                    self.lookup.contains_key(id)
                })?;
                let identities_changed = self.manuscript.known_characters != known_characters
                    || self.manuscript.configuration.entity_corrections
                        != configuration.entity_corrections;
                invalidate_document = identities_changed;
                invalidate_continuity =
                    self.manuscript.configuration.limits != configuration.limits;
                self.manuscript.configuration = configuration;
                self.manuscript.known_characters = known_characters;
                if let Some(prepared) = &mut self.prepared {
                    prepared.refresh(&self.manuscript);
                }
                for (i, slot) in self.slots.iter_mut().enumerate() {
                    if identities_changed {
                        slot.upstream.narrative = None;
                        self.bytes -= slot.upstream_bytes;
                        self.upstream_bytes -= slot.upstream_bytes;
                        slot.upstream_bytes = 0;
                    }
                    slot.version.evidence_revision = next;
                    self.pending.insert(i);
                }
                for i in std::mem::take(&mut self.local_findings)
                    .into_values()
                    .flatten()
                {
                    self.remove_finding(i, &mut delta);
                }
            }
        }
        let dropped_document = invalidate_document && self.document_evidence.take().is_some();
        let dropped_continuity = (invalidate_document || invalidate_continuity)
            && self.continuity_evidence.take().is_some();
        if dropped_document || dropped_continuity {
            self.mark_document_source(next);
        }
        self.advance(next, impact, &mut delta);
        Ok(delta)
    }

    /// Get the scene owners and text revisions required for this revision's document extraction.
    pub fn narrative_source_scenes(&self, expected: u32) -> Result<Vec<NarrativeSourceScene>> {
        self.require_revision(expected)?;
        Ok(self
            .manuscript
            .scenes
            .iter()
            .zip(&self.slots)
            .map(|(scene, slot)| NarrativeSourceScene {
                scene_id: scene.id.clone(),
                text_revision: Some(slot.version.text_revision),
            })
            .collect())
    }

    /// Collect source passages and Graph hints for a revision-bound semantic projection.
    pub fn continuity_source(
        &mut self,
        expected: u32,
        cancellation: &Cancellation,
    ) -> Result<ContinuitySource> {
        if cancellation.is_cancelled() {
            return Err(super::context::interrupted());
        }
        let started = Instant::now();
        let scenes = self.narrative_source_scenes(expected)?;
        let limits = &self.manuscript.configuration.limits;
        let mut out = ContinuitySource {
            source: NarrativeEvidenceSource {
                extraction_id: "semantic-continuity-v1".into(),
                sha256: NarrativeEvidenceSource::text_digest(&self.manuscript),
                scenes,
            },
            passages: Vec::new(),
            hints: Vec::new(),
            model_input_bytes: limits.model_input_bytes,
            pair_limit: limits.nli_pairs,
            omitted_scenes: self.slots.len(),
            omitted_hints: 0,
            graph_runs: 0,
            graph_ms: 0.0,
            source_ms: 0.0,
        };
        let prepared = self
            .prepared
            .get_or_insert_with(|| Prepared::for_manuscript(&self.manuscript));
        let mut offset = 0;
        for (index, (scene, slot)) in self.manuscript.scenes.iter().zip(&self.slots).enumerate() {
            if cancellation.is_cancelled() {
                return Err(super::context::interrupted());
            }
            if offset + scene.text.len() > limits.model_input_bytes * 32 {
                break;
            }
            // Pending scenes were extracted under earlier controls; extract afresh.
            let data = slot
                .data
                .as_ref()
                .filter(|_| !self.pending.contains(&index));
            let spans_from_source;
            let spans = if let Some(data) = data {
                &data.sentences
            } else {
                spans_from_source = crate::substrate::utils::sentence_spans(&scene.text);
                &spans_from_source
            };
            if out.passages.len() + spans.len() > projection_source::MAX_PASSAGES {
                break;
            }
            if !spans.is_empty() {
                let extracted;
                let graph = if let Some(graph) = slot
                    .upstream
                    .narrative
                    .as_deref()
                    .or_else(|| data.and_then(Intermediate::graph))
                {
                    graph
                } else {
                    let graph_started = Instant::now();
                    extracted = prepared.analyze_graph_document(&scene.text)?;
                    upstream::validate_graph(&extracted, &scene.text)?;
                    out.graph_runs += 1;
                    out.graph_ms += graph_started.elapsed().as_secs_f64() * 1000.0;
                    &extracted
                };
                out.add_hints(graph, offset, &scene.text);
                for &(start, end) in spans {
                    out.passages.push(ContinuityPassage {
                        scene_id: scene.id.clone(),
                        lane: scene
                            .chronology
                            .as_ref()
                            .map(|c| c.lane.clone())
                            .or_else(|| scene.chronology_lane.clone()),
                        chronology: scene.chronology.as_ref().map(|c| c.key.clone()),
                        span: [start + offset, end + offset],
                        text: scene.text[start..end].to_owned(),
                    });
                }
            }
            offset += scene.text.len() + 2;
            out.omitted_scenes -= 1;
        }
        if cancellation.is_cancelled() {
            return Err(super::context::interrupted());
        }
        out.source_ms = started.elapsed().as_secs_f64() * 1000.0;
        Ok(out)
    }

    /// Replace or clear the source-validated extraction for the current manuscript revision.
    /// A rejected replacement leaves both the revision and the previous extraction intact.
    pub fn set_narrative_evidence(
        &mut self,
        expected: u32,
        evidence: Option<NarrativeDocumentEvidence>,
    ) -> Result<AnalysisDelta> {
        self.replace_document_evidence(expected, evidence, None, Vec::new())
    }

    /// Attach a whole-document Narrative Graph analysis to the current revision.
    pub fn set_graph_document(
        &mut self,
        expected: u32,
        extraction_id: &str,
        source_sha256: &str,
        graph: &narrative_graph::DocumentAnalysis,
    ) -> Result<AnalysisDelta> {
        let source = reasoning::NarrativeEvidenceSource {
            extraction_id: extraction_id.into(),
            sha256: source_sha256.into(),
            scenes: self.narrative_source_scenes(expected)?,
        };
        source.validate_text(&self.manuscript)?;
        let evidence = graph_document::project(&self.manuscript, source, graph)?;
        self.set_narrative_evidence(expected, Some(evidence))
    }

    /// Install a semantic projection as additional evidence alongside scene Graph observations.
    pub fn set_continuity_evidence(
        &mut self,
        expected: u32,
        evidence: NarrativeDocumentEvidence,
        cancellation: &Cancellation,
    ) -> Result<AnalysisDelta> {
        self.set_continuity_evidence_with_contexts(expected, evidence, Vec::new(), cancellation)
    }

    pub(crate) fn set_continuity_evidence_with_contexts(
        &mut self,
        expected: u32,
        evidence: NarrativeDocumentEvidence,
        contexts: Vec<reasoning::ContinuityContextInput>,
        cancellation: &Cancellation,
    ) -> Result<AnalysisDelta> {
        self.replace_document_evidence(expected, Some(evidence), Some(cancellation), contexts)
    }

    /// Wall time for the solver of the current completed analysis.
    pub fn continuity_solver_millis(&self, expected: u32) -> Option<f64> {
        (expected == self.revision && self.stage == AnalysisPriority::Deep)
            .then_some(self.reasoning.elapsed)
            .flatten()
            .map(|elapsed| elapsed.as_secs_f64() * 1000.0)
    }

    fn replace_document_evidence(
        &mut self,
        expected: u32,
        evidence: Option<NarrativeDocumentEvidence>,
        derived: Option<&Cancellation>,
        contexts: Vec<reasoning::ContinuityContextInput>,
    ) -> Result<AnalysisDelta> {
        let cancelled = || derived.is_some_and(Cancellation::is_cancelled);
        if cancelled() {
            return Err(super::context::interrupted());
        }
        let next = self.next_revision(expected)?;
        if evidence.is_none() && self.document_evidence.is_none() {
            return Ok(self.delta(self.assessment()));
        }
        let document = evidence
            .map(|d| {
                if !d
                    .source
                    .scenes
                    .iter()
                    .map(|s| s.text_revision)
                    .eq(self.slots.iter().map(|s| Some(s.version.text_revision)))
                {
                    return Err(invalid("document narrative source revision has changed"));
                }
                let namespace = if derived.is_some() {
                    "continuity"
                } else {
                    "document"
                };
                reasoning::prepare_projection(&self.manuscript, d, namespace, contexts)
            })
            .transpose()?;
        if cancelled() {
            return Err(super::context::interrupted());
        }
        if derived.is_some() {
            self.continuity_evidence = document;
        } else {
            self.document_evidence = document;
        }
        self.mark_document_source(next);
        let mut delta = self.delta(Assessment::Unassessed);
        self.advance(next, None, &mut delta);
        Ok(delta)
    }

    fn mark_document_source(&mut self, revision: u32) {
        for slot in &mut self.slots {
            slot.version.evidence_revision = revision;
        }
    }

    /// Reanalyze an exact scene with shared Graph settings, preserving mechanical measurements.
    /// For scenes over Graph's limit, use [`Self::set_graph_feedback_by_section`] for
    /// feedback with source spans. Names, narrator and cancellation can be shared directly.
    ///
    /// # Errors
    /// Returns an error for stale input, invalid evidence, failed extraction or a rejected update.
    pub fn set_graph_feedback(
        &mut self,
        expected: u32,
        id: &str,
        text_revision: u32,
        feedback: &narrative_graph::Context,
    ) -> Result<AnalysisDelta> {
        self.apply_graph_feedback(expected, id, text_revision, feedback.clone(), |_, _, _| {
            Ok(None)
        })
    }

    /// Supply Graph feedback for each section of a scene, including boundary checks.
    /// The callback receives the section's byte offset, exact text, and learned context.
    /// Return a context with spans relative to that text. Calls can overlap.
    ///
    /// # Errors
    /// A stale revision, callback error, extraction failure or invalid upstream evidence
    /// rejects the entire update.
    pub fn set_graph_feedback_by_section(
        &mut self,
        expected: u32,
        id: &str,
        text_revision: u32,
        mut feedback: impl FnMut(
            usize,
            &str,
            &narrative_graph::Context,
        ) -> Result<narrative_graph::Context>,
    ) -> Result<AnalysisDelta> {
        self.apply_graph_feedback(
            expected,
            id,
            text_revision,
            Default::default(),
            |offset, text, context| feedback(offset, text, context).map(Some),
        )
    }

    fn apply_graph_feedback(
        &mut self,
        expected: u32,
        id: &str,
        text_revision: u32,
        context: narrative_graph::Context,
        feedback: impl FnMut(
            usize,
            &str,
            &narrative_graph::Context,
        ) -> Result<Option<narrative_graph::Context>>,
    ) -> Result<AnalysisDelta> {
        self.next_revision(expected)?;
        let i = self.position(id)?;
        let slot = &self.slots[i];
        if slot.version.text_revision != text_revision {
            return Err(invalid("upstream source revision has changed"));
        }
        let prepared = Prepared::for_manuscript(&self.manuscript);
        let text = &self.manuscript.scenes[i].text;
        let graph = graph_chunks::extract_with(text, prepared.graph_options(), context, feedback)?;
        self.set_upstream(
            expected,
            id,
            text_revision,
            UpstreamScene {
                narrative: Some(Arc::new(graph)),
                readability: slot.upstream.readability,
            },
        )
    }

    pub fn set_upstream(
        &mut self,
        expected: u32,
        id: &str,
        text_revision: u32,
        upstream: UpstreamScene,
    ) -> Result<AnalysisDelta> {
        let next = self.next_revision(expected)?;
        let i = self.position(id)?;
        let slot = &self.slots[i];
        if slot.version.text_revision != text_revision {
            return Err(invalid("upstream source revision has changed"));
        }
        let text = &self.manuscript.scenes[i].text;
        let measure = upstream::measurement_key(upstream.readability, text.len())?;
        let same_graph = match (&slot.upstream.narrative, &upstream.narrative) {
            (Some(old), Some(new)) => Arc::ptr_eq(old, new),
            (None, None) => true,
            _ => false,
        };
        let bytes = if same_graph {
            if measure == upstream::measurement_key(slot.upstream.readability, text.len())? {
                return Ok(self.delta(self.assessment()));
            }
            slot.upstream_bytes
        } else {
            upstream
                .narrative
                .as_deref()
                .map_or(Ok(0), |g| upstream::validate_graph(g, text))?
        };
        if self.upstream_bytes - slot.upstream_bytes + bytes > 128 * 1024 * 1024 {
            return Err(invalid("upstream evidence exceeds session limit"));
        }
        let slot = &mut self.slots[i];
        self.bytes = self.bytes - slot.upstream_bytes - slot.charge + bytes;
        self.upstream_bytes = self.upstream_bytes - slot.upstream_bytes + bytes;
        if let Some(data) = slot.data.as_ref() {
            self.model.invalidate(data.identity);
        }
        slot.upstream = upstream;
        slot.upstream_bytes = bytes;
        slot.data = None;
        slot.charge = 0;
        slot.version.evidence_revision = next;
        self.pending.insert(i);
        self.recent = Some(i);
        let mut delta = self.delta(Assessment::Unassessed);
        self.invalidate_local(i, &mut delta);
        if !same_graph && self.continuity_evidence.take().is_some() {
            self.mark_document_source(next);
        }
        self.advance(next, Some(i), &mut delta);
        Ok(delta)
    }

    pub fn clear_cache(&mut self) {
        for slot in &mut self.slots {
            self.bytes -= slot.charge;
            slot.charge = 0;
            slot.data = None;
        }
        self.pending = (0..self.slots.len()).collect();
        self.prepared = None;
        self.checkpoints = Default::default();
        self.reasoning.budget(0);
        self.model = Default::default();
        self.semantic_index = Default::default();
    }

    pub fn step(
        &mut self,
        expected: u32,
        request: &AnalysisRequest,
        cancellation: &Cancellation,
    ) -> Result<AnalysisDelta> {
        self.run(
            expected,
            request,
            cancellation,
            crate::onnx::backend(),
            None,
        )
    }

    /// Change `backend_revision` when any model weights, tokenizer, or backend settings change.
    pub fn step_with_backend(
        &mut self,
        expected: u32,
        request: &AnalysisRequest,
        cancellation: &Cancellation,
        backend: &dyn crate::onnx::InferenceBackend,
        backend_revision: u64,
    ) -> Result<AnalysisDelta> {
        self.run(
            expected,
            request,
            cancellation,
            backend,
            Some(backend_revision),
        )
    }

    fn run(
        &mut self,
        expected: u32,
        request: &AnalysisRequest,
        cancellation: &Cancellation,
        backend: &dyn crate::onnx::InferenceBackend,
        backend_revision: Option<u64>,
    ) -> Result<AnalysisDelta> {
        if expected != self.revision {
            return Ok(self.delta(Assessment::Superseded));
        }
        if cancellation.is_cancelled() {
            return Ok(self.delta(Assessment::Cancelled));
        }
        if request.visible_scenes.len() > 1024 || request.retained_bytes > 256 * 1024 * 1024 {
            return Err(invalid("analysis request exceeds resource limits"));
        }
        let mut delta = self.delta(self.assessment());
        let priority = if request.visible_only {
            request.priority.min(AnalysisPriority::Local)
        } else {
            request.priority
        };
        let generation = crate::onnx::model_generation();
        if self.generation != generation || self.backend_revision != backend_revision {
            self.generation = generation;
            self.backend_revision = backend_revision;
            self.model = Default::default();
            if self.stage == AnalysisPriority::Deep || self.baseline.take().is_some() {
                self.invalidate_modeled(&mut delta);
                self.stage = AnalysisPriority::Local;
            }
        }
        let started = Instant::now();
        let stop = || {
            cancellation.is_cancelled()
                || started.elapsed() >= Duration::from_millis(request.max_millis.into())
        };
        if self.retained_bytes() > request.retained_bytes {
            self.checkpoints = Default::default();
            self.reasoning.budget(0);
            self.model = Default::default();
            self.semantic_index = Default::default();
        }
        let supplied_bytes = self.supplied_bytes();
        if self.bytes + supplied_bytes > request.retained_bytes {
            self.clear_cache();
        }
        if self.bytes + supplied_bytes > request.retained_bytes {
            delta.diagnostics.push(Diagnostic {
                code: "retained_budget_exhausted".into(),
                message: "Caller-supplied evidence exceeds the retained-byte budget.".into(),
                scene_ids: vec![],
            });
            let mut delta = self.finish_delta(delta);
            delta.assessment = Assessment::Incomplete;
            return Ok(delta);
        }
        if priority == AnalysisPriority::Immediate {
            return Ok(self.finish_delta(delta));
        }
        let mut seen = BTreeSet::new();
        let order = request
            .visible_scenes
            .iter()
            .filter_map(|id| self.lookup.get(id).copied())
            .chain(self.recent.filter(|_| !request.visible_only))
            .filter(|i| self.pending.contains(i))
            .chain(
                self.pending
                    .iter()
                    .copied()
                    .filter(|_| !request.visible_only),
            )
            .filter(|&i| seen.insert(i))
            .take(request.max_work_units)
            .collect::<Vec<_>>();
        for (&i, (data, cancelled)) in order.iter().zip(self.compute(
            &order,
            request.retained_bytes - supplied_bytes,
            cancellation,
            &stop,
        )) {
            let scene = &self.manuscript.scenes[i];
            let slot = &mut self.slots[i];
            let data = match data {
                Ok(data) => data,
                Err(error) if delta.work_units != 0 => {
                    delta.diagnostics.push(Diagnostic {
                        code: "scene_analysis_failure".into(),
                        message: error.to_string(),
                        scene_ids: vec![scene.id.clone()],
                    });
                    break;
                }
                Err(error) => return Err(error),
            };
            delta.work_units += 1;
            if cancelled {
                break;
            }
            let charge = data.retained_bytes();
            let charged = self.bytes - slot.charge + charge;
            if charged + supplied_bytes > request.retained_bytes {
                delta.diagnostics.push(Diagnostic {
                    code: "retained_budget_exhausted".into(),
                    message: "Scene evidence exceeds the current retained-byte budget.".into(),
                    scene_ids: vec![scene.id.clone()],
                });
                break;
            }
            if charged
                + supplied_bytes
                + self.reasoning.bytes
                + self.checkpoints.bytes
                + self.model.bytes()
                + self.semantic_index.bytes()
                > request.retained_bytes
            {
                self.checkpoints = Default::default();
                self.reasoning.budget(0);
                self.model = Default::default();
                self.semantic_index = Default::default();
            }
            self.bytes = charged;
            slot.charge = charge;
            let mut collector = Collector::for_scene(
                &self.manuscript.document_id,
                &self.manuscript.configuration,
                &scene.id,
            );
            for f in super::collector::merge_spelling(
                &self.manuscript.configuration,
                data.local_findings(),
            ) {
                // Judged against the other scenes, in the global pass.
                if !super::style::compared(
                    &self.manuscript.configuration,
                    &f.rule_id,
                    self.manuscript.scenes.len(),
                ) {
                    collector.emit(f);
                }
            }
            delta.metrics.push(data.metrics().clone());
            delta
                .diagnostics
                .extend(data.local_diagnostics().iter().cloned());
            if let Some(old) = slot.data.as_ref() {
                self.model.invalidate(old.identity);
            }
            slot.data = Some(data);
            self.semantic_index.mark_dirty(i);
            self.pending.remove(&i);
            let (findings, _, _) = collector.finish();
            self.publish_local(i, findings, &mut delta);
        }
        if self.pending.is_empty() {
            self.stage = self.stage.max(AnalysisPriority::Local);
        }
        if self.stage >= AnalysisPriority::Local
            && self.pending.is_empty()
            && priority >= AnalysisPriority::Global
            && self.stage < priority
            && delta.work_units == 0
            && request.max_work_units > 0
            && !stop()
        {
            let has_model = self.manuscript.configuration.nli != ModelPolicy::Disabled
                && self.manuscript.configuration.selected("NL-CONTINUITY-NLI");
            let deep = !has_model || self.stage == AnalysisPriority::Global;
            let spare = request.retained_bytes - self.bytes - supplied_bytes;
            let model_budget = if has_model { spare / 4 } else { 0 };
            let index_budget = if has_model { spare / 2 } else { 0 };
            let reading_budget = if self.manuscript.configuration.selected(reasoning::RULE) {
                (spare - index_budget - model_budget) / 2
            } else {
                0
            };
            let checkpoint_budget = spare - index_budget - model_budget - reading_budget;
            if self.checkpoints.bytes > checkpoint_budget {
                self.checkpoints = Default::default();
                self.reasoning.budget(0);
            }
            self.checkpoints.budget = checkpoint_budget;
            self.reasoning.budget(reading_budget);
            self.reasoning.evaluated = 0;
            if self.model.bytes() > model_budget {
                self.model = Default::default();
            }
            self.model.budget = model_budget;
            if self.semantic_index.bytes() > index_budget {
                self.semantic_index = Default::default();
            }
            self.semantic_index.budget = index_budget;
            let scene_data = |index: usize| Self::scene_data(&self.slots[index]);
            delta.work_units += 1;
            self.semantic_index.refreshed = 0;
            let result = if self.stage == AnalysisPriority::Global {
                deepen_report(
                    &self.manuscript,
                    &scene_data,
                    self.baseline
                        .as_ref()
                        .or(self.report.as_ref())
                        .expect("global report"),
                    backend,
                    &|| cancellation.is_cancelled(),
                    &stop,
                    &|scene| {
                        request
                            .visible_scenes
                            .contains(&self.manuscript.scenes[scene].id)
                    },
                    &mut self.model,
                    &mut self.semantic_index,
                )
            } else {
                let data = (0..self.slots.len()).map(scene_data).collect::<Vec<_>>();
                build_report(
                    &self.manuscript,
                    &data,
                    &self.annotations,
                    reasoning::DocumentProjections {
                        supplied: self.document_evidence.as_ref(),
                        continuity: self.continuity_evidence.as_ref(),
                    },
                    &mut self.reasoning,
                    backend,
                    deep,
                    &|| cancellation.is_cancelled(),
                    &mut self.checkpoints,
                    &mut self.model,
                    &mut self.semantic_index,
                )
                .map(|report| (report, false))
            };
            delta.narrative_observations_evaluated = self.reasoning.evaluated;
            delta.semantic_scenes_refreshed = self.semantic_index.refreshed;
            if !cancellation.is_cancelled()
                && generation == crate::onnx::model_generation()
                && (result.is_ok() || !stop())
            {
                let (report, pending) = result?;
                let last = self.publish_report(report, &mut delta);
                // Findings of the pairs scored so far are out; the next step scores more.
                self.baseline = if pending {
                    self.baseline.take().or(last)
                } else {
                    None
                };
                self.stage = if deep && !pending {
                    AnalysisPriority::Deep
                } else {
                    AnalysisPriority::Global
                };
            }
        }
        let mut delta = self.finish_delta(delta);
        if cancellation.is_cancelled() {
            delta.assessment = Assessment::Cancelled;
        } else if self.generation != crate::onnx::model_generation() {
            self.baseline = None;
            self.invalidate_modeled(&mut delta);
            delta
                .upserted
                .retain(|f| f.confidence.source != ConfidenceSource::Model);
            self.stage = AnalysisPriority::Local;
            delta.priority = self.stage;
            delta.coverage.clear();
            delta.assessment = Assessment::Superseded;
        } else if self.stage < priority || !self.pending.is_empty() {
            delta.assessment = if delta.upserted.is_empty() && delta.metrics.is_empty() {
                Assessment::Incomplete
            } else {
                Assessment::Provisional
            };
        }
        Ok(delta)
    }

    /// Analyzes the scenes of `order` on several threads until `stop`, or until their data
    /// outgrows `budget`. Returns the outcomes from the first scene on without gaps, each with
    /// whether the request was cancelled by the time it was ready.
    fn compute(
        &mut self,
        order: &[usize],
        budget: usize,
        cancellation: &Cancellation,
        stop: &(impl Fn() -> bool + Sync),
    ) -> Vec<(Result<Intermediate>, bool)> {
        if order.is_empty() || stop() {
            return Vec::new();
        }
        let prepared = self
            .prepared
            .get_or_insert_with(|| Prepared::for_manuscript(&self.manuscript));
        let (manuscript, slots) = (&self.manuscript, &self.slots);
        let text = order.iter().map(|&i| manuscript.scenes[i].text.len()).sum();
        let added = AtomicUsize::new(self.bytes);
        compute_scenes(
            order.len(),
            text,
            || !stop() && added.load(Ordering::Relaxed) <= budget,
            |at| {
                let (scene, slot) = (&manuscript.scenes[order[at]], &slots[order[at]]);
                let data = prepared.compute_upstream(
                    &manuscript.document_id,
                    &manuscript.configuration,
                    scene,
                    slot.data.as_ref(),
                    false,
                    &mut CacheStats::default(),
                    &slot.upstream,
                );
                if let Ok(data) = &data {
                    let grown = data.retained_bytes().saturating_sub(slot.charge);
                    added.fetch_add(grown, Ordering::Relaxed);
                }
                let cancelled = cancellation.is_cancelled();
                let go_on = data.is_ok() && !cancelled;
                ((data, cancelled), go_on)
            },
        )
    }

    fn position(&self, id: &str) -> Result<usize> {
        self.lookup
            .get(id)
            .copied()
            .ok_or_else(|| invalid("unknown scene ID"))
    }
    fn next_revision(&self, expected: u32) -> Result<u32> {
        self.require_revision(expected)?;
        expected
            .checked_add(1)
            .ok_or_else(|| invalid("revision space exhausted"))
    }
    fn reindex(&mut self) {
        self.lookup = self
            .manuscript
            .scenes
            .iter()
            .enumerate()
            .map(|(i, s)| (s.id.clone(), i))
            .collect();
    }
    fn remap(&mut self, map: impl Fn(usize) -> Option<usize>) {
        self.reindex();
        self.pending = std::mem::take(&mut self.pending)
            .into_iter()
            .filter_map(&map)
            .collect();
        self.local_findings = std::mem::take(&mut self.local_findings)
            .into_iter()
            .filter_map(|(i, ids)| map(i).map(|j| (j, ids)))
            .collect();
        self.recent = self.recent.and_then(map);
    }
    fn dirty(&mut self, i: usize, revision: u32, text_changed: bool) {
        let slot = &mut self.slots[i];
        if text_changed {
            slot.editorial_digest.take();
            self.bytes -= slot.charge + slot.upstream_bytes;
            self.upstream_bytes -= slot.upstream_bytes;
            if let Some(data) = slot.data.as_ref() {
                self.model.invalidate(data.identity);
            }
            slot.data = None;
            slot.charge = 0;
            slot.upstream_bytes = 0;
            slot.upstream = UpstreamScene::default();
            slot.version.text_revision = revision;
            slot.version.evidence_revision = revision;
        }
        self.pending.insert(i);
        self.recent = Some(i);
    }
    fn drop_annotations(&mut self, id: &str) {
        for row in self.annotations.remove(id).into_iter().flatten() {
            self.annotation_ids.remove(&row.id);
            self.annotation_bytes -= row.heap_bytes();
        }
    }

    fn rebase_annotations(
        &mut self,
        i: usize,
        span: &TextRange,
        replacement_bytes: usize,
        replacement_units: u32,
    ) {
        let scene = &self.manuscript.scenes[i];
        let Some(rows) = self.annotations.get_mut(&scene.id) else {
            return;
        };
        rows.retain_mut(|row| {
            let r = &row.source.range;
            self.annotation_bytes -= row.heap_bytes();
            if r.byte_end > span.byte_start && r.byte_start < span.byte_end {
                self.annotation_ids.remove(&row.id);
                return false;
            }
            let mut range = r.clone();
            if r.byte_start >= span.byte_end {
                range.byte_start =
                    r.byte_start - (span.byte_end - span.byte_start) + replacement_bytes;
                range.byte_end = range.byte_start + row.source.quote.len();
                range.utf16_start =
                    r.utf16_start - (span.utf16_end - span.utf16_start) + replacement_units;
                range.utf16_end = range.utf16_start + (r.utf16_end - r.utf16_start);
            }
            let context = Some(finding::context(
                &scene.text,
                range.byte_start,
                range.byte_end,
            ));
            if row.source.range != range || row.source.context != context {
                let source = &mut Arc::make_mut(row).source;
                source.range = range;
                source.context = context;
            }
            self.annotation_bytes += row.heap_bytes();
            true
        });
    }

    pub fn scene_observations(
        &self,
        expected: u32,
        id: &str,
    ) -> Result<Vec<&NarrativeObservation>> {
        self.require_revision(expected)?;
        let i = self.position(id)?;
        let scene_projected = self.slots[i]
            .data
            .as_ref()
            .filter(|_| !self.pending.contains(&i))
            .map_or(&[][..], |d| d.projected.observations.as_slice());
        let projected = self
            .document_evidence
            .as_ref()
            .map_or(scene_projected, |d| d.scene_observations(id));
        let continuity = self
            .continuity_evidence
            .as_ref()
            .map_or(&[][..], |d| d.scene_observations(id));
        Ok(self
            .annotations
            .get(id)
            .into_iter()
            .flatten()
            .chain(projected)
            .chain(continuity)
            .map(Arc::as_ref)
            .collect())
    }

    fn remove_finding(&mut self, id: String, delta: &mut AnalysisDelta) {
        if self.findings.remove(&id) {
            delta.removed.push(id);
        }
    }
    fn invalidate_local(&mut self, i: usize, delta: &mut AnalysisDelta) {
        for id in self.local_findings.remove(&i).into_iter().flatten() {
            self.remove_finding(id, delta);
        }
    }
    fn invalidate_modeled(&mut self, delta: &mut AnalysisDelta) {
        let report = self.report.as_ref();
        self.global_findings.retain(|id| {
            if self
                .findings
                .get(id, report)
                .is_some_and(|f| f.confidence.source == ConfidenceSource::Model)
            {
                self.findings.remove(id);
                delta.removed.push(id.clone());
                false
            } else {
                true
            }
        });
    }
    fn advance(&mut self, revision: u32, impact: Option<usize>, delta: &mut AnalysisDelta) {
        if impact.is_none() {
            self.semantic_index = Default::default();
        }
        for id in std::mem::take(&mut self.global_findings) {
            self.remove_finding(id, delta);
        }
        let invalid = if let Some(i) = impact {
            self.physical_findings
                .affected(&self.manuscript.scenes[i].id)
        } else {
            self.physical_findings.drain().collect()
        };
        for id in invalid {
            self.remove_finding(id, delta);
        }
        if self.findings.report.is_empty() {
            self.report = None;
        }
        self.baseline = None;
        self.stage = AnalysisPriority::Immediate;
        self.revision = revision;
        delta.revision = revision;
        delta.priority = self.stage;
        delta.pending_scenes = self.pending.len();
        delta.retained_bytes = self.retained_bytes();
        delta.coverage.clear();
    }
    fn publish_local(&mut self, i: usize, incoming: Vec<Finding>, delta: &mut AnalysisDelta) {
        let mut ids = Vec::new();
        for f in incoming {
            if self.findings.len() >= self.manuscript.configuration.limits.max_findings
                && self.finding(&f.fingerprint).is_none()
            {
                break;
            }
            ids.push(f.fingerprint.clone());
            self.upsert(f, delta);
        }
        self.local_findings.insert(i, ids);
    }
    fn upsert(&mut self, finding: Finding, delta: &mut AnalysisDelta) {
        if self.finding(&finding.fingerprint) != Some(&finding) {
            delta.upserted.push(finding.clone());
            self.findings.report.remove(&finding.fingerprint);
            self.findings
                .local
                .insert(finding.fingerprint.clone(), finding);
        }
    }
    fn finding(&self, id: &str) -> Option<&Finding> {
        self.findings.get(id, self.report.as_ref())
    }
    /// Replaces the report and returns the last one.
    fn publish_report(&mut self, report: Report, delta: &mut AnalysisDelta) -> Option<Report> {
        let by_id = report
            .findings
            .iter()
            .enumerate()
            .map(|(i, f)| (f.fingerprint.clone(), i))
            .collect::<BTreeMap<_, _>>();
        delta.removed.extend(
            self.findings
                .report
                .keys()
                .chain(self.findings.local.keys())
                .filter(|id| !by_id.contains_key(*id))
                .cloned(),
        );
        self.local_findings.clear();
        self.global_findings.clear();
        self.physical_findings = PhysicalDependencies::from_report(&report);
        for finding in &report.findings {
            let id = finding.fingerprint.clone();
            match (&finding.scope, finding.analyzer.as_str()) {
                (
                    Scope::Scene { scene_id } | Scope::Passage { scene_id },
                    "grammar" | "readability" | "pacing" | "prose",
                ) if !super::style::compared(
                    &self.manuscript.configuration,
                    &finding.rule_id,
                    self.manuscript.scenes.len(),
                ) =>
                {
                    self.local_findings
                        .entry(self.lookup[scene_id])
                        .or_default()
                        .push(id);
                }
                _ if !is_physical(finding) => {
                    self.global_findings.insert(id);
                }
                _ => {}
            }
            if self.finding(&finding.fingerprint) != Some(finding) {
                delta.upserted.push(finding.clone());
            }
        }
        delta.removed.retain(|id| !by_id.contains_key(id));
        self.findings = CurrentFindings {
            report: by_id,
            local: BTreeMap::new(),
        };
        self.report.replace(report)
    }
    fn retained_bytes(&self) -> usize {
        self.bytes
            + self.supplied_bytes()
            + self.reasoning.bytes
            + self.checkpoints.bytes
            + self.model.bytes()
            + self.semantic_index.bytes()
    }
    fn supplied_bytes(&self) -> usize {
        self.annotation_bytes
            + self.document_evidence.as_ref().map_or(0, |d| d.bytes)
            + self.continuity_evidence.as_ref().map_or(0, |d| d.bytes)
    }
    fn assessment(&self) -> Assessment {
        match self.stage {
            AnalysisPriority::Immediate => Assessment::Unassessed,
            AnalysisPriority::Local | AnalysisPriority::Global => Assessment::Provisional,
            AnalysisPriority::Deep => match self.report() {
                Some(report)
                    if report.summary.omitted_findings == 0
                        && report.summary.omitted_suppressed == 0
                        && report.coverage.iter().all(|c| {
                            !matches!(
                                c.status,
                                Status::HeuristicFallback | Status::ExecutionFailure
                            ) && (c.status != Status::Unavailable
                                || c.analyzer != "nli"
                                || self.manuscript.configuration.nli == ModelPolicy::Disabled
                                || !self.manuscript.configuration.selected("NL-CONTINUITY-NLI"))
                        }) =>
                {
                    Assessment::Corroborated
                }
                _ => Assessment::Incomplete,
            },
        }
    }
    fn delta(&self, assessment: Assessment) -> AnalysisDelta {
        AnalysisDelta {
            revision: self.revision,
            priority: self.stage,
            assessment,
            removed: Vec::new(),
            upserted: Vec::new(),
            metrics: Vec::new(),
            pending_scenes: self.pending.len(),
            work_units: 0,
            semantic_scenes_refreshed: 0,
            narrative_observations_evaluated: 0,
            retained_bytes: self.retained_bytes(),
            coverage: Vec::new(),
            diagnostics: Vec::new(),
        }
    }
    fn finish_delta(&self, mut delta: AnalysisDelta) -> AnalysisDelta {
        delta.priority = self.stage;
        delta.assessment = self.assessment();
        delta.pending_scenes = self.pending.len();
        delta.retained_bytes = self.retained_bytes();
        if let Some(report) = self.report() {
            delta.coverage.clone_from(&report.coverage);
        }
        delta
    }
}

fn invalid(message: &str) -> Error {
    Error::InvalidInput(message.into())
}

fn replacement_span(old: &str, new: &str) -> Result<(TextRange, usize, u32)> {
    let prefix: usize = old
        .chars()
        .zip(new.chars())
        .take_while(|(a, b)| a == b)
        .map(|(c, _)| c.len_utf8())
        .sum();
    let suffix: usize = old[prefix..]
        .chars()
        .rev()
        .zip(new[prefix..].chars().rev())
        .take_while(|(a, b)| a == b)
        .map(|(c, _)| c.len_utf8())
        .sum();
    let replacement = &new[prefix..new.len() - suffix];
    Ok((
        TextRange::new(old, prefix, old.len() - suffix)?,
        replacement.len(),
        replacement.encode_utf16().count() as u32,
    ))
}

fn check_length(other: usize, scene: usize) -> Result<()> {
    if scene > 16 * 1024 * 1024 || other.saturating_add(scene) > 64 * 1024 * 1024 {
        return Err(invalid("manuscript exceeds text limits"));
    }
    Ok(())
}

pub(super) fn validate_controls(
    config: &Configuration,
    characters: &[String],
    contains: impl Fn(&str) -> bool,
) -> Result<()> {
    config.validate()?;
    if characters.len() > 256 {
        return Err(invalid("manuscript exceeds 256 known characters"));
    }
    let mut seen = BTreeSet::new();
    for c in characters {
        super::config::validate_name(c)?;
        if !seen.insert(c.to_lowercase()) {
            return Err(invalid("known characters must be unique ignoring case"));
        }
    }
    if config
        .suppressions
        .iter()
        .any(|s| s.scene_id.as_deref().is_some_and(|id| !contains(id)))
    {
        return Err(invalid("suppression refers to an unknown scene ID"));
    }
    Ok(())
}
