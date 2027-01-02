use bluepencil::text::sentence::lens_spans;
use narrative_graph::prose::{
    self, CueBasis, MAX_LINES, MAX_TEXT_BYTES, Names, QuotationScopes, SpeakerHistory,
    normalize_name,
};
use serde::{Deserialize, Serialize};
use std::{cell::LazyCell, collections::BTreeMap};

use super::DialogueLine;
use crate::{
    Result,
    manuscript::TextRange,
    substrate::{common_types::invalid, offsets::OffsetIndex, utils::AnalysisAvailability},
};

#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DialogueAttributionMode {
    /// Explicit speech tags only, plus the narrative model's speaker when a
    /// verified model is configured.
    #[default]
    ExplicitOnly,
    /// Also proximity and alternation guesses for quotes neither a tag nor the
    /// model attributes.
    ConservativeHeuristic,
}

#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DialogueExtractionOptions {
    #[serde(default)]
    pub attribution: DialogueAttributionMode,
    #[serde(default)]
    pub include_indirect: bool,
}

#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DialogueKind {
    Direct,
    Indirect,
}

/// What attributed a quotation's speaker.
#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum SpeakerBasis {
    /// The multi-head speaker model (`continuity::speakers`).
    SpeakerModel,
    /// The narrative model's quotation speaker (`continuity::narrative`).
    NarrativeModel,
    /// Explicit speech tags, proximity and alternation rules.
    Heuristic,
}

#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocatedDialogueLine {
    pub line: DialogueLine,
    /// The speaker model's character id for `line.speaker`; absent for other
    /// bases. The id is only unique within one extraction: the same character
    /// can have another id in another scene, so do not key a book on it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speaker_character: Option<String>,
    /// The model's probability of the speaker; absent for heuristic attribution
    /// and when an explicit tag names a different character than the model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub probability: Option<f64>,
    /// Absent when no speaker was found.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub basis: Option<SpeakerBasis>,
    /// Selects the exact original line.quote; delimiters and outside whitespace are excluded.
    pub range: TextRange,
    pub quotation_range: Option<TextRange>,
    pub attribution_range: Option<TextRange>,
    pub kind: DialogueKind,
}

#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DialogueExtractionResult {
    pub availability: AnalysisAvailability,
    pub diagnostics: Vec<String>,
    pub lines: Vec<LocatedDialogueLine>,
    /// The model behind the lines with a model basis: the speaker model when
    /// any line has basis `speaker_model`, else the narrative model when any
    /// line has basis `narrative_model`. Absent when no line has a model basis.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_identity: Option<crate::onnx::model::ModelIdentity>,
    /// The narrative model, when lines with basis `narrative_model` occur
    /// beside lines with basis `speaker_model` (then `model_identity` is the
    /// speaker model). Absent otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub narrative_model_identity: Option<crate::onnx::model::ModelIdentity>,
}

pub(crate) fn quotation_scopes(text: &str) -> Result<QuotationScopes> {
    prose::quotation_scopes(text).map_err(invalid)
}

fn range(index: &OffsetIndex<'_>, start: usize, end: usize) -> TextRange {
    TextRange {
        byte_start: start,
        byte_end: end,
        utf16_start: index.utf16(start).expect("original boundary"),
        utf16_end: index.utf16(end).expect("original boundary"),
    }
}

/// A model's speaker for one quotation.
#[derive(Clone, Debug)]
struct Scored {
    name: String,
    aliases: Vec<String>,
    character: Option<String>,
    probability: f64,
}

impl Scored {
    fn labels(&self) -> Vec<String> {
        std::iter::once(&self.name)
            .chain(&self.aliases)
            .map(|name| normalize_name(name))
            .collect()
    }
}

/// One model's answers, one entry per quotation in extraction order.
#[derive(Clone, Debug)]
struct Attribution {
    per_quote: Vec<Option<Scored>>,
    identity: crate::onnx::model::ModelIdentity,
}

#[derive(Default)]
struct Sources {
    speaker: Option<Attribution>,
    narrative: Option<Attribution>,
}

/// The diagnostic for a model that could not attribute; none when no model is
/// configured, which is not a failure.
fn fallback_diagnostic(failure: &crate::onnx::checked::ModelFailure) -> Option<String> {
    (failure.kind != crate::onnx::checked::FailureKind::Unavailable)
        .then(|| format!("model_fallback:{}", failure.code))
}

impl Sources {
    fn query(text: &str, spans: &[(usize, usize)], diagnostics: &mut Vec<String>) -> Self {
        let mut note = |failure: crate::onnx::checked::ModelFailure| {
            diagnostics.extend(fallback_diagnostic(&failure));
        };
        #[cfg(feature = "onnx")]
        let speaker = match speaker_attribution(text, spans) {
            Ok(attribution) => Some(attribution),
            Err(failure) => {
                note(failure);
                None
            }
        };
        #[cfg(not(feature = "onnx"))]
        let speaker = None;
        let covered = speaker
            .as_ref()
            .is_some_and(|a: &Attribution| a.per_quote.iter().all(Option::is_some));
        let narrative = if covered {
            None
        } else {
            match crate::continuity::narrative::analyze(text, spans) {
                Ok(analysis) => Some(Attribution {
                    per_quote: analysis
                        .quotes
                        .iter()
                        .enumerate()
                        .map(|(position, quote)| {
                            narrative_answer(quote, analysis.speaker_name(position))
                        })
                        .collect(),
                    identity: analysis.identity,
                }),
                Err(failure) => {
                    note(failure);
                    None
                }
            }
        };
        Self { speaker, narrative }
    }
}

/// The narrative model's answer for one quotation. Its fallback rules name a speaker the model
/// never scored, so they are no model answer.
fn narrative_answer(
    quote: &crate::continuity::narrative::NarrativeQuote,
    name: Option<&str>,
) -> Option<Scored> {
    if quote.speaker_source != crate::continuity::narrative::SpeakerSource::Model {
        return None;
    }
    Some(Scored {
        name: name?.to_string(),
        aliases: Vec::new(),
        character: None,
        probability: quote.confidence,
    })
}

