//! Pure-Rust ([`tract`]) backend for [`InferenceBackend`], used on `wasm32` and on Intel Macs.
//!
//! `ort` (ONNX Runtime) officially dropped the `wasm32` target, so the wasm
//! build runs inference through `tract-onnx`, a pure-Rust CPU runtime, and
//! tokenizes with the `unstable_wasm` build of HuggingFace `tokenizers` (the
//! native `onig` C regex does not compile for wasm; that feature swaps in a
//! pure-Rust regex).
//!
//! `wasm32-unknown-unknown` has no filesystem, so the model-search paths the
//! native backend uses never resolve. Instead the host (which *can* fetch over
//! the network) supplies the ONNX model bytes and the `tokenizer.json` bytes via
//! [`set_sbert_model_bytes`] / [`set_ner_model_bytes`]; setters replace or retry models.
//! Until then — or if a load fails — the backend degrades to empty output,
//! exactly the historical missing-model contract; nothing ever panics.
//!
//! Everything after the raw tensor (masked mean-pooling, BIO span decoding) is
//! the runtime-agnostic [`super::decode`] code the native backend also uses, so
//! backend numerical parity remains a tolerance-based runtime check.

use super::InferenceBackend;
use super::batch::Batch;
use super::checked::{ModelFailure, ModelKind};
use super::model::{ModelIdentity, ModelManifest, ModelMetadata};
use std::sync::{Arc, Mutex, OnceLock};
use tokenizers::Tokenizer;
use tract_onnx::prelude::*;

type RunnableModel = TypedRunnableModel;
struct TractModel {
    model: Arc<RunnableModel>,
    input_names: Vec<String>,
    tokenizer: Tokenizer,
    metadata: ModelMetadata,
}

impl TractModel {
    fn batch<'s, I: Copy + Into<tokenizers::EncodeInput<'s>>>(
        &self,
        inputs: &[I],
    ) -> Result<Batch, ModelFailure> {
        let needs_type_ids = self.input_names.iter().any(|name| name == "token_type_ids");
        let failure = if self.metadata.identity.kind == ModelKind::Nli {
            "model_tokenization_or_input_limit"
        } else {
            "tokenization_failed"
        };
        Batch::encode(
            &self.tokenizer,
            &self.metadata,
            inputs,
            needs_type_ids,
            failure,
        )
    }
}

#[derive(Default)]
struct ModelSlot {
    bytes: Option<Arc<(Vec<u8>, Vec<u8>)>>,
    generation: u64,
    loaded: Option<Result<Arc<TractModel>, ModelFailure>>,
}
struct TractBackend;
static BACKEND: TractBackend = TractBackend;
static SBERT_MODEL: OnceLock<Mutex<ModelSlot>> = OnceLock::new();
static NER_MODEL: OnceLock<Mutex<ModelSlot>> = OnceLock::new();
static EMOTION_MODEL: OnceLock<Mutex<ModelSlot>> = OnceLock::new();
static NLI_MODEL: OnceLock<Mutex<ModelSlot>> = OnceLock::new();
pub fn backend() -> &'static dyn InferenceBackend {
    &BACKEND
}

fn set_pending(slot: &OnceLock<Mutex<ModelSlot>>, bytes: Result<(Vec<u8>, Vec<u8>), ModelFailure>) {
    let bytes = bytes.map(Arc::new);
    let previous = {
        let mut state = slot
            .get_or_init(Default::default)
            .lock()
            .expect("model configuration lock poisoned");
        state.generation = state.generation.wrapping_add(1);
        let previous = (state.bytes.take(), state.loaded.take());
        match bytes {
            Ok(bytes) => state.bytes = Some(bytes),
            Err(error) => state.loaded = Some(Err(error)),
        }
        super::bump_model_generation();
        previous
    };
    drop(previous);
}

