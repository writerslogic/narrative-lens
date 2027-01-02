//! Evidence-linked interpretations. Observation indices address the same report's source table.
mod cache;
mod document;
mod history;
mod inference;
mod order;
mod propositions;
pub(super) use propositions::SourceScopes;
mod typed;
pub(super) use cache::ReasoningCache;
pub(crate) use document::ContinuityContextInput;
pub use document::{
    AssertionScope, NarrativeDocumentEvidence, NarrativeEvidenceSource, NarrativeProof,
    NarrativeRelation, NarrativeRelationInput, NarrativeRelationKind, NarrativeSourceScene,
    NarrativeStatement, StatementSemantics,
};
pub(super) use document::{DocumentProjections, prepare_projection};
pub(super) use document::{ProjectedDocument, prepare_document};
mod decisions;
mod revision;
pub use decisions::DecisionExplanation;
pub use revision::{InferenceChange, InferenceImpact};
pub(super) use revision::{compare, grounded};

use super::{Evidence, EvidenceRole, Manuscript, Scene, TextRange, config::validate_id, finding};
use crate::{
    Error, Result, manuscript::author_source::AuthorSource, substrate::offsets::OffsetIndex,
};
use narrative_graph::{
    DocumentAnalysis, EventKind, Factuality, KnowledgeKind, Modality, Polarity,
    PropositionLinkKind, RelationshipState,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    sync::Arc,
};

pub(super) type Annotations = BTreeMap<String, Vec<Arc<NarrativeObservation>>>;
pub(super) const MAX_OBSERVATIONS: usize = 32_768;
const MAX_QUOTE: usize = 8192;
const MAX_PROPOSITION_BYTES: usize = 2048;
const MAX_EXPLANATION_BYTES: usize = 4096;

/// Cuts a composed explanation that embeds long propositions down to the
/// report limit on a character boundary; shorter text is returned unchanged.
fn fit_explanation(mut text: String) -> String {
    if text.len() > MAX_EXPLANATION_BYTES {
        let mut end = MAX_EXPLANATION_BYTES - '…'.len_utf8();
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text.truncate(end);
        text.push('…');
    }
    text
}
const MAX_PREMISES: usize = 8;
pub(super) const RULE: &str = "NL-NARRATIVE-DEPENDENCY";

#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NarrativeRole {
    Truth,
    Assertion,
    Knowledge,
    Belief,
    Forget,
    Intention,
    Tell,
    Conceal,
    Decision,
    Event,
    Relationship,
    Setup,
    Question,
    Signal,
    Trigger,
    Payoff,
    Reversal,
    Misdirection,
    Abandonment,
    Theme,
    Presence,
    Custody,
    Access,
}

#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NarrativeFact {
    pub role: NarrativeRole,
    pub thread: String,
    #[serde(default)]
    pub actor: Option<String>,
    #[serde(default)]
    pub counterpart: Option<String>,
    #[serde(default = "affirmative")]
    pub value: bool,
}
fn affirmative() -> bool {
    true
}

#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DependencyKind {
    ExplicitCause,
    Prerequisite,
    Enables,
    Motivation,
    Interpretation,
}

impl DependencyKind {
    fn carries_consequences(self) -> bool {
        matches!(
            self,
            Self::ExplicitCause | Self::Prerequisite | Self::Enables
        )
    }
}

#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NarrativePremise {
    pub relation: DependencyKind,
    pub fact: NarrativeFact,
}

#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StoryInterval {
    pub lane: String,
    pub earliest: String,
    pub latest: String,
    #[serde(default)]
    pub valid_through: Option<String>,
    #[serde(default)]
    pub perspective: Option<String>,
}

#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NarrativeAnnotation {
    pub id: String,
    #[serde(default)]
    pub reader_visible: Option<bool>,
    pub source: AuthorSource,
    pub fact: NarrativeFact,
    #[serde(default)]
    pub interval: Option<StoryInterval>,
    #[serde(default)]
    pub premises: Vec<NarrativePremise>,
}

#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ObservationOrigin {
    NarrativeGraph,
    Author,
    Document,
}

#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NarrativeObservation {
    pub id: String,
    pub origin: ObservationOrigin,
    #[serde(default)]
    pub trigger: Option<TextRange>,
    pub reader_visible: bool,
    pub source: Evidence,
    pub fact: NarrativeFact,
    pub interval: Option<StoryInterval>,
    pub premises: Vec<NarrativePremise>,
    /// Present for document-scoped statements.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub semantics: Option<Box<StatementSemantics>>,
}

#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InferenceKind {
    Dependency,
    TextualCause,
    TemporalSequence,
    Disclosure,
    KnowledgeSource,
    Misconception,
    Testimony,
    Subtext,
    Trajectory,
    Expectation,
    ThematicDevelopment,
    Anticipation,
    Curiosity,
    Suspense,
    Surprise,
    InformationAsymmetry,
    Retrospective,
    TemporalConstraint,
    StateChange,
    StateConsistency,
    HistoryConflict,
}

#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SupportStatus {
    Established,
    Plausible,
    Unresolved,
    Unsupported,
    Contradicted,
    Unknown,
    Unassessed,
    DeliberatelyOpen,
    Abandoned,
}

#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NarrativeInference {
    pub kind: InferenceKind,
    pub anchor: u32,
    pub premise: Option<u8>,
    pub status: SupportStatus,
    pub support: Vec<u32>,
    /// Exclusive end of each required group of alternative witnesses. Trailing witnesses provide context.
    /// An empty partition treats all witnesses as alternatives for one requirement.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub support_groups: Vec<u8>,
    pub conflict: Vec<u32>,
    pub explanation: String,
    #[serde(default)]
    pub connective: Option<Evidence>,
    /// Index of the typed relation being evaluated, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relation: Option<u32>,
    /// Alternative sufficient proofs of the conclusion.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub proofs: Vec<NarrativeProof>,
    /// Alternative source sets opposing the conclusion.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub counterproofs: Vec<NarrativeProof>,
}

impl NarrativeInference {
    fn required_support(&self) -> impl Iterator<Item = &[u32]> {
        std::iter::once(self.support.as_slice())
            .filter(|group| self.support_groups.is_empty() && !group.is_empty())
            .chain(self.support_groups.iter().scan(0, |start, &end| {
                let end = usize::from(end);
                let group = &self.support[*start..end];
                *start = end;
                Some(group)
            }))
    }

    fn carries_consequences(&self, anchor: &NarrativeObservation) -> bool {
        self.kind == InferenceKind::TextualCause
            || self.kind == InferenceKind::Dependency
                && self.premise.is_some_and(|p| {
                    anchor.premises[usize::from(p)]
                        .relation
                        .carries_consequences()
                })
    }
}

