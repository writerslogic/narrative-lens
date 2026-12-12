//! Quotation speakers from the multi-head speaker model
//! (`ModelKind::SpeakerMultihead`).
//!
//! Narrative Graph owns the model (`narrative_graph::SpeakerModel`): it reads
//! the raw text, prepares windows, scores them and decodes characters and
//! quotations. This module keeps the process-wide model configuration and
//! binds the model to its verified identity. It sits beside
//! [`super::narrative`]; speaker priority is decided by the callers.

use crate::onnx::{checked::ModelFailure, model::ModelIdentity};

pub use narrative_graph::{
    SpeakerAnalysis, SpeakerCharacter, SpeakerPlan, SpeakerQuote, SpeakerWindow, WindowResult,
};

mod configured {
    use super::*;
    use crate::continuity::narrative::failure;
    use crate::onnx::{
        checked::ModelKind,
        model::{ModelManifest, ModelVerification},
    };
    use narrative_graph::SpeakerModel;
    use std::sync::{Arc, RwLock};

    type Loaded = Result<Arc<(SpeakerModel, ModelIdentity)>, ModelFailure>;

    static MODEL: RwLock<Option<Loaded>> = RwLock::new(None);

    /// The manifest in the form Narrative Graph parses: the shared fields
    /// only, since its manifest rejects the entity-label list.
    fn graph_manifest_json(manifest: &ModelManifest) -> Result<Vec<u8>, ModelFailure> {
        let invalid = |_| ModelFailure::incompatible("model_manifest_invalid");
        let mut value = serde_json::to_value(manifest).map_err(invalid)?;
        if let Some(object) = value.as_object_mut() {
            object.remove("labels");
        }
        serde_json::to_vec(&value).map_err(invalid)
    }

    fn load(manifest: &ModelManifest, model: &[u8], tokenizer: &[u8]) -> Loaded {
        manifest.validate(ModelKind::SpeakerMultihead)?;
        let json = graph_manifest_json(manifest)?;
        let model = SpeakerModel::from_bytes(&json, model, tokenizer).map_err(failure)?;
        let identity = ModelIdentity {
            kind: ModelKind::SpeakerMultihead,
            verification: ModelVerification::VerifiedManifestV1,
            manifest: Some(manifest.clone()),
        };
        Ok(Arc::new((model, identity)))
    }

    /// Replace the configured model. A failed load disables the model, so no
    /// result can come from the artifact it was meant to replace.
    pub(crate) fn configure(
        manifest: &ModelManifest,
        model: &[u8],
        tokenizer: &[u8],
    ) -> Result<ModelIdentity, ModelFailure> {
        publish(load(manifest, model, tokenizer))
    }