fn set_directory(slot: &OnceLock<Mutex<ModelSlot>>, path: &str, subdirectory: &str) {
    #[cfg(not(target_arch = "wasm32"))]
    set_pending(slot, super::read_model_directory(path, subdirectory));
    #[cfg(target_arch = "wasm32")]
    let _ = (slot, path, subdirectory);
}

pub fn set_sbert_model_directory(path: &str) {
    set_directory(&SBERT_MODEL, path, "sbert-onnx");
}
pub fn set_ner_model_directory(path: &str) {
    set_directory(&NER_MODEL, path, "ner-onnx");
}
pub fn set_emotion_model_directory(path: &str) {
    set_directory(&EMOTION_MODEL, path, "emotion-onnx");
}
pub fn set_nli_model_directory(path: &str) {
    set_directory(&NLI_MODEL, path, "nli-onnx");
}

fn set_bytes(slot: &OnceLock<Mutex<ModelSlot>>, model: &[u8], tokenizer: &[u8]) {
    let bytes = if model.len() > 1024 * 1024 * 1024 || tokenizer.len() > 64 * 1024 * 1024 {
        Err(ModelFailure::incompatible("model_file_size_or_type"))
    } else {
        Ok((model.to_vec(), tokenizer.to_vec()))
    };
    set_pending(slot, bytes);
}
pub fn set_sbert_model_bytes(model: &[u8], tokenizer: &[u8]) {
    set_bytes(&SBERT_MODEL, model, tokenizer);
}
pub fn set_ner_model_bytes(model: &[u8], tokenizer: &[u8]) {
    set_bytes(&NER_MODEL, model, tokenizer);
}
pub fn set_emotion_model_bytes(model: &[u8], tokenizer: &[u8]) {
    set_bytes(&EMOTION_MODEL, model, tokenizer);
}
pub fn set_nli_model_bytes(model: &[u8], tokenizer: &[u8]) {
    set_bytes(&NLI_MODEL, model, tokenizer);
}

fn validate_model(model: &TypedModel, metadata: &ModelMetadata) -> Result<(), ModelFailure> {
    metadata.validate_input_names(
        model
            .inputs
            .iter()
            .map(|outlet| model.node(outlet.node).name.as_str()),
    )?;
    for i in 0..model.inputs.len() {
        let rank = 2;
        let fact = model
            .input_fact(i)
            .map_err(|_| ModelFailure::incompatible("model_profile_input_tensor"))?;
        if fact.datum_type != DatumType::I64
            || fact.shape.rank() != rank
            || fact
                .shape
                .iter()
                .any(|dim| dim.as_i64().is_some_and(|n| n <= 0))
        {
            return Err(ModelFailure::incompatible("model_profile_input_tensor"));
        }
    }
    let expected = metadata.output_shapes();
    if model.outputs.len() != expected.len() {
        return Err(ModelFailure::incompatible("model_profile_outputs"));
    }
    for (i, expected) in expected.into_iter().enumerate() {
        let fact = model
            .output_fact(i)
            .map_err(|_| ModelFailure::incompatible("model_profile_output_tensor"))?;
        if fact.datum_type != DatumType::F32 {
            return Err(ModelFailure::incompatible("model_profile_output_tensor"));
        }
        if fact.shape.rank() != expected.len()
            || fact.shape.iter().zip(expected).any(|(actual, expected)| {
                actual.as_i64().is_some_and(|n| n <= 0)
                    || expected.is_some_and(|n| actual.as_i64() != Some(n as i64))
            })
        {
            return Err(ModelFailure::incompatible("model_profile_output_shape"));
        }
    }
    Ok(())
}