#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NarrativeReading {
    pub observations: Vec<Arc<NarrativeObservation>>,
    pub inferences: Vec<NarrativeInference>,
    pub progression: BTreeMap<String, Vec<u32>>,
    pub omitted_observations: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub evidence_source: Option<NarrativeEvidenceSource>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub relations: Vec<NarrativeRelation>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub omitted_relations: usize,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reasoning_limited: bool,
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

impl StoryInterval {
    fn validate(&self) -> Result<()> {
        for key in [&self.lane, &self.earliest, &self.latest]
            .into_iter()
            .chain(&self.perspective)
            .chain(&self.valid_through)
        {
            validate_id(key)?;
        }
        if self.latest < self.earliest
            || self
                .valid_through
                .as_ref()
                .is_some_and(|end| end < &self.latest)
        {
            return Err(Error::InvalidInput(
                "reversed story interval or validity range".into(),
            ));
        }
        Ok(())
    }
}

impl NarrativeFact {
    fn validate(&self) -> Result<()> {
        use NarrativeRole::*;
        if self.thread.trim().is_empty()
            || self.thread.len() > MAX_PROPOSITION_BYTES
            || self.thread.chars().any(char::is_control)
        {
            return Err(Error::InvalidInput(
                "narrative propositions must contain 1..=2048 bytes and no control characters"
                    .into(),
            ));
        }
        for s in self.actor.iter().chain(&self.counterpart) {
            validate_id(s)?;
        }
        if matches!(
            self.role,
            Knowledge
                | Belief
                | Forget
                | Intention
                | Tell
                | Conceal
                | Decision
                | Relationship
                | Presence
                | Custody
                | Access
        ) && self.actor.is_none()
            || self.role == Relationship && self.counterpart.is_none()
        {
            return Err(Error::InvalidInput(
                "narrative observation requires a participant".into(),
            ));
        }
        Ok(())
    }

    fn heap_bytes(&self) -> usize {
        self.thread.capacity()
            + self.actor.as_ref().map_or(0, String::capacity)
            + self.counterpart.as_ref().map_or(0, String::capacity)
    }
}

impl NarrativeObservation {
    pub(super) fn same_input(&self, next: &Self, include_context: bool) -> bool {
        self.id == next.id
            && self.origin == next.origin
            && self.reader_visible == next.reader_visible
            && self.fact == next.fact
            && self.semantics == next.semantics
            && self.premises == next.premises
            && self.interval == next.interval
            && self.trigger == next.trigger
            && self.source.document_id == next.source.document_id
            && self.source.scene_id == next.source.scene_id
            && self.source.range == next.source.range
            && self.source.role == next.source.role
            && self.source.quote == next.source.quote
            && (!include_context || self.source.context == next.source.context)
    }

    pub(super) fn heap_bytes(&self) -> usize {
        size_of::<Self>()
            + self.id.capacity()
            + finding::evidence_heap_bytes(&self.source)
            + self.fact.heap_bytes()
            + self
                .semantics
                .as_deref()
                .map_or(0, |s| size_of::<StatementSemantics>() + s.bytes())
            + self.premises.capacity() * size_of::<NarrativePremise>()
            + self
                .premises
                .iter()
                .map(|p| p.fact.heap_bytes())
                .sum::<usize>()
            + self.interval.as_ref().map_or(0, |t| {
                t.lane.capacity()
                    + t.earliest.capacity()
                    + t.latest.capacity()
                    + t.valid_through.as_ref().map_or(0, String::capacity)
                    + t.perspective.as_ref().map_or(0, String::capacity)
            })
            + 64
    }
}

fn evidence(
    document: &str,
    scene: &Scene,
    offsets: &OffsetIndex<'_>,
    [start, end]: [usize; 2],
) -> Evidence {
    Evidence {
        document_id: document.into(),
        scene_id: scene.id.clone(),
        role: EvidenceRole::Primary,
        range: TextRange {
            byte_start: start,
            byte_end: end,
            utf16_start: offsets.utf16(start).expect("validated span"),
            utf16_end: offsets.utf16(end).expect("validated span"),
        },
        quote: scene.text[start..end].into(),
        context: Some(finding::context(&scene.text, start, end)),
    }
}

pub(super) fn annotated(
    document: &str,
    scene: &Scene,
    cues: Vec<NarrativeAnnotation>,
) -> Result<Vec<Arc<NarrativeObservation>>> {
    if cues.len() > 4096 {
        return Err(Error::InvalidInput(
            "too many annotations in one scene".into(),
        ));
    }
    let offsets = OffsetIndex::new(&scene.text)?;
    let mut ids = BTreeSet::new();
    let mut result = Vec::with_capacity(cues.len());
    for cue in cues {
        validate_id(&cue.id)?;
        cue.fact.validate()?;
        if !ids.insert(cue.id.clone()) || cue.premises.len() > MAX_PREMISES {
            return Err(Error::InvalidInput(
                "duplicate annotation ID or excessive premises".into(),
            ));
        }
        if cue.premises.iter().collect::<BTreeSet<_>>().len() != cue.premises.len() {
            return Err(Error::InvalidInput("duplicate narrative premise".into()));
        }
        for p in &cue.premises {
            p.fact.validate()?;
        }
        if let Some(t) = &cue.interval {
            t.validate()?;
        }
        let source = cue.source;
        let span = offsets
            .byte(source.utf16_start)
            .zip(offsets.byte(source.utf16_end))
            .filter(|&(a, b)| {
                a < b
                    && source.scene_id == scene.id
                    && source.quote.len() <= MAX_QUOTE
                    && !source.quote.trim().is_empty()
                    && scene.text.get(a..b) == Some(&source.quote)
            })
            .ok_or_else(|| {
                Error::InvalidInput("annotation does not match the original scene passage".into())
            })?;
        result.push(Arc::new(NarrativeObservation {
            id: format!("author/{}", cue.id),
            origin: ObservationOrigin::Author,
            trigger: None,
            reader_visible: cue
                .reader_visible
                .unwrap_or(cue.fact.role != NarrativeRole::Truth),
            source: evidence(document, scene, &offsets, [span.0, span.1]),
            fact: cue.fact,
            interval: cue.interval,
            premises: cue.premises,
            semantics: None,
        }));
    }
    Ok(result)
}

#[derive(Clone, Debug, Default)]
pub(super) struct Projected {
    pub observations: Vec<Arc<NarrativeObservation>>,
    pub cues: Vec<(String, u8, Evidence)>,
    pub omitted: usize,
    pub bytes: usize,
}

