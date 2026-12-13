use serde::{Deserialize, Serialize};

pub(crate) fn invalid(message: &str) -> crate::Error {
    crate::Error::InvalidInput(message.into())
}

/// Where a field's value came from. Re-extraction may overwrite [`AiDerived`]
/// values but never [`UserEdited`] ones — the reconciliation rule that keeps a
/// writer's manual corrections from being clobbered.
///
/// [`AiDerived`]: Provenance::AiDerived
/// [`UserEdited`]: Provenance::UserEdited
#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Provenance {
    #[default]
    AiDerived,
    UserEdited,
}
