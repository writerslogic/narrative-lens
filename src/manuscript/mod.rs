//! Optional orchestration over the standalone analyzers; no I/O or persistence.
pub(crate) mod author_source;
mod collector;
pub mod comparison;
pub mod config;
mod context;
mod continuity;
mod dependencies;
mod feedback;
pub mod finding;
mod graph_chunks;
mod graph_document;
mod measurements;
pub use graph_chunks::extract_graph;
pub use measurements::SceneMeasurements;
mod projection_source;
mod reasoning;
pub mod rules;
pub use reasoning::*;
mod narrator;
#[cfg(feature = "ud")]
mod parse;
#[cfg(feature = "ud")]
pub use parse::SceneParser;
mod semantic;
mod session;
mod state;
pub use state::{StateFinding, StateReport, StorySentence, StoryTime};
mod style;
mod upstream;
pub use session::*;
pub use upstream::*;
mod validation;

use crate::{Error, Result, onnx::InferenceBackend};
pub use comparison::{
    ChangeDirection, MatchKind, PersistentFinding, RevisionComparison, UnassessedFinding,
    assign_fingerprints, compare_reports, try_compare_reports,
};
pub use config::{
    AnalysisLimits, Configuration, Intention, ModelPolicy, RULES, RuleDefinition, RuleId,
    RuleMethod, Suppression, Thresholds, rule_definitions,
};
pub use context::{AnalysisContext, CacheStats};
pub use continuity::{ChronologyReport, ReaderKnowledge};
pub use feedback::{
    DraftStage, EditorialNote, EditorialRequest, EditorialReview, FeedbackInput, FeedbackSnapshot,
    FeedbackVerdict, RecordedFeedback, ReviewedDisposition,
};
pub use finding::{
    Confidence, ConfidenceSource, Evidence, EvidenceContext, EvidenceRole, Finding, Scope,
    Severity, TextRange,
};
pub use projection_source::{ContinuityHint, ContinuityPassage, ContinuitySource};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Chronology {
    /// Position within the lane. Keys are compared as strings, byte by byte, so
    /// `"10"` sorts before `"2"`: use zero-padded keys of equal width (`"02"`, `"10"`)
    /// for numeric order.
    pub key: String,
    pub lane: String,
}
#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Scene {
    pub id: String,
    pub text: String,
    #[serde(default)]
    pub chronology: Option<Chronology>,
    #[serde(default)]
    pub chronology_lane: Option<String>,
    #[serde(default)]
    pub intentions: Vec<Intention>,
    #[serde(default)]
    pub purpose: String,
    /// Name of the scene's viewpoint character, as the author recorded it. Entity corrections
    /// assigned to this name count as other names for the character.
    #[serde(default)]
    pub viewpoint: Option<String>,
    /// The scene's Universal Dependencies parse, as Narrative Graph's `ud::UdModel::parse` gives it.
    /// Rules that read grammar outside English abstain without it.
    #[serde(default)]
    pub words: Vec<ParsedWord>,
}
/// A syntactic word of a scene's parse.
#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ParsedWord {
    /// UTF-8 byte range in the scene text of the token that spells the word.
    pub span: [usize; 2],
    #[serde(default)]
    pub lemma: String,
    /// Universal part-of-speech tag.
    pub upos: String,
    /// UD `FEATS`, such as `Number=Sing|Person=1`, or `_`.
    #[serde(default)]
    pub feats: String,
    /// Index of the governor among the scene's words; none for a sentence's root.
    #[serde(default)]
    pub head: Option<usize>,
    pub deprel: String,
}
impl ParsedWord {
    /// The value of a UD feature, such as `Person`.
    pub(crate) fn feature(&self, name: &str) -> Option<&str> {
        self.feats.split('|').find_map(|pair| {
            pair.split_once('=')
                .filter(|(key, _)| *key == name)
                .map(|(_, value)| value)
        })
    }
}
/// Whether `words` can be the parse of `text`: spans in order and inside it, governors among the
/// words, fields within their limits, and no more words than bytes.
pub(crate) fn words_fit(text: &str, words: &[ParsedWord]) -> bool {
    let mut previous = [0, 0];
    words.len() <= text.len()
        && words.iter().all(|word| {
            let [start, end] = word.span;
            let fits = (start >= previous[1] || word.span == previous)
                && start < end
                && text.get(start..end).is_some()
                && word.head.is_none_or(|h| h < words.len())
                && word.upos.len() <= 16
                && word.deprel.len() <= 32
                && word.feats.len() <= 256
                && word.lemma.len() <= 256;
            previous = word.span;
            fits
        })
}
impl Scene {
    pub(crate) fn validate(&self) -> Result<()> {
        config::validate_id(&self.id)?;
        let scene = self;
        if scene.text.len() > 16 * 1024 * 1024
            || scene.purpose.len() > 4096
            || scene.intentions.len() > 32
        {
            return Err(Error::InvalidInput(
                "manuscript exceeds text or metadata limits".into(),
            ));
        }
        if let Some(lane) = &scene.chronology_lane {
            config::validate_id(lane)?;
        }
        if !words_fit(&scene.text, &scene.words) {
            return Err(Error::InvalidInput(
                "scene words must have ordered spans in the text and governors among them".into(),
            ));
        }
        if let Some(name) = &scene.viewpoint {
            config::validate_name(name)?;
        }
        if scene
            .chronology
            .as_ref()
            .zip(scene.chronology_lane.as_ref())
            .is_some_and(|(c, lane)| &c.lane != lane)
        {
            return Err(Error::InvalidInput(
                "chronology lane conflicts with its lane hint".into(),
            ));
        }
        if let Some(c) = &scene.chronology {
            config::validate_id(&c.key)?;
            config::validate_id(&c.lane)?;
        }
        Ok(())
    }

