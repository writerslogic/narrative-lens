use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use super::{DialogueLine, speech_verbs};
use crate::{
    Result,
    craft::lexicon::is_word_char as word_char,
    manuscript::TextRange,
    substrate::{common_types::invalid, offsets::OffsetIndex, utils::AnalysisAvailability},
};

const MAX_TEXT_BYTES: usize = 16 * 1024 * 1024;
const MAX_LINES: usize = 10_000;
const MAX_DEPTH: usize = 32;
const TAG_WINDOW: usize = 512;
const NAME_WINDOW: usize = 256;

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

fn name_char(ch: char) -> bool {
    word_char(ch) || matches!(ch, '\'' | '’' | '-')
}
fn normalize_name(text: &str) -> String {
    text.split_whitespace()
        .map(|part| part.replace('’', "'").to_lowercase())
        .collect::<Vec<_>>()
        .join(" ")
}

#[derive(Clone)]
struct NameIdentity {
    speaker: Option<String>,
    full: bool,
}

fn name_title(word: &str) -> bool {
    matches!(
        word.to_ascii_lowercase().as_str(),
        "mr" | "mrs" | "ms" | "dr" | "sir" | "lady" | "lord" | "miss"
    )
}

fn incompatible_before(text: &str) -> bool {
    let text = text.trim_end_matches([' ', '\t']);
    if !text.chars().next_back().is_some_and(word_char) {
        return false;
    }
    let start = text
        .char_indices()
        .rev()
        .find(|(_, ch)| !word_char(*ch))
        .map_or(0, |(i, ch)| i + ch.len_utf8());
    let word = &text[start..];
    let lower = word.to_ascii_lowercase();
    word.chars().next().is_some_and(char::is_uppercase)
        && !name_title(word)
        && !speech_verbs().contains(lower.as_str())
        && !matches!(
            lower.as_str(),
            "and" | "but" | "then" | "so" | "now" | "finally" | "suddenly" | "meanwhile"
        )
}

fn incompatible_after(text: &str, end: usize) -> bool {
    let remainder = text[end..].trim_start_matches([' ', '\t']);
    if !remainder.chars().next().is_some_and(char::is_uppercase) {
        return false;
    }
    !speech_verbs().contains(edge_word(remainder, false).as_str())
}

#[derive(Default)]
struct NameNode {
    children: BTreeMap<char, usize>,
    terminal: Option<NameIdentity>,
}
struct Names {
    forward: Vec<NameNode>,
    backward: Vec<NameNode>,
}
struct NameMatch {
    speaker: Option<String>,
    start: usize,
    end: usize,
}

