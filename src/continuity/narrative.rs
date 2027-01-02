//! Person mentions, coreference clusters, and quotation speakers from the
//! narrative multi-task model (`ModelKind::NarrativeMultitask`).
//!
//! Narrative Graph owns the model (`narrative_graph::narrative_model`): window
//! planning, decoding, antecedent and speaker selection, and alias merging.
//! This module keeps the process-wide model configuration and binds every
//! result to the verified model identity. The heuristic resolvers in
//! [`super::coreference`] and [`crate::craft::dialogue`] call [`analyze`] first
//! and keep their own logic as the fallback when no model is configured.

use crate::onnx::{NerSpans, checked::ModelFailure, model::ModelIdentity};

pub use narrative_graph::narrative_model::{
    ALIAS_MIN_CONFIDENCE, NarrativeMention, NarrativeMentionKind as MentionKind, NarrativeQuote,
    SpeakerSource,
};

#[derive(Debug, Clone)]
pub struct NarrativeAnalysis {
    pub identity: ModelIdentity,
    /// Every entity span the entity head produced (all labels), in text order.
    pub entities: NerSpans,
    /// Mention candidates in `(start, end)` order.
    pub mentions: Vec<NarrativeMention>,
    /// One entry per requested quotation, in the caller's order.
    pub quotes: Vec<NarrativeQuote>,
    /// The most frequent proper-name surface of each cluster, else its most
    /// frequent nominal surface; `None` for a cluster of pronouns only.
    pub cluster_names: Vec<Option<String>>,
    pub windows: usize,
}

impl NarrativeAnalysis {
    pub fn mention_name(&self, mention: usize) -> Option<&str> {
        self.cluster_names[self.mentions[mention].cluster].as_deref()
    }

    pub fn speaker_name(&self, quote: usize) -> Option<&str> {
        self.quotes[quote]
            .speaker
            .and_then(|mention| self.mention_name(mention))
    }
}

#[cfg(feature = "onnx")]
mod configured {
    use super::*;
    use crate::onnx::{
        checked::{FailureKind, ModelKind},
        graph_model::GraphModel,
        model::ModelManifest,
    };
    use narrative_graph::narrative_model::{
        NarrativeFailureKind, NarrativeManifest, NarrativeModel, NarrativeModelError, analyze_with,
    };

    pub(crate) static MODEL: GraphModel<NarrativeModel> = GraphModel::new(
        ModelKind::NarrativeMultitask,
        "narrative-multitask-onnx",
        read,
    );

    pub(crate) fn failure(error: NarrativeModelError) -> ModelFailure {
        ModelFailure {
            kind: match error.kind {
                NarrativeFailureKind::Unavailable => FailureKind::Unavailable,
                NarrativeFailureKind::Incompatible => FailureKind::Incompatible,
                NarrativeFailureKind::Execution | _ => FailureKind::Execution,
            },
            code: error.code,
        }
    }

    fn read(
        manifest: &ModelManifest,
        model: &[u8],
        tokenizer: &[u8],
    ) -> Result<NarrativeModel, ModelFailure> {
        let json = serde_json::to_vec(manifest)
            .map_err(|_| ModelFailure::incompatible("model_manifest_invalid"))?;
        let manifest = NarrativeManifest::from_json(&json).map_err(failure)?;
        NarrativeModel::from_bytes(manifest, model, tokenizer).map_err(failure)
    }

    pub(super) fn analyze(
        text: &str,
        quotes: &[(usize, usize)],
        check: &dyn Fn() -> Result<(), ModelFailure>,
    ) -> Result<NarrativeAnalysis, ModelFailure> {
        check()?;
        // The analysis holds its own reference, so a concurrent replacement
        // cannot mix two models' outputs in one result.
        let generation = crate::onnx::model_generation();
        let loaded = MODEL.current()?;
        let (model, identity) = &*loaded;
        let mut refused = None;
        let analysis = analyze_with(text, quotes, |text, mentions, quotes| {
            if let Err(reason) = check() {
                refused = Some(reason);
                return Err(NarrativeModelError::execution("analysis_stopped"));
            }
            model.windows(text, mentions, quotes)
        })
        .map_err(|error| refused.take().unwrap_or_else(|| failure(error)))?;
        // Results from one model are consistent, but a caller comparing them with
        // state read after a replacement would mix configurations.
        if crate::onnx::model_generation() != generation {
            return Err(ModelFailure::execution(
                "model_replaced_during_narrative_analysis",
            ));
        }
        Ok(NarrativeAnalysis {
            identity: identity.clone(),
            entities: analysis.entities,
            mentions: analysis.mentions,
            quotes: analysis.quotes,
            cluster_names: analysis.cluster_names,
            windows: analysis.windows,
        })
    }
}

#[cfg(feature = "onnx")]
pub(crate) use configured::{MODEL, failure};

/// Whether a verified narrative model is configured.
pub fn available() -> bool {
    identity().is_ok()
}

/// The configured model's identity, or why there is none.
pub fn identity() -> Result<ModelIdentity, ModelFailure> {
    #[cfg(feature = "onnx")]
    {
        MODEL.current().map(|loaded| loaded.1.clone())
    }
    #[cfg(not(feature = "onnx"))]
    {
        Err(ModelFailure::unavailable("onnx_feature_disabled"))
    }
}

/// Mentions, clusters and a speaker for each quotation byte span (any order;
/// results keep it), from the configured model.
pub fn analyze(text: &str, quotes: &[(usize, usize)]) -> Result<NarrativeAnalysis, ModelFailure> {
    analyze_with_check(text, quotes, &|| Ok(()))
}

/// [`analyze`], calling `check` first and again before each pass over the text, so a host can
/// cancel a long scene. A failed check ends the analysis with that failure.
pub fn analyze_with_check(
    text: &str,
    quotes: &[(usize, usize)],
    check: &dyn Fn() -> Result<(), ModelFailure>,
) -> Result<NarrativeAnalysis, ModelFailure> {
    #[cfg(feature = "onnx")]
    {
        configured::analyze(text, quotes, check)
    }
    #[cfg(not(feature = "onnx"))]
    {
        let _ = (text, quotes, check);
        Err(ModelFailure::unavailable("onnx_feature_disabled"))
    }
}