/// Extracted spans are disjoint. Graph's quotes start in source order but one
/// interrupted quotation can enclose several spans, even across an exact match.
#[cfg(any(feature = "onnx", test))]
fn speaker_quote_indices(
    spans: &[(usize, usize)],
    quotes: impl Iterator<Item = std::ops::Range<usize>> + Clone,
) -> impl Iterator<Item = Option<usize>> {
    let mut exact = quotes.clone().enumerate().peekable();
    let mut enclosing = quotes.enumerate().peekable();
    spans.iter().map(move |&(start, end)| {
        while let Some((index, quote)) = exact.next_if(|(_, q)| q.start <= start) {
            if quote == (start..end) {
                return Some(index);
            }
        }
        while enclosing.next_if(|(_, q)| q.end < end).is_some() {}
        let (index, quote) = enclosing.peek()?;
        (quote.start <= start).then_some(*index)
    })
}

#[cfg(feature = "onnx")]
fn speaker_attribution(
    text: &str,
    spans: &[(usize, usize)],
) -> std::result::Result<Attribution, crate::onnx::checked::ModelFailure> {
    let (analysis, identity) = crate::continuity::speakers::analyze_identified(text)?;
    let quotes = analysis.quotes.iter().map(|q| q.start..q.end);
    let per_quote = speaker_quote_indices(spans, quotes)
        .map(|index| {
            let quote = &analysis.quotes[index?];
            quote.window?;
            let character = analysis.characters.get(quote.speaker?)?;
            // A character the reader kept no profile for has only its id, which is not a name.
            if character.name == character.id && character.aliases.is_empty() {
                return None;
            }
            Some(Scored {
                name: character.name.clone(),
                aliases: character.aliases.clone(),
                character: Some(character.id.clone()),
                probability: f64::from(quote.probability),
            })
        })
        .collect();
    Ok(Attribution {
        per_quote,
        identity,
    })
}

/// Equal normalized names or a whole-word prefix or suffix.
fn related_names(a: &str, b: &str) -> bool {
    let (short, long) = if a.len() <= b.len() { (a, b) } else { (b, a) };
    !short.is_empty()
        && (short == long
            || long.strip_prefix(short).is_some_and(|s| s.starts_with(' '))
            || long.strip_suffix(short).is_some_and(|s| s.ends_with(' ')))
}

fn model_cast(cast: &[String]) -> BTreeMap<String, &str> {
    let mut entries = BTreeMap::new();
    for name in cast {
        // Match the canonical spelling chosen by Graph's `Names`.
        let entry = entries.entry(normalize_name(name)).or_insert(name.as_str());
        *entry = (*entry).min(name.as_str());
    }
    entries
}

/// Prefer a unique exact match. A bare surname alias can fit an entire family,
/// so only the primary name and multiword aliases qualify for partial matches.
fn cast_entry<'a>(cast: &BTreeMap<String, &'a str>, labels: &[String]) -> Option<&'a str> {
    let mut exact = labels.iter().filter_map(|label| cast.get(label)).copied();
    if let Some(first) = exact.next() {
        return exact.all(|other| other == first).then_some(first);
    }
    let mut related = cast.iter().filter(|(name, _)| {
        labels
            .iter()
            .enumerate()
            .any(|(index, label)| (index == 0 || label.contains(' ')) && related_names(name, label))
    });
    let (_, &first) = related.next()?;
    related.next().is_none().then_some(first)
}

/// Extract paired quotation candidates and explicit grammatical speakers. Rule
/// weights in legacy confidence are not calibrated attribution probabilities.
/// Unquoted speech and speech-versus-title semantics are not inferred.
pub fn extract_dialogue_checked(
    text: &str,
    scene_id: usize,
    cast: &[String],
    options: &DialogueExtractionOptions,
) -> Result<DialogueExtractionResult> {
    extract_with(text, scene_id, cast, options, Sources::query)
}

/// [`extract_dialogue_checked`] without the speaker and narrative models: the
/// quotations and the heuristics only, independent of process-wide model state.
pub(crate) fn extract_dialogue_heuristic(
    text: &str,
    scene_id: usize,
    cast: &[String],
    options: &DialogueExtractionOptions,
) -> Result<DialogueExtractionResult> {
    extract_with(text, scene_id, cast, options, |_, _, _| Sources::default())
}

