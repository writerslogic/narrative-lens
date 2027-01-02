use super::SceneMeasurements;
use super::{Error, Intention, Result, Scene, SceneMetrics, TextRange};
use narrative_graph::ReadGap;
use narrative_graph::{DialogueLine, DocumentAnalysis, FactOccurrence, Factuality, Modality};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

pub use bluepencil::stats::readability::Readability as BluePencilReadability;

pub(super) fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes
        .iter()
        .fold(String::with_capacity(bytes.len() * 2), |mut hex, byte| {
            write!(hex, "{byte:02x}").expect("write digest to string");
            hex
        })
}

pub(super) fn supported_identity<T: Into<f64>>(confidence: Option<T>) -> bool {
    confidence.is_none_or(|p| p.into() >= 0.85)
}

pub(super) fn world_fact(f: &narrative_graph::FactOccurrence) -> bool {
    f.factuality == narrative_graph::Factuality::Asserted
        && f.modality == narrative_graph::Modality::Actual
        && f.speaker.is_none()
}

pub(super) fn world_event(
    graph: &DocumentAnalysis,
    event: &narrative_graph::EventCandidate,
) -> bool {
    let mut propositions = graph.propositions.iter().filter(|p| {
        p.span[0] <= event.span[0]
            && event.trigger[0] < p.predicate[1]
            && p.predicate[0] < event.trigger[1]
    });
    propositions.next().is_none_or(|first| {
        std::iter::once(first).chain(propositions).all(|p| {
            p.factuality == narrative_graph::Factuality::Asserted
                && p.modality == narrative_graph::Modality::Actual
                && p.polarity == narrative_graph::Polarity::Asserted
                && p.speaker.is_none()
                && p.utterance.is_none()
        })
    })
}

pub use narrative_graph::DocumentAnalysis as NarrativeGraphAnalysis;

#[derive(Debug, Default)]
pub struct UpstreamScene {
    pub narrative: Option<Arc<NarrativeGraphAnalysis>>,
    pub readability: Option<BluePencilReadability>,
}

/// What a patch does to one upstream input.
#[derive(Debug, Clone, Default)]
pub enum UpstreamChange<T> {
    #[default]
    Keep,
    Set(T),
    Clear,
}

impl<T> UpstreamChange<T> {
    fn resolve(self, current: Option<T>) -> Option<T> {
        match self {
            Self::Keep => current,
            Self::Set(value) => Some(value),
            Self::Clear => None,
        }
    }
}

/// What a supplied input was read from and how.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(
    feature = "node-api",
    derive(Serialize, Deserialize),
    serde(deny_unknown_fields, rename_all = "camelCase")
)]
pub struct EvidenceSource {
    /// Lowercase hexadecimal SHA-256 digest of the exact scene text that was read.
    pub sha256: String,
    /// The engine, version and settings that produced the input.
    pub method: String,
    /// Ordered scene ranges the reading did not cover. Empty for a complete reading.
    #[cfg_attr(feature = "node-api", serde(default))]
    pub gaps: Vec<ReadGap>,
}

impl EvidenceSource {
    pub const GRAPH: &'static str = "narrative-graph@0.12.4";
    pub const MEASUREMENTS: &'static str = "bluepencil@0.11.2/lens";

    pub fn digest(text: &str) -> String {
        use sha2::{Digest, Sha256};
        hex(&Sha256::digest(text))
    }

    fn validate(&self, digest: &str, producer: &str) -> Result<()> {
        super::config::validate_id(&self.method)?;
        if !self.matches_method(producer) {
            return Err(Error::InvalidInput(
                "upstream evidence method mismatch".into(),
            ));
        }
        if self.sha256 != digest {
            return Err(Error::InvalidInput(
                "upstream evidence was read from different scene text".into(),
            ));
        }
        Ok(())
    }

    pub(super) fn matches_method(&self, producer: &str) -> bool {
        self.method.strip_prefix(producer).is_some_and(|suffix| {
            suffix.is_empty()
                || suffix
                    .strip_prefix(':')
                    .is_some_and(|key| !key.trim().is_empty())
        })
    }

    fn heap_bytes(&self) -> usize {
        self.sha256.capacity() + self.method.capacity() + vec_bytes(&self.gaps)
    }
}