pub(super) fn project(
    document: &str,
    scene: &Scene,
    graph: Option<&DocumentAnalysis>,
    limit: usize,
    claims: &[narrative_graph::ClaimContext<'_>],
) -> Result<Projected> {
    use NarrativeRole::*;
    let mut out = Projected::default();
    let Some(g) = graph else {
        return Ok(out);
    };
    if g.knowledge.is_empty()
        && g.events.is_empty()
        && g.timeline.is_empty()
        && g.propositions.is_empty()
    {
        return Ok(out);
    }
    let offsets = OffsetIndex::new(&scene.text)?;
    let scopes = propositions::SourceScopes::new(g, claims);
    let mut ordinals = BTreeMap::<[u8; 16], usize>::new();
    let mut oversized = 0;
    let mut push = |role,
                    thread: &str,
                    actor: Option<&str>,
                    counterpart: Option<&str>,
                    value,
                    span: [usize; 2],
                    trigger: Option<[usize; 2]>| {
        if span[0] == span[1]
            || span[1] - span[0] > MAX_QUOTE
            || thread.trim().is_empty()
            || thread.len() > 256
            || thread.chars().any(char::is_control)
            || [actor, counterpart]
                .into_iter()
                .flatten()
                .any(|a| a.trim().is_empty() || a.len() > 256 || a.chars().any(char::is_control))
            || out.observations.len() >= limit
            || out.bytes >= 4 * 1024 * 1024
        {
            out.omitted += 1;
            return;
        }
        let mut digest = Sha256::new();
        digest.update([role as u8, u8::from(value)]);
        for s in [
            &scene.id,
            thread,
            actor.unwrap_or(""),
            counterpart.unwrap_or(""),
        ] {
            digest.update((s.len() as u32).to_le_bytes());
            digest.update(s.as_bytes());
        }
        let hash: [u8; 16] = digest.finalize()[..16].try_into().expect("128-bit digest");
        let ordinal = ordinals.entry(hash).or_default();
        let physical = actor.is_some()
            && ((role == Event && matches!(thread, "journey" | "duel"))
                || role == Setup && thread == "marriage");
        let premises = if physical {
            vec![NarrativePremise {
                relation: DependencyKind::Prerequisite,
                fact: NarrativeFact {
                    role: Truth,
                    thread: "alive".into(),
                    actor: actor.map(str::to_owned),
                    counterpart: None,
                    value: true,
                },
            }]
        } else {
            Vec::new()
        };
        let obs = NarrativeObservation {
            id: format!("graph/{:032x}/{}", u128::from_be_bytes(hash), *ordinal),
            origin: ObservationOrigin::NarrativeGraph,
            trigger: trigger.map(|[a, b]| TextRange {
                byte_start: a,
                byte_end: b,
                utf16_start: offsets.utf16(a).expect("validated trigger"),
                utf16_end: offsets.utf16(b).expect("validated trigger"),
            }),
            reader_visible: true,
            fact: NarrativeFact {
                role,
                thread: thread.into(),
                actor: actor.map(str::to_owned),
                counterpart: counterpart.map(str::to_owned),
                value,
            },
            source: evidence(document, scene, &offsets, span),
            interval: None,
            premises,
            semantics: None,
        };
        *ordinal += 1;
        out.bytes += obs.heap_bytes();
        out.observations.push(Arc::new(obs));
    };
    // Quoted and embedded assertions are attributed only by the upstream contract.
    let quotations = crate::manuscript::upstream::Quotations::new(&g.dialogue.lines);
    let quotation = |span: [usize; 2]| quotations.find(span);
    for k in &g.knowledge {
        let governing = [k.span[0], k.content[0]];
        if quotation(k.span).is_some()
            || scopes.blocks_narration(governing)
            || scopes.has_linked_content(governing)
        {
            continue;
        }
        let content = &scene.text[k.content[0]..k.content[1]];
        if content.len() > MAX_QUOTE {
            oversized += 1;
            continue;
        }
        let (topic, value) = proposition(content);
        push(
            if k.kind == KnowledgeKind::Told {
                Tell
            } else {
                Knowledge
            },
            &topic,
            Some(&k.actor),
            k.recipient.as_deref(),
            value,
            k.span,
            None,
        );
    }
    let mut embedded: Vec<_> = g.knowledge.iter().map(|k| k.content).collect();
    embedded.sort_unstable();
    let mut furthest = 0;
    for span in &mut embedded {
        furthest = furthest.max(span[1]);
        span[1] = furthest;
    }
    let in_content = |start| {
        let i = embedded.partition_point(|s| s[0] <= start);
        i > 0 && start < embedded[i - 1][1]
    };
    let mut predicates = BTreeMap::new();
    for p in &g.propositions {
        predicates
            .entry(p.predicate[0])
            .and_modify(|p| *p = None)
            .or_insert(Some(p));
    }
    for e in &g.events {
        let p = predicates
            .get(&e.trigger[0])
            .copied()
            .flatten()
            .filter(|p| p.predicate[1] <= e.span[1]);
        if quotation(e.span).is_some()
            || in_content(e.span[0])
            || !super::upstream::world_event(g, e)
            || scopes.blocks_occurrence(e.trigger)
        {
            continue;
        }
        let (role, thread) = match e.kind {
            EventKind::Proposal => (Setup, "marriage"),
            EventKind::Duel => (Event, "duel"),
            EventKind::Journey => (Event, "journey"),
            EventKind::Death => (Event, "death"),
            _ => continue,
        };
        push(
            role,
            thread,
            Some(&e.actor),
            e.target.as_deref().or(e.location.as_deref()),
            true,
            e.span,
            Some(p.map_or(e.trigger, |p| p.predicate)),
        );
    }
    for f in &g.timeline {
        let c = &f.candidate;
        if in_content(c.span[0])
            || f.modality != Modality::Actual
            || !matches!(f.factuality, Factuality::Asserted | Factuality::Reported)
        {
            continue;
        }
        let utterance = quotation(c.span);
        // "According to Clara, ..." is Clara's statement, without quotation marks.
        let source = (f.factuality == Factuality::Reported)
            .then_some(f.speaker.as_deref())
            .flatten();
        if !super::upstream::stated(f, utterance.is_some() || source.is_some()) {
            continue;
        }
        if utterance.map_or_else(
            || scopes.blocks_narration(c.span),
            |_| scopes.blocks_testimony(c.span),
        ) {
            continue;
        }
        let value = !f.ends_state && f.polarity == Polarity::Asserted;
        if utterance.is_some() || f.factuality == Factuality::Reported || f.state.is_none() {
            let (role, speaker, listener) = if let Some(line) = utterance {
                let Some(speaker) = line.speaker.as_deref() else {
                    continue;
                };
                if !super::upstream::supported_identity(line.confidence) {
                    continue;
                }
                if !line
                    .spoken_spans
                    .iter()
                    .any(|s| s[0] <= c.span[0] && c.span[1] <= s[1])
                {
                    continue;
                }
                (
                    Tell,
                    Some(speaker),
                    line.listener
                        .as_deref()
                        .filter(|_| super::upstream::supported_identity(line.listener_confidence)),
                )
            } else if f.factuality == Factuality::Reported {
                let Some(speaker) = f.speaker.as_deref() else {
                    continue;
                };
                (Tell, Some(speaker), None)
            } else if super::upstream::world_fact(f) {
                (Assertion, None, None)
            } else {
                continue;
            };
            if c.subject.len() + c.relation.len() + c.object.len() + 2 > 256 {
                oversized += 1;
                continue;
            }
            let claim = format!(
                "{} {} {}",
                c.subject,
                c.relation.replace('_', " "),
                c.object
            );
            push(role, &claim, speaker, listener, value, c.span, None);
        } else if super::upstream::world_fact(f)
            && let Some(state) = f.state
        {
            let thread = match state {
                RelationshipState::Engaged => "engagement",
                RelationshipState::Married => "marriage",
                RelationshipState::Widowed => "widowhood",
                RelationshipState::Divorced => "divorce",
                RelationshipState::Friends => "friendship",
                RelationshipState::Enemies => "enmity",
                RelationshipState::Allies => "alliance",
                _ => continue,
            };
            push(
                Relationship,
                thread,
                Some(&c.subject),
                Some(&c.object),
                value,
                c.span,
                None,
            );
        }
    }
    let mut propositions = BTreeMap::new();
    for proposition in &g.propositions {
        propositions
            .entry(proposition.predicate)
            .and_modify(|entry: &mut Option<_>| *entry = None)
            .or_insert(Some(proposition));
    }
    for link in &g.proposition_links {
        if link.kind != PropositionLinkKind::Cause {
            continue;
        }
        let (Some(from), Some(to)) = (
            propositions.get(&link.from).copied().flatten(),
            propositions.get(&link.to).copied().flatten(),
        ) else {
            continue;
        };
        if [from, to].iter().any(|p| {
            p.factuality != Factuality::Asserted
                || p.modality != Modality::Actual
                || p.polarity != Polarity::Asserted
                || p.utterance.is_some()
        }) {
            continue;
        }
        let unique_observation = |anchor: [usize; 2]| {
            let mut matches = out.observations.iter().enumerate().filter(|(_, o)| {
                o.source.range.byte_start <= anchor[0]
                    && anchor[1] <= o.source.range.byte_end
                    && matches!(o.fact.role, Event | Relationship | Setup)
            });
            matches
                .next()
                .filter(|_| matches.next().is_none())
                .map(|(i, _)| i)
        };
        let (Some(cause), Some(effect)) =
            (unique_observation(link.from), unique_observation(link.to))
        else {
            continue;
        };
        if cause == effect
            || out.observations[cause].source.range.byte_end
                > out.observations[effect].source.range.byte_start
            || out.observations[effect].premises.len() >= MAX_PREMISES
        {
            continue;
        }
        let premise = NarrativePremise {
            relation: DependencyKind::ExplicitCause,
            fact: out.observations[cause].fact.clone(),
        };
        if !out.observations[effect].premises.contains(&premise) {
            let mut cue = evidence(document, scene, &offsets, link.cue);
            cue.role = EvidenceRole::Context;
            cue.context = None;
            let charge = size_of::<NarrativePremise>()
                + premise.fact.heap_bytes()
                + size_of::<(String, u8, Evidence)>()
                + out.observations[effect].id.len()
                + finding::evidence_heap_bytes(&cue);
            if out.bytes.saturating_add(charge) > 4 * 1024 * 1024 {
                out.omitted += 1;
                continue;
            }
            let observation = Arc::make_mut(&mut out.observations[effect]);
            let index = observation.premises.len() as u8;
            out.cues.push((observation.id.clone(), index, cue));
            observation.premises.push(premise);
            out.bytes += charge;
        }
    }
    out.omitted += oversized;
    propositions::project(document, scene, g, &scopes, &offsets, limit, &mut out);
    Ok(out)
}

fn source_order(o: &NarrativeObservation) -> (usize, usize, &str) {
    (o.source.range.byte_start, o.source.range.byte_end, &o.id)
}

pub(super) fn analyze(
    m: &Manuscript,
    local: &[super::semantic::SceneData<'_>],
    annotations: &Annotations,
    documents: DocumentProjections<'_>,
    cache: &mut ReasoningCache,
    cancel: &dyn Fn() -> bool,
    emit: &mut dyn FnMut(super::Finding),
) -> Result<(NarrativeReading, super::Coverage)> {
    let mut reading = NarrativeReading::default();
    let selected = m.configuration.selected(RULE);
    let mut eligible = 0;
    let mut assessed = 0;
    let mut unread = 0;
    let mut bytes = 0;
    const READING_BYTES: usize = 32 * 1024 * 1024;
    let documents = if selected {
        documents
    } else {
        DocumentProjections::default()
    };
    let empty = Projected::default();
    for (scene, (data, _)) in m.scenes.iter().zip(local) {
        if cancel() {
            return Err(super::context::interrupted());
        }
        let nonempty = data.metrics().word_count > 0;
        eligible += usize::from(nonempty);
        if !selected {
            continue;
        }
        let start = reading.observations.len();
        let supplied = annotations.get(&scene.id).map_or(&[][..], Vec::as_slice);
        let before = reading.omitted_observations;
        let projected = if documents.supplied.is_some() {
            &empty
        } else {
            &data.projected
        };
        let typed = documents
            .supplied
            .map_or(&[][..], |d| d.scene_observations(&scene.id));
        let semantic = documents
            .continuity
            .map_or(&[][..], |d| d.scene_observations(&scene.id));
        reading.omitted_observations += projected.omitted;
        // Evidence the scene may hold counts as omitted, so its absence proves nothing.
        if data.graph_incomplete() && documents.supplied.is_none() {
            reading.omitted_observations += 1;
            unread += 1;
        }
        if supplied.is_empty()
            && typed.is_empty()
            && semantic.is_empty()
            && start + projected.observations.len() <= MAX_OBSERVATIONS
            && bytes + projected.bytes <= READING_BYTES
        {
            bytes += projected.bytes;
            reading
                .observations
                .extend(projected.observations.iter().cloned());
        } else {
            for observation in typed
                .iter()
                .chain(semantic)
                .chain(supplied)
                .chain(&projected.observations)
            {
                let charge = observation.heap_bytes();
                if reading.observations.len() < MAX_OBSERVATIONS && bytes + charge <= READING_BYTES
                {
                    bytes += charge;
                    reading.observations.push(Arc::clone(observation));
                } else {
                    reading.omitted_observations += 1;
                }
            }
        }
        reading.observations[start..].sort_by(|a, b| source_order(a).cmp(&source_order(b)));
        assessed += usize::from(
            nonempty
                && before == reading.omitted_observations
                && reading.observations.len() > start,
        );
    }
    if let Some(source) = documents.supplied.or(documents.continuity) {
        let ids: BTreeMap<_, _> = reading
            .observations
            .iter()
            .enumerate()
            .filter(|(_, o)| o.semantics.is_some())
            .map(|(i, o)| (o.id.as_str(), i as u32))
            .collect();
        reading.evidence_source = Some(source.source.clone());
        for (from, to, row) in documents
            .supplied
            .into_iter()
            .chain(documents.continuity)
            .flat_map(|d| &d.relations)
        {
            if reading.relations.len() >= document::MAX_RELATIONS {
                reading.omitted_relations += 1;
                continue;
            }
            if let (Some(&from), Some(&to)) = (ids.get(from.as_str()), ids.get(to.as_str())) {
                reading.relations.push(NarrativeRelation {
                    from,
                    to,
                    ..row.clone()
                });
            } else {
                reading.omitted_relations += 1;
            }
        }
    }
    let solver_started = std::time::Instant::now();
    cache.analyze(
        m,
        local,
        &mut reading,
        documents.continuity.map(|d| &d.contexts),
        cancel,
        emit,
    )?;
    if documents.supplied.is_none() {
        let cues: BTreeMap<_, _> = local
            .iter()
            .flat_map(|(data, _)| &data.projected.cues)
            .map(|(id, premise, cue)| ((id.as_str(), *premise), cue))
            .collect();
        for row in &mut reading.inferences {
            if row.kind == InferenceKind::Dependency
                && let Some(premise) = row.premise
                && let Some(observation) = reading.observations.get(row.anchor as usize)
                && let Some(cue) = cues.get(&(observation.id.as_str(), premise))
            {
                row.connective = Some((*cue).clone());
            }
        }
    }
    cache.elapsed = Some(solver_started.elapsed());
    let mut coverage =
        super::Coverage::scenes("narrative", selected, assessed, eligible, m.scenes.len());
    if !selected {
        coverage.diagnostics.push("rule_not_selected".into());
    } else if reading.omitted_observations > 0 || reading.omitted_relations > 0 {
        coverage.status = super::Status::HeuristicFallback;
        if unread > 0 {
            coverage
                .diagnostics
                .push("graph_evidence_incomplete".into());
        }
        if reading.omitted_observations > unread || reading.omitted_relations > 0 {
            coverage
                .diagnostics
                .push("narrative_candidate_limit".into());
        }
    }
    if reading.reasoning_limited {
        coverage.status = super::Status::HeuristicFallback;
        coverage
            .diagnostics
            .push("narrative_reasoning_work_limit".into());
    }
    if selected && assessed < eligible {
        coverage
            .diagnostics
            .push(if reading.observations.is_empty() {
                "no_supported_narrative_observations".into()
            } else {
                "narrative_scene_evidence_incomplete".into()
            });
    }
    Ok((reading, coverage))
}

pub(super) fn prepare_annotations(
    m: &Manuscript,
    input: &[NarrativeAnnotation],
) -> Result<Annotations> {
    if input.len() > MAX_OBSERVATIONS {
        return Err(Error::InvalidInput(
            "too many manuscript annotations".into(),
        ));
    }
    if input.is_empty() {
        return Ok(BTreeMap::new());
    }
    let mut groups = BTreeMap::<_, Vec<_>>::new();
    let mut ids = BTreeSet::new();
    for row in input {
        if !ids.insert(&row.id) {
            return Err(Error::InvalidInput(
                "duplicate manuscript annotation ID".into(),
            ));
        }
        groups.entry(&row.source.scene_id).or_default().push(row);
    }
    let mut prepared = BTreeMap::new();
    let mut bytes = 0;
    for scene in &m.scenes {
        if let Some(group) = groups.remove(&scene.id) {
            let rows = annotated(&m.document_id, scene, group.into_iter().cloned().collect())?;
            bytes += rows.iter().map(|o| o.heap_bytes()).sum::<usize>();
            if bytes > 16 * 1024 * 1024 {
                return Err(Error::InvalidInput(
                    "manuscript annotation limit exceeded".into(),
                ));
            }
            prepared.insert(scene.id.clone(), rows);
        }
    }
    if !groups.is_empty() {
        return Err(Error::InvalidInput(
            "annotation refers to an unknown scene".into(),
        ));
    }
    Ok(prepared)
}

impl NarrativeObservation {
    /// Checks everything that holds for the observation apart from the reading around it.
    pub(super) fn validate(&self, document: &str) -> Result<()> {
        let fail =
            || Error::InvalidInput("invalid narrative evidence or inference reference".into());
        if self.id.len() > 272
            || self.id.is_empty()
            || self.source.quote.len() > MAX_QUOTE
            || self.source.quote.is_empty()
            || self.premises.len() > MAX_PREMISES
        {
            return Err(fail());
        }
        super::validation::validate_quote(&self.source, document)?;
        if let Some(t) = &self.trigger {
            let r = &self.source.range;
            if t.byte_start < r.byte_start
                || t.byte_end > r.byte_end
                || t.byte_start >= t.byte_end
                || t.utf16_start < r.utf16_start
                || t.utf16_end > r.utf16_end
                || t.utf16_start >= t.utf16_end
            {
                return Err(fail());
            }
            let q = &self.source.quote;
            let a = t.byte_start - r.byte_start;
            let b = t.byte_end - r.byte_start;
            if q.get(..a).is_none_or(|v| {
                v.encode_utf16().count() != (t.utf16_start - r.utf16_start) as usize
            }) || q
                .get(a..b)
                .is_none_or(|v| v.encode_utf16().count() != (t.utf16_end - t.utf16_start) as usize)
            {
                return Err(fail());
            }
        }
        self.fact.validate()?;
        match (&self.semantics, self.origin) {
            (Some(s), ObservationOrigin::Document) => {
                s.validate(&self.fact, self.interval.as_ref())?
            }
            (None, ObservationOrigin::Author | ObservationOrigin::NarrativeGraph) => {}
            _ => return Err(fail()),
        }
        for need in &self.premises {
            need.fact.validate()?;
        }
        if let Some(t) = &self.interval {
            t.validate()?;
        }
        Ok(())
    }
}

impl NarrativeReading {
    /// Checks how the reading fits together. Its observations are validated on their own.
    pub(super) fn validate(&self, document: &str, positions: &BTreeMap<&str, usize>) -> Result<()> {
        let fail =
            || Error::InvalidInput("invalid narrative evidence or inference reference".into());
        let n = self.observations.len();
        if n > MAX_OBSERVATIONS
            || self.relations.len() > document::MAX_RELATIONS
            || self.inferences.len()
                > n.saturating_mul(2 * MAX_PREMISES + 12) + self.relations.len()
            || self.progression.len() > positions.len()
        {
            return Err(fail());
        }
        if let Some(source) = &self.evidence_source {
            let mut ordered = vec![""; positions.len()];
            for (&id, &index) in positions {
                ordered[index] = id;
            }
            source.validate(ordered.into_iter())?;
        } else if !self.relations.is_empty() || self.omitted_relations != 0 {
            return Err(fail());
        }
        let mut ids = HashSet::with_capacity(n);
        let mut last = None;
        for o in &self.observations {
            let Some(&scene) = positions.get(o.source.scene_id.as_str()) else {
                return Err(super::validation::foreign_evidence());
            };
            if !ids.insert(&o.id) || o.semantics.is_some() && self.evidence_source.is_none() {
                return Err(fail());
            }
            let point = (scene, o.source.range.byte_start, o.source.range.byte_end);
            if last.is_some_and(|p| p > point) {
                return Err(fail());
            }
            last = Some(point);
        }
        let mut relation_ids = BTreeSet::new();
        for r in &self.relations {
            validate_id(&r.id)?;
            super::validation::validate_evidence(&r.cue, document, positions)?;
            if !relation_ids.insert(&r.id)
                || r.from == r.to
                || r.cue.quote.is_empty()
                || r.cue.quote.len() > MAX_QUOTE
                || [r.from, r.to].into_iter().any(|i| {
                    self.observations
                        .get(i as usize)
                        .is_none_or(|o| o.semantics.is_none())
                })
            {
                return Err(fail());
            }
            if r.kind == NarrativeRelationKind::Alternative {
                let a = &self.observations[r.from as usize].source;
                let b = &self.observations[r.to as usize].source;
                if a.scene_id != b.scene_id
                    || a.range != b.range
                    || a.quote != b.quote
                    || r.cue.scene_id != a.scene_id
                    || r.cue.range.byte_start < a.range.byte_start
                    || r.cue.range.byte_end > a.range.byte_end
                {
                    return Err(fail());
                }
            }
        }
        for row in &self.inferences {
            let o = self
                .observations
                .get(row.anchor as usize)
                .ok_or_else(fail)?;
            if let Some(e) = &row.connective {
                super::validation::validate_evidence(e, document, positions)?;
            }
            if row.explanation.len() > MAX_EXPLANATION_BYTES
                || row.support.len() + row.conflict.len() > 64
                || row.support_groups.first() == Some(&0)
                || row.support_groups.windows(2).any(|w| w[0] >= w[1])
                || row
                    .support_groups
                    .last()
                    .is_some_and(|&end| usize::from(end) > row.support.len())
                || row
                    .premise
                    .is_some_and(|p| usize::from(p) >= o.premises.len())
                || row
                    .support
                    .iter()
                    .chain(&row.conflict)
                    .any(|&i| i as usize >= n || i == row.anchor)
                || (row.kind == InferenceKind::Dependency
                    && row.premise.is_none()
                    && row.relation.is_none())
                || row.relation.is_some_and(|i| {
                    self.relations.get(i as usize).is_none_or(|r| {
                        r.to != row.anchor || Some(&r.cue) != row.connective.as_ref()
                    })
                })
                || row.proofs.len() > typed::ALTERNATIVES
                || row.counterproofs.len() > typed::ALTERNATIVES
                || row.proofs.iter().chain(&row.counterproofs).any(|p| {
                    let len = p.observations.len() + p.relations.len();
                    o.semantics.is_none()
                        || len == 0
                        || len > order::PROOF_LIMIT
                        || !p.observations.windows(2).all(|w| w[0] < w[1])
                        || !p.relations.windows(2).all(|w| w[0] < w[1])
                        || p.observations
                            .iter()
                            .any(|&i| i as usize >= n || i == row.anchor)
                        || p.relations
                            .iter()
                            .any(|&i| i as usize >= self.relations.len())
                })
            {
                return Err(fail());
            }
            if row.kind.reader_signal()
                && (!o.reader_visible
                    || row.relation.is_some()
                    || !row.proofs.is_empty()
                    || !row.counterproofs.is_empty()
                    || row
                        .support
                        .iter()
                        .chain(&row.conflict)
                        .any(|&i| i >= row.anchor || !self.observations[i as usize].reader_visible))
            {
                return Err(fail());
            }
        }
        for (s, indices) in &self.progression {
            if !positions.contains_key(s.as_str())
                || indices.len() > n
                || !indices.windows(2).all(|w| w[0] < w[1])
                || indices.iter().any(|&i| {
                    self.observations
                        .get(i as usize)
                        .is_none_or(|o| &o.source.scene_id != s)
                })
            {
                return Err(fail());
            }
        }
        Ok(())
    }
}

impl InferenceKind {
    fn reader_signal(self) -> bool {
        matches!(
            self,
            Self::Disclosure
                | Self::Anticipation
                | Self::Curiosity
                | Self::Suspense
                | Self::Surprise
                | Self::InformationAsymmetry
                | Self::Testimony
                | Self::Retrospective
        )
    }
}

#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReaderSignal {
    pub kind: InferenceKind,
    pub status: SupportStatus,
    pub passage: Evidence,
    pub antecedents: Vec<Evidence>,
    pub explanation: String,
}

impl super::Report {
    pub fn reader_through(&self, scene_id: &str) -> Result<Vec<ReaderSignal>> {
        let end = self
            .scene_ids
            .iter()
            .position(|id| id == scene_id)
            .ok_or_else(|| Error::InvalidInput("unknown reader prefix scene".into()))?;
        let reading = self
            .narrative
            .as_ref()
            .ok_or_else(|| Error::InvalidInput("narrative analysis is unavailable".into()))?;
        let prefix: BTreeSet<_> = self.scene_ids[..=end].iter().collect();
        let mut signals = Vec::new();
        for row in reading.inferences.iter().filter(|r| r.kind.reader_signal()) {
            let anchor = reading
                .observations
                .get(row.anchor as usize)
                .ok_or_else(|| Error::InvalidInput("invalid reader signal".into()))?;
            if !prefix.contains(&anchor.source.scene_id) || !anchor.reader_visible {
                continue;
            }
            let mut antecedents = Vec::new();
            for &i in row.support.iter().chain(&row.conflict) {
                let source = reading
                    .observations
                    .get(i as usize)
                    .filter(|o| {
                        i < row.anchor && o.reader_visible && prefix.contains(&o.source.scene_id)
                    })
                    .ok_or_else(|| {
                        Error::InvalidInput("invalid reader signal antecedent".into())
                    })?;
                antecedents.push(source.source.clone());
            }
            signals.push(ReaderSignal {
                kind: row.kind,
                status: row.status,
                passage: anchor.source.clone(),
                antecedents,
                explanation: row.explanation.clone(),
            });
        }
        Ok(signals)
    }
}

fn proposition(content: &str) -> (String, bool) {
    let words = content
        .trim()
        .trim_end_matches(['.', '!', '?'])
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    // Only negate a single, unqualified locative complement. Other scopes retain their literal identity.
    static NEGATIVE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"^((?:(?:the|a|an) )?[\p{L}-]+(?: [\p{L}-]+){0,2} (?:is|was|are|were)) not ((?:in|inside|at|on|under|behind) (?:the |a |an )?[\p{L}-]+)$").expect("locative proposition")
    });
    if let Some(c) = NEGATIVE.captures(&words)
        && !words.split_whitespace().any(|w| {
            matches!(
                w,
                "no" | "nobody" | "nothing" | "neither" | "if" | "whether"
            )
        })
    {
        return (format!("{} {}", &c[1], &c[2]), false);
    }
    (words, true)
}