fn extract_with(
    text: &str,
    scene_id: usize,
    cast: &[String],
    options: &DialogueExtractionOptions,
    query: impl FnOnce(&str, &[(usize, usize)], &mut Vec<String>) -> Sources,
) -> Result<DialogueExtractionResult> {
    if text.len() > MAX_TEXT_BYTES || cast.len() > 256 {
        return Err(invalid("dialogue exceeds 16 MiB or 256 characters"));
    }
    for name in cast {
        crate::manuscript::config::validate_name(name)?;
    }
    let names = Names::new(cast);
    let QuotationScopes {
        quotes,
        mut diagnostics,
        spans: scopes,
        boundaries: _,
    } = super::quotation_scopes(text)?;
    let reports = if options.include_indirect {
        let sentences = lens_spans(text).map(|span| (span.start, span.end));
        prose::indirect_reports(text, &names, &scopes, sentences, MAX_LINES - quotes.len())
            .map_err(invalid)?
    } else {
        Vec::new()
    };
    let offsets = if quotes.is_empty() && reports.is_empty() {
        None
    } else {
        Some(OffsetIndex::new(text)?)
    };
    // The speaker model is asked first, then the narrative model for the
    // quotations it left out. An explicit tag names the speaker where it
    // resolves (it is exact), and the model's probability and character id are
    // kept when the model names the same character. The heuristics fill what
    // neither attributes.
    let sources = if quotes.is_empty() {
        Sources::default()
    } else {
        let spans: Vec<_> = quotes
            .iter()
            .map(|quote| (quote.start, quote.end))
            .collect();
        query(text, &spans, &mut diagnostics)
    };
    let model_cast = LazyCell::new(|| model_cast(cast));
    let mut lines = Vec::with_capacity(quotes.len() + reports.len());
    let mut history = SpeakerHistory::default();
    for (position, turn) in prose::cast_turns(text, &quotes, &names).enumerate() {
        let quote = turn.quote;
        let index = offsets.as_ref().expect("quoted source index");
        let mut speaker = "Unknown".to_string();
        let mut confidence = 0.0;
        let mut method = "unknown".to_string();
        let mut tag_verb = None;
        let mut attribution = None;
        let mut model_score = None::<(Option<String>, f64, SpeakerBasis)>;
        let model_hit = [
            (&sources.speaker, SpeakerBasis::SpeakerModel),
            (&sources.narrative, SpeakerBasis::NarrativeModel),
        ]
        .into_iter()
        .find_map(|(source, basis)| {
            source
                .as_ref()
                .and_then(|a| a.per_quote.get(position))
                .and_then(Option::as_ref)
                .map(|scored| (scored, basis))
        });
        if let Some(tag) = turn.tag() {
            speaker = tag.speaker.clone().expect("resolved tag");
            confidence = if turn.trailing { 0.95 } else { 0.9 };
            method = "explicit_tag".into();
            tag_verb = Some(tag.verb.clone());
            attribution = Some(range(index, tag.start, tag.end));
            if let Some((scored, from)) = model_hit {
                let labels = scored.labels();
                let entry = cast_entry(&model_cast, &labels);
                if entry == Some(speaker.as_str()) {
                    model_score = Some((scored.character.clone(), scored.probability, from));
                } else {
                    // A name that fits several of the cast, the tagged one among them, neither
                    // confirms nor contradicts the tag.
                    let tagged = normalize_name(&speaker);
                    if entry.is_some() || !labels.iter().any(|label| related_names(label, &tagged))
                    {
                        diagnostics.push("speaker_tag_model_disagreement".into());
                    }
                }
            }
        } else if let Some((scored, from)) = model_hit {
            speaker = cast_entry(&model_cast, &scored.labels())
                .map_or_else(|| scored.name.clone(), str::to_string);
            confidence = scored.probability;
            method = if from == SpeakerBasis::SpeakerModel {
                "speaker_model"
            } else {
                "narrative_model"
            }
            .into();
            model_score = Some((scored.character.clone(), scored.probability, from));
        } else if options.attribution == DialogueAttributionMode::ConservativeHeuristic
            && let Some((name, basis)) = turn.infer(&history)
        {
            speaker = name;
            (confidence, method) = match basis {
                CueBasis::Proximity => (0.65, "proximity".into()),
                CueBasis::Alternation => (0.45, "pattern".into()),
                _ => unreachable!("cast inference only returns proximity or alternation"),
            };
        }
        if speaker != "Unknown" {
            history.record(&speaker);
        }
        let (speaker_character, probability, basis) = match model_score {
            Some((character, probability, basis)) => (character, Some(probability), Some(basis)),
            None => (
                None,
                None,
                (speaker != "Unknown").then_some(SpeakerBasis::Heuristic),
            ),
        };
        lines.push(LocatedDialogueLine {
            speaker_character,
            probability,
            basis,
            line: DialogueLine {
                scene_id,
                quote: text[quote.content_start..quote.content_end].into(),
                speaker,
                confidence,
                method,
                tag_verb,
            },
            range: range(index, quote.content_start, quote.content_end),
            quotation_range: Some(range(index, quote.start, quote.end)),
            attribution_range: attribution,
            kind: DialogueKind::Direct,
        });
        if turn.conflict {
            diagnostics.push("conflicting_adjacent_speech_tags".into());
        }
        if turn.unresolved {
            diagnostics.push("unresolved_adjacent_speech_tag".into());
        }
    }
    for report in reports {
        let [start, end] = report.span;
        let index = offsets.as_ref().expect("reported source index");
        lines.push(LocatedDialogueLine {
            speaker_character: None,
            probability: None,
            basis: Some(SpeakerBasis::Heuristic),
            line: DialogueLine {
                scene_id,
                quote: text[start..end].into(),
                speaker: report.speaker,
                confidence: 0.8,
                method: "indirect_speech".into(),
                tag_verb: Some(report.verb),
            },
            range: range(index, start, end),
            quotation_range: None,
            attribution_range: Some(range(index, start, report.tag_end)),
            kind: DialogueKind::Indirect,
        });
    }
    lines.sort_by_key(|line| (line.range.byte_start, line.range.byte_end));
    let used = |basis| lines.iter().any(|line| line.basis == Some(basis));
    let (used_speaker_model, used_narrative_model) = (
        used(SpeakerBasis::SpeakerModel),
        used(SpeakerBasis::NarrativeModel),
    );
    if lines.iter().any(|line| line.line.speaker == "Unknown") {
        diagnostics.push("speaker_attribution_incomplete".into());
    }
    if lines
        .iter()
        .any(|line| matches!(line.line.method.as_str(), "proximity" | "pattern"))
    {
        diagnostics.push("heuristic_speakers_unverified".into());
    }
    let partial = !diagnostics.is_empty();
    diagnostics.push("quotation_candidates_are_not_verified_spoken_events".into());
    diagnostics.push("confidence_values_are_uncalibrated_rule_weights".into());
    diagnostics.sort();
    diagnostics.dedup();
    Ok(DialogueExtractionResult {
        availability: if partial {
            AnalysisAvailability::Partial
        } else {
            AnalysisAvailability::Complete
        },
        diagnostics,
        lines,
        model_identity: if used_speaker_model {
            sources.speaker.as_ref().map(|a| a.identity.clone())
        } else if used_narrative_model {
            sources.narrative.as_ref().map(|a| a.identity.clone())
        } else {
            None
        },
        narrative_model_identity: if used_speaker_model && used_narrative_model {
            sources.narrative.as_ref().map(|a| a.identity.clone())
        } else {
            None
        },
    })
}

#[cfg(test)]
mod scope_tests {
    use super::*;
    use narrative_graph::prose::MAX_DEPTH;