fn load_model(
    model_bytes: &[u8],
    tokenizer_bytes: &[u8],
    metadata: ModelMetadata,
) -> Result<Arc<TractModel>, ModelFailure> {
    let tokenizer = Tokenizer::from_bytes(tokenizer_bytes)
        .map_err(|_| ModelFailure::incompatible("tokenizer_invalid"))?;
    metadata.validate_tokenizer(&tokenizer)?;
    let mut reader = model_bytes;
    let typed = tract_onnx::onnx()
        .model_for_read(&mut reader)
        .and_then(|model| model.into_optimized())
        .map_err(|_| ModelFailure::incompatible("model_load_failed"))?;
    if metadata.identity.manifest.is_some() {
        validate_model(&typed, &metadata)?;
    }
    let input_names = typed
        .inputs
        .iter()
        .map(|outlet| typed.node(outlet.node).name.clone())
        .collect();
    let model = typed
        .into_runnable()
        .map_err(|_| ModelFailure::incompatible("model_load_failed"))?;
    Ok(Arc::new(TractModel {
        model,
        input_names,
        tokenizer,
        metadata,
    }))
}
fn configured_model(
    slot: &OnceLock<Mutex<ModelSlot>>,
    kind: ModelKind,
) -> Result<Arc<TractModel>, ModelFailure> {
    let slot = slot.get_or_init(Default::default);
    loop {
        let (bytes, generation) = {
            let state = slot
                .lock()
                .map_err(|_| ModelFailure::execution("model_configuration_lock_failed"))?;
            if let Some(loaded) = &state.loaded {
                return loaded.clone();
            }
            (
                state
                    .bytes
                    .clone()
                    .ok_or_else(|| ModelFailure::unavailable("model_bytes_missing"))?,
                state.generation,
            )
        };
        let loaded = load_model(&bytes.0, &bytes.1, ModelMetadata::unverified(kind));
        let mut state = slot
            .lock()
            .map_err(|_| ModelFailure::execution("model_configuration_lock_failed"))?;
        if state.generation != generation {
            drop(state);
            drop(loaded);
            continue;
        }
        if let Some(existing) = &state.loaded {
            let existing = existing.clone();
            drop(state);
            drop(loaded);
            return existing;
        }
        state.loaded = Some(loaded.clone());
        state.bytes = None;
        drop(state);
        return loaded;
    }
}
fn sbert_model() -> Result<Arc<TractModel>, ModelFailure> {
    configured_model(&SBERT_MODEL, ModelKind::Embedding)
}
fn ner_model() -> Result<Arc<TractModel>, ModelFailure> {
    configured_model(&NER_MODEL, ModelKind::Ner)
}
fn emotion_model() -> Result<Arc<TractModel>, ModelFailure> {
    configured_model(&EMOTION_MODEL, ModelKind::Emotion)
}
fn nli_model() -> Result<Arc<TractModel>, ModelFailure> {
    configured_model(&NLI_MODEL, ModelKind::Nli)
}
fn slot_for_kind(kind: ModelKind) -> Result<&'static OnceLock<Mutex<ModelSlot>>, ModelFailure> {
    Ok(match kind {
        ModelKind::Embedding => &SBERT_MODEL,
        ModelKind::Ner => &NER_MODEL,
        ModelKind::Emotion => &EMOTION_MODEL,
        ModelKind::Nli => &NLI_MODEL,
        // Narrative Graph runs this model; `continuity::narrative` holds it.
        ModelKind::NarrativeMultitask | ModelKind::SpeakerMultihead => {
            return Err(ModelFailure::incompatible("model_kind_not_in_backend"));
        }
    })
}

pub fn set_model_bytes_verified(
    kind: ModelKind,
    model: &[u8],
    tokenizer: &[u8],
    manifest: &ModelManifest,
) -> Result<ModelIdentity, ModelFailure> {
    publish_verified(kind, load_verified(kind, model, tokenizer, manifest))
}

fn load_verified(
    kind: ModelKind,
    model: &[u8],
    tokenizer: &[u8],
    manifest: &ModelManifest,
) -> Result<Arc<TractModel>, ModelFailure> {
    let metadata = ModelMetadata::verify(kind, manifest, model, tokenizer)?;
    load_model(model, tokenizer, metadata)
}

