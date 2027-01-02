//! Native ONNX Runtime ([`ort`]) backend for [`InferenceBackend`].
//!
//! This is the runtime emathy-core has always used; the inference logic here is
//! the code that previously lived inline in `sbert.rs` and `ner.rs`, now behind
//! the [`InferenceBackend`] trait. Legacy methods retain degrade-to-empty behavior;
//! checked methods preserve load, compatibility, and execution failures.

use ort::session::Session;
use ort::value::TensorRef;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use tokenizers::Tokenizer;

use super::InferenceBackend;
use super::batch::Batch;
use super::checked::{ModelFailure, ModelKind};
use super::model::{ModelIdentity, ModelManifest, ModelMetadata};

struct OnnxModel {
    session: Mutex<Session>,
    tokenizer: Tokenizer,
    metadata: ModelMetadata,
    needs_type_ids: bool,
}

impl OnnxModel {
    fn new(session: Session, tokenizer: Tokenizer, metadata: ModelMetadata) -> Self {
        let needs_type_ids = session
            .inputs()
            .iter()
            .any(|i| i.name() == "token_type_ids");
        Self {
            session: Mutex::new(session),
            tokenizer,
            metadata,
            needs_type_ids,
        }
    }

    fn batch<'s, I: Copy + Into<tokenizers::EncodeInput<'s>>>(
        &self,
        inputs: &[I],
    ) -> Result<Batch, ModelFailure> {
        Batch::encode(
            &self.tokenizer,
            &self.metadata,
            inputs,
            self.needs_type_ids,
            "tokenization_failed",
        )
    }
}

#[derive(Default)]
struct ModelSlot {
    directory: Option<PathBuf>,
    generation: u64,
    loaded: Option<Result<Arc<OnnxModel>, ModelFailure>>,
}

struct OrtBackend;
static BACKEND: OrtBackend = OrtBackend;
static SBERT_MODEL: OnceLock<Mutex<ModelSlot>> = OnceLock::new();
static NER_MODEL: OnceLock<Mutex<ModelSlot>> = OnceLock::new();
static EMOTION_MODEL: OnceLock<Mutex<ModelSlot>> = OnceLock::new();
static NLI_MODEL: OnceLock<Mutex<ModelSlot>> = OnceLock::new();
static ENVIRONMENT: OnceLock<Result<ort::environment::Environment, ModelFailure>> = OnceLock::new();

pub fn backend() -> &'static dyn InferenceBackend {
    &BACKEND
}

fn set_directory(
    slot: &OnceLock<Mutex<ModelSlot>>,
    path: &str,
    cache_generation: &std::sync::atomic::AtomicU64,
) {
    let directory = if path.trim().is_empty() || path.len() > 4096 || path.contains('\0') {
        Err(ModelFailure::incompatible("model_directory_invalid"))
    } else {
        let path = PathBuf::from(path);
        if path.is_absolute() {
            Ok(path)
        } else {
            std::env::current_dir()
                .map(|cwd| cwd.join(path))
                .map_err(|_| ModelFailure::execution("model_directory_unresolved"))
        }
    };
    let previous = {
        let mut state = slot
            .get_or_init(Default::default)
            .lock()
            .expect("model configuration lock poisoned");
        state.generation = state.generation.wrapping_add(1);
        let previous = state.loaded.take();
        match directory {
            Ok(directory) => state.directory = Some(directory),
            Err(error) => {
                state.directory = None;
                state.loaded = Some(Err(error));
            }
        }
        cache_generation.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        previous
    };
    drop(previous);
}

pub fn set_sbert_model_directory(path: &str) {
    set_directory(&SBERT_MODEL, path, &super::MODEL_GENERATION);
}
pub fn set_ner_model_directory(path: &str) {
    set_directory(&NER_MODEL, path, &super::MODEL_GENERATION);
}
pub fn set_emotion_model_directory(path: &str) {
    set_directory(&EMOTION_MODEL, path, &super::MODEL_GENERATION);
}
pub fn set_nli_model_directory(path: &str) {
    set_directory(&NLI_MODEL, path, &super::MODEL_GENERATION);
}

fn environment() -> Result<&'static ort::environment::Environment, ModelFailure> {
    ENVIRONMENT
        .get_or_init(|| {
            ort::init()
                .with_telemetry(false)
                .build()
                .map_err(|_| ModelFailure::execution("onnx_environment_failed"))
        })
        .as_ref()
        .map_err(Clone::clone)
}

