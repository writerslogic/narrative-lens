//! Continuity rules over a story a writer has annotated: what the writer recorded about people,
//! causes and knowledge, checked against scene dates, reading order and the prose.
//!
//! Every rule is deterministic, returns the sentences that show the problem, and says nothing
//! when the prose or the dates leave room for doubt. Each rule family keeps its own notion of
//! "earlier", described on its function, because they answer different questions about scenes
//! without a date.

use serde::{Deserialize, Serialize};

pub mod causal;
pub mod claims;
pub mod cues;
pub mod declared_facts;
pub mod dialogue;
pub mod knowledge;
pub mod relationships;

#[cfg(test)]
mod tests;

pub use causal::{causal_findings, effect_before_cause_findings};
pub use cues::cue_findings;
pub use declared_facts::{DeclaredFact, FactKind, FactReport, declared_fact_findings};
pub use knowledge::{KnowledgeFinding, KnowledgeScene, knowledge_findings};

/// Most findings one call returns.
pub const MAX_STORY_FINDINGS: usize = 500;

/// One scene of the manuscript, with its prose split into sentences.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoryScene {
    pub id: String,
    /// Position in reading order.
    pub order: usize,
    /// Story day, when the scene is dated.
    pub day: Option<i64>,
    pub sentences: Vec<String>,
}

/// One contradiction and the passages that show it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StoryFinding {
    /// The rule that reported it.
    pub detail: &'static str,
    /// Stable for the same contradiction between runs, within one `detail`.
    pub key: String,
    pub subjects: Vec<String>,
    /// Scene id and quotation pairs.
    pub evidence: Vec<(String, String)>,
}

/// One authored cause and effect pair, each with the passage the author marked.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoryLink {
    pub cause: String,
    pub effect: String,
    pub cause_scene: String,
    pub effect_scene: String,
    pub cause_text: String,
    pub effect_text: String,
    pub cause_quote: String,
    pub effect_quote: String,
}

fn normalized_quote(quote: &str) -> String {
    quote.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Whether `quote` is in `prose` and does not start or end inside a longer word.
fn has_quote(prose: &str, quote: &str) -> bool {
    if quote.is_empty() {
        return false;
    }
    let word = |c: char| c.is_ascii_alphanumeric();
    let starts_word = quote.starts_with(word);
    let ends_word = quote.ends_with(word);
    prose.match_indices(quote).any(|(offset, _)| {
        (!starts_word || !prose[..offset].ends_with(word))
            && (!ends_word || !prose[offset + quote.len()..].starts_with(word))
    })
}