fn publish_verified(
    kind: ModelKind,
    loaded: Result<Arc<TractModel>, ModelFailure>,
) -> Result<ModelIdentity, ModelFailure> {
    let identity = loaded
        .as_ref()
        .map(|m| m.metadata.identity.clone())
        .map_err(Clone::clone);
    let previous = {
        let mut state = slot_for_kind(kind)?
            .get_or_init(Default::default)
            .lock()
            .map_err(|_| ModelFailure::execution("model_configuration_lock_failed"))?;
        state.generation = state.generation.wrapping_add(1);
        let bytes = state.bytes.take();
        let previous = state.loaded.replace(loaded);
        super::bump_model_generation();
        (bytes, previous)
    };
    drop(previous);
    identity
}

/// Load the pinned files from `directory/<kind>-onnx/`, the layout the ONNX Runtime backend reads.
/// Native tract builds have a filesystem; wasm hosts hand in bytes instead.
#[cfg(not(target_arch = "wasm32"))]
pub fn set_model_directory_verified(
    kind: ModelKind,
    directory: &str,
    manifest: &ModelManifest,
) -> Result<ModelIdentity, ModelFailure> {
    let subdirectory = match kind {
        ModelKind::Embedding => "sbert-onnx",
        ModelKind::Ner => "ner-onnx",
        ModelKind::Emotion => "emotion-onnx",
        ModelKind::Nli => "nli-onnx",
        ModelKind::NarrativeMultitask | ModelKind::SpeakerMultihead => {
            return Err(ModelFailure::incompatible("model_kind_not_in_backend"));
        }
    };
    let loaded = (|| {
        manifest.validate(kind)?;
        let (model, tokenizer) = super::read_model_directory(directory, subdirectory)?;
        load_verified(kind, &model, &tokenizer, manifest)
    })();
    publish_verified(kind, loaded)
}

/// Decode directly from the first output's row-major storage.
fn run<T>(
    model: &TractModel,
    batch: &Batch,
    decode: impl FnOnce(&[i64], &[f32]) -> Result<T, ModelFailure>,
) -> Result<T, ModelFailure> {
    let unfit = || ModelFailure::execution("model_tokenization_or_input_limit");
    // Inputs go in the model's own order, so one it does not declare is never passed.
    let inputs = model
        .input_names
        .iter()
        .map(|name| {
            let values = match name.as_str() {
                "attention_mask" => &batch.mask,
                "token_type_ids" => &batch.type_ids,
                "input_ids" => &batch.ids,
                _ => return Err(unfit()),
            };
            Tensor::from_shape(&[batch.rows, batch.tokens], values)
                .map(Into::into)
                .map_err(|_| unfit())
        })
        .collect::<std::result::Result<TVec<TValue>, _>>()?;
    let outputs = model
        .model
        .run(inputs)
        .map_err(|_| ModelFailure::execution("onnx_execution_failed"))?;
    let output = outputs
        .first()
        .ok_or_else(|| ModelFailure::incompatible("model_has_no_outputs"))?;
    let data = output
        .try_as_plain_ram()
        .and_then(|view| view.as_slice::<f32>())
        .map_err(|_| ModelFailure::incompatible("model_output_not_float32"))?;
    let shape: TVec<_> = output.shape().iter().map(|&n| n as i64).collect();
    decode(&shape, data)
}

/// Runs `items` in chunks; a chunk that fails yields an empty row for each of its items.
fn legacy_rows<I, T: Default + Clone>(
    items: &[I],
    run: impl Fn(&[I]) -> std::result::Result<Vec<T>, ModelFailure>,
) -> Vec<T> {
    items
        .chunks(256)
        .flat_map(|chunk| run(chunk).unwrap_or_else(|_| vec![T::default(); chunk.len()]))
        .collect()
}

fn embed(texts: &[&str]) -> std::result::Result<Vec<Vec<f64>>, ModelFailure> {
    if texts.is_empty() {
        return Ok(Vec::new());
    }
    let model = sbert_model()?;
    let batch = model.batch(texts)?;
    run(&model, &batch, |shape, data| batch.pooled(shape, data))
}

