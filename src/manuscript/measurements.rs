use super::{BluePencilReadability, Configuration, Error, Result, Scene, context, upstream};
use bluepencil::{
    Document, Format, Span,
    analysis::{
        grammar::{FindingKind, GrammarFinding, SelectedGrammar, Selection},
        readability::{self, ReadabilityMethod},
    },
    engine::{MeasurementRequest, SelectedMeasurements},
    stats::readability::ReadabilityTotals,
};
use std::sync::Arc;

#[derive(Debug, PartialEq)]
#[cfg_attr(feature = "node-api", derive(serde::Deserialize))]
struct Reading {
    method: ReadabilityMethod,
    totals: ReadabilityTotals,
    scores: Option<BluePencilReadability>,
}

#[derive(Debug)]
#[cfg_attr(feature = "node-api", derive(serde::Deserialize))]
struct Measurements {
    schema: u32,
    revision: u64,
    sequence: u64,
    language: String,
    format: Format,
    range: Span,
    words: Vec<Span>,
    sentences: Vec<Span>,
    paragraphs: Vec<Span>,
    readability: Reading,
}

#[derive(Debug)]
#[cfg_attr(
    feature = "node-api",
    derive(serde::Deserialize),
    serde(deny_unknown_fields)
)]
struct Grammar {
    revision: u64,
    sequence: u64,
    language: String,
    findings: Vec<GrammarFinding>,
    limited: bool,
}

#[derive(Debug)]
#[cfg_attr(
    feature = "node-api",
    derive(serde::Deserialize),
    serde(deny_unknown_fields)
)]
struct Product {
    measurements: Measurements,
    grammar: Option<Grammar>,
}

#[derive(Debug, PartialEq, Eq, Default)]
pub(super) struct Mechanics {
    pub findings: Vec<GrammarFinding>,
    pub limited: bool,
}

impl Mechanics {
    pub fn retained_bytes(&self) -> usize {
        size_of::<Self>()
            + upstream::vec_bytes(&self.findings)
            + self
                .findings
                .iter()
                .map(|g| g.message.capacity() + upstream::strings(&g.replacements))
                .sum::<usize>()
    }
}

/// A whole-scene selection over one immutable BluePencil revision, in UTF-8 bytes.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(
    feature = "node-api",
    derive(serde::Deserialize),
    serde(try_from = "Product")
)]
pub struct SceneMeasurements {
    language: String,
    range: Span,
    pub(super) words: Arc<Vec<Span>>,
    pub(super) paragraphs: Arc<Vec<Span>>,
    pub(super) sentences: Arc<Vec<(usize, usize)>>,
    pub(super) scores: Option<BluePencilReadability>,
    pub(super) grammar: Option<Arc<Mechanics>>,
}

fn invalid() -> Error {
    Error::InvalidInput("invalid BluePencil measurements".into())
}

impl TryFrom<Product> for SceneMeasurements {
    type Error = Error;

    fn try_from(product: Product) -> Result<Self> {
        let Product {
            measurements: m,
            grammar,
        } = product;
        let Reading {
            method,
            totals,
            scores,
        } = m.readability;
        let english = context::primary_language(&m.language).eq_ignore_ascii_case("en");
        if m.schema != 1
            || m.format != Format::Plain
            || m.range.start != 0
            || method != ReadabilityMethod::Lens
            || totals.words != m.words.len()
            || totals.sentences != m.sentences.len()
            || totals.complex > totals.words
            || totals.letters > m.range.end
            || totals.syllables > m.range.end
            || scores.is_some() != (english && totals.words > 0 && totals.sentences > 0)
            || scores.is_some_and(|r| r.words != totals.words || r.sentences != totals.sentences)
            || grammar.as_ref().is_some_and(|g| {
                g.language != m.language || g.revision != m.revision || g.sequence != m.sequence
            })
        {
            return Err(invalid());
        }
        upstream::measurement_key(scores, m.range.end)?;
        Ok(Self {
            language: m.language,
            range: m.range,
            words: Arc::new(m.words),
            paragraphs: Arc::new(m.paragraphs),
            sentences: Arc::new(m.sentences.into_iter().map(|s| (s.start, s.end)).collect()),
            scores,
            grammar: grammar.map(|g| {
                Arc::new(Mechanics {
                    findings: g.findings,
                    limited: g.limited,
                })
            }),
        })
    }
}

impl SceneMeasurements {
    pub fn request() -> MeasurementRequest {
        MeasurementRequest {
            words: true,
            sentences: true,
            paragraphs: true,
            readability: Some(ReadabilityMethod::Lens),
            ..Default::default()
        }
    }