#[cfg(test)]
mod tests {
    use super::proposition;

    #[test]
    fn proposition_negates_only_a_single_unqualified_locative_complement() {
        let cases = [
            // negated locative: the negation is lifted into the polarity flag
            (
                "The key was not in the drawer.",
                ("the key was in the drawer", false),
            ),
            ("Marsh is not at the gate!", ("marsh is at the gate", false)),
            // case and whitespace are normalised
            (
                "  THE  KEY\twas NOT in the DRAWER ?",
                ("the key was in the drawer", false),
            ),
            // subject of three words is negated, four words keep their literal form
            (
                "The old man was not in the barn.",
                ("the old man was in the barn", false),
            ),
            (
                "The very old tired man was not in the barn.",
                ("the very old tired man was not in the barn", true),
            ),
            // exclusions: if, whether, no and other quantifier words
            (
                "If the key was not in the drawer.",
                ("if the key was not in the drawer", true),
            ),
            (
                "Whether the key was not in the drawer.",
                ("whether the key was not in the drawer", true),
            ),
            (
                "Nobody was not in the house.",
                ("nobody was not in the house", true),
            ),
            // other prepositions and longer complements stay literal
            (
                "The key was not near the gate.",
                ("the key was not near the gate", true),
            ),
            (
                "The key was not in the old drawer.",
                ("the key was not in the old drawer", true),
            ),
            // an affirmative sentence is unchanged apart from normalisation
            (
                "The key was in the drawer.",
                ("the key was in the drawer", true),
            ),
        ];
        for (input, (text, positive)) in cases {
            assert_eq!(proposition(input), (text.to_string(), positive), "{input}");
        }
    }
}

