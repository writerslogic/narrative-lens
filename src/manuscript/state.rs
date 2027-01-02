//! Story checks that need the writer's dates and a complete scene reading.
mod objects;
mod people;
mod time;

use super::{Cancellation, ManuscriptSession, NarrativeScene, context, continuity, graph_document};
use crate::continuity::story_rules::{MAX_STORY_FINDINGS, StoryFinding};
use crate::{Error, Result};
use bluepencil::Span;
use narrative_graph::{CharacterMention, ClaimContext};
use std::collections::BTreeMap;

const MAX_TRACKED: usize = super::reasoning::MAX_OBSERVATIONS;

#[derive(Debug, Clone, Copy, Default)]
pub struct StoryTime {
    pub day: Option<i64>,
    /// Minutes since midnight, only for scenes with a known clock time.
    pub minute: Option<u16>,
}

#[derive(Debug, Default)]
pub struct StateReport {
    pub findings: Vec<StateFinding>,
    pub unassessed: Vec<String>,
    pub truncated: bool,
}

#[derive(Debug)]
pub struct StateFinding {
    pub finding: StoryFinding,
    /// Scene-relative UTF-8 ranges in the order of the quoted passages.
    pub spans: Vec<[usize; 2]>,
}

#[derive(Clone, Copy)]
struct Anchor<'a> {
    id: &'a str,
    day: Option<i64>,
    quote: &'a str,
    span: [usize; 2],
}

impl Anchor<'_> {
    fn precedes(self, other: Anchor<'_>) -> bool {
        self.day.zip(other.day).is_none_or(|(a, b)| a <= b)
    }
}

impl StateReport {
    fn emit(
        &mut self,
        detail: &'static str,
        key: String,
        subjects: Vec<String>,
        evidence: &[Anchor<'_>],
    ) {
        if self.truncated
            || self.findings.len() == MAX_STORY_FINDINGS
            || evidence.iter().any(|e| e.quote.len() > 16 * 1024)
        {
            self.truncated = true;
            return;
        }
        self.findings.push(StateFinding {
            finding: StoryFinding {
                detail,
                key,
                subjects,
                evidence: evidence
                    .iter()
                    .map(|e| (e.id.into(), e.quote.into()))
                    .collect(),
            },
            spans: evidence.iter().map(|e| e.span).collect(),
        });
    }
}

struct Passage<'a, 'g> {
    anchor: Anchor<'a>,
    text: &'a str,
    index: usize,
    minute: Option<u16>,
    time: Option<&'a str>,
    narrated: bool,
    words: &'a [Span],
    scene_words: &'a [Span],
    assignments: &'a BTreeMap<&'a str, Option<String>>,
    names: &'a BTreeMap<&'a str, &'a str>,
    claims: &'g [ClaimContext<'g>],
    mentions: &'a [CharacterMention],
}

fn within(words: &[Span], [start, end]: [usize; 2]) -> &[Span] {
    let words = &words[words.partition_point(|w| w.start < start)..];
    &words[..words.partition_point(|w| w.end <= end)]
}

impl<'a> Passage<'a, '_> {
    fn slice(&self, [a, b]: [usize; 2]) -> &'a str {
        &self.text[a..b]
    }
    fn word(&self, span: Span) -> &'a str {
        &self.text[span.start..span.end]
    }
    fn identity(&self, m: &'a CharacterMention) -> Option<&'a str> {
        match self.assignments.get(self.slice(m.span)) {
            Some(value) => value.as_deref(),
            None => Some(self.names.get(m.id.as_str()).copied().unwrap_or(&m.id)),
        }
    }
    fn words_in(&self, span: [usize; 2]) -> &'a [Span] {
        within(self.words, span)
    }
    fn matches(&self, words: &[Span], terms: &[&str]) -> bool {
        words.iter().any(|&w| {
            terms
                .iter()
                .any(|term| self.word(w).eq_ignore_ascii_case(term))
        })
    }
    fn has(&self, terms: &[&str]) -> bool {
        self.matches(self.words, terms)
    }
    fn scene_has(&self, terms: &[&str]) -> bool {
        self.matches(self.scene_words, terms)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct StorySentence<'a> {
    pub span: [usize; 2],
    pub text: &'a str,
    /// False when any part overlaps speech or another represented voice.
    pub narrated: bool,
}