    pub fn new(id: impl Into<String>, text: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            text: text.into(),
            chronology: None,
            chronology_lane: None,
            intentions: Vec::new(),
            purpose: String::new(),
            viewpoint: None,
            words: Vec::new(),
        }
    }
    #[deprecated(
        since = "0.2.0",
        note = "use `Scene::new` and set `chronology` / `chronology_lane` from the timeline entry directly"
    )]
    pub fn from_timeline(
        entry: &crate::continuity::timeline::TimelineEntry,
        text: impl Into<String>,
    ) -> Self {
        let mut scene = Self::new(&entry.document_id, text);
        scene.chronology_lane = entry.lane.clone();
        if let Some(key) = &entry.chronology_key {
            scene.chronology = Some(Chronology {
                key: key.clone(),
                lane: entry.lane.clone().unwrap_or_else(|| "main".into()),
            });
        }
        scene
    }
}
#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Manuscript {
    pub document_id: String,
    pub scenes: Vec<Scene>,
    #[serde(default)]
    pub known_characters: Vec<String>,
    #[serde(default)]
    pub configuration: Configuration,
}
impl Manuscript {
    pub fn validate(&self) -> Result<()> {
        config::validate_id(&self.document_id)?;
        if self.scenes.len() > 10_000 {
            return Err(Error::InvalidInput(
                "manuscript exceeds 10000 scenes".into(),
            ));
        }
        let mut ids = BTreeSet::new();
        let mut bytes = 0usize;
        for scene in &self.scenes {
            if !ids.insert(scene.id.as_str()) {
                return Err(Error::InvalidInput("scene IDs must be unique".into()));
            }
            bytes = bytes
                .checked_add(scene.text.len())
                .ok_or_else(|| Error::InvalidInput("manuscript length overflow".into()))?;
            scene.validate()?;
            if bytes > 64 * 1024 * 1024 {
                return Err(Error::InvalidInput("manuscript exceeds text limit".into()));
            }
        }
        session::validate_controls(&self.configuration, &self.known_characters, |id| {
            ids.contains(id)
        })
    }
}
#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Complete,
    HeuristicFallback,
    Unavailable,
    InsufficientInput,
    ExecutionFailure,
}
#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Coverage {
    pub analyzer: String,
    pub status: Status,
    pub total_units: usize,
    pub analyzed_units: usize,
    pub unit: String,
    pub diagnostics: Vec<String>,
}
impl Coverage {
    /// Scene-unit coverage: a selected analyzer saw `analyzed` of `eligible`
    /// nonempty scenes out of `total`; diagnostics start empty.
    pub(crate) fn scenes(
        analyzer: &str,
        selected: bool,
        analyzed: usize,
        eligible: usize,
        total: usize,
    ) -> Self {
        Self {
            analyzer: analyzer.into(),
            status: if !selected {
                Status::Unavailable
            } else if analyzed == 0 {
                Status::InsufficientInput
            } else if analyzed < eligible {
                Status::HeuristicFallback
            } else {
                Status::Complete
            },
            total_units: total,
            analyzed_units: if selected { analyzed } else { 0 },
            unit: "scenes".into(),
            diagnostics: Vec::new(),
        }
    }
}
#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Diagnostic {
    pub code: String,
    pub message: String,
    pub scene_ids: Vec<String>,
}
#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SceneMetrics {
    pub scene_id: String,
    pub word_count: usize,
    pub sentence_count: usize,
    pub grade: f64,
    pub sentence_words: f64,
    pub dialogue_ratio: f64,
    pub tension: f64,
}
#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SuppressedFinding {
    pub finding: Finding,
    pub reason: String,
}
#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    #[serde(default)]
    pub summary: ReportSummary,
    pub schema_version: String,
    #[serde(default)]
    pub configuration: Option<Configuration>,
    #[serde(default)]
    pub model_identities: Vec<crate::onnx::model::ModelIdentity>,
    pub document_id: String,
    /// Presentation order, never changed by chronology.
    pub scene_ids: Vec<String>,
    pub findings: Vec<Finding>,
    pub suppressed: Vec<SuppressedFinding>,
    pub metrics: Vec<SceneMetrics>,
    pub coverage: Vec<Coverage>,
    pub diagnostics: Vec<Diagnostic>,
    pub chronology: ChronologyReport,
    #[serde(default)]
    pub narrative: Option<NarrativeReading>,
}

pub fn analyze_manuscript(manuscript: &Manuscript) -> Result<Report> {
    AnalysisContext::default().analyze(manuscript)
}
pub fn analyze_with_backend(
    manuscript: &Manuscript,
    backend: &dyn InferenceBackend,
) -> Result<Report> {
    AnalysisContext::default().analyze_with_backend(manuscript, backend)
}

#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportSummary {
    pub total_findings: usize,
    pub suppressed_findings: usize,
    pub returned_findings: usize,
    pub omitted_findings: usize,
    pub omitted_suppressed: usize,
    pub severity_counts: std::collections::BTreeMap<Severity, usize>,
}