    #[test]
    fn shared_scopes_preserve_nested_original_ranges_and_spaced_apostrophes() {
        let text = "🜂 'Tis late. “They ’ll bring 'em and ‘nested’ words,” Alice said.";
        let scopes = super::super::quotation_scopes(text).unwrap();
        let start = text.find('“').unwrap();
        let end = text.find('”').unwrap() + '”'.len_utf8();
        assert_eq!(scopes.spans, [(start, end)]);
        assert!(scopes.diagnostics.is_empty());
        let extracted =
            extract_dialogue_checked(text, 0, &["Alice".into()], &Default::default()).unwrap();
        let range = extracted.lines[0].quotation_range.as_ref().unwrap();
        assert_eq!(scopes.spans, [(range.byte_start, range.byte_end)]);
    }
    #[test]
    fn unclosed_outer_scope_remains_a_barrier_despite_balanced_descendant_recovery() {
        let text = "Before ‘ unclosed parent with \"balanced\" inner words.";
        let scopes = super::super::quotation_scopes(text).unwrap();
        assert_eq!(scopes.spans, [(text.find('‘').unwrap(), text.len())]);
        assert!(
            scopes
                .diagnostics
                .contains(&"unbalanced_quote_delimiters".into())
        );
        let extracted = extract_dialogue_checked(text, 0, &[], &Default::default()).unwrap();
        assert_eq!(extracted.lines[0].line.quote, "balanced");
    }
    #[test]
    fn indirect_reports_inside_unclosed_quotation_are_not_promoted_to_facts() {
        let result = extract_dialogue_checked(
            "“Alice told Bob that the road was closed.",
            0,
            &["Alice".into(), "Bob".into()],
            &DialogueExtractionOptions {
                include_indirect: true,
                ..Default::default()
            },
        )
        .unwrap();
        assert!(result.lines.is_empty());
        assert!(
            result
                .diagnostics
                .contains(&"unbalanced_quote_delimiters".into())
        );
    }
    #[test]
    fn nested_scope_boundaries_exclude_lexical_and_escaped_apostrophes() {
        let text = r#"🜂 “Alice ’s words: ‘she waits’ and \"not a delimiter\".”"#;
        let scopes = super::super::quotation_scopes(text).unwrap();
        let expected: Vec<_> = text
            .char_indices()
            .filter(|(_, ch)| matches!(ch, '“' | '”' | '‘' | '’'))
            .filter(|(index, _)| *index != text.find('’').unwrap())
            .map(|(i, _)| i)
            .collect();
        assert_eq!(scopes.boundaries, expected);
    }
    #[test]
    fn repeated_structural_delimiters_have_a_separate_bounded_metadata_budget() {
        let max = 2 * MAX_LINES * MAX_DEPTH + MAX_DEPTH;
        for count in [max - 1, max, max + 1] {
            let text = "“x\n\n".repeat(count);
            let result = super::super::quotation_scopes(&text);
            assert_eq!(result.is_ok(), count <= max);
            if let Ok(result) = result {
                assert_eq!(result.boundaries.len(), count);
            }
        }
    }
    #[test]
    fn shared_scope_input_byte_boundaries_are_checked() {
        for bytes in [MAX_TEXT_BYTES - 1, MAX_TEXT_BYTES, MAX_TEXT_BYTES + 1] {
            assert_eq!(
                super::super::quotation_scopes(&" ".repeat(bytes)).is_ok(),
                bytes <= MAX_TEXT_BYTES
            );
        }
    }
}

#[cfg(test)]
mod indirect_tests {
    use super::*;

    fn render(text: &str, indirect: bool) -> String {
        let cast = ["Mira".to_string(), "Joss".to_string()];
        let options = DialogueExtractionOptions {
            include_indirect: indirect,
            ..Default::default()
        };
        let result = extract_dialogue_heuristic(text, 0, &cast, &options).unwrap();
        let mut out = format!("{:?}\n", result.diagnostics);
        for line in &result.lines {
            out += &format!(
                "{}|{}|{:?}|{}|{}|{}\n",
                line.line.quote,
                line.line.speaker,
                line.line.tag_verb,
                line.line.method,
                line.range.byte_start,
                line.range.byte_end
            );
        }
        out
    }

    const CORPUS: &[&str] = &[
        "Mira told Joss that the bridge was out.",
        "Mira told that Joss was late.",
        "Mira said that rain was coming.",
        "Mira said about the rain.",
        "Mira whispered Joss about it.",
        "Joss told Mira",
        "Mira told Joss thatch roofs leak.",
        "Mira told Joss that",
        "Mira told Joss about",
        "Mira told Joss THAT it was over.",
        "Mira told Joss\nthat it was over.",
        "Mira told\tthat it was over.",
        "Mira told Joss, that is, nothing.",
        "Mira told Joss the news and that was all.",
        "Mira told Joss the news and thatch was all.",
        "Mira warned Joss. That was all.",
        "Mira reminded Joss aboutX nothing. Joss assured Mira about it.",
        "Joss said that Mira told Joss that it rained. Mira told Joss that.",
        "Mira told Mira told Mira that it rained.",
        "Mira told Joss \u{201c}that\u{201d} it rained.",
        "\u{201c}Mira told Joss that\u{201d} he said. Mira told Joss that again.",
        "Mira explained  that\u{00a0}it rained.",
        "Mira mentioned Joss\u{00a0}that it rained.",
        "Mira said Joss that",
        "Mira smiled at Joss that night. Joss informed Mira about Joss",
    ];