impl Names {
    fn new(cast: &[String]) -> Self {
        let mut full = BTreeMap::<String, String>::new();
        for name in cast {
            full.entry(normalize_name(name))
                .and_modify(|value| {
                    if name < value {
                        *value = name.clone();
                    }
                })
                .or_insert_with(|| name.clone());
        }
        let mut aliases = BTreeMap::<String, BTreeSet<String>>::new();
        for (key, canonical) in &full {
            aliases
                .entry(key.clone())
                .or_default()
                .insert(canonical.clone());
            let parts: Vec<_> = key.split_whitespace().collect();
            for short in [parts.first().copied(), parts.last().copied()]
                .into_iter()
                .flatten()
            {
                if !full.contains_key(short)
                    && ![
                        "a", "an", "the", "mr.", "mrs.", "ms.", "dr.", "sir", "lady", "lord",
                    ]
                    .contains(&short)
                {
                    aliases
                        .entry(short.into())
                        .or_default()
                        .insert(canonical.clone());
                }
            }
        }
        let mut names = Self {
            forward: vec![NameNode::default()],
            backward: vec![NameNode::default()],
        };
        for (alias, identities) in aliases {
            let terminal = NameIdentity {
                full: full.contains_key(&alias),
                speaker: if identities.len() == 1 {
                    identities.into_iter().next()
                } else {
                    None
                },
            };
            Self::insert(&mut names.forward, alias.chars(), terminal.clone());
            Self::insert(&mut names.backward, alias.chars().rev(), terminal);
        }
        names
    }
    fn insert(
        nodes: &mut Vec<NameNode>,
        chars: impl Iterator<Item = char>,
        terminal: NameIdentity,
    ) {
        let mut node = 0;
        for ch in chars {
            node = if let Some(&child) = nodes[node].children.get(&ch) {
                child
            } else {
                let child = nodes.len();
                nodes.push(NameNode::default());
                nodes[node].children.insert(ch, child);
                child
            };
        }
        nodes[node].terminal = Some(terminal);
    }
    fn prefix(&self, text: &str) -> Option<NameMatch> {
        let trimmed = text.trim_start();
        let base = text.len() - trimmed.len();
        let mut node = 0;
        let mut space = false;
        let mut best = None;
        for (position, ch) in trimmed.char_indices() {
            if position > NAME_WINDOW {
                break;
            }
            let mapped = if ch.is_whitespace() {
                if space {
                    continue;
                }
                space = true;
                ' '
            } else {
                space = false;
                if ch == '’' { '\'' } else { ch }
            };
            for unit in mapped.to_lowercase() {
                let Some(&next) = self.forward[node].children.get(&unit) else {
                    return best;
                };
                node = next;
            }
            let end = base + position + ch.len_utf8();
            if text[end..]
                .chars()
                .next()
                .is_none_or(|next| !name_char(next))
                && let Some(identity) = &self.forward[node].terminal
            {
                best = Some(NameMatch {
                    speaker: if !identity.full && incompatible_after(text, end) {
                        None
                    } else {
                        identity.speaker.clone()
                    },
                    start: base,
                    end,
                });
            }
        }
        best
    }
    fn suffix(&self, text: &str) -> Option<NameMatch> {
        let trimmed = text.trim_end();
        let mut node = 0;
        let mut space = false;
        let mut best = None;
        for (position, ch) in trimmed.char_indices().rev() {
            if trimmed.len() - position > NAME_WINDOW {
                break;
            }
            let mapped = if ch.is_whitespace() {
                if space {
                    continue;
                }
                space = true;
                ' '
            } else {
                space = false;
                if ch == '’' { '\'' } else { ch }
            };
            for unit in mapped.to_lowercase().rev() {
                let Some(&next) = self.backward[node].children.get(&unit) else {
                    return best;
                };
                node = next;
            }
            if trimmed[..position]
                .chars()
                .next_back()
                .is_none_or(|previous| !name_char(previous))
                && let Some(identity) = &self.backward[node].terminal
            {
                best = Some(NameMatch {
                    speaker: if !identity.full && incompatible_before(&trimmed[..position]) {
                        None
                    } else {
                        identity.speaker.clone()
                    },
                    start: position,
                    end: trimmed.len(),
                });
            }
        }
        best
    }
    fn in_text(&self, text: &str) -> BTreeSet<String> {
        let mut found = BTreeSet::new();
        for (position, ch) in text.char_indices() {
            if word_char(ch)
                && text[..position]
                    .chars()
                    .next_back()
                    .is_none_or(|previous| !name_char(previous))
                && let Some(name) = self.prefix(&text[position..])
                && let Some(identity) = name.speaker
            {
                found.insert(identity);
            }
        }
        found
    }
}

#[derive(Clone, Copy)]
struct Quote {
    start: usize,
    end: usize,
    content_start: usize,
    content_end: usize,
}
pub(crate) struct QuotationScopes {
    pub spans: Vec<(usize, usize)>,
    pub diagnostics: Vec<String>,
    pub boundaries: Vec<usize>,
    quotes: Vec<Quote>,
}

struct ScannedQuotes {
    quotes: Vec<Quote>,
    diagnostics: Vec<String>,
    unclosed: Option<(usize, usize)>,
    boundaries: Vec<usize>,
}

struct Frame {
    opening: char,
    closing: char,
    start: usize,
    content_start: usize,
}

fn edge_word(text: &str, from_end: bool) -> String {
    if from_end {
        text.chars()
            .rev()
            .take_while(|ch| word_char(*ch))
            .take(16)
            .collect::<String>()
            .chars()
            .rev()
            .collect::<String>()
            .to_ascii_lowercase()
    } else {
        text.chars()
            .take_while(|ch| word_char(*ch))
            .take(16)
            .collect::<String>()
            .to_ascii_lowercase()
    }
}