    pub fn from_bluepencil(
        m: SelectedMeasurements,
        grammar: Option<SelectedGrammar>,
    ) -> Result<Self> {
        let report = m.readability.ok_or_else(invalid)?;
        Product {
            measurements: Measurements {
                schema: m.schema,
                revision: m.revision,
                sequence: m.sequence,
                language: m.language,
                format: m.format,
                range: m.range,
                words: m.words.ok_or_else(invalid)?,
                sentences: m.sentences.ok_or_else(invalid)?,
                paragraphs: m.paragraphs.ok_or_else(invalid)?,
                readability: Reading {
                    method: report.method,
                    totals: report.totals,
                    scores: report.scores,
                },
            },
            grammar: grammar.map(|g| Grammar {
                revision: g.revision,
                sequence: g.sequence,
                language: g.language,
                findings: g.findings,
                limited: g.limited,
            }),
        }
        .try_into()
    }

    pub(super) fn standalone(doc: &Document, language: &str) -> Self {
        let english = context::primary_language(language).eq_ignore_ascii_case("en");
        let words = doc.alphabetic_words().collect();
        let report = readability::measure(doc, ReadabilityMethod::Lens, english);
        Self {
            language: language.into(),
            range: Span::new(0, doc.source.len()),
            words: Arc::new(words),
            paragraphs: Arc::new(doc.paragraphs.iter().map(|p| p.span).collect()),
            sentences: Arc::new(
                readability::lens_sentences(doc)
                    .iter()
                    .map(|s| (s.start, s.end))
                    .collect(),
            ),
            scores: report.scores,
            grammar: None,
        }
    }

    pub(super) fn same_ranges(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
            || (self.words == other.words
                && self.sentences == other.sentences
                && self.paragraphs == other.paragraphs)
    }

    pub(super) fn validate(
        &self,
        scene: &Scene,
        config: &Configuration,
        selection: &Selection,
    ) -> Result<()> {
        let text = &scene.text;
        let ordered = |spans: &[Span]| {
            spans.iter().all(|s| !s.is_empty() && s.get(text).is_some())
                && spans.windows(2).all(|s| s[0].end <= s[1].start)
        };
        if self.range.end != text.len()
            || !self.language.eq_ignore_ascii_case(&config.language)
            || !ordered(&self.words)
            || !ordered(&self.paragraphs)
            || !self
                .sentences
                .iter()
                .all(|&(a, b)| a < b && text.get(a..b).is_some())
            || !self.sentences.windows(2).all(|s| s[0].1 <= s[1].0)
        {
            return Err(invalid());
        }
        if let Some(grammar) = &self.grammar {
            let findings = &grammar.findings;
            let limit = config.limits.scene_candidates;
            if findings.len() > limit
                || grammar.limited && findings.len() != limit
                || !findings
                    .windows(2)
                    .all(|w| w[0].span.start <= w[1].span.start)
                || !findings.iter().all(|g| {
                    let Some(word) = g.span.get(text).filter(|word| !word.is_empty()) else {
                        return false;
                    };
                    !g.message.is_empty()
                        && g.message.len() <= word.len() + 128
                        && g.replacements.len() <= 32
                        && g.replacements.iter().all(|s| s.len() <= 256)
                        && match g.kind {
                            FindingKind::Spelling => {
                                selection.spelling && !selection.dictionary.contains(word)
                            }
                            FindingKind::Repetition => selection.repetition,
                            FindingKind::Whitespace => selection.whitespace,
                        }
                })
            {
                return Err(invalid());
            }
        }
        Ok(())
    }

    pub(super) fn retained_bytes(&self, supplied: Option<&Self>) -> usize {
        if supplied.is_some_and(|m| std::ptr::eq(self, m)) {
            return 0;
        }
        fn charge<T>(data: &Arc<Vec<T>>, supplied: Option<&Arc<Vec<T>>>) -> usize {
            if supplied.is_some_and(|s| Arc::ptr_eq(data, s)) {
                0
            } else {
                size_of::<Vec<T>>() + upstream::vec_bytes(data) + 2 * size_of::<usize>()
            }
        }
        size_of::<Self>()
            + self.language.capacity()
            + 2 * size_of::<usize>()
            + charge(&self.words, supplied.map(|s| &s.words))
            + charge(&self.paragraphs, supplied.map(|s| &s.paragraphs))
            + charge(&self.sentences, supplied.map(|s| &s.sentences))
            + self
                .grammar
                .as_ref()
                .filter(|g| {
                    supplied
                        .and_then(|s| s.grammar.as_ref())
                        .is_none_or(|m| !Arc::ptr_eq(m, g))
                })
                .map_or(0, |g| g.retained_bytes() + 2 * size_of::<usize>())
    }
}