    /// Load `model.onnx` and `tokenizer.json` from `directory/speaker-multihead-onnx`.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn configure_directory(
        directory: &str,
        manifest: &ModelManifest,
    ) -> Result<ModelIdentity, ModelFailure> {
        let loaded = (|| {
            manifest.validate(ModelKind::SpeakerMultihead)?;
            if directory.trim().is_empty() || directory.len() > 4096 || directory.contains('\0') {
                return Err(ModelFailure::incompatible("model_directory_invalid"));
            }
            let path = std::path::Path::new(directory).join("speaker-multihead-onnx");
            let model = crate::onnx::read_model_file(&path.join("model.onnx"), 1024 * 1024 * 1024)?;
            let tokenizer =
                crate::onnx::read_model_file(&path.join("tokenizer.json"), 64 * 1024 * 1024)?;
            load(manifest, &model, &tokenizer)
        })();
        publish(loaded)
    }

    fn publish(loaded: Loaded) -> Result<ModelIdentity, ModelFailure> {
        let identity = loaded
            .as_ref()
            .map(|pair| pair.1.clone())
            .map_err(Clone::clone);
        let previous = {
            let mut slot = MODEL
                .write()
                .map_err(|_| ModelFailure::execution("model_configuration_lock_failed"))?;
            crate::onnx::bump_model_generation();
            slot.replace(loaded)
        };
        drop(previous);
        identity
    }

    #[cfg(test)]
    pub(super) fn clear() {
        crate::onnx::bump_model_generation();
        *MODEL.write().unwrap() = None;
    }

    pub(super) fn current() -> Loaded {
        MODEL
            .read()
            .map_err(|_| ModelFailure::execution("model_configuration_lock_failed"))?
            .clone()
            .unwrap_or_else(|| Err(ModelFailure::unavailable("model_bytes_missing")))
    }

    /// Run `work` and reject its result when the model was replaced meanwhile,
    /// so a caller never mixes results of two configurations.
    pub(super) fn guarded<T>(
        work: impl FnOnce() -> Result<T, ModelFailure>,
    ) -> Result<T, ModelFailure> {
        let generation = crate::onnx::model_generation();
        let result = work()?;
        if crate::onnx::model_generation() != generation {
            return Err(ModelFailure::execution(
                "model_replaced_during_speaker_analysis",
            ));
        }
        Ok(result)
    }

    pub(super) fn analyze(text: &str) -> Result<SpeakerAnalysis, ModelFailure> {
        guarded(|| {
            let loaded = current()?;
            loaded.0.analyze(text).map_err(failure)
        })
    }

    /// The analysis and the identity of the very model that produced it.
    pub(super) fn analyze_identified(
        text: &str,
    ) -> Result<(SpeakerAnalysis, ModelIdentity), ModelFailure> {
        guarded(|| {
            let loaded = current()?;
            let analysis = loaded.0.analyze(text).map_err(failure)?;
            Ok((analysis, loaded.1.clone()))
        })
    }

    pub(super) fn plan(text: &str) -> Result<SpeakerPlan, ModelFailure> {
        guarded(|| current()?.0.plan(text).map_err(failure))
    }

    pub(super) fn run_window(
        plan: &SpeakerPlan,
        index: usize,
    ) -> Result<WindowResult, ModelFailure> {
        guarded(|| current()?.0.run_window(plan, index).map_err(failure))
    }

    pub(super) fn decode(
        plan: &SpeakerPlan,
        results: &[WindowResult],
    ) -> Result<SpeakerAnalysis, ModelFailure> {
        guarded(|| {
            current()?;
            plan.decode(results).map_err(failure)
        })
    }
}

pub(crate) use configured::configure;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use configured::configure_directory;

/// Whether a verified speaker model is configured.
pub fn available() -> bool {
    identity().is_ok()
}

/// The configured model's identity, or why there is none.
pub fn identity() -> Result<ModelIdentity, ModelFailure> {
    configured::current().map(|loaded| loaded.1.clone())
}

/// The speaker of every quotation in `text`, from the configured model.
pub fn analyze(text: &str) -> Result<SpeakerAnalysis, ModelFailure> {
    configured::analyze(text)
}

/// [`analyze`] together with the identity of the model that scored `text`, read
/// from the same configuration.
pub fn analyze_identified(text: &str) -> Result<(SpeakerAnalysis, ModelIdentity), ModelFailure> {
    configured::analyze_identified(text)
}

/// Read `text` and prepare its windows; each window's `key` binds its inputs
/// and the model digest, so a caller may cache a [`WindowResult`] by key.
pub fn plan(text: &str) -> Result<SpeakerPlan, ModelFailure> {
    configured::plan(text)
}

/// Score one window of `plan` with the configured model.
pub fn run_window(plan: &SpeakerPlan, index: usize) -> Result<WindowResult, ModelFailure> {
    configured::run_window(plan, index)
}