#[cfg(test)]
mod graph_upgrade_tests {
    use super::*;

    fn scene_projection(scene: &Scene, graph: &DocumentAnalysis) -> Result<Projected> {
        crate::manuscript::graph_document::with_claims(graph, &scene.text, &[], |claims| {
            project("doc", scene, Some(graph), 100, claims)
        })
    }

    #[test]
    fn a_state_holder_needs_unambiguous_mention_evidence_at_the_argument_span() {
        use narrative_graph::{CharacterMention, MentionKind, SemanticRole};
        let first = Scene::new("first", "Nora was quiet.");
        let last = Scene::new("last", "She changed from quiet to restless.");
        let initial = narrative_graph::analyze_document(&first.text, &Default::default()).unwrap();
        let observed = scene_projection(&first, &initial).unwrap();
        let mut graph = narrative_graph::analyze_document(&last.text, &Default::default()).unwrap();
        let mention = CharacterMention {
            span: [0, 3],
            id: "nora".into(),
            kind: MentionKind::Pronoun,
            confidence: Some(0.95),
        };
        let matches = |graph: &DocumentAnalysis| {
            let projected = scene_projection(&last, graph).unwrap();
            projected
                .observations
                .iter()
                .flat_map(|o| &o.premises)
                .any(|need| need.fact == observed.observations[0].fact)
        };
        assert!(!matches(&graph));
        graph.mentions.push(mention.clone());
        assert!(matches(&graph));
        graph.mentions.push(CharacterMention {
            id: "jane".into(),
            ..mention.clone()
        });
        assert!(!matches(&graph));
        graph.mentions.pop();
        let subject = graph.propositions[0]
            .arguments
            .iter_mut()
            .find(|a| a.role == SemanticRole::Subject)
            .unwrap();
        subject.entity = Some("nora".into());
        for (confidence, supported) in [(0.849, false), (0.85, true), (0.851, true)] {
            graph.mentions[0].confidence = Some(confidence);
            assert_eq!(matches(&graph), supported);
        }
    }

