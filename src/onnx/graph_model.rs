//! Process-wide configuration of a model that Narrative Graph runs.

use super::checked::{ModelFailure, ModelKind};
use super::model::{ModelIdentity, ModelManifest, ModelVerification};
use std::sync::{Arc, RwLock};

/// Builds the model from its manifest, model bytes and tokenizer bytes.
type Reader<M> = fn(&ModelManifest, &[u8], &[u8]) -> Result<M, ModelFailure>;
type Loaded<M> = Result<Arc<(M, ModelIdentity)>, ModelFailure>;

/// One model of `kind` with its verified identity. A failed load disables the model, so no
/// result can come from the artifact it was meant to replace.
pub(crate) struct GraphModel<M> {
    kind: ModelKind,
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    subdirectory: &'static str,
    read: Reader<M>,
    slot: RwLock<Option<Loaded<M>>>,
}

impl<M> GraphModel<M> {
    pub const fn new(kind: ModelKind, subdirectory: &'static str, read: Reader<M>) -> Self {
        Self {
            kind,
            subdirectory,
            read,
            slot: RwLock::new(None),
        }
    }

    fn load(&self, manifest: &ModelManifest, model: &[u8], tokenizer: &[u8]) -> Loaded<M> {
        let model = (self.read)(manifest, model, tokenizer)?;
        let identity = ModelIdentity {
            kind: self.kind,
            verification: ModelVerification::VerifiedManifestV1,
            manifest: Some(manifest.clone()),
        };
        Ok(Arc::new((model, identity)))
    }

    /// Replaces the configured model.
    pub fn configure(
        &self,
        manifest: &ModelManifest,
        model: &[u8],
        tokenizer: &[u8],
    ) -> Result<ModelIdentity, ModelFailure> {
        self.publish(
            manifest
                .validate(self.kind)
                .and_then(|()| self.load(manifest, model, tokenizer)),
        )
    }

    /// Replaces the configured model with the files in its subdirectory of `directory`.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn configure_directory(
        &self,
        directory: &str,
        manifest: &ModelManifest,
    ) -> Result<ModelIdentity, ModelFailure> {
        self.publish(manifest.validate(self.kind).and_then(|()| {
            let (model, tokenizer) = super::read_model_directory(directory, self.subdirectory)?;
            self.load(manifest, &model, &tokenizer)
        }))
    }

    fn publish(&self, loaded: Loaded<M>) -> Result<ModelIdentity, ModelFailure> {
        let identity = loaded
            .as_ref()
            .map(|pair| pair.1.clone())
            .map_err(Clone::clone);
        let previous = {
            let mut slot = self
                .slot
                .write()
                .map_err(|_| ModelFailure::execution("model_configuration_lock_failed"))?;
            super::bump_model_generation();
            slot.replace(loaded)
        };
        // Freed outside the lock, so a large model does not block readers.
        drop(previous);
        identity
    }

    pub fn current(&self) -> Loaded<M> {
        self.slot
            .read()
            .map_err(|_| ModelFailure::execution("model_configuration_lock_failed"))?
            .clone()
            .unwrap_or_else(|| Err(ModelFailure::unavailable("model_bytes_missing")))
    }

    #[cfg(test)]
    pub fn clear(&self) {
        let previous = {
            let mut slot = self.slot.write().unwrap();
            super::bump_model_generation();
            slot.take()
        };
        drop(previous);
    }
}