fn lexical_apostrophe(
    text: &str,
    position: usize,
    ch: char,
    previous: Option<char>,
    next: Option<char>,
) -> bool {
    if !matches!(ch, '\'' | '‘' | '’') {
        return false;
    }
    if previous.is_some_and(word_char) && next.is_some_and(word_char) {
        return true;
    }
    if ch == '‘' {
        return false;
    }
    let after = &text[position + ch.len_utf8()..];
    let right = edge_word(after.trim_start_matches([' ', '\t']), false);
    if next.is_some_and(word_char)
        && matches!(
            right.as_str(),
            "tis" | "twas" | "twere" | "twill" | "em" | "cause" | "bout" | "round"
        )
    {
        return true;
    }
    let before = text[..position].trim_end_matches([' ', '\t']);
    if !before.chars().next_back().is_some_and(word_char) {
        return false;
    }
    let left = edge_word(before, true);
    let pronoun = matches!(
        left.as_str(),
        "i" | "you"
            | "he"
            | "she"
            | "it"
            | "we"
            | "they"
            | "who"
            | "what"
            | "where"
            | "when"
            | "how"
            | "why"
            | "there"
            | "that"
    );
    match right.as_str() {
        "s" => true,
        "m" => left == "i",
        "d" | "ll" => pronoun,
        "re" => matches!(
            left.as_str(),
            "you" | "we" | "they" | "who" | "what" | "where" | "how" | "there"
        ),
        "ve" => {
            pronoun
                || matches!(
                    left.as_str(),
                    "would" | "could" | "should" | "must" | "might"
                )
        }
        "t" => left.ends_with('n'),
        _ => false,
    }
}

fn scan_quotes(text: &str) -> Result<ScannedQuotes> {
    let mut completed = Vec::<Quote>::new();
    let mut boundaries = Vec::new();
    let mut stack = Vec::<Frame>::new();
    let mut chars = text.char_indices().peekable();
    let mut previous = None;
    let mut slashes = 0;
    let mut line_start = true;
    let mut line_breaks = 0usize;
    let mut malformed = false;
    let mut root_count = 0usize;
    while let Some((position, ch)) = chars.next() {
        let next = chars.peek().map(|(_, ch)| *ch);
        let apostrophe = lexical_apostrophe(text, position, ch, previous, next);
        let escaped = slashes % 2 == 1;
        let continuation = stack.len() == 1
            && stack[0].opening == ch
            && line_start
            && (matches!(ch, '“' | '‘') || line_breaks >= 2)
            && text[position + ch.len_utf8()..]
                .chars()
                .find(|c| !c.is_whitespace())
                .is_some_and(word_char);
        if !escaped && !apostrophe && continuation {
            boundaries.push(position);
        }
        if !escaped
            && !apostrophe
            && !continuation
            && matches!(ch, '“' | '”' | '‘' | '’' | '"' | '\'')
        {
            if let Some(index) = stack.iter().rposition(|frame| frame.closing == ch) {
                boundaries.push(position);
                malformed |= index + 1 != stack.len();
                stack.truncate(index + 1);
                let frame = stack.pop().expect("closing frame exists");
                let content = &text[frame.content_start..position];
                let trimmed = content.trim();
                if !trimmed.is_empty() {
                    let start = frame.content_start + content.len() - content.trim_start().len();
                    completed.push(Quote {
                        start: frame.start,
                        end: position + ch.len_utf8(),
                        content_start: start,
                        content_end: start + trimmed.len(),
                    });
                    if stack.is_empty() {
                        root_count += 1;
                    }
                    if root_count > MAX_LINES || completed.len() > MAX_LINES * MAX_DEPTH {
                        return Err(invalid(
                            "dialogue quote count exceeds bounded extraction budget",
                        ));
                    }
                }
            } else {
                let closing = match ch {
                    '“' => Some('”'),
                    '‘' => Some('’'),
                    '"' => Some('"'),
                    '\'' => Some('\''),
                    _ => None,
                };
                if let Some(closing) = closing {
                    if matches!(ch, '\'' | '"') && previous.is_some_and(word_char) {
                    } else {
                        if stack.len() == MAX_DEPTH {
                            return Err(invalid("dialogue quote nesting exceeds 32"));
                        }
                        boundaries.push(position);
                        stack.push(Frame {
                            opening: ch,
                            closing,
                            start: position,
                            content_start: position + ch.len_utf8(),
                        });
                    }
                } else if matches!(ch, '”' | '’') && !previous.is_some_and(word_char) {
                    boundaries.push(position);
                    malformed = true;
                }
            }
        }
        if boundaries.len() > 2 * MAX_LINES * MAX_DEPTH + MAX_DEPTH {
            return Err(invalid(
                "dialogue delimiter count exceeds bounded extraction budget",
            ));
        }
        if matches!(ch, '\n' | '\r') {
            line_start = true;
            if ch != '\n' || previous != Some('\r') {
                line_breaks = (line_breaks + 1).min(2);
            }
        } else if !ch.is_whitespace() {
            line_start = false;
            line_breaks = 0;
        }
        slashes = if ch == '\\' { slashes + 1 } else { 0 };
        previous = Some(ch);
    }
    completed.sort_by(|a, b| a.start.cmp(&b.start).then_with(|| b.end.cmp(&a.end)));
    let mut quotes = Vec::<Quote>::new();
    for quote in completed {
        if quotes
            .last()
            .is_none_or(|previous| quote.start >= previous.end)
        {
            quotes.push(quote);
        }
        if quotes.len() > MAX_LINES {
            return Err(invalid("dialogue line count exceeds 10000"));
        }
    }
    let diagnostics = if malformed || !stack.is_empty() {
        vec!["unbalanced_quote_delimiters".into()]
    } else {
        Vec::new()
    };
    Ok(ScannedQuotes {
        quotes,
        diagnostics,
        unclosed: stack.first().map(|frame| (frame.start, text.len())),
        boundaries,
    })
}