/// Settings and sources for the two independent scene reads. Append a unique suffix
/// to the method when external feedback or producer settings change.
#[derive(Debug)]
pub struct InputRequest {
    pub text_revision: u32,
    pub narrative_source: EvidenceSource,
    pub readability_source: EvidenceSource,
    pub measurements: bluepencil::engine::MeasurementRequest,
    pub grammar: Option<bluepencil::analysis::grammar::GrammarRequest>,
}

/// Changes to a scene's upstream inputs, each independent of the other. A source describes the
/// input set beside it.
#[derive(Debug, Clone, Default)]
pub struct UpstreamPatch {
    pub narrative: UpstreamChange<Arc<NarrativeGraphAnalysis>>,
    pub narrative_source: Option<EvidenceSource>,
    pub readability: UpstreamChange<BluePencilReadability>,
    /// Full BluePencil product in place of a score alone. Both use readability_source.
    pub measurements: UpstreamChange<Arc<SceneMeasurements>>,
    pub readability_source: Option<EvidenceSource>,
}

impl UpstreamPatch {
    pub(super) fn apply(
        self,
        current: &UpstreamScene,
        sources: &UpstreamSources,
    ) -> Result<(UpstreamScene, UpstreamSources)> {
        fn source<T>(
            change: &UpstreamChange<T>,
            supplied: Option<EvidenceSource>,
            current: &Option<EvidenceSource>,
        ) -> Result<Option<EvidenceSource>> {
            match change {
                UpstreamChange::Set(_) => Ok(supplied),
                _ if supplied.is_some() => Err(Error::InvalidInput(
                    "an upstream source needs the input it describes".into(),
                )),
                UpstreamChange::Keep => Ok(current.clone()),
                UpstreamChange::Clear => Ok(None),
            }
        }
        let (readability, measurements, readability_source) =
            match (self.readability, self.measurements) {
                (UpstreamChange::Keep, UpstreamChange::Keep) => (
                    current.readability,
                    sources.measurements.clone(),
                    source(
                        &UpstreamChange::<()>::Keep,
                        self.readability_source,
                        &sources.readability,
                    )?,
                ),
                (change, UpstreamChange::Keep) => {
                    let key = source(&change, self.readability_source, &sources.readability)?;
                    (change.resolve(None), None, key)
                }
                (UpstreamChange::Keep, change) => {
                    let key = source(&change, self.readability_source, &sources.readability)?;
                    let measurements = change.resolve(None);
                    (
                        measurements.as_ref().and_then(|m| m.scores),
                        measurements,
                        key,
                    )
                }
                _ => {
                    return Err(Error::InvalidInput(
                        "supply only one measurement format".into(),
                    ));
                }
            };
        let sources = UpstreamSources {
            narrative: source(&self.narrative, self.narrative_source, &sources.narrative)?,
            readability: readability_source,
            measurements,
        };
        let scene = UpstreamScene {
            narrative: self.narrative.resolve(current.narrative.clone()),
            readability,
        };
        Ok((scene, sources))
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct UpstreamSources {
    pub narrative: Option<EvidenceSource>,
    pub readability: Option<EvidenceSource>,
    pub measurements: Option<Arc<SceneMeasurements>>,
}

impl UpstreamSources {
    pub fn validate(
        &self,
        inputs: &UpstreamScene,
        text: &str,
        digest: &str,
        hosted: bool,
        methods: (&str, Option<&str>),
    ) -> Result<usize> {
        if hosted
            && (inputs.narrative.is_some() && self.narrative.is_none()
                || (inputs.readability.is_some() || self.measurements.is_some())
                    && self.readability.is_none())
        {
            return Err(Error::InvalidInput(
                "a hosted session requires the source of each upstream input".into(),
            ));
        }
        if let (Some(source), Some(method)) = (&self.readability, methods.1) {
            source.validate(digest, method)?;
            if !source.gaps.is_empty() {
                return Err(Error::InvalidInput(
                    "measurements must cover the whole scene".into(),
                ));
            }
        }
        if let Some(source) = &self.narrative {
            source.validate(digest, methods.0)?;
            if !source.gaps.is_empty() {
                return ReadGap::validate_partial(text, &source.gaps)
                    .map_err(|_| Error::InvalidInput("invalid upstream coverage gaps".into()));
            }
        }
        Ok(text.len())
    }
    pub fn narrative_gaps(&self) -> &[ReadGap] {
        self.narrative.as_ref().map_or(&[], |source| &source.gaps)
    }

    pub fn heap_bytes(&self) -> usize {
        [&self.narrative, &self.readability]
            .into_iter()
            .flatten()
            .map(EvidenceSource::heap_bytes)
            .sum::<usize>()
            + self
                .measurements
                .as_ref()
                .map_or(0, |m| m.retained_bytes(None))
    }
}

/// The evidence available to one scene's analysis.
#[derive(Clone, Copy)]
pub(super) struct SceneEvidence<'a> {
    pub upstream: &'a UpstreamScene,
    /// The caller owns every reading, so a missing one is reported and never replaced.
    pub hosted: bool,
    /// The supplied Graph reading has gaps.
    pub partial: bool,
    pub measurements: Option<&'a Arc<SceneMeasurements>>,
    pub cancellation: Option<&'a super::Cancellation>,
}

impl<'a> From<&'a UpstreamScene> for SceneEvidence<'a> {
    fn from(upstream: &'a UpstreamScene) -> Self {
        Self {
            upstream,
            hosted: false,
            partial: false,
            measurements: None,
            cancellation: None,
        }
    }
}