    #[test]
    fn explicit_state_replacement_withdraws_the_old_value_until_restored() {
        use crate::manuscript::AnalysisContext;
        use SupportStatus::*;

        let mut manuscript = Manuscript {
            document_id: "restoration".into(),
            scenes: vec![
                Scene::new("before", "Nora was quiet in 1990."),
                Scene::new("turn", "Nora changed from quiet to restless in 1991."),
                Scene::new("return", "Nora changed from restless to quiet in 1992."),
                Scene::new("later", "Nora changed from quiet to angry in 1993."),
            ],
            known_characters: vec![],
            configuration: Default::default(),
        };
        let mut context = AnalysisContext::default();
        for (text, expected, witness) in [
            (
                "Nora changed from restless to quiet in 1992.",
                Established,
                "return",
            ),
            ("Rain fell.", Contradicted, "turn"),
            (
                "Nora changed from restless to quiet in 1992.",
                Established,
                "return",
            ),
        ] {
            manuscript.scenes[2].text = text.into();
            let reading = context.analyze(&manuscript).unwrap().narrative.unwrap();
            let row = reading
                .inferences
                .iter()
                .find(|r| {
                    r.kind == InferenceKind::Dependency
                        && reading.observations[r.anchor as usize].source.scene_id == "later"
                })
                .unwrap();
            assert_eq!(row.status, expected);
            let evidence = if expected == Established {
                &row.support
            } else {
                &row.conflict
            };
            assert_eq!(evidence.len(), 1);
            assert_eq!(
                reading.observations[evidence[0] as usize].source.scene_id,
                witness
            );
        }
    }

