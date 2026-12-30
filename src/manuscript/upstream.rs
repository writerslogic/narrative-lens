use super::{Error, Intention, Result, Scene, SceneMetrics, TextRange};
use narrative_graph::{DialogueLine, DocumentAnalysis, FactOccurrence, Factuality, Modality};
use std::collections::BTreeSet;
use std::sync::Arc;

pub use bluepencil::stats::readability::Readability as BluePencilReadability;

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
    let span = |[a, b]: [usize; 2]| a <= b && text.is_char_boundary(a) && text.is_char_boundary(b);
    let inside = |outer: [usize; 2], inner: [usize; 2]| {
        span(inner) && outer[0] <= inner[0] && inner[1] <= outer[1]
    };
    let triple = |c: &TripleCandidate| {
        (span(c.span) && (0.0..=1.0).contains(&c.confidence)).then(|| {
            c.subject.capacity() + c.relation.capacity() + c.object.capacity() + c.rule.capacity()
        })
    };
    let aggregate = |a: &AggregateTriple| {
        ((0.0..=1.0).contains(&a.confidence) && a.spans.iter().copied().all(span)).then(|| {
            a.subject.capacity()
                + a.relation.capacity()
                + a.object.capacity()
                + vec_bytes(&a.spans)
                + strings(&a.rules)
        })
    };
    // Names the first field whose coordinates or confidence are invalid.
    let count = || -> std::result::Result<usize, &'static str> {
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
        g.story.spans().all(span).then_some(()).ok_or("story")?;
        for c in &g.analysis.candidates {
            bytes += triple(c).ok_or("candidates")?;
        }
        for a in &g.analysis.aggregates {
            bytes += aggregate(a).ok_or("aggregates")?;
        }
        for c in &g.analysis.conflicts {
            bytes +=
                aggregate(&c.left).ok_or("conflicts")? + aggregate(&c.right).ok_or("conflicts")?;
        }
        for character in &g.characters {
            bytes += character.id.capacity()
                + strings(&character.aliases)
                + vec_bytes(&character.family);
            bytes += character
                .family
                .iter()
                .map(|f| f.role.capacity() + f.relative.capacity())
                .sum::<usize>();
        }
        for m in &g.mentions {
            (span(m.span) && m.confidence.is_none_or(|p| (0.0..=1.0).contains(&p)))
                .then_some(())
                .ok_or("mentions")?;
            bytes += m.id.capacity();
        }
        for f in &g.timeline {
            if f.calibrated_confidence
                .is_some_and(|p| !(0.0..=1.0).contains(&p))
            {
                return Err("timeline");
            }
            if f.evidence.as_ref().is_some_and(|e| {
                ![e.sentence, e.cue, e.subject.span, e.object.span]
                    .into_iter()
                    .all(span)
            }) {
                return Err("timeline");
            }
            bytes += triple(&f.candidate).ok_or("timeline")?;
            bytes += optional(&f.speaker);
            if let Some(e) = &f.evidence {
                (span(e.sentence)
                    && inside(e.sentence, e.cue)
                    && inside(e.sentence, e.subject.span)
                    && inside(e.sentence, e.object.span)
                    && e.subject.supplied.is_none_or(|p| (0.0..=1.0).contains(&p))
                    && e.object.supplied.is_none_or(|p| (0.0..=1.0).contains(&p)))
                .then_some(())
                .ok_or("timeline")?;
            }
        }
        for e in &g.events {
            (span(e.span) && inside(e.span, e.trigger) && e.trigger[0] < e.trigger[1])
                .then_some(())
                .ok_or("events")?;
            bytes += e.actor.capacity() + optional(&e.target) + optional(&e.location);
        }
        for k in &g.knowledge {
            (span(k.span) && inside(k.span, k.content))
                .then_some(())
                .ok_or("knowledge")?;
            bytes += k.actor.capacity() + optional(&k.recipient) + optional(&k.topic);
        }
        let mut start = 0;
        for l in &g.dialogue.lines {
            // A quotation nested in a speech is its own line, so only starts
            // are ordered; see [`Quotations`].
            (span(l.span)
                && l.span[0] >= start
                && l.spoken_spans.iter().all(|&s| inside(l.span, s))
                && l.tag_span.is_none_or(span)
                && l.confidence.is_none_or(|p| (0.0..=1.0).contains(&p))
                && l.listener_confidence
                    .is_none_or(|p| (0.0..=1.0).contains(&p))
                && l.possible_speakers
                    .iter()
                    .all(|p| (0.0..=1.0).contains(&p.confidence)))
            .then_some(())
            .ok_or("dialogue")?;
            start = l.span[0];
            bytes += optional(&l.speaker)
                + optional(&l.listener)
                + vec_bytes(&l.spoken_spans)
                + vec_bytes(&l.possible_speakers)
                + l.possible_speakers
                    .iter()
                    .map(|p| p.speaker.capacity())
                    .sum::<usize>();
        }
        let mut predicates = BTreeSet::new();
        for p in &g.propositions {
            (span(p.span)
                && inside(p.span, p.predicate)
                && p.predicate[0] < p.predicate[1]
                && predicates.insert(p.predicate)
                && p.arguments
                    .iter()
                    .all(|a| span(a.span) && a.span[0] < a.span[1])
                && p.qualifiers.iter().all(|q| span(q.cue))
                && p.utterance.is_none_or(span))
            .then_some(())
            .ok_or("propositions")?;
            bytes += vec_bytes(&p.arguments)
                + vec_bytes(&p.qualifiers)
                + optional(&p.speaker)
                + optional(&p.listener)
                + p.arguments
                    .iter()
                    .map(|a| optional(&a.entity))
                    .sum::<usize>();
        }
        for link in &g.proposition_links {
            (span(link.cue)
                && link.cue[0] < link.cue[1]
                && link.from != link.to
                && predicates.contains(&link.from)
                && predicates.contains(&link.to))
            .then_some(())
            .ok_or("proposition_links")?;
        }
        for response in &g.dialogue.responses {
            (span(response.utterance)
                && span(response.cue)
                && predicates.contains(&response.antecedent)
                && response.replacement.is_none_or(|p| predicates.contains(&p)))
            .then_some(())
            .ok_or("dialogue_responses")?;
            if let Some(argument) = &response.argument {
                span(argument.span)
                    .then_some(())
                    .ok_or("dialogue_responses")?;
                bytes += optional(&argument.entity);
            }
        }
        for lock in &g.locks {
            (span(lock.span)
                && lock.span[0] < lock.span[1]
                && span(lock.object_span)
                && lock.object_span[0] < lock.object_span[1]
                && inside(lock.span, lock.trigger))
            .then_some(())
            .ok_or("locks")?;
            bytes += optional(&lock.actor) + lock.object.capacity();
        }
        for transfer in &g.transfers {
            (span(transfer.span)
                && transfer.span[0] < transfer.span[1]
                && span(transfer.object_span)
                && transfer.object_span[0] < transfer.object_span[1]
                && inside(transfer.span, transfer.trigger))
            .then_some(())
            .ok_or("transfers")?;
            bytes += transfer.giver.capacity()
                + transfer.receiver.capacity()
                + transfer.object.capacity();
        }
        for attribute in &g.attributes {
            (span(attribute.span)
                && attribute.span[0] < attribute.span[1]
                && inside(attribute.span, attribute.value_span))
            .then_some(())
            .ok_or("attributes")?;
            bytes += attribute.subject.capacity()
                + attribute.attribute.capacity()
                + attribute.value.capacity();
        }
        Ok(bytes)
    };
    count().map_err(|field| {
        Error::InvalidInput(format!(
            "invalid upstream narrative coordinates or confidence in {field}"
        ))
    })
}

fn vec_bytes<T>(v: &Vec<T>) -> usize {
    v.capacity() * size_of::<T>()
}
fn strings(v: &Vec<String>) -> usize {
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
        assert!(error.to_string().ends_with("in dialogue"), "{error}");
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