/// Where one of a scene's inputs stands at the session's revision.
#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum InputStatus {
    /// The caller supplied it.
    Supplied,
    /// This session read it from the text.
    Computed,
    /// A later step reads it from the text.
    Pending,
    /// The selected rules need it and the caller of this hosted session has not supplied it.
    Missing,
    /// No selected rule needs it.
    Unused,
}

#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(
    feature = "node-api",
    derive(Serialize),
    serde(rename_all = "camelCase")
)]
pub struct SceneInput<'a> {
    pub status: InputStatus,
    pub source: Option<&'a EvidenceSource>,
}

/// The inputs behind a scene's analysis. Local findings use the measurements, and the global
/// stage also uses the Graph evidence.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(
    feature = "node-api",
    derive(Serialize),
    serde(rename_all = "camelCase")
)]
pub struct SceneInputs<'a> {
    pub revision: u32,
    pub text_revision: u32,
    pub evidence_revision: u32,
    /// The last stage completed at this revision.
    pub stage: super::AnalysisPriority,
    pub narrative: SceneInput<'a>,
    pub readability: SceneInput<'a>,
    pub grammar: SceneInput<'a>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SceneKey(pub(crate) u32);

impl SceneKey {
    pub fn get(self) -> u32 {
        self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SceneVersion {
    pub key: SceneKey,
    pub text_revision: u32,
    pub evidence_revision: u32,
}

pub struct NarrativeScene<'a> {
    pub version: SceneVersion,
    pub discourse_index: usize,
    pub scene: &'a Scene,
    pub upstream: Option<&'a NarrativeGraphAnalysis>,
    pub metrics: Option<&'a SceneMetrics>,
    pub(super) reading: Option<&'a super::context::Intermediate>,
    pub(crate) events: &'a [super::continuity::Event],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Transition<'a> {
    Location(&'a str),
    Constrain,
    Release,
    Attribute(&'a str),
    ObjectLocation { object: &'a str, location: &'a str },
    ObjectTransfer(&'a str),
}

pub struct TransitionEvidence<'a> {
    pub index: u32,
    pub actor: &'a str,
    pub transition: Transition<'a>,
    pub range: &'a TextRange,
    pub source: &'a str,
}

impl<'a> NarrativeScene<'a> {
    pub fn voice_evidence(&self) -> &'a [narrative_graph::VoiceEvidence] {
        self.upstream.map_or(&[], |graph| &graph.story.voices)
    }

    pub fn explicit_transitions(&self) -> impl Iterator<Item = TransitionEvidence<'_>> {
        use super::continuity::EventKind;
        self.events
            .iter()
            .enumerate()
            .map(|(index, e)| TransitionEvidence {
                index: index as u32,
                actor: &e.character,
                transition: match &e.kind {
                    EventKind::Location(place) => Transition::Location(place),
                    EventKind::Lock => Transition::Constrain,
                    EventKind::Release => Transition::Release,
                    EventKind::Attribute(value) => Transition::Attribute(value),
                    EventKind::Object(object, location) => {
                        Transition::ObjectLocation { object, location }
                    }
                    EventKind::ObjectTransfer(object) => Transition::ObjectTransfer(object),
                },
                range: e.range.as_ref().expect("explicit event coordinates"),
                source: &self.scene.text[e.start..e.end],
            })
    }

    pub fn intentions(&self) -> &[Intention] {
        &self.scene.intentions
    }
}

/// Finds the dialogue line covering a span. Graph reports a quotation inside
/// a speech as its own line, so line ends are ordered only across the outer
/// lines; a nested line always lies inside the outer line before it.
pub(super) struct Quotations<'a> {
    lines: &'a [DialogueLine],
    outer: Vec<usize>,
}

impl<'a> Quotations<'a> {
    /// `lines` must be ordered by start, as [`validate_graph`] checks.
    pub(super) fn new(lines: &'a [DialogueLine]) -> Self {
        let mut end = 0;
        let mut outer = Vec::new();
        for (index, line) in lines.iter().enumerate() {
            if outer.is_empty() || line.span[1] > end {
                end = line.span[1];
                outer.push(index);
            }
        }
        Self { lines, outer }
    }

