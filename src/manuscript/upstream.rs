use super::{Error, Intention, Result, Scene, SceneMetrics, TextRange};
use narrative_graph::DocumentAnalysis;
use std::sync::Arc;

pub use bluepencil_core::stats::readability::Readability as BluePencilReadability;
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
    let count = || {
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
            + vec_bytes(&g.dialogue.lines);
        for c in &g.analysis.candidates {
            bytes += triple(c)?;
        }
        for a in &g.analysis.aggregates {
            bytes += aggregate(a)?;
        }
        for c in &g.analysis.conflicts {
            bytes += aggregate(&c.left)? + aggregate(&c.right)?;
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
            span(m.span).then_some(())?;
            bytes += m.id.capacity();
        }
        for f in &g.timeline {
            if f.calibrated_confidence
                .is_some_and(|p| !(0.0..=1.0).contains(&p))
            {
                return None;
            }
            bytes += triple(&f.candidate)?;
        }
        for e in &g.events {
            (span(e.span) && inside(e.span, e.trigger) && e.trigger[0] < e.trigger[1])
                .then_some(())?;
            bytes += e.actor.capacity() + optional(&e.target) + optional(&e.location);
        }
        for k in &g.knowledge {
            (span(k.span) && inside(k.span, k.content)).then_some(())?;
            bytes += k.actor.capacity() + optional(&k.recipient) + optional(&k.topic);
        }
        let mut start = 0;
        let mut end = 0;
        for l in &g.dialogue.lines {
            (span(l.span)
                && l.span[0] >= start
                && l.span[1] >= end
                && l.spoken_spans.iter().all(|&s| inside(l.span, s)))
            .then_some(())?;
            start = l.span[0];
            end = l.span[1];
            bytes += optional(&l.speaker) + optional(&l.listener) + vec_bytes(&l.spoken_spans);
        }
        Some(bytes)
    };
    count().ok_or_else(|| {
        Error::InvalidInput("invalid upstream narrative coordinates or confidence".into())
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