fn tag(texts: &[&str]) -> std::result::Result<Vec<super::NerSpans>, ModelFailure> {
    if texts.is_empty() {
        return Ok(Vec::new());
    }
    let model = ner_model()?;
    let batch = model.batch(texts)?;
    batch.validate_offsets(texts)?;
    run(&model, &batch, |shape, data| {
        batch.entities(&model.metadata, texts, shape, data)
    })
}

/// Class probabilities for each text, or for each premise and hypothesis pair.
fn classify<'s, I: Copy + Into<tokenizers::EncodeInput<'s>>>(
    model: fn() -> std::result::Result<Arc<TractModel>, ModelFailure>,
    inputs: &[I],
) -> std::result::Result<Vec<Vec<f64>>, ModelFailure> {
    if inputs.is_empty() {
        return Ok(Vec::new());
    }
    let model = model()?;
    let batch = model.batch(inputs)?;
    run(&model, &batch, |shape, data| {
        batch.probabilities(&model.metadata, shape, data)
    })
}

impl InferenceBackend for TractBackend {
    fn model_identity(&self, kind: ModelKind) -> Result<ModelIdentity, ModelFailure> {
        if kind == ModelKind::NarrativeMultitask {
            return crate::continuity::narrative::identity();
        }
        if kind == ModelKind::SpeakerMultihead {
            return crate::continuity::speakers::identity();
        }
        Ok(configured_model(slot_for_kind(kind)?, kind)?
            .metadata
            .identity
            .clone())
    }

    fn embed_checked(&self, texts: &[&str]) -> std::result::Result<Vec<Vec<f64>>, ModelFailure> {
        super::checked::validate_texts(texts, 256)?;
        embed(texts)
    }
    fn classify_checked(&self, texts: &[&str]) -> std::result::Result<Vec<Vec<f64>>, ModelFailure> {
        super::checked::validate_texts(texts, 256)?;
        classify(emotion_model, texts)
    }
    fn tag_batch_checked(
        &self,
        texts: &[&str],
    ) -> std::result::Result<Vec<super::NerSpans>, ModelFailure> {
        super::checked::validate_texts(texts, 256)?;
        tag(texts)
    }
    fn classify_pairs_checked(
        &self,
        pairs: &[(&str, &str)],
    ) -> std::result::Result<Vec<Vec<f64>>, ModelFailure> {
        super::checked::validate_pairs(pairs)?;
        classify(nli_model, pairs)
    }
    fn check_model(
        &self,
        kind: super::checked::ModelKind,
    ) -> std::result::Result<(), super::checked::ModelFailure> {
        match kind {
            ModelKind::Embedding => sbert_model(),
            ModelKind::Ner => ner_model(),
            ModelKind::Emotion => emotion_model(),
            ModelKind::Nli => nli_model(),
            ModelKind::NarrativeMultitask => {
                return crate::continuity::narrative::identity().map(|_| ());
            }
            ModelKind::SpeakerMultihead => {
                return crate::continuity::speakers::identity().map(|_| ());
            }
        }
        .map(|_| ())
    }

    fn embed(&self, texts: &[&str]) -> Vec<Vec<f64>> {
        legacy_rows(texts, embed)
    }

    fn tag(&self, text: &str) -> Vec<(String, String, usize, usize)> {
        legacy_rows(&[text], tag).pop().unwrap_or_default()
    }

    fn tag_batch(&self, texts: &[&str]) -> Vec<super::NerSpans> {
        legacy_rows(texts, tag)
    }

    fn classify(&self, texts: &[&str]) -> Vec<Vec<f64>> {
        legacy_rows(texts, |texts| classify(emotion_model, texts))
    }

    fn classify_pairs(&self, pairs: &[(&str, &str)]) -> Vec<Vec<f64>> {
        legacy_rows(pairs, |pairs| classify(nli_model, pairs))
    }
}