    /// The innermost line that overlaps `span`.
    pub(super) fn find(&self, span: [usize; 2]) -> Option<&'a DialogueLine> {
        let overlaps = |line: &&DialogueLine| line.span[0] < span[1] && span[0] < line.span[1];
        let at = self
            .outer
            .partition_point(|&i| self.lines[i].span[1] <= span[0]);
        let first = *self.outer.get(at)?;
        let next = self.outer.get(at + 1).map_or(self.lines.len(), |&i| i);
        let outer = Some(&self.lines[first]).filter(overlaps)?;
        self.lines[first + 1..next]
            .iter()
            .rev()
            .find(overlaps)
            .or(Some(outer))
    }
}

/// Whether the story states the fact, by its narration or, when `spoken`, by a character. The
/// timeline also lists what a character only thinks, wishes or calls possible.
pub(super) fn stated(fact: &FactOccurrence, spoken: bool) -> bool {
    (fact.factuality == Factuality::Asserted || spoken && fact.factuality == Factuality::Reported)
        && !matches!(
            fact.modality,
            Modality::Possible | Modality::Conditional | Modality::Intended
        )
}

pub(super) fn validate_graph(g: &DocumentAnalysis, text: &str) -> Result<usize> {
    use narrative_graph::{AggregateTriple, TripleCandidate};
    g.validate_ranges(text).map_err(|_| {
        Error::InvalidInput("invalid upstream narrative coordinates or confidence".into())
    })?;
    let triple = |c: &TripleCandidate| {
        c.subject.capacity() + c.relation.capacity() + c.object.capacity() + c.rule.capacity()
    };
    let aggregate = |a: &AggregateTriple| {
        a.subject.capacity()
            + a.relation.capacity()
            + a.object.capacity()
            + vec_bytes(&a.spans)
            + strings(&a.rules)
    };
    let mut bytes = size_of::<DocumentAnalysis>()
        + 64
        + vec_bytes(&g.analysis.candidates)
        + vec_bytes(&g.analysis.aggregates)
        + vec_bytes(&g.analysis.conflicts)
        + vec_bytes(&g.characters)
        + vec_bytes(&g.mentions)
        + vec_bytes(&g.timeline)
        + vec_bytes(&g.events)
        + vec_bytes(&g.knowledge)
        + vec_bytes(&g.dialogue.lines)
        + vec_bytes(&g.dialogue.responses)
        + vec_bytes(&g.locks)
        + vec_bytes(&g.transfers)
        + vec_bytes(&g.attributes)
        + vec_bytes(&g.propositions)
        + vec_bytes(&g.proposition_links)
        + g.story.retained_bytes();
    for c in &g.analysis.candidates {
        bytes += triple(c);
    }
    for a in &g.analysis.aggregates {
        bytes += aggregate(a);
    }
    for c in &g.analysis.conflicts {
        bytes += aggregate(&c.left) + aggregate(&c.right);
    }
    for character in &g.characters {
        bytes +=
            character.id.capacity() + strings(&character.aliases) + vec_bytes(&character.family);
        bytes += character
            .family
            .iter()
            .map(|f| f.role.capacity() + f.relative.capacity())
            .sum::<usize>();
    }
    let mut previous = 0;
    for m in &g.mentions {
        if m.span[0] < previous {
            return Err(Error::InvalidInput(
                "upstream mentions are out of order".into(),
            ));
        }
        previous = m.span[0];
        bytes += m.id.capacity();
    }
    for f in &g.timeline {
        bytes += triple(&f.candidate) + optional(&f.speaker);
    }
    for e in &g.events {
        bytes += e.actor.capacity() + optional(&e.target) + optional(&e.location);
    }
    for k in &g.knowledge {
        bytes += k.actor.capacity() + optional(&k.recipient) + optional(&k.topic);
    }
    for l in &g.dialogue.lines {
        bytes += optional(&l.speaker)
            + optional(&l.listener)
            + vec_bytes(&l.spoken_spans)
            + vec_bytes(&l.possible_speakers)
            + l.possible_speakers
                .iter()
                .map(|p| p.speaker.capacity())
                .sum::<usize>();
    }
    for p in &g.propositions {
        bytes += vec_bytes(&p.arguments)
            + vec_bytes(&p.qualifiers)
            + optional(&p.speaker)
            + optional(&p.listener)
            + p.arguments
                .iter()
                .map(|a| optional(&a.entity))
                .sum::<usize>();
    }
    for response in &g.dialogue.responses {
        if let Some(argument) = &response.argument {
            bytes += optional(&argument.entity);
        }
    }
    for lock in &g.locks {
        bytes += optional(&lock.actor) + lock.object.capacity();
    }
    for transfer in &g.transfers {
        bytes +=
            transfer.giver.capacity() + transfer.receiver.capacity() + transfer.object.capacity();
    }
    for attribute in &g.attributes {
        bytes += attribute.subject.capacity()
            + attribute.attribute.capacity()
            + attribute.value.capacity();
    }
    Ok(bytes)
}