/// Turn the window results (any order, cached or fresh) into the analysis.
pub fn decode(
    plan: &SpeakerPlan,
    results: &[WindowResult],
) -> Result<SpeakerAnalysis, ModelFailure> {
    configured::decode(plan, results)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::onnx::{
        checked::{FailureKind, ModelKind},
        model::{ModelManifest, ModelProfile, SpeakerQuantization},
    };

    fn manifest(kind: ModelKind, profile: ModelProfile) -> ModelManifest {
        let speaker = kind == ModelKind::SpeakerMultihead;
        ModelManifest {
            schema_version: 1,
            kind,
            profile,
            model_sha256: "a".repeat(64),
            tokenizer_sha256: "b".repeat(64),
            max_tokens: if speaker { 2000 } else { 512 },
            padding_token_id: if speaker { 50283 } else { 0 },
            labels: if speaker {
                Vec::new()
            } else {
                [
                    "O", "B-MISC", "I-MISC", "B-PER", "I-PER", "B-ORG", "I-ORG", "B-LOC", "I-LOC",
                ]
                .map(String::from)
                .to_vec()
            },
            nominal_labels: if speaker {
                Vec::new()
            } else {
                ["O", "B-NOM", "I-NOM"].map(String::from).to_vec()
            },
            window_tokens: None,
            roster_slots: speaker.then_some(24),
            quantization: speaker.then_some(SpeakerQuantization::WeightOnlyInt8),
            inputs: if speaker {
                [
                    "ids", "quote", "name", "mention", "kind", "linked", "cue", "act", "st", "kn",
                    "kn_char", "ctx",
                ]
                .map(String::from)
                .to_vec()
            } else {
                Vec::new()
            },
        }
    }

    #[test]
    fn unconfigured_is_unavailable_and_a_failed_load_stays_disabled() {
        assert!(!available());
        let failure = identity().unwrap_err();
        assert_eq!(failure.kind, FailureKind::Unavailable);
        assert_eq!(
            analyze("\"Hello,\" said Mara.").unwrap_err().kind,
            FailureKind::Unavailable
        );

        // Bytes that do not match the pinned digests are never loaded.
        let speaker = manifest(
            ModelKind::SpeakerMultihead,
            ModelProfile::SpeakerMultiheadV1,
        );
        let failure = crate::onnx::set_model_bytes_verified(
            ModelKind::SpeakerMultihead,
            b"model",
            b"tokenizer",
            &speaker,
        )
        .unwrap_err();
        assert_eq!(failure.kind, FailureKind::Incompatible);
        assert_eq!(failure.code, "speaker_model_digest");
        assert!(!available());

        // A narrative manifest cannot configure the speaker model.
        let narrative = manifest(
            ModelKind::NarrativeMultitask,
            ModelProfile::NarrativeMultitaskV1,
        );
        let failure = crate::onnx::set_model_bytes_verified(
            ModelKind::SpeakerMultihead,
            b"model",
            b"tokenizer",
            &narrative,
        )
        .unwrap_err();
        assert_eq!(failure.code, "model_profile_kind");
        assert!(!available());
        // The failed loads above left the process-wide slot in the failed state;
        // other tests in this process must see no model at all.
        configured::clear();
    }

    #[test]
    fn the_exported_speaker_manifest_parses_without_labels() {
        let json = serde_json::json!({
            "schemaVersion": 1,
            "kind": "speaker_multihead",
            "profile": "speaker_multihead_v1",
            "modelSha256": "a".repeat(64),
            "tokenizerSha256": "b".repeat(64),
            "maxTokens": 2000,
            "paddingTokenId": 50283,
            "rosterSlots": 24,
            "quantization": "weight_only_int8",
            "inputs": [
                "ids", "quote", "name", "mention", "kind", "linked", "cue", "act", "st", "kn",
                "kn_char", "ctx"
            ],
        });
        let manifest = ModelManifest::from_json(&serde_json::to_vec(&json).unwrap()).unwrap();
        assert!(manifest.labels.is_empty());
        assert_eq!(manifest.kind, ModelKind::SpeakerMultihead);
    }

    #[test]
    fn a_result_is_rejected_when_the_model_was_replaced_meanwhile() {
        let kept = configured::guarded(|| Ok(7)).unwrap();
        assert_eq!(kept, 7);
        let failure = configured::guarded(|| {
            crate::onnx::bump_model_generation();
            Ok(7)
        })
        .unwrap_err();
        assert_eq!(failure.kind, FailureKind::Execution);
        assert_eq!(failure.code, "model_replaced_during_speaker_analysis");
    }

    #[test]
    fn identity_binds_the_model_digest() {
        let speaker = manifest(
            ModelKind::SpeakerMultihead,
            ModelProfile::SpeakerMultiheadV1,
        );
        let identity = crate::onnx::model::ModelIdentity {
            kind: ModelKind::SpeakerMultihead,
            verification: crate::onnx::model::ModelVerification::VerifiedManifestV1,
            manifest: Some(speaker.clone()),
        };
        identity.validate(ModelKind::SpeakerMultihead).unwrap();
        assert_eq!(identity.model_id(), Some(speaker.model_sha256.as_str()));
        assert!(identity.validate(ModelKind::NarrativeMultitask).is_err());
        assert_eq!(
            crate::onnx::model::ModelIdentity::unverified(ModelKind::SpeakerMultihead).model_id(),
            None
        );
    }
}