/// Maximal source scopes, including unmatched opener-to-EOF barriers. Balanced
/// descendants recovered as dialogue remain inside an unclosed parent scope.
pub(crate) fn quotation_scopes(text: &str) -> Result<super::QuotationScopes> {
    if text.len() > MAX_TEXT_BYTES {
        return Err(invalid("quotation source exceeds 16 MiB"));
    }
    let scanned = scan_quotes(text)?;
    let mut spans: Vec<_> = scanned
        .quotes
        .iter()
        .map(|quote| (quote.start, quote.end))
        .chain(scanned.unclosed)
        .collect();
    spans.sort_unstable();
    let mut merged = Vec::<(usize, usize)>::new();
    for (start, end) in spans {
        if let Some(previous) = merged.last_mut()
            && start <= previous.1
        {
            previous.1 = previous.1.max(end);
        } else {
            merged.push((start, end));
        }
    }
    let result = QuotationScopes {
        spans: merged,
        diagnostics: scanned.diagnostics,
        boundaries: scanned.boundaries,
        quotes: scanned.quotes,
    };
    debug_assert!(result.boundaries.windows(2).all(|pair| pair[0] < pair[1]));
    Ok(result)
}

fn words(text: &str) -> Vec<(usize, usize)> {
    let mut found = Vec::new();
    let mut start = None;
    for (position, ch) in text.char_indices() {
        if word_char(ch) {
            start.get_or_insert(position);
        } else if let Some(begin) = start.take() {
            found.push((begin, position));
        }
    }
    if let Some(begin) = start {
        found.push((begin, text.len()));
    }
    found
}
/// The first word of `text` when only whitespace precedes it.
fn first_word(text: &str) -> Option<(usize, usize)> {
    let start = text.char_indices().find_map(|(position, ch)| {
        if word_char(ch) {
            Some(Some(position))
        } else if ch.is_whitespace() {
            None
        } else {
            Some(None)
        }
    })??;
    let end = text[start..]
        .char_indices()
        .find(|(_, ch)| !word_char(*ch))
        .map_or(text.len(), |(position, _)| start + position);
    Some((start, end))
}

/// Case-insensitive ` that ` / ` about ` markers of one sentence, found in a
/// single pass so that each name hit answers the complement test in O(1).
struct SentenceMarkers {
    /// Start of the last marker preceded by a space and ended by a space or
    /// the sentence end.
    last_spaced: Option<usize>,
    /// End of the sentence without trailing whitespace.
    trimmed_end: usize,
}