fn load_model(directory: &std::path::Path, subdir: &str) -> Result<Arc<OnnxModel>, ModelFailure> {
    let model = directory.join(subdir).join("model.onnx");
    let tokenizer = directory.join(subdir).join("tokenizer.json");
    for (path, maximum) in [
        (&model, 1024 * 1024 * 1024u64),
        (&tokenizer, 64 * 1024 * 1024u64),
    ] {
        let metadata = std::fs::metadata(path).map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                ModelFailure::unavailable("model_files_missing")
            } else {
                ModelFailure::execution("model_files_unreadable")
            }
        })?;
        if !metadata.is_file() || metadata.len() > maximum {
            return Err(ModelFailure::incompatible("model_file_size_or_type"));
        }
    }
    let tokenizer = Tokenizer::from_file(tokenizer)
        .map_err(|_| ModelFailure::incompatible("tokenizer_invalid"))?;
    let session = Session::builder(environment()?)
        .and_then(|mut builder| builder.commit_from_file(model))
        .map_err(|_| ModelFailure::incompatible("model_load_failed"))?;
    Ok(Arc::new(OnnxModel::new(
        session,
        tokenizer,
        ModelMetadata::unverified(kind_for_subdir(subdir)),
    )))
}

fn kind_for_subdir(subdir: &str) -> ModelKind {
    match subdir {
        "sbert-onnx" => ModelKind::Embedding,
        "ner-onnx" => ModelKind::Ner,
        "emotion-onnx" => ModelKind::Emotion,
        "nli-onnx" => ModelKind::Nli,
        _ => unreachable!("model subdirectory is internal"),
    }
}

fn slot_and_subdir(
    kind: ModelKind,
) -> Result<(&'static OnceLock<Mutex<ModelSlot>>, &'static str), ModelFailure> {
    Ok(match kind {
        ModelKind::Embedding => (&SBERT_MODEL, "sbert-onnx"),
        ModelKind::Ner => (&NER_MODEL, "ner-onnx"),
        ModelKind::Emotion => (&EMOTION_MODEL, "emotion-onnx"),
        ModelKind::Nli => (&NLI_MODEL, "nli-onnx"),
        // Narrative Graph runs this model; `continuity::narrative` holds it.
        ModelKind::NarrativeMultitask | ModelKind::SpeakerMultihead => {
            return Err(ModelFailure::incompatible("model_kind_not_in_backend"));
        }
    })
}

fn validate_session(session: &Session, metadata: &ModelMetadata) -> Result<(), ModelFailure> {
    use ort::value::{TensorElementType, ValueType};
    metadata.validate_input_names(session.inputs().iter().map(|input| input.name()))?;
    for input in session.inputs() {
        let rank = 2;
        if !matches!(input.dtype(), ValueType::Tensor { ty: TensorElementType::Int64, shape, .. } if shape.len() == rank && shape.iter().all(|d| *d == -1 || *d > 0))
        {
            return Err(ModelFailure::incompatible("model_profile_input_tensor"));
        }
    }
    let expected = metadata.output_shapes();
    if session.outputs().len() != expected.len() {
        return Err(ModelFailure::incompatible("model_profile_outputs"));
    }
    for (output, expected) in session.outputs().iter().zip(expected) {
        let ValueType::Tensor {
            ty: TensorElementType::Float32,
            shape,
            ..
        } = output.dtype()
        else {
            return Err(ModelFailure::incompatible("model_profile_output_tensor"));
        };
        if shape.len() != expected.len()
            || shape.iter().zip(expected).any(|(actual, expected)| {
                (*actual != -1 && *actual <= 0) || expected.is_some_and(|n| *actual != n as i64)
            })
        {
            return Err(ModelFailure::incompatible("model_profile_output_shape"));
        }
    }
    Ok(())
}

fn load_verified(
    kind: ModelKind,
    model: &[u8],
    tokenizer: &[u8],
    manifest: &ModelManifest,
) -> Result<Arc<OnnxModel>, ModelFailure> {
    let metadata = ModelMetadata::verify(kind, manifest, model, tokenizer)?;
    let tokenizer = Tokenizer::from_bytes(tokenizer)
        .map_err(|_| ModelFailure::incompatible("tokenizer_invalid"))?;
    metadata.validate_tokenizer(&tokenizer)?;
    let session = Session::builder(environment()?)
        .and_then(|mut builder| builder.commit_from_memory(model))
        .map_err(|_| ModelFailure::incompatible("model_load_failed"))?;
    validate_session(&session, &metadata)?;
    Ok(Arc::new(OnnxModel::new(session, tokenizer, metadata)))
}

fn publish_verified(
    kind: ModelKind,
    result: Result<Arc<OnnxModel>, ModelFailure>,
) -> Result<ModelIdentity, ModelFailure> {
    let identity = result
        .as_ref()
        .map(|m| m.metadata.identity.clone())
        .map_err(Clone::clone);
    let previous = {
        let mut state = slot_and_subdir(kind)?
            .0
            .get_or_init(Default::default)
            .lock()
            .map_err(|_| ModelFailure::execution("model_configuration_lock_failed"))?;
        state.generation = state.generation.wrapping_add(1);
        state.directory = None;
        let previous = state.loaded.replace(result);
        super::bump_model_generation();
        previous
    };
    drop(previous);
    identity
}