    #[test]
    fn dated_states_follow_story_time_across_scenes_and_edits() {
        use crate::manuscript::AnalysisContext;
        use SupportStatus::*;

        let mut m = Manuscript {
            document_id: "flashback".into(),
            scenes: vec![
                Scene::new("change", "Nora changed from quiet to restless in 1991."),
                Scene::new("prior", "Nora was quiet in 1990."),
            ],
            known_characters: vec![],
            configuration: Default::default(),
        };
        let mut context = AnalysisContext::default();
        for (text, expected) in [
            ("In 1990, Nora was quiet.", Established),
            ("Nora was quiet in 1990.", Established),
            ("Nora was quiet in 1991.", Unknown),
            ("Nora was quiet in 1992.", Unsupported),
            ("Nora was not quiet in 1990.", Contradicted),
            ("Nora was quiet.", Unknown),
            ("Robin was quiet in 1990.", Unsupported),
            ("Nora was quiet in 1990.", Established),
        ] {
            m.scenes[1].text = text.into();
            let reading = context.analyze(&m).unwrap().narrative.unwrap();
            let dependency = reading
                .inferences
                .iter()
                .find(|r| r.kind == InferenceKind::Dependency)
                .unwrap();
            assert_eq!(dependency.status, expected, "{text}");
            assert_eq!(
                dependency.support.len(),
                usize::from(expected == Established)
            );
            if expected == Established {
                assert_eq!(
                    reading.observations[dependency.support[0] as usize]
                        .source
                        .scene_id,
                    "prior"
                );
            }
        }
    }

