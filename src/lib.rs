//! narrative-lens: local, deterministic prose and narrative-craft analysis.
//!
//! Analyzers (`continuity`, `craft`, `structure`, `substrate`) are pure
//! functions -- text in, a structured, confidence-scored result out -- with
//! `manuscript` for caller-owned multi-scene contexts and `onnx` for the
//! optional bring-your-own-model runtime. No project model, storage, or network access
//! lives here; that belongs in the consuming application.

pub mod continuity;
pub mod craft;
pub mod structure;
pub mod substrate;

pub mod onnx;

#[cfg(feature = "node-api")]
mod napi_bindings;

pub mod manuscript;

pub mod error;
pub mod types;

pub use error::{Error, Result};
#[allow(deprecated)]
pub use types::{AnalysisResult, Options};