pub fn set_model_bytes_verified(
    kind: ModelKind,
    model: &[u8],
    tokenizer: &[u8],
    manifest: &ModelManifest,
) -> Result<ModelIdentity, ModelFailure> {
    publish_verified(kind, load_verified(kind, model, tokenizer, manifest))
}

pub fn set_model_directory_verified(
    kind: ModelKind,
    directory: &str,
    manifest: &ModelManifest,
) -> Result<ModelIdentity, ModelFailure> {
    let loaded = (|| {
        manifest.validate(kind)?;
        let (model, tokenizer) = super::read_model_directory(directory, slot_and_subdir(kind)?.1)?;
        load_verified(kind, &model, &tokenizer, manifest)
    })();
    publish_verified(kind, loaded)
}

fn configured_model(
    slot: &OnceLock<Mutex<ModelSlot>>,
    subdir: &str,
) -> Result<Arc<OnnxModel>, ModelFailure> {
    let slot = slot.get_or_init(Default::default);
    loop {
        let (directory, generation) = {
            let state = slot
                .lock()
                .map_err(|_| ModelFailure::execution("model_configuration_lock_failed"))?;
            if let Some(loaded) = &state.loaded {
                return loaded.clone();
            }
            (
                state
                    .directory
                    .clone()
                    .ok_or_else(|| ModelFailure::unavailable("model_directory_not_configured"))?,
                state.generation,
            )
        };
        let loaded = load_model(&directory, subdir);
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
        drop(state);
        return loaded;
    }
}

fn sbert_model() -> Result<Arc<OnnxModel>, ModelFailure> {
    configured_model(&SBERT_MODEL, "sbert-onnx")
}
fn ner_model() -> Result<Arc<OnnxModel>, ModelFailure> {
    configured_model(&NER_MODEL, "ner-onnx")
}
fn emotion_model() -> Result<Arc<OnnxModel>, ModelFailure> {
    configured_model(&EMOTION_MODEL, "emotion-onnx")
}
fn nli_model() -> Result<Arc<OnnxModel>, ModelFailure> {
    configured_model(&NLI_MODEL, "nli-onnx")
}

/// Decode directly from the first output after releasing the session lock.
fn run<T>(
    model: &OnnxModel,
    batch: &Batch,
    decode: impl FnOnce(&[i64], &[f32]) -> Result<T, ModelFailure>,
) -> Result<T, ModelFailure> {
    let failed = |_| ModelFailure::execution("onnx_execution_failed");
    let input = |values| TensorRef::from_array_view(([batch.rows, batch.tokens], values));
    let mut inputs = ort::inputs![
        "input_ids" => input(batch.ids.as_slice()).map_err(failed)?,
        "attention_mask" => input(batch.mask.as_slice()).map_err(failed)?,
    ];
    // Exports that take no token types reject the input by name.
    if model.needs_type_ids {
        let type_ids = input(batch.type_ids.as_slice()).map_err(failed)?;
        inputs.push(("token_type_ids".into(), type_ids.into()));
    }
    let mut session = model
        .session
        .lock()
        .map_err(|_| ModelFailure::execution("onnx_execution_failed"))?;
    let (_, output) = session
        .run(inputs)
        .map_err(failed)?
        .into_iter()
        .next()
        .ok_or_else(|| ModelFailure::execution("onnx_execution_failed"))?;
    drop(session);
    let (shape, data) = output.try_extract_tensor::<f32>().map_err(failed)?;
    decode(shape, data)
}

/// Legacy (non-checked) batching: a failing 256-row chunk is retried row by row,
/// so one over-limit text yields an empty row for itself instead of for every
/// text in the chunk. Rows that still fail come back empty.
fn legacy_rows<I: Copy, T: Default + Clone>(
    items: &[I],
    run: impl Fn(&[I]) -> Result<Vec<T>, ModelFailure>,
) -> Vec<T> {
    items
        .chunks(256)
        .flat_map(|chunk| match run(chunk) {
            Ok(rows) => rows,
            Err(_) if chunk.len() > 1 => chunk
                .iter()
                .map(|item| {
                    run(std::slice::from_ref(item))
                        .ok()
                        .and_then(|rows| rows.into_iter().next())
                        .unwrap_or_default()
                })
                .collect(),
            Err(_) => vec![T::default()],
        })
        .collect()
}