    const GOLDEN: &[&str] = &[
        "[\"confidence_values_are_uncalibrated_rule_weights\", \"quotation_candidates_are_not_verified_spoken_events\"]\nMira told Joss that the bridge was out.|Mira|Some(\"told\")|indirect_speech|0|39\n",
        "[\"confidence_values_are_uncalibrated_rule_weights\", \"quotation_candidates_are_not_verified_spoken_events\"]\n",
        "[\"confidence_values_are_uncalibrated_rule_weights\", \"quotation_candidates_are_not_verified_spoken_events\"]\nMira told that Joss was late.|Mira|Some(\"told\")|indirect_speech|0|29\n",
        "[\"confidence_values_are_uncalibrated_rule_weights\", \"quotation_candidates_are_not_verified_spoken_events\"]\n",
        "[\"confidence_values_are_uncalibrated_rule_weights\", \"quotation_candidates_are_not_verified_spoken_events\"]\nMira said that rain was coming.|Mira|Some(\"said\")|indirect_speech|0|31\n",
        "[\"confidence_values_are_uncalibrated_rule_weights\", \"quotation_candidates_are_not_verified_spoken_events\"]\n",
        "[\"confidence_values_are_uncalibrated_rule_weights\", \"quotation_candidates_are_not_verified_spoken_events\"]\nMira said about the rain.|Mira|Some(\"said\")|indirect_speech|0|25\n",
        "[\"confidence_values_are_uncalibrated_rule_weights\", \"quotation_candidates_are_not_verified_spoken_events\"]\n",
        "[\"confidence_values_are_uncalibrated_rule_weights\", \"quotation_candidates_are_not_verified_spoken_events\"]\nMira whispered Joss about it.|Mira|Some(\"whispered\")|indirect_speech|0|29\n",
        "[\"confidence_values_are_uncalibrated_rule_weights\", \"quotation_candidates_are_not_verified_spoken_events\"]\n",
        "[\"confidence_values_are_uncalibrated_rule_weights\", \"quotation_candidates_are_not_verified_spoken_events\"]\n",
        "[\"confidence_values_are_uncalibrated_rule_weights\", \"quotation_candidates_are_not_verified_spoken_events\"]\n",
        "[\"confidence_values_are_uncalibrated_rule_weights\", \"quotation_candidates_are_not_verified_spoken_events\"]\n",
        "[\"confidence_values_are_uncalibrated_rule_weights\", \"quotation_candidates_are_not_verified_spoken_events\"]\n",
        "[\"confidence_values_are_uncalibrated_rule_weights\", \"quotation_candidates_are_not_verified_spoken_events\"]\nMira told Joss that|Mira|Some(\"told\")|indirect_speech|0|19\n",
        "[\"confidence_values_are_uncalibrated_rule_weights\", \"quotation_candidates_are_not_verified_spoken_events\"]\n",
        "[\"confidence_values_are_uncalibrated_rule_weights\", \"quotation_candidates_are_not_verified_spoken_events\"]\nMira told Joss about|Mira|Some(\"told\")|indirect_speech|0|20\n",
        "[\"confidence_values_are_uncalibrated_rule_weights\", \"quotation_candidates_are_not_verified_spoken_events\"]\n",
        "[\"confidence_values_are_uncalibrated_rule_weights\", \"quotation_candidates_are_not_verified_spoken_events\"]\nMira told Joss THAT it was over.|Mira|Some(\"told\")|indirect_speech|0|32\n",
        "[\"confidence_values_are_uncalibrated_rule_weights\", \"quotation_candidates_are_not_verified_spoken_events\"]\n",
        "[\"confidence_values_are_uncalibrated_rule_weights\", \"quotation_candidates_are_not_verified_spoken_events\"]\n",
        "[\"confidence_values_are_uncalibrated_rule_weights\", \"quotation_candidates_are_not_verified_spoken_events\"]\n",
        "[\"confidence_values_are_uncalibrated_rule_weights\", \"quotation_candidates_are_not_verified_spoken_events\"]\nMira told\tthat it was over.|Mira|Some(\"told\")|indirect_speech|0|27\n",
        "[\"confidence_values_are_uncalibrated_rule_weights\", \"quotation_candidates_are_not_verified_spoken_events\"]\n",
        "[\"confidence_values_are_uncalibrated_rule_weights\", \"quotation_candidates_are_not_verified_spoken_events\"]\nMira told Joss, that is, nothing.|Mira|Some(\"told\")|indirect_speech|0|33\n",
        "[\"confidence_values_are_uncalibrated_rule_weights\", \"quotation_candidates_are_not_verified_spoken_events\"]\n",
        "[\"confidence_values_are_uncalibrated_rule_weights\", \"quotation_candidates_are_not_verified_spoken_events\"]\nMira told Joss the news and that was all.|Mira|Some(\"told\")|indirect_speech|0|41\n",
        "[\"confidence_values_are_uncalibrated_rule_weights\", \"quotation_candidates_are_not_verified_spoken_events\"]\n",
        "[\"confidence_values_are_uncalibrated_rule_weights\", \"quotation_candidates_are_not_verified_spoken_events\"]\n",
        "[\"confidence_values_are_uncalibrated_rule_weights\", \"quotation_candidates_are_not_verified_spoken_events\"]\n",
        "[\"confidence_values_are_uncalibrated_rule_weights\", \"quotation_candidates_are_not_verified_spoken_events\"]\n",
        "[\"confidence_values_are_uncalibrated_rule_weights\", \"quotation_candidates_are_not_verified_spoken_events\"]\n",
        "[\"confidence_values_are_uncalibrated_rule_weights\", \"quotation_candidates_are_not_verified_spoken_events\"]\nJoss assured Mira about it.|Joss|Some(\"assured\")|indirect_speech|35|62\n",
        "[\"confidence_values_are_uncalibrated_rule_weights\", \"quotation_candidates_are_not_verified_spoken_events\"]\n",
        "[\"confidence_values_are_uncalibrated_rule_weights\", \"quotation_candidates_are_not_verified_spoken_events\"]\nJoss said that Mira told Joss that it rained.|Joss|Some(\"said\")|indirect_speech|0|45\n",
        "[\"confidence_values_are_uncalibrated_rule_weights\", \"quotation_candidates_are_not_verified_spoken_events\"]\n",
        "[\"confidence_values_are_uncalibrated_rule_weights\", \"quotation_candidates_are_not_verified_spoken_events\"]\nMira told Mira told Mira that it rained.|Mira|Some(\"told\")|indirect_speech|0|40\n",
        "[\"confidence_values_are_uncalibrated_rule_weights\", \"quotation_candidates_are_not_verified_spoken_events\"]\n",
        "[\"confidence_values_are_uncalibrated_rule_weights\", \"quotation_candidates_are_not_verified_spoken_events\", \"speaker_attribution_incomplete\"]\nthat|Unknown|None|unknown|18|22\n",
        "[\"confidence_values_are_uncalibrated_rule_weights\", \"quotation_candidates_are_not_verified_spoken_events\", \"speaker_attribution_incomplete\"]\nthat|Unknown|None|unknown|18|22\n",
        "[\"confidence_values_are_uncalibrated_rule_weights\", \"quotation_candidates_are_not_verified_spoken_events\", \"speaker_attribution_incomplete\", \"unresolved_adjacent_speech_tag\"]\nMira told Joss that|Unknown|None|unknown|3|22\nMira told Joss that again.|Mira|Some(\"told\")|indirect_speech|35|61\n",
        "[\"confidence_values_are_uncalibrated_rule_weights\", \"quotation_candidates_are_not_verified_spoken_events\", \"speaker_attribution_incomplete\", \"unresolved_adjacent_speech_tag\"]\nMira told Joss that|Unknown|None|unknown|3|22\n",
        "[\"confidence_values_are_uncalibrated_rule_weights\", \"quotation_candidates_are_not_verified_spoken_events\"]\n",
        "[\"confidence_values_are_uncalibrated_rule_weights\", \"quotation_candidates_are_not_verified_spoken_events\"]\n",
        "[\"confidence_values_are_uncalibrated_rule_weights\", \"quotation_candidates_are_not_verified_spoken_events\"]\n",
        "[\"confidence_values_are_uncalibrated_rule_weights\", \"quotation_candidates_are_not_verified_spoken_events\"]\n",
        "[\"confidence_values_are_uncalibrated_rule_weights\", \"quotation_candidates_are_not_verified_spoken_events\"]\nMira said Joss that|Mira|Some(\"said\")|indirect_speech|0|19\n",
        "[\"confidence_values_are_uncalibrated_rule_weights\", \"quotation_candidates_are_not_verified_spoken_events\"]\n",
        "[\"confidence_values_are_uncalibrated_rule_weights\", \"quotation_candidates_are_not_verified_spoken_events\"]\nJoss informed Mira about Joss|Joss|Some(\"informed\")|indirect_speech|32|61\n",
        "[\"confidence_values_are_uncalibrated_rule_weights\", \"quotation_candidates_are_not_verified_spoken_events\"]\n",
    ];