impl SentenceMarkers {
    const WORDS: [&'static [u8]; 2] = [b"that", b"about"];

    fn new(text: &str, begin: usize, end: usize) -> Self {
        let trimmed_end = begin + text[begin..end].trim_end().len();
        let bytes = text.as_bytes();
        let mut found = Self {
            last_spaced: None,
            trimmed_end,
        };
        for position in begin + 1..trimmed_end {
            if bytes[position - 1] == b' ' && found.marker_at(bytes, position) {
                found.last_spaced = Some(position);
            }
        }
        found
    }

    fn marker_at(&self, bytes: &[u8], position: usize) -> bool {
        Self::WORDS.iter().any(|word| {
            let stop = position + word.len();
            stop <= self.trimmed_end
                && bytes[position..stop].eq_ignore_ascii_case(word)
                && (stop == self.trimmed_end || bytes[stop] == b' ')
        })
    }

    /// Whether the text after `verb_end` contains a `that` or `about` word:
    /// either right after its leading whitespace or after a single space.
    fn follows(&self, text: &str, verb_end: usize) -> bool {
        if self
            .last_spaced
            .is_some_and(|position| position >= verb_end)
        {
            return true;
        }
        let lead = text[verb_end..self.trimmed_end].trim_start();
        let first = self.trimmed_end - lead.len();
        first < self.trimmed_end && self.marker_at(text.as_bytes(), first)
    }
}

fn adverb(word: &str) -> bool {
    word.chars().next().is_some_and(char::is_lowercase) && word.ends_with("ly")
}

fn verb_at(text: &str, names: &Names) -> Option<(usize, usize, String)> {
    let trimmed = text.trim_start();
    let base = text.len() - trimmed.len();
    let end = trimmed
        .char_indices()
        .find(|(_, ch)| !word_char(*ch))
        .map_or(trimmed.len(), |(i, _)| i);
    if end == 0 {
        return None;
    }
    let word = trimmed[..end].to_lowercase();
    if speech_verbs().contains(word.as_str()) {
        Some((base, base + end, word))
    } else if adverb(&trimmed[..end]) && names.prefix(trimmed).is_none() {
        verb_at_no_adverb(&text[base + end..]).map(|(a, b, v)| (base + end + a, base + end + b, v))
    } else {
        None
    }
}
fn verb_at_no_adverb(text: &str) -> Option<(usize, usize, String)> {
    let trimmed = text.trim_start();
    let base = text.len() - trimmed.len();
    let end = trimmed
        .char_indices()
        .find(|(_, ch)| !word_char(*ch))
        .map_or(trimmed.len(), |(i, _)| i);
    let word = trimmed[..end].to_lowercase();
    speech_verbs()
        .contains(word.as_str())
        .then_some((base, base + end, word))
}

struct Tag {
    speaker: Option<String>,
    verb: String,
    start: usize,
    end: usize,
}
fn after_tag(text: &str, names: &Names) -> Option<Tag> {
    let clean = text.trim_start_matches(|ch: char| ch.is_whitespace() || matches!(ch, ',' | ':'));
    let base = text.len() - clean.len();
    if let Some(name) = names.prefix(clean)
        && let Some((_, end, verb)) = verb_at(&clean[name.end..], names)
    {
        return Some(Tag {
            speaker: name.speaker,
            verb,
            start: base + name.start,
            end: base + name.end + end,
        });
    }
    if let Some((start, end, verb)) = verb_at_no_adverb(clean)
        && start == 0
    {
        let mut remainder = &clean[end..];
        let mut offset = end;
        let immediate = names.prefix(remainder);
        if immediate.is_none()
            && let Some((a, b)) = words(remainder).first().copied()
            && adverb(&remainder[a..b])
        {
            offset += b;
            remainder = &clean[offset..];
        }
        if let Some(name) = immediate.or_else(|| names.prefix(remainder)) {
            return Some(Tag {
                speaker: name.speaker,
                verb,
                start: base,
                end: base + offset + name.end,
            });
        }
        return Some(Tag {
            speaker: None,
            verb,
            start: base,
            end: base + end,
        });
    }
    for (a, b) in words(clean).into_iter().take(8) {
        let verb = clean[a..b].to_lowercase();
        if speech_verbs().contains(verb.as_str()) {
            return Some(Tag {
                speaker: None,
                verb,
                start: base,
                end: base + b,
            });
        }
        if clean[..a].contains(['.', ';', '!', '?', '\n', '\r']) {
            break;
        }
    }
    None
}
fn before_tag(text: &str, names: &Names) -> Option<Tag> {
    let clean = text.trim_end_matches(|ch: char| {
        ch.is_whitespace() || matches!(ch, ',' | ':' | '.' | '!' | '?' | ';')
    });
    if let Some(name) = names.suffix(clean) {
        let prefix = clean[..name.start].trim_end();
        if let Some((a, b)) = words(prefix).last().copied() {
            let verb = prefix[a..b].to_lowercase();
            if speech_verbs().contains(verb.as_str()) {
                return Some(Tag {
                    speaker: name.speaker,
                    verb,
                    start: a,
                    end: name.end,
                });
            }
        }
    }
    for (a, b) in words(clean).into_iter().rev() {
        let verb = clean[a..b].to_lowercase();
        if !speech_verbs().contains(verb.as_str()) {
            continue;
        }
        let tail = clean[b..].trim();
        let tail_words: Vec<_> = tail.split_whitespace().collect();
        let allowed = tail.is_empty()
            || tail_words.len() == 1 && adverb(tail_words[0])
            || tail_words
                .first()
                .is_some_and(|word| word.eq_ignore_ascii_case("to"))
                && tail_words.len() >= 2
                && !tail.contains(['.', ';', '!', '?'])
            || tail.eq_ignore_ascii_case("that");
        if !allowed {
            continue;
        }
        let mut subject = &clean[..a];
        let immediate = names.suffix(subject);
        if immediate.is_none()
            && let Some((adverb_start, adverb_end)) = words(subject).last().copied()
            && adverb(&subject[adverb_start..adverb_end])
        {
            subject = &subject[..adverb_start];
        }
        if let Some(name) = immediate.or_else(|| names.suffix(subject)) {
            return Some(Tag {
                speaker: name.speaker,
                verb,
                start: name.start,
                end: b,
            });
        }
        if !subject.trim().is_empty() {
            return Some(Tag {
                speaker: None,
                verb,
                start: 0,
                end: b,
            });
        }
    }
    None
}

fn continuation_tail(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.contains(',') && trimmed.chars().all(|ch| ch == ',' || ch.is_whitespace()) {
        return true;
    }
    let Some(recipient) = trimmed
        .strip_suffix(',')
        .and_then(|value| value.trim().strip_prefix("to "))
    else {
        return false;
    };
    !recipient.contains([',', '.', ';', '!', '?'])
        && (1..=4).contains(&recipient.split_whitespace().count())
}

fn lower_boundary(text: &str, mut position: usize) -> usize {
    while !text.is_char_boundary(position) {
        position += 1;
    }
    position
}
fn upper_boundary(text: &str, mut position: usize) -> usize {
    while !text.is_char_boundary(position) {
        position -= 1;
    }
    position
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

/// The speaker model's answer for each of `spans`, matched by byte span: the
/// model's quotation with the same span, else the one containing it (a
/// quotation a speech tag interrupts is one model quotation). A quotation no
/// window scored has no answer.
#[cfg(feature = "onnx")]
fn speaker_attribution(
    text: &str,
    spans: &[(usize, usize)],
) -> std::result::Result<Attribution, crate::onnx::checked::ModelFailure> {
    let (analysis, identity) = crate::continuity::speakers::analyze_identified(text)?;
    let per_quote = spans
        .iter()
        .map(|&(start, end)| {
            let quote = analysis
                .quotes
                .iter()
                .find(|q| q.start == start && q.end == end)
                .or_else(|| {
                    analysis
                        .quotes
                        .iter()
                        .find(|q| q.start <= start && end <= q.end)
                })?;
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

/// Whether two names can be one person: equal, or one a whole-word prefix or
/// suffix of the other ("Mara" and "Mara Quill").
fn related_names(a: &str, b: &str) -> bool {
    let a = normalize_name(a);
    let b = normalize_name(b);
    let (a, b): (Vec<_>, Vec<_>) = (a.split(' ').collect(), b.split(' ').collect());
    let (short, long) = if a.len() <= b.len() { (&a, &b) } else { (&b, &a) };
    !short.is_empty()
        && !short[0].is_empty()
        && (long.starts_with(short) || long.ends_with(short))
}

/// The one cast entry a model character is: an exact name match, else an entry
/// related to its name or to an alias of several words (a bare surname alias
/// fits a whole family). `None` when nothing or several cast entries qualify.
fn cast_entry<'a>(cast: &'a [String], scored: &Scored) -> Option<&'a str> {
    let labels = || std::iter::once(&scored.name).chain(&scored.aliases);
    let exact: Vec<_> = cast
        .iter()
        .filter(|entry| labels().any(|l| normalize_name(l) == normalize_name(entry)))
        .collect();
    let mut found: Vec<_> = if exact.is_empty() {
        let full = scored.aliases.iter().filter(|alias| alias.split_whitespace().nth(1).is_some());
        let full: Vec<_> = std::iter::once(&scored.name).chain(full).collect();
        cast.iter()
            .filter(|entry| full.iter().any(|l| related_names(l, entry)))
            .collect()
    } else {
        exact
    };
    // `Names` keeps the first spelling in byte order of a name the cast repeats.
    found.sort_by_key(|entry| (normalize_name(entry), entry.as_str()));
    found.dedup_by_key(|entry| normalize_name(entry));
    match found.as_slice() {
        [one] => Some(one.as_str()),
        _ => None,
    }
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
    let mut offsets = if quotes.is_empty() {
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
    let mut lines = Vec::new();
    let mut recent = Vec::<String>::new();
    let mut previous_speaker = None;
    let mut previous_after = None::<(usize, usize)>;
    for (position, quote) in quotes.iter().enumerate() {
        let index = offsets.as_ref().expect("quoted source index");
        let lo =
            lower_boundary(text, quote.start.saturating_sub(TAG_WINDOW)).max(if position == 0 {
                0
            } else {
                quotes[position - 1].end
            });
        let hi = upper_boundary(text, (quote.end + TAG_WINDOW).min(text.len()))
            .min(quotes.get(position + 1).map_or(text.len(), |q| q.start));
        let before = &text[lo..quote.start];
        let after = &text[quote.end..hi];
        let mut pre = before_tag(before, &names);
        if let Some(tag) = &mut pre {
            tag.start += lo;
            tag.end += lo;
        }
        let mut post = after_tag(after, &names);
        if let Some(tag) = &mut post {
            tag.start += quote.end;
            tag.end += quote.end;
        }
        let prior_after = previous_after;
        if pre.as_ref().is_some_and(|tag| {
            prior_after == Some((tag.start, tag.end))
                && !continuation_tail(&text[tag.end..quote.start])
        }) {
            pre = None;
        }
        previous_after = post.as_ref().map(|tag| (tag.start, tag.end));
        let unresolved = pre.as_ref().is_some_and(|tag| tag.speaker.is_none())
            || post.as_ref().is_some_and(|tag| tag.speaker.is_none());
        let conflict = matches!((&pre,&post), (Some(a),Some(b)) if a.speaker.is_some() && b.speaker.is_some() && a.speaker != b.speaker);
        let chosen = if unresolved || conflict {
            None
        } else {
            post.as_ref().or(pre.as_ref())
        };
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
        if let Some(tag) = chosen {
            speaker = tag.speaker.clone().expect("resolved tag");
            confidence = if post.is_some() { 0.95 } else { 0.9 };
            method = "explicit_tag".into();
            tag_verb = Some(tag.verb.clone());
            attribution = Some(range(index, tag.start, tag.end));
            if let Some((scored, from)) = model_hit {
                let entry = cast_entry(cast, scored);
                if entry.is_some_and(|entry| normalize_name(entry) == normalize_name(&speaker)) {
                    model_score = Some((scored.character.clone(), scored.probability, from));
                } else if entry.is_some()
                    || !std::iter::once(&scored.name)
                        .chain(&scored.aliases)
                        .any(|label| related_names(label, &speaker))
                {
                    // A name that fits several of the cast, the tagged one among them, neither
                    // confirms nor contradicts the tag.
                    diagnostics.push("speaker_tag_model_disagreement".into());
                }
            }
        } else if let Some((scored, from)) = model_hit {
            speaker = cast_entry(cast, scored).map_or_else(|| scored.name.clone(), str::to_string);
            confidence = scored.probability;
            method = if from == SpeakerBasis::SpeakerModel {
                "speaker_model"
            } else {
                "narrative_model"
            }
            .into();
            model_score = Some((scored.character.clone(), scored.probability, from));
        } else if options.attribution == DialogueAttributionMode::ConservativeHeuristic
            && !unresolved
            && !conflict
        {
            let proximity_before = if prior_after.is_some() {
                before
                    .rfind(['.', '!', '?', '\n', '\r'])
                    .map_or("", |position| &before[position + 1..])
            } else {
                before
            };
            let mut candidates = names.in_text(proximity_before);
            candidates.extend(names.in_text(after));
            if candidates.len() == 1 {
                speaker = candidates.into_iter().next().expect("one candidate");
                confidence = 0.65;
                method = "proximity".into();
            } else if candidates.is_empty()
                && recent.len() == 2
                && let Some(previous) = &previous_speaker
                && let Some(other) = recent.iter().find(|name| *name != previous)
            {
                speaker = other.clone();
                confidence = 0.45;
                method = "pattern".into();
            }
        }
        if speaker != "Unknown" {
            previous_speaker = Some(speaker.clone());
            if !recent.contains(&speaker) {
                recent.push(speaker.clone());
                if recent.len() > 2 {
                    recent.remove(0);
                }
            }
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
        if conflict {
            diagnostics.push("conflicting_adjacent_speech_tags".into());
        }
        if unresolved {
            diagnostics.push("unresolved_adjacent_speech_tag".into());
        }
    }
    if options.include_indirect {
        let mut quote_position = 0;
        for (begin, end) in crate::substrate::utils::sentence_spans(text) {
            let sentence = &text[begin..end];
            let mut sentence_markers = None;
            for (a, ch) in sentence.char_indices() {
                if !word_char(ch) || sentence[..a].chars().next_back().is_some_and(name_char) {
                    continue;
                }
                let start = begin + a;
                while scopes
                    .get(quote_position)
                    .is_some_and(|scope| scope.1 <= start)
                {
                    quote_position += 1;
                }
                if scopes
                    .get(quote_position)
                    .is_some_and(|scope| scope.0 <= start)
                {
                    continue;
                }
                let Some(actor) = names.prefix(&text[start..end]) else {
                    continue;
                };
                let Some(speaker) = actor.speaker else {
                    continue;
                };
                let rest = &text[start + actor.end..end];
                let Some((vstart, vend)) = first_word(rest) else {
                    continue;
                };
                let verb = rest[vstart..vend].to_lowercase();
                if ![
                    "told",
                    "informed",
                    "explained",
                    "mentioned",
                    "reminded",
                    "assured",
                    "convinced",
                    "warned",
                    "said",
                    "whispered",
                ]
                .contains(&verb.as_str())
                {
                    continue;
                }
                let markers =
                    sentence_markers.get_or_insert_with(|| SentenceMarkers::new(text, begin, end));
                if !markers.follows(text, start + actor.end + vend) {
                    continue;
                }
                let content_end = scopes
                    .get(quote_position)
                    .filter(|scope| scope.0 > start && scope.0 < end)
                    .map_or(end, |scope| scope.0);
                let original = text[start..content_end].trim_end();
                if original.len() <= actor.end + vend {
                    continue;
                }
                let stop = start + original.len();
                if offsets.is_none() {
                    offsets = Some(OffsetIndex::new(text)?);
                }
                let index = offsets.as_ref().expect("reported source index");
                lines.push(LocatedDialogueLine {
                    speaker_character: None,
                    probability: None,
                    basis: Some(SpeakerBasis::Heuristic),
                    line: DialogueLine {
                        scene_id,
                        quote: text[start..stop].into(),
                        speaker,
                        confidence: 0.8,
                        method: "indirect_speech".into(),
                        tag_verb: Some(verb),
                    },
                    range: range(index, start, stop),
                    quotation_range: None,
                    attribution_range: Some(range(index, start, start + actor.end + vend)),
                    kind: DialogueKind::Indirect,
                });
                if lines.len() > MAX_LINES {
                    return Err(invalid("dialogue line count exceeds 10000"));
                }
                break;
            }
        }
    }
    lines.sort_by_key(|line| (line.range.byte_start, line.range.byte_end));
    let used = |basis| lines.iter().any(|line| line.basis == Some(basis));
    let (used_speaker_model, used_narrative_model) =
        (used(SpeakerBasis::SpeakerModel), used(SpeakerBasis::NarrativeModel));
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
        assert_eq!((line.speaker_character.as_deref(), line.probability), (None, None));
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
        assert_eq!(result.lines[1].line.speaker, "Marrowfield", "not a whole word");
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
            (&["Odile Marrow"], "The captain", &["Captain Odile", "Odile Marrow"], Some("Odile Marrow")),
            (&["Odile Marrow"], "Marrow", &[], Some("Odile Marrow")),
            (&["odile", "Odile"], "Odile", &[], Some("Odile")),
            (&["Odile", "Odile Marrow"], "Odile Marrow", &[], Some("Odile Marrow")),
        ] {
            let cast: Vec<_> = cast.iter().map(|entry| entry.to_string()).collect();
            assert_eq!(cast_entry(&cast, &answer(name, aliases)), expected, "{name} in {cast:?}");
        }
    }

    #[test]
    fn a_tag_takes_the_model_score_only_from_the_same_cast_entry() {
        let disagreement = "speaker_tag_model_disagreement".to_string();
        for (cast, model, scored_line, reported) in [
            (["Odile Marrow", "Brannoc Marrow"], "Odile Marrow", true, false),
            (["Odile Marrow", "Brannoc Marrow"], "Marrow", false, false),
            (["Odile Marrow", "Brannoc Marrow"], "Brannoc Marrow", false, true),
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
            assert_eq!(line.probability.is_some(), scored_line, "{model} in {cast:?}");
            assert_eq!(result.diagnostics.contains(&disagreement), reported, "{model} in {cast:?}");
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
        let result = run(Some(vec![None, None, scored("Brannoc", Some("c1"), 0.9)]), None);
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
        assert_eq!(result.lines[0].basis, None, "untagged quotes stay unattributed");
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
            assert!(result.diagnostics.iter().all(|d| !d.starts_with("model_fallback")));
            assert!(result.model_identity.is_none());
        }
    }
}