pub(super) fn vec_bytes<T>(v: &Vec<T>) -> usize {
    v.capacity() * size_of::<T>()
}
pub(super) fn strings(v: &Vec<String>) -> usize {
    vec_bytes(v) + v.iter().map(String::capacity).sum::<usize>()
}
fn optional(v: &Option<String>) -> usize {
    v.as_ref().map_or(0, String::capacity)
}

pub(super) fn measurement_key(
    value: Option<BluePencilReadability>,
    bytes: usize,
) -> Result<Option<[u64; 7]>> {
    let Some(r) = value else {
        return Ok(None);
    };
    let scores = [
        r.flesch_reading_ease,
        r.flesch_kincaid_grade,
        r.gunning_fog,
        r.coleman_liau,
        r.automated_readability,
    ];
    if !scores.iter().all(|s| s.is_finite()) || r.words > bytes || r.sentences > bytes {
        return Err(Error::InvalidInput("invalid upstream readability".into()));
    }
    let [a, b, c, d, e] = scores.map(f64::to_bits);
    Ok(Some([a, b, c, d, e, r.words as u64, r.sentences as u64]))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(span: [usize; 2]) -> DialogueLine {
        DialogueLine {
            speaker: None,
            listener: None,
            span,
            spoken_spans: vec![span],
            tag_span: None,
            supplied: false,
            confidence: None,
            listener_confidence: None,
            possible_speakers: Vec::new(),
        }
    }

    #[test]
    fn a_quotation_nested_in_a_speech_is_valid_graph_output() {
        let text = "“I reached the gate at dusk and the old warden stood there. ‘You will not \
                    pass tonight,’ he said to me. So I turned back,” Anna told them.\n\n“And the \
                    key?” Peter asked.";
        let graph = narrative_graph::analyze_document(text, &Default::default()).unwrap();
        let lines = &graph.dialogue.lines;
        assert!(
            lines.windows(2).any(|w| w[1].span[1] < w[0].span[1]),
            "the fixture must produce a nested line: {lines:?}"
        );
        validate_graph(&graph, text).unwrap();
    }

    #[test]
    fn unordered_dialogue_lines_are_rejected() {
        let text = "a".repeat(40);
        let mut graph = narrative_graph::analyze_document(&text, &Default::default()).unwrap();
        graph.dialogue.lines = vec![line([10, 20]), line([5, 30])];
        let error = validate_graph(&graph, &text).unwrap_err();
        assert!(matches!(error, Error::InvalidInput(_)), "{error}");
    }

    #[test]
    fn quotations_find_every_overlap_and_prefer_the_nested_line() {
        // Disjoint, nested twice in one speech, crossing, then disjoint again.
        let lines = [[2, 5], [8, 30], [10, 14], [18, 22], [26, 34], [40, 44]].map(line);
        let quotations = Quotations::new(&lines);
        for start in 0..48 {
            for end in start + 1..48 {
                let overlaps = lines.iter().any(|l| l.span[0] < end && start < l.span[1]);
                let found = quotations.find([start, end]);
                assert_eq!(found.is_some(), overlaps, "{start}..{end}");
                if let Some(l) = found {
                    assert!(l.span[0] < end && start < l.span[1], "{start}..{end}");
                }
            }
        }
        assert_eq!(quotations.find([11, 13]).unwrap().span, [10, 14]);
        assert_eq!(quotations.find([15, 17]).unwrap().span, [8, 30]);
        assert_eq!(quotations.find([19, 20]).unwrap().span, [18, 22]);
    }

    #[test]
    fn newer_graph_evidence_is_validated_and_charged() {
        let text = "Alice went to London, so Robert went to Paris.";
        let mut graph = narrative_graph::analyze_document(text, &Default::default()).unwrap();
        let baseline = validate_graph(&graph, text).unwrap();

        graph.mentions[0].confidence = Some(1.0);
        assert!(validate_graph(&graph, text).is_ok());
        graph.mentions[0].confidence = Some(0.99);
        assert!(validate_graph(&graph, text).is_ok());
        graph.mentions[0].confidence = Some(1.01);
        assert!(validate_graph(&graph, text).is_err());
        graph.mentions[0].confidence = None;

        let first = graph.propositions.first_mut().unwrap();
        let original = first.predicate;
        first.predicate = [text.len() + 1, text.len() + 2];
        assert!(validate_graph(&graph, text).is_err());
        graph.propositions[0].predicate = original;

        graph.propositions.push(graph.propositions[0].clone());
        assert!(validate_graph(&graph, text).is_err());
        graph.propositions.pop();

        graph.locks.push(narrative_graph::LockEvidence {
            state: narrative_graph::LockState::Locked,
            actor: Some("alice".into()),
            object: "door".into(),
            object_span: [0, 5],
            span: [0, 5],
            trigger: [0, 5],
        });
        assert!(validate_graph(&graph, text).unwrap() > baseline);
        graph.locks[0].trigger = [text.len() + 1, text.len() + 2];
        assert!(validate_graph(&graph, text).is_err());
        graph.locks[0].trigger = [6, 8];
        assert!(validate_graph(&graph, text).is_err());
        graph.locks.clear();

        graph.story.voices.push(narrative_graph::VoiceEvidence {
            span: [0, 5],
            mode: narrative_graph::VoiceMode::DirectThought,
            content: vec![[0, 5]],
            reporting: None,
            artifact: None,
            roles: Vec::new(),
        });
        assert!(validate_graph(&graph, text).unwrap() > baseline);
        graph.story.voices[0].content[0] = [0, text.len() + 1];
        assert!(validate_graph(&graph, text).is_err());
        graph.story.voices.clear();

        let mut open = line([0, 5]);
        open.possible_speakers
            .push(narrative_graph::PossibleSpeaker {
                speaker: "mara".into(),
                confidence: 0.4,
            });
        graph.dialogue.lines = vec![open];
        assert!(validate_graph(&graph, text).unwrap() > baseline);
        graph.dialogue.lines[0].possible_speakers[0].confidence = f32::NAN;
        assert!(validate_graph(&graph, text).is_err());
    }
}