    #[test]
    fn indirect_scan_output_is_unchanged_on_edge_sentences() {
        let mut actual = Vec::new();
        for text in CORPUS {
            for indirect in [true, false] {
                actual.push(render(text, indirect));
            }
        }
        if GOLDEN.is_empty() {
            for item in &actual {
                println!("GOLDEN<<{}>>", item.escape_debug());
            }
            panic!("golden not recorded");
        }
        assert_eq!(actual.len(), GOLDEN.len());
        for (index, (got, want)) in actual.iter().zip(GOLDEN).enumerate() {
            assert_eq!(got, want, "case {}", index);
        }
    }

    #[test]
    fn direct_and_indirect_lines_share_the_extraction_limit() {
        let options = DialogueExtractionOptions {
            include_indirect: true,
            ..Default::default()
        };
        for count in [MAX_LINES - 1, MAX_LINES, MAX_LINES + 1] {
            let text = format!(
                "“Wait.”\n{}",
                "Mira said that it rained.\n".repeat(count - 1)
            );
            let result = extract_dialogue_heuristic(&text, 0, &["Mira".into()], &options);
            if count > MAX_LINES {
                assert!(result.is_err());
            } else {
                let lines = result.unwrap().lines;
                assert_eq!(lines.len(), count);
                assert_eq!(lines[0].kind, DialogueKind::Direct);
                assert_eq!(lines[count - 1].kind, DialogueKind::Indirect);
            }
        }
    }

    #[test]
    #[ignore = "timing; bound is generous"]
    fn indirect_scan_is_not_quadratic_in_sentence_length() {
        for unit in ["Alice ", "Alice told "] {
            let text = unit.repeat(1_000_000 / unit.len());
            let started = std::time::Instant::now();
            let options = DialogueExtractionOptions {
                include_indirect: true,
                ..Default::default()
            };
            let result = extract_dialogue_checked(&text, 0, &["Alice".into()], &options);
            let elapsed = started.elapsed();
            println!("unit={unit:?} bytes={} elapsed={elapsed:?}", text.len());
            drop(result);
            assert!(elapsed.as_secs() < 5, "{elapsed:?}");
        }
    }
}

#[cfg(test)]
mod source_tests {
    use super::*;
    use crate::onnx::{checked::ModelKind, model::ModelIdentity, model::ModelVerification};

    const LIMIT: usize = 1024 * 1024;
    const TEXT: &str = "\"Light the lamp.\" \"Not yet.\" \"Then we wait,\" said Odile.";

    fn identity(kind: ModelKind) -> ModelIdentity {
        ModelIdentity {
            kind,
            verification: ModelVerification::VerifiedManifestV1,
            manifest: None,
        }
    }

    fn scored(name: &str, character: Option<&str>, probability: f64) -> Option<Scored> {
        Some(Scored {
            name: name.into(),
            aliases: Vec::new(),
            character: character.map(Into::into),
            probability,
        })
    }

    fn run(
        speaker: Option<Vec<Option<Scored>>>,
        narrative: Option<Vec<Option<Scored>>>,
    ) -> DialogueExtractionResult {
        let cast = vec!["Odile".to_string(), "Brannoc".to_string()];
        let options = DialogueExtractionOptions::default();
        extract_with(TEXT, 0, &cast, &options, |_, _, _| Sources {
            speaker: speaker.map(|per_quote| Attribution {
                per_quote,
                identity: identity(ModelKind::SpeakerMultihead),
            }),
            narrative: narrative.map(|per_quote| Attribution {
                per_quote,
                identity: identity(ModelKind::NarrativeMultitask),
            }),
        })
        .unwrap()
    }

    fn bases(result: &DialogueExtractionResult) -> Vec<Option<SpeakerBasis>> {
        result.lines.iter().map(|line| line.basis).collect()
    }

    #[test]
    fn exact_matches_preserve_the_first_enclosing_interrupted_quote() {
        let quotes = [2..30, 5..22, 10..19, 10..14, 34..39];
        let spans = [
            (0, 2),
            (2, 4),
            (10, 14),
            (16, 18),
            (25, 30),
            (32, 36),
            (37, 39),
        ];
        assert_eq!(
            speaker_quote_indices(&spans, quotes.into_iter()).collect::<Vec<_>>(),
            [None, Some(0), Some(3), Some(0), Some(0), None, Some(4)]
        );
    }

    #[test]
    fn heuristic_only_marks_tagged_lines_and_leaves_the_rest_unknown() {
        let result = run(None, None);
        assert_eq!(bases(&result), [None, None, Some(SpeakerBasis::Heuristic)]);
        assert_eq!(result.lines[2].line.speaker, "Odile");
        assert_eq!(result.lines[2].probability, None);
        assert!(result.model_identity.is_none());
    }

    #[test]
    fn speaker_model_is_asked_first_with_graph_character_and_probability() {
        let result = run(
            Some(vec![
                scored("Brannoc", Some("c1"), 0.9),
                scored("Odile", Some("c0"), 0.8),
                scored("Odile", Some("c0"), 0.7),
            ]),
            Some(vec![scored("Other", None, 0.5); 3]),
        );
        assert_eq!(
            bases(&result),
            [
                Some(SpeakerBasis::SpeakerModel),
                Some(SpeakerBasis::SpeakerModel),
                Some(SpeakerBasis::SpeakerModel),
            ]
        );
        assert_eq!(result.lines[0].line.speaker, "Brannoc");
        assert_eq!(result.lines[0].speaker_character.as_deref(), Some("c1"));
        assert_eq!(result.lines[0].probability, Some(0.9));
        assert_eq!(result.lines[2].line.speaker, "Odile");
        assert_eq!(result.lines[2].line.method, "explicit_tag");
        assert_eq!(result.lines[2].speaker_character.as_deref(), Some("c0"));
        assert_eq!(result.lines[2].probability, Some(0.7));
        assert!(result.narrative_model_identity.is_none());
        assert_eq!(
            result.model_identity.unwrap().kind,
            ModelKind::SpeakerMultihead
        );
    }