/// One pooled vector per text from a single padded run. Batch shape can change results by small
/// numerical differences, so callers compare with a tolerance.
fn embed(texts: &[&str]) -> Result<Vec<Vec<f64>>, ModelFailure> {
    if texts.is_empty() {
        return Ok(Vec::new());
    }
    let model = sbert_model()?;
    let batch = model.batch(texts)?;
    run(&model, &batch, |shape, data| batch.pooled(shape, data))
}

fn tag(texts: &[&str]) -> Result<Vec<super::NerSpans>, ModelFailure> {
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
    model: fn() -> Result<Arc<OnnxModel>, ModelFailure>,
    inputs: &[I],
) -> Result<Vec<Vec<f64>>, ModelFailure> {
    if inputs.is_empty() {
        return Ok(Vec::new());
    }
    let model = model()?;
    let batch = model.batch(inputs)?;
    run(&model, &batch, |shape, data| {
        batch.probabilities(&model.metadata, shape, data)
    })
}

impl InferenceBackend for OrtBackend {
    fn model_identity(&self, kind: ModelKind) -> Result<ModelIdentity, ModelFailure> {
        if kind == ModelKind::NarrativeMultitask {
            return crate::continuity::narrative::identity();
        }
        if kind == ModelKind::SpeakerMultihead {
            return crate::continuity::speakers::identity();
        }
        let (slot, subdir) = slot_and_subdir(kind)?;
        Ok(configured_model(slot, subdir)?.metadata.identity.clone())
    }

    fn embed_checked(&self, texts: &[&str]) -> Result<Vec<Vec<f64>>, ModelFailure> {
        super::checked::validate_texts(texts, 256)?;
        embed(texts)
    }
    fn tag_batch_checked(&self, texts: &[&str]) -> Result<Vec<super::NerSpans>, ModelFailure> {
        super::checked::validate_texts(texts, 256)?;
        tag(texts)
    }
    fn classify_checked(&self, texts: &[&str]) -> Result<Vec<Vec<f64>>, ModelFailure> {
        super::checked::validate_texts(texts, 256)?;
        classify(emotion_model, texts)
    }
    fn classify_pairs_checked(
        &self,
        pairs: &[(&str, &str)],
    ) -> Result<Vec<Vec<f64>>, ModelFailure> {
        super::checked::validate_pairs(pairs)?;
        classify(nli_model, pairs)
    }
    fn check_model(&self, kind: ModelKind) -> Result<(), ModelFailure> {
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

#[cfg(test)]
mod configuration_tests {
    use super::*;

    #[test]
    fn configuration_can_recover_and_replace_a_loaded_model() {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let root = std::env::temp_dir().join(format!(
            "narrative-model-lifecycle-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        let model_dir = root.join("nli-onnx");
        let slot = OnceLock::new();
        let cache_generation = std::sync::atomic::AtomicU64::new(0);
        assert!(matches!(
            configured_model(&slot, "nli-onnx"),
            Err(ModelFailure {
                kind: super::super::checked::FailureKind::Unavailable,
                ..
            })
        ));
        set_directory(&slot, root.to_str().unwrap(), &cache_generation);
        assert_eq!(
            cache_generation.load(std::sync::atomic::Ordering::SeqCst),
            1
        );
        assert!(configured_model(&slot, "nli-onnx").is_err());
        std::fs::create_dir_all(&model_dir).unwrap();
        std::fs::copy(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/fixtures/models/valid-nli.onnx"),
            model_dir.join("model.onnx"),
        )
        .unwrap();
        let vocabulary = tokenizers::models::wordlevel::WordLevel::builder()
            .vocab([("[UNK]".into(), 0)].into_iter().collect())
            .unk_token("[UNK]".into())
            .build()
            .unwrap();
        Tokenizer::new(vocabulary)
            .save(model_dir.join("tokenizer.json"), false)
            .unwrap();
        set_directory(&slot, root.to_str().unwrap(), &cache_generation);
        let loaded = configured_model(&slot, "nli-onnx");
        assert!(loaded.is_ok(), "{:?}", loaded.err());
        set_directory(
            &slot,
            root.join("missing").to_str().unwrap(),
            &cache_generation,
        );
        assert!(configured_model(&slot, "nli-onnx").is_err());
        set_directory(&slot, root.to_str().unwrap(), &cache_generation);
        let loaded = configured_model(&slot, "nli-onnx");
        assert!(loaded.is_ok(), "{:?}", loaded.err());
        set_directory(&slot, "", &cache_generation);
        assert!(matches!(
            configured_model(&slot, "nli-onnx"),
            Err(ModelFailure {
                kind: super::super::checked::FailureKind::Incompatible,
                ..
            })
        ));
        std::fs::remove_dir_all(root).unwrap();
    }
}