impl<'a> NarrativeScene<'a> {
    /// Available once Graph and sentence ranges cover this scene at the current revision.
    pub fn sentences(&self) -> Option<impl Iterator<Item = StorySentence<'a>> + 'a> {
        let data = self.reading?;
        let ranges = data.ranges.as_deref()?;
        let voices = context::voice_spans(self.upstream?, &data.speech);
        let text = &self.scene.text;
        let mut cursor = 0;
        Some(ranges.sentences.iter().map(move |&(start, end)| {
            while cursor < voices.len() && voices[cursor][1] <= start {
                cursor += 1;
            }
            StorySentence {
                span: [start, end],
                text: &text[start..end],
                narrated: voices.get(cursor).is_none_or(|s| s[0] >= end),
            }
        }))
    }
}

#[derive(Default)]
struct State<'a> {
    clock: time::Clock<'a>,
    people: people::People<'a>,
    objects: objects::Objects<'a>,
}

impl ManuscriptSession {
    /// Assess the current English manuscript against dated scene openings and state changes.
    /// A gap prevents comparisons across the missing evidence. No input is computed here.
    pub fn state_findings(
        &self,
        expected: u32,
        times: &BTreeMap<String, StoryTime>,
        cancel: &Cancellation,
    ) -> Result<StateReport> {
        self.require_revision(expected)?;
        let m = self.manuscript();
        if times.len() > m.scenes.len()
            || times
                .iter()
                .any(|(id, t)| t.minute.is_some_and(|n| n >= 1440) || self.scene(id).is_none())
        {
            return Err(Error::InvalidInput("invalid scene time".into()));
        }
        let english =
            context::primary_language(&m.configuration.language).eq_ignore_ascii_case("en");
        let assignments = graph_document::assignments(&m.configuration.entity_corrections);
        let decisions = graph_document::decisions(&assignments);
        let mut out = StateReport::default();
        let names = if english {
            people::names(self, &assignments, cancel, &mut out)?
        } else {
            BTreeMap::new()
        };
        if out.truncated {
            return Ok(out);
        }
        let mut state = State::default();
        for (i, scene) in m.scenes.iter().enumerate() {
            if cancel.is_cancelled() {
                return Err(context::interrupted());
            }
            if scene.text.trim().is_empty() {
                continue;
            }
            let view = self.scene_at(i);
            let usable = english && !super::semantic::barrier(scene);
            let Some((graph, ranges)) = view
                .upstream
                .zip(view.reading.and_then(|d| d.ranges.as_deref()))
                .filter(|(_, r)| usable && !r.sentences.is_empty())
            else {
                out.unassessed.push(scene.id.clone());
                state = State::default();
                continue;
            };
            let StoryTime { day, minute } = times.get(&scene.id).copied().unwrap_or_default();
            let text = &scene.text;
            let time = graph.story.scenes.iter().filter_map(|s| s.time).min();
            let mut asserted = graph_document::claims(graph, text, &decisions)?;
            asserted.retain(continuity::asserted);
            let mut claims = asserted.as_slice();
            let mut mentions = graph.mentions.as_slice();
            for (index, sentence) in view.sentences().expect("complete reading").enumerate() {
                if cancel.is_cancelled() {
                    return Err(context::interrupted());
                }
                let [a, b] = sentence.span;
                let take_claims = claims.partition_point(|c| c.proposition.predicate[0] < b);
                let take_mentions = mentions.partition_point(|m| m.span[0] < b);
                let passage = Passage {
                    anchor: Anchor {
                        id: &scene.id,
                        day,
                        quote: sentence.text,
                        span: sentence.span,
                    },
                    text,
                    index,
                    minute,
                    narrated: sentence.narrated,
                    names: &names,
                    assignments: &assignments,
                    time: time
                        .filter(|&[start, end]| start >= a && end <= b)
                        .map(|[start, end]| &text[start..end]),
                    words: within(&ranges.words, sentence.span),
                    scene_words: &ranges.words,
                    claims: &claims[claims[..take_claims]
                        .partition_point(|c| c.proposition.predicate[0] < a)
                        ..take_claims],
                    mentions: &mentions[mentions[..take_mentions].partition_point(|m| m.span[0] < a)
                        ..take_mentions],
                };
                state.clock.observe(&passage, &mut out);
                state.people.observe(&passage, &mut out);
                if sentence.narrated {
                    state.objects.observe(&passage, &mut out);
                }
                if out.truncated {
                    break;
                }
                claims = &claims[take_claims..];
                mentions = &mentions[take_mentions..];
            }
            if out.truncated {
                break;
            }
        }
        Ok(out)
    }
}