    #[test]
    fn narrative_model_alone_has_narrative_basis_and_no_character_id() {
        let result = run(None, Some(vec![scored("Brannoc", None, 0.6), None, None]));
        assert_eq!(result.lines[0].basis, Some(SpeakerBasis::NarrativeModel));
        assert_eq!(result.lines[0].speaker_character, None);
        assert_eq!(result.lines[0].probability, Some(0.6));
        assert_eq!(result.lines[1].basis, None);
        assert_eq!(
            result.model_identity.unwrap().kind,
            ModelKind::NarrativeMultitask
        );
    }

    #[test]
    fn a_quote_the_speaker_model_omits_falls_back_to_the_narrative_model() {
        let result = run(
            Some(vec![scored("Brannoc", Some("c1"), 0.9), None, None]),
            Some(vec![
                scored("Odile", None, 0.5),
                scored("Odile", None, 0.4),
                None,
            ]),
        );
        assert_eq!(result.lines[0].basis, Some(SpeakerBasis::SpeakerModel));
        assert_eq!(result.lines[1].basis, Some(SpeakerBasis::NarrativeModel));
        assert_eq!(result.lines[1].line.speaker, "Odile");
        assert_eq!(result.lines[1].speaker_character, None);
    }

    #[test]
    fn unscored_quotes_fall_through_to_the_heuristic() {
        let cast = vec!["Odile".to_string(), "Brannoc".to_string()];
        let options = DialogueExtractionOptions {
            attribution: DialogueAttributionMode::ConservativeHeuristic,
            ..Default::default()
        };
        let text = "\"Light the lamp.\" Brannoc waited.";
        let result = extract_with(text, 0, &cast, &options, |_, _, _| Sources {
            speaker: Some(Attribution {
                per_quote: vec![None],
                identity: identity(ModelKind::SpeakerMultihead),
            }),
            narrative: None,
        })
        .unwrap();
        assert_eq!(result.lines[0].line.speaker, "Brannoc");
        assert_eq!(result.lines[0].basis, Some(SpeakerBasis::Heuristic));
    }

    #[test]
    fn alternation_uses_the_last_two_distinct_model_speakers() {
        let options = DialogueExtractionOptions {
            attribution: DialogueAttributionMode::ConservativeHeuristic,
            ..Default::default()
        };
        let text = "“One.” “Two.” “Three.” “Four.” “Five.”";
        let cast = ["Odile", "Brannoc", "Mira"].map(String::from);
        let result = extract_with(text, 0, &cast, &options, |_, _, _| Sources {
            speaker: Some(Attribution {
                per_quote: vec![
                    scored("Odile", Some("c0"), 0.9),
                    scored("Brannoc", Some("c1"), 0.8),
                    scored("Odile", Some("c0"), 0.7),
                    scored("Mira", Some("c2"), 0.9),
                    None,
                ],
                identity: identity(ModelKind::SpeakerMultihead),
            }),
            narrative: None,
        })
        .unwrap();
        let inferred = &result.lines[4];
        assert_eq!(inferred.line.speaker, "Odile");
        assert_eq!(inferred.line.method, "pattern");
        assert_eq!(inferred.basis, Some(SpeakerBasis::Heuristic));
        assert_eq!(inferred.probability, None);
    }

    #[test]
    fn a_tag_naming_another_character_than_the_model_keeps_the_tag_and_reports_it() {
        let result = run(
            Some(vec![
                scored("Brannoc", Some("c1"), 0.9),
                None,
                scored("Brannoc", Some("c1"), 0.7),
            ]),
            None,
        );
        let line = &result.lines[2];
        assert_eq!(line.line.speaker, "Odile");
        assert_eq!(line.basis, Some(SpeakerBasis::Heuristic));
        assert_eq!(
            (line.speaker_character.as_deref(), line.probability),
            (None, None)
        );
        assert!(
            result
                .diagnostics
                .contains(&"speaker_tag_model_disagreement".to_string())
        );
        assert_eq!(result.availability, AnalysisAvailability::Partial);
    }

    #[test]
    fn a_model_character_is_matched_to_the_cast_by_a_whole_word_name() {
        let cast = vec!["Odile Marrow".to_string(), "Brannoc Vell".to_string()];
        let options = DialogueExtractionOptions::default();
        let text = "\"Light the lamp.\" \"Not yet.\"";
        let result = extract_with(text, 0, &cast, &options, |_, _, _| Sources {
            speaker: Some(Attribution {
                per_quote: vec![
                    scored("Odile", Some("odile"), 0.9),
                    scored("Marrowfield", Some("marrowfield"), 0.8),
                ],
                identity: identity(ModelKind::SpeakerMultihead),
            }),
            narrative: None,
        })
        .unwrap();
        assert_eq!(result.lines[0].line.speaker, "Odile Marrow");
        assert_eq!(result.lines[0].speaker_character.as_deref(), Some("odile"));
        assert_eq!(
            result.lines[1].line.speaker, "Marrowfield",
            "not a whole word"
        );
        let ambiguous = vec!["Odile Marrow".to_string(), "Odile Vell".to_string()];
        let result = extract_with(text, 0, &ambiguous, &options, |_, _, _| Sources {
            speaker: Some(Attribution {
                per_quote: vec![scored("Odile", None, 0.9), None],
                identity: identity(ModelKind::SpeakerMultihead),
            }),
            narrative: None,
        })
        .unwrap();
        assert_eq!(result.lines[0].line.speaker, "Odile");
    }