    #[test]
    fn a_change_with_only_a_patient_uses_the_same_state_as_a_subject() {
        use narrative_graph::{PropositionKind, SemanticRole};
        let scene = Scene::new("change", "Nora changed from quiet to restless.");
        let mut graph =
            narrative_graph::analyze_document(&scene.text, &Default::default()).unwrap();
        let change = graph
            .propositions
            .iter_mut()
            .find(|p| p.kind == PropositionKind::StateChange)
            .unwrap();
        let holder = change
            .arguments
            .iter_mut()
            .find(|a| a.role == SemanticRole::Subject)
            .unwrap();
        holder.role = SemanticRole::Patient;
        let initial = Scene::new("start", "Nora was quiet.");
        let before = narrative_graph::analyze_document(&initial.text, &Default::default()).unwrap();
        let source = scene_projection(&initial, &before).unwrap();
        let transition = scene_projection(&scene, &graph).unwrap();
        let prior = &transition.observations[0].premises[0].fact;
        assert_eq!(prior, &source.observations[0].fact);
        assert_ne!(prior.thread, transition.observations[1].fact.thread);
    }

    #[test]
    fn uncertain_speaker_does_not_become_named_testimony() {
        let scene = Scene::new("s0", "Alice said, \"Robert is Alice's brother.\"");
        let mut graph =
            narrative_graph::analyze_document(&scene.text, &Default::default()).unwrap();
        assert!(!graph.dialogue.lines.is_empty());
        for (confidence, expected) in [
            (None, true),
            (Some(0.84), false),
            (Some(0.85), true),
            (Some(0.86), true),
        ] {
            graph.dialogue.lines[0].confidence = confidence;
            let tell = scene_projection(&scene, &graph)
                .unwrap()
                .observations
                .iter()
                .any(|o| o.fact.role == NarrativeRole::Tell);
            assert_eq!(tell, expected, "speaker confidence: {confidence:?}");
        }
    }

    #[test]
    fn reported_and_possible_relationships_do_not_become_world_relationships() {
        let scene = Scene::new("s0", "Robert married Alice.");
        let mut graph =
            narrative_graph::analyze_document(&scene.text, &Default::default()).unwrap();
        assert!(
            graph
                .timeline
                .iter()
                .any(|f| f.state == Some(RelationshipState::Married))
        );
        let roles = |g: &DocumentAnalysis| {
            scene_projection(&scene, g)
                .unwrap()
                .observations
                .iter()
                .map(|o| o.fact.role)
                .collect::<Vec<_>>()
        };
        assert!(roles(&graph).contains(&NarrativeRole::Relationship));

        for fact in &mut graph.timeline {
            fact.factuality = Factuality::Embedded;
        }
        assert!(!roles(&graph).contains(&NarrativeRole::Relationship));
        assert!(!roles(&graph).contains(&NarrativeRole::Tell));

        for fact in &mut graph.timeline {
            fact.factuality = Factuality::Reported;
            fact.speaker = Some("alice".into());
        }
        assert!(roles(&graph).contains(&NarrativeRole::Tell));
        assert!(!roles(&graph).contains(&NarrativeRole::Relationship));

        for fact in &mut graph.timeline {
            fact.speaker = None;
        }
        assert!(!roles(&graph).contains(&NarrativeRole::Tell));

        for fact in &mut graph.timeline {
            fact.modality = Modality::Possible;
            fact.speaker = Some("alice".into());
        }
        assert!(!roles(&graph).contains(&NarrativeRole::Tell));
    }

    #[test]
    fn embedded_event_does_not_gain_a_world_event_role() {
        let scene = Scene::new("s0", "Robert died.");
        let mut graph =
            narrative_graph::analyze_document(&scene.text, &Default::default()).unwrap();
        assert!(!graph.events.is_empty());
        assert!(graph.propositions.iter().any(|p| {
            p.predicate[0] < graph.events[0].trigger[1]
                && graph.events[0].trigger[0] < p.predicate[1]
        }));
        assert!(
            scene_projection(&scene, &graph)
                .unwrap()
                .observations
                .iter()
                .any(|o| o.fact.role == NarrativeRole::Event)
        );
        for proposition in &mut graph.propositions {
            proposition.factuality = Factuality::Embedded;
        }
        assert!(
            !scene_projection(&scene, &graph)
                .unwrap()
                .observations
                .iter()
                .any(|o| o.fact.role == NarrativeRole::Event)
        );
    }

    #[test]
    fn explicit_graph_cause_requires_two_supported_actual_observations() {
        let scene = Scene::new("s0", "Alice went to London, so Robert went to Paris.");
        let mut graph =
            narrative_graph::analyze_document(&scene.text, &Default::default()).unwrap();
        assert!(
            graph
                .proposition_links
                .iter()
                .any(|l| l.kind == PropositionLinkKind::Cause)
        );
        let projected = scene_projection(&scene, &graph).unwrap();
        assert!(projected.observations.iter().any(|o| {
            o.premises
                .iter()
                .any(|p| p.relation == DependencyKind::ExplicitCause)
        }));
        assert!(projected.cues.iter().any(|(_, _, cue)| cue.quote == "so"));
        graph
            .propositions
            .iter_mut()
            .for_each(|p| p.modality = Modality::Possible);
        let projected = scene_projection(&scene, &graph).unwrap();
        assert!(!projected.observations.iter().any(|o| {
            o.premises
                .iter()
                .any(|p| p.relation == DependencyKind::ExplicitCause)
        }));
    }
}