    #[test]
    fn the_cast_entry_of_a_model_character() {
        let answer = |name: &str, aliases: &[&str]| Scored {
            name: name.into(),
            aliases: aliases.iter().map(|alias| alias.to_string()).collect(),
            character: None,
            probability: 0.9,
        };
        for (cast, name, aliases, expected) in [
            (&["Mrs Marrow"][..], "Mr Marrow", &["Marrow"][..], None),
            (
                &["Odile Marrow"],
                "The captain",
                &["Captain Odile", "Odile Marrow"],
                Some("Odile Marrow"),
            ),
            (&["Odile Marrow"], "Marrow", &[], Some("Odile Marrow")),
            (&["odile", "Odile"], "Odile", &[], Some("Odile")),
            (&["Odile", "Mira"], "Odile", &["Mira"], None),
            (&["Odile", "Mira"], "Odile", &["ODILE"], Some("Odile")),
            (
                &["Lady O’Neil"],
                "The captain",
                &["lady  o'neil"],
                Some("Lady O’Neil"),
            ),
            (
                &["Lady Odile Marrow"],
                "The captain",
                &["Odile Marrow"],
                Some("Lady Odile Marrow"),
            ),
            (
                &["Odile", "Odile Marrow"],
                "Odile Marrow",
                &[],
                Some("Odile Marrow"),
            ),
        ] {
            let cast: Vec<_> = cast.iter().map(|entry| entry.to_string()).collect();
            assert_eq!(
                cast_entry(&model_cast(&cast), &answer(name, aliases).labels()),
                expected,
                "{name} in {cast:?}"
            );
        }
    }

    #[test]
    fn a_tag_takes_the_model_score_only_from_the_same_cast_entry() {
        let disagreement = "speaker_tag_model_disagreement".to_string();
        for (cast, model, scored_line, reported) in [
            (
                ["Odile Marrow", "Brannoc Marrow"],
                "Odile Marrow",
                true,
                false,
            ),
            (["Odile Marrow", "Brannoc Marrow"], "Marrow", false, false),
            (["odile marrow", "Odile Marrow"], "ODILE", true, false),
            (
                ["Odile Marrow", "Brannoc Marrow"],
                "Brannoc Marrow",
                false,
                true,
            ),
            (["Odile Marrow", "Odile"], "Odile", false, true),
        ] {
            let cast = cast.map(String::from).to_vec();
            let result = extract_with(
                "\"Not yet,\" said Odile Marrow.",
                0,
                &cast,
                &DialogueExtractionOptions::default(),
                |_, _, _| Sources {
                    speaker: Some(Attribution {
                        per_quote: vec![scored(model, Some("c1"), 0.9)],
                        identity: identity(ModelKind::SpeakerMultihead),
                    }),
                    narrative: None,
                },
            )
            .unwrap();
            let line = &result.lines[0];
            assert_eq!(line.line.speaker, "Odile Marrow");
            assert_eq!(
                line.probability.is_some(),
                scored_line,
                "{model} in {cast:?}"
            );
            assert_eq!(
                result.diagnostics.contains(&disagreement),
                reported,
                "{model} in {cast:?}"
            );
        }
    }

    #[test]
    fn a_fallback_rule_of_the_narrative_model_is_no_model_answer() {
        use crate::continuity::narrative::{NarrativeQuote, SpeakerSource};
        let quote = |speaker_source| NarrativeQuote {
            start: 0,
            end: 5,
            speaker: Some(0),
            confidence: 0.4,
            speaker_source,
        };
        for (source, probability) in [
            (SpeakerSource::Model, Some(0.4)),
            (SpeakerSource::Nearest, None),
        ] {
            let answer = narrative_answer(&quote(source), Some("Odile"));
            assert_eq!(answer.map(|a| a.probability), probability, "{source:?}");
        }
        assert!(narrative_answer(&quote(SpeakerSource::Model), None).is_none());
    }

    #[test]
    fn model_identity_names_only_models_that_attributed_a_line() {
        // The narrative model was consulted, but tags and Unknown account for every line.
        let result = run(None, Some(vec![None, None, None]));
        assert!(result.model_identity.is_none());
        assert!(result.narrative_model_identity.is_none());
        // Both models attributed lines: each line's model is identified.
        let result = run(
            Some(vec![scored("Brannoc", Some("c1"), 0.9), None, None]),
            Some(vec![None, scored("Odile", None, 0.4), None]),
        );
        assert_eq!(
            result.model_identity.unwrap().kind,
            ModelKind::SpeakerMultihead
        );
        assert_eq!(
            result.narrative_model_identity.unwrap().kind,
            ModelKind::NarrativeMultitask
        );
        // The speaker model was consulted but a tag won every line it scored differently.
        let result = run(
            Some(vec![None, None, scored("Brannoc", Some("c1"), 0.9)]),
            None,
        );
        assert!(result.model_identity.is_none());
    }

    #[test]
    fn a_model_failure_leaves_the_heuristic_lines_and_makes_the_result_partial() {
        use crate::onnx::checked::ModelFailure;
        assert_eq!(
            fallback_diagnostic(&ModelFailure::execution("speaker_text_limit")).as_deref(),
            Some("model_fallback:speaker_text_limit")
        );
        assert_eq!(
            fallback_diagnostic(&ModelFailure::unavailable("model_bytes_missing")),
            None
        );
        let cast = vec!["Odile".to_string()];
        let result = extract_with(
            TEXT,
            0,
            &cast,
            &DialogueExtractionOptions::default(),
            |_, _, diagnostics| {
                diagnostics.extend(fallback_diagnostic(&ModelFailure::execution(
                    "speaker_text_limit",
                )));
                Sources::default()
            },
        )
        .unwrap();
        assert_eq!(result.availability, AnalysisAvailability::Partial);
        assert!(
            result
                .diagnostics
                .contains(&"model_fallback:speaker_text_limit".to_string())
        );
        assert_eq!(result.lines[2].basis, Some(SpeakerBasis::Heuristic));
        assert_eq!(
            result.lines[0].basis, None,
            "untagged quotes stay unattributed"
        );
        assert!(result.model_identity.is_none());
    }

    #[test]
    fn texts_around_one_mebibyte_are_extracted_without_a_model() {
        let opening = "\"Light the lamp,\" said Odile. ";
        let filler = "The tide rose slowly. ";
        let cast = vec!["Odile".to_string()];
        for len in [LIMIT - 1, LIMIT, LIMIT + 1] {
            let mut text = format!("{opening}{}", filler.repeat(len / filler.len() + 1));
            text.truncate(len);
            let result =
                extract_dialogue_checked(&text, 0, &cast, &DialogueExtractionOptions::default())
                    .unwrap();
            assert!(!result.lines.is_empty(), "len {len}");
            assert!(
                result
                    .diagnostics
                    .iter()
                    .all(|d| !d.starts_with("model_fallback"))
            );
            assert!(result.model_identity.is_none());
        }
    }
}
