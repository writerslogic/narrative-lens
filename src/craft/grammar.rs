//! Fast, local writing mechanics checks. This deliberately stays conservative:
//! it reports high-confidence mechanical issues and unknown lowercase words, while
//! leaving names, invented language, dialect, and stylistic choices alone.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FindingKind {
    Spelling,
    Repetition,
    Whitespace,
    Capitalization,
}

#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GrammarFinding {
    pub kind: FindingKind,
    pub utf16_start: u32,
    pub utf16_end: u32,
    pub message: String,
    #[serde(default)]
    pub replacements: Vec<String>,
}

pub fn check(text: &str) -> Vec<GrammarFinding> {
    check_bounded(text, usize::MAX).0
}

pub(crate) fn check_bounded(text: &str, limit: usize) -> (Vec<GrammarFinding>, bool) {
    check_selected(text, limit, &Selection::default(), None)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Selection {
    pub repetition: bool,
    pub spelling: bool,
    pub common_typos_only: bool,
    pub whitespace: bool,
    pub dictionary: std::sync::Arc<std::collections::BTreeSet<String>>,
}
impl Default for Selection {
    fn default() -> Self {
        Self {
            repetition: true,
            spelling: true,
            common_typos_only: false,
            whitespace: true,
            dictionary: Default::default(),
        }
    }
}
/// `parse`, the scene's Universal Dependencies words, replaces the English word lists for repeated
/// words in another language.
pub(crate) fn check_selected(
    text: &str,
    limit: usize,
    selection: &Selection,
    parse: Option<&[crate::manuscript::ParsedWord]>,
) -> (Vec<GrammarFinding>, bool) {
    if !(selection.repetition || selection.spelling || selection.whitespace) {
        return (Vec::new(), false);
    }
    let offsets = crate::substrate::offsets::OffsetIndex::new(text)
        .expect("grammar text fits offset coordinates");
    let words = word_spans(text);

    // Cheap candidates first, so the limit keeps the earliest findings in the
    // text; corrections are looked up in that order, until the limit is reached.
    struct Candidate<'t> {
        kind: FindingKind,
        start: usize,
        end: usize,
        message: String,
        /// The unknown word, and whether it stands among other unknown ones.
        misspelled: Option<(&'t str, bool)>,
    }
    let mut candidates: Vec<Candidate<'_>> = Vec::new();

    if selection.repetition {
        for at in 1..words.len() {
            if is_doubling_slip(text, &words, at, parse) {
                let word = &words[at];
                candidates.push(Candidate {
                    kind: FindingKind::Repetition,
                    start: word.start,
                    end: word.end,
                    message: format!("Repeated word ‘{}’.", word.word),
                    misspelled: None,
                });
            }
        }
    }

    if selection.spelling {
        let unknown = words
            .iter()
            .enumerate()
            .filter(|(_, span)| is_unknown(text, span))
            .collect::<Vec<_>>();
        let dialect = (!unknown.is_empty()).then(|| Dialect::read(text, &words));
        for (nth, &(at, span)) in unknown.iter().enumerate() {
            // Names, possessives, contractions and words with other letters are left alone.
            if span.word.len() < 3 || !span.word.bytes().all(|b| b.is_ascii_lowercase()) {
                continue;
            }
            if selection.common_typos_only
                && (in_other_language(&words, at)
                    || has_stem(span.word, "est", 2)
                    || has_stem(span.word, "eth", 2))
            {
                continue;
            }
            if !selection.dictionary.contains(span.word)
                && !is_word_fragment(text, span, span.word)
                && (selection.common_typos_only || !is_formed_regularly(span.word))
                && !dialect.as_ref().is_some_and(|d| d.covers(at, span))
            {
                candidates.push(Candidate {
                    kind: FindingKind::Spelling,
                    start: span.start,
                    end: span.end,
                    message: format!("‘{}’ is not in the local dictionary.", span.word),
                    misspelled: Some((span.word, in_unknown_passage(&unknown, nth, at))),
                });
            }
        }
    }

    let bytes = text.as_bytes();
    let wide_sentence_gaps = selection.whitespace && uses_wide_sentence_gaps(text);
    let (mut line_end, mut prose_line) = (0, false);
    let mut index = 0;
    while index + 1 < bytes.len() {
        if selection.whitespace && bytes[index] == b' ' && bytes[index + 1] == b' ' {
            let start = index + 1;
            let mut end = start;
            while end < bytes.len() && bytes[end] == b' ' {
                end += 1;
            }
            // Indentation and trailing spaces are layout, not extra spaces in the prose.
            let indents = index == 0 || matches!(bytes[index - 1], b'\n' | b'\r' | b'\t');
            let trails = matches!(bytes.get(end), None | Some(b'\n' | b'\r'));
            let conventional = wide_sentence_gaps && ends_sentence(&text[..index]);
            if index >= line_end {
                line_end = text[index..].find('\n').map_or(text.len(), |i| index + i);
                let start = text[..index].rfind('\n').map_or(0, |i| i + 1);
                prose_line = is_prose_line(&text[start..line_end]);
            }
            if !(indents || trails || conventional) && prose_line {
                candidates.push(Candidate {
                    kind: FindingKind::Whitespace,
                    start,
                    end,
                    message: "Multiple spaces.".into(),
                    misspelled: None,
                });
            }
            index = end;
        } else {
            index += 1;
        }
    }

    candidates.sort_by_key(|c| (c.start, c.end));
    let local = std::cell::OnceCell::new();
    let mut corrections = HashMap::<(&str, bool), Vec<String>>::new();
    let mut findings = Vec::new();
    for c in candidates {
        let replacements = match c.misspelled {
            Some((word, crowded)) => {
                let words = corrections.entry((word, crowded)).or_insert_with(|| {
                    let used = selection.common_typos_only.then(|| {
                        local.get_or_init(|| {
                            words
                                .iter()
                                .map(|s| s.word)
                                .filter(|w| (3..=24).contains(&w.len()))
                                .collect()
                        })
                    });
                    likely_corrections(word, crowded, used)
                });
                // An unknown word that resembles no other is a coinage or a foreign word.
                if words.is_empty() {
                    continue;
                }
                words.clone()
            }
            None if c.kind == FindingKind::Whitespace => vec![String::new()],
            None => vec![],
        };
        if findings.len() == limit {
            return (findings, true);
        }
        findings.push(finding(
            c.kind,
            &offsets,
            c.start,
            c.end,
            c.message,
            replacements,
        ));
    }
    (findings, false)
}

struct WordSpan<'a> {
    word: &'a str,
    start: usize,
    end: usize,
}

fn word_spans(text: &str) -> Vec<WordSpan<'_>> {
    let mut spans = Vec::new();
    let mut start = None;
    for (index, ch) in text.char_indices() {
        let word_char = ch.is_alphabetic()
            || (start.is_some()
                && matches!(ch, '\'' | '’')
                && text[index + ch.len_utf8()..]
                    .chars()
                    .next()
                    .is_some_and(char::is_alphabetic));
        match (start, word_char) {
            (None, true) => start = Some(index),
            (Some(begin), false) => {
                spans.push(WordSpan {
                    word: &text[begin..index],
                    start: begin,
                    end: index,
                });
                start = None;
            }
            _ => {}
        }
    }
    if let Some(begin) = start {
        spans.push(WordSpan {
            word: &text[begin..],
            start: begin,
            end: text.len(),
        });
    }
    spans
}

/// Part of a hyphenated compound, or a word whose apostrophe marks dropped letters
/// (`goin’`, `’ere`): the dictionary lists neither, and neither is a misspelling.
fn is_word_fragment(text: &str, span: &WordSpan<'_>, lower: &str) -> bool {
    let hyphen = |c: Option<char>| matches!(c, Some('-' | '\u{2010}' | '\u{2011}'));
    let letter = |c: Option<char>| c.is_some_and(char::is_alphabetic);
    let mut before = text[..span.start].chars().rev();
    let mut after = text[span.end..].chars();
    let (previous, next) = (before.next(), after.next());
    hyphen(previous) && letter(before.next())
        || hyphen(next) && letter(after.next())
        || previous == Some('’')
        || matches!(next, Some('\'' | '’'))
            && lower.ends_with("in")
            && crate::substrate::dictionary::contains(&format!("{lower}g"))
}

/// Whether only space stands between two words of one paragraph.
fn separator_is_only_space(text: &str, start: usize, end: usize) -> bool {
    let between = &text[start..end];
    !between.is_empty()
        && between.chars().all(char::is_whitespace)
        && between.matches('\n').count() < 2
}

/// Doubled on purpose, for emphasis or as a cry, or by grammar: a verb's particle before a
/// preposition ("came in in the evening"), "had had", "that that".
const DOUBLED_ON_PURPOSE: &[&str] = &[
    "about",
    "again",
    "ah",
    "always",
    "big",
    "blah",
    "bye",
    "dear",
    "down",
    "etc",
    "far",
    "go",
    "good",
    "goody",
    "ha",
    "had",
    "hey",
    "ho",
    "in",
    "knock",
    "little",
    "long",
    "many",
    "more",
    "much",
    "never",
    "no",
    "now",
    "oh",
    "old",
    "please",
    "really",
    "so",
    "something",
    "that",
    "thousand",
    "too",
    "very",
    "wait",
    "way",
    "well",
    "why",
    "yeah",
    "yes",
];

/// Whether the word at `at` was typed twice by mistake. Fiction doubles words for emphasis and
/// for sound, and grammar doubles others, so the pair must be unlikely on both counts.
fn is_doubling_slip(
    text: &str,
    words: &[WordSpan<'_>],
    at: usize,
    parse: Option<&[crate::manuscript::ParsedWord]>,
) -> bool {
    let (first, second) = (&words[at - 1], &words[at]);
    if !first.word.eq_ignore_ascii_case(second.word)
        || !separator_is_only_space(text, first.end, second.start)
        // A second capital makes a name or a title: "Duran Duran", "in the The Times".
        || second.word != "I" && second.word.starts_with(char::is_uppercase)
    {
        return false;
    }
    let word = second.word.to_lowercase();
    let word = word.as_str();
    if parse.is_none() && DOUBLED_ON_PURPOSE.contains(&word)
        || parse.is_none()
            && word.len() >= 3
            && word.bytes().all(|b| b.is_ascii_alphabetic())
            && !crate::substrate::dictionary::contains(word)
    {
        return false;
    }
    let joined = |a: &WordSpan<'_>, b: &WordSpan<'_>| {
        a.word.eq_ignore_ascii_case(b.word) && separator_is_only_space(text, a.end, b.start)
    };
    let previous = at.checked_sub(2).map(|i| &words[i]);
    if previous.is_some_and(|p| joined(p, first))
        || words.get(at + 1).is_some_and(|next| joined(second, next))
    {
        return false;
    }
    let before = text[..first.start].trim_end().chars().next_back();
    let after = text[second.end..].trim_start().chars().next();
    let starts_clause = !before.is_some_and(char::is_alphanumeric);
    let hyphen = |c: Option<char>| matches!(c, Some('-' | '\u{2010}' | '\u{2011}'));
    if starts_clause && !after.is_some_and(char::is_alphanumeric) || hyphen(before) || hyphen(after)
    {
        return false;
    }
    if let Some(parse) = parse {
        return same_role(parse, first, second);
    }
    let previous = previous
        .filter(|_| !starts_clause)
        .map(|p| p.word.to_lowercase())
        .unwrap_or_default();
    let previous = previous.as_str();
    match word {
        // "She gave her her coat", but not "with her her coat".
        "her" => matches!(
            previous,
            "in" | "on" | "at" | "with" | "from" | "to" | "of" | "for" | "by" | "and" | "into"
        ),
        // "When she saw it it was gone", but not "and it it was gone".
        "it" | "you" | "what" => {
            starts_clause
                || matches!(
                    previous,
                    "and" | "but" | "or" | "if" | "that" | "when" | "because" | "as" | "so"
                )
        }
        // "What it is is a mistake."
        "is" | "are" | "was" | "were" => {
            !matches!(previous, "it" | "there" | "this" | "that" | "they" | "all")
                && !previous.ends_with("ever")
        }
        _ => true,
    }
}

/// Whether the parse gives two copies of a word the same part of speech, relation and head, as in
/// "el el perro", or hangs one on the other; the articles in "von den den Garten umgebenden
/// Feldern" have different heads.
/// Only function words are judged: content words are doubled for emphasis ("appena appena",
/// "casi casi"), and personal pronouns double as subject and object ("nous nous sommes"). A word
/// the parse does not cover is not judged.
fn same_role(
    parse: &[crate::manuscript::ParsedWord],
    first: &WordSpan<'_>,
    second: &WordSpan<'_>,
) -> bool {
    let at = |span: &WordSpan<'_>| {
        let index = parse.partition_point(|w| w.span[1] <= span.start);
        parse
            .get(index)
            .filter(|w| w.span[0] < span.end)
            .map(|w| (index, w))
    };
    let relation = |deprel: &str| deprel.split(':').next().unwrap_or("").to_owned();
    match (at(first), at(second)) {
        (Some((ia, a)), Some((ib, b))) => {
            let function = match b.upos.as_str() {
                "DET" | "ADP" | "CCONJ" | "SCONJ" | "AUX" | "PART" => true,
                "PRON" => b.feature("PronType") != Some("Prs"),
                _ => false,
            };
            // Same head, or one copy hung on the other.
            function
                && (a.head == b.head || a.head == Some(ib) || b.head == Some(ia))
                && a.upos == b.upos
                && relation(&a.deprel) == relation(&b.deprel)
                && !matches!(relation(&b.deprel).as_str(), "fixed" | "flat" | "compound")
        }
        _ => false,
    }
}

/// Whether a word is missing from the dictionary. It may still be no misspelling.
fn is_unknown(text: &str, span: &WordSpan<'_>) -> bool {
    let word = span.word;
    word.starts_with(char::is_lowercase)
        && !word.contains(['\'', '’'])
        && if word.is_ascii() {
            word.len() >= 3 && {
                let lower = word.to_ascii_lowercase();
                !crate::substrate::dictionary::contains(&lower)
                    && !is_word_fragment(text, span, &lower)
            }
        } else {
            true
        }
}

/// Whether a word stands among other unknown ones, as in a foreign phrase, dialect or code.
/// Looks at the four nearest on either side, so it stays linear however many there are.
fn in_unknown_passage(unknown: &[(usize, &WordSpan<'_>)], nth: usize, at: usize) -> bool {
    const REACH: usize = 8;
    let word = unknown[nth].1.word;
    let mut others = unknown[nth.saturating_sub(4)..(nth + 5).min(unknown.len())]
        .iter()
        .filter(|(other, span)| other.abs_diff(at) <= REACH && span.word != word)
        .map(|(_, span)| span.word);
    let first = others.next();
    others.any(|other| Some(other) != first)
}

// A lone function word such as “die” can also be English.
fn in_other_language(words: &[WordSpan<'_>], at: usize) -> bool {
    use crate::substrate::text::{stopwords, stopwords_for};
    use narrative_graph::Language::{French, German, Italian, Portuguese, Spanish};

    let nearby = &words[at.saturating_sub(4)..(at + 5).min(words.len())];
    [French, German, Italian, Portuguese, Spanish]
        .into_iter()
        .any(|language| {
            let list = stopwords_for(language);
            let mut cues = nearby
                .iter()
                .map(|s| s.word)
                .filter(|w| !stopwords().contains(*w) && list.contains(*w));
            cues.next()
                .is_some_and(|first| cues.any(|other| other != first))
        })
}

/// Words that mark dialect and that no slip produces: letters dropped on purpose (`lookin’`,
/// `th’`, `’ere`, `o’my`) and listed dialect words.
struct Dialect<'t> {
    text: &'t str,
    /// Word number, start and spelling of each mark, in order.
    marks: Vec<(usize, usize, &'t str)>,
    /// Where each paragraph starts. A character's dialect says nothing of the next paragraph.
    paragraphs: Vec<usize>,
}

impl<'t> Dialect<'t> {
    fn read(text: &'t str, words: &[WordSpan<'t>]) -> Self {
        let marks = words
            .iter()
            .enumerate()
            .filter(|(_, span)| is_dialect_mark(text, span))
            .map(|(at, span)| (at, span.start, span.word))
            .collect::<Vec<_>>();
        let paragraphs = if marks.is_empty() {
            Vec::new()
        } else {
            super::narrator::paragraphs(text)
                .map(|p| p.as_ptr() as usize - text.as_ptr() as usize)
                .collect()
        };
        Self {
            text,
            marks,
            paragraphs,
        }
    }

    /// Whether a word stands next to a mark in its paragraph, or in reach of two different ones.
    fn covers(&self, at: usize, span: &WordSpan<'_>) -> bool {
        const NEXT: usize = 8;
        const REACH: usize = 25;
        let from = self.marks.partition_point(|&(mark, ..)| mark + REACH < at);
        let to = self.marks.partition_point(|&(mark, ..)| mark <= at + REACH);
        if from == to {
            return false;
        }
        let next = self
            .paragraphs
            .partition_point(|&start| start <= span.start);
        let start = next.checked_sub(1).map_or(0, |i| self.paragraphs[i]);
        let end = self.paragraphs.get(next).map_or(self.text.len(), |&i| i);
        let mut near = self.marks[from..to]
            .iter()
            .filter(|(_, mark, _)| (start..end).contains(mark));
        let mut first = None;
        near.any(|&(mark, _, word)| mark.abs_diff(at) <= NEXT || *first.get_or_insert(word) != word)
    }
}

fn is_dialect_mark(text: &str, span: &WordSpan<'_>) -> bool {
    const CLIPPED: &[&str] = &[
        "a", "an", "fo", "ha", "i", "mo", "mus", "o", "ol", "t", "th", "wi", "wid",
    ];
    const BEHEADED: &[&str] = &[
        "ad", "ave", "ead", "er", "ere", "im", "ome", "ope", "orse", "ouse", "ow", "ud", "un",
        "uns",
    ];
    const DIALECT: &[&str] = &[
        "ain't", "ain’t", "aye", "dat", "dey", "nay", "naw", "nowt", "owt", "wuz", "ye", "yer",
    ];
    let word = span.word;
    let listed = |list: &[&str]| list.iter().any(|w| w.eq_ignore_ascii_case(word));
    if word.len() <= "ain’t".len() && listed(DIALECT) {
        return true;
    }
    if let Some((start, rest)) = word.split_once(['\'', '’']) {
        // Not "I'm" or "O'Brien".
        return matches!(start, "o" | "t" | "th" | "d" | "y" | "wi" | "i")
            && !matches!(rest, "clock" | "you" | "know");
    }
    let apostrophe = |c: Option<char>| matches!(c, Some('\'' | '’'));
    if apostrophe(text[span.end..].chars().next()) {
        let clipped = |stem: &str| {
            let whole = format!("{}g", stem.to_lowercase());
            crate::substrate::dictionary::contains(&whole)
        };
        if listed(CLIPPED) || word.len() > 3 && word.ends_with("in") && clipped(word) {
            return true;
        }
    }
    apostrophe(text[..span.start].chars().next_back()) && listed(BEHEADED)
}

/// Whether `word` is a dictionary word of at least `shortest` letters with `suffix` added.
fn has_stem(word: &str, suffix: &str, shortest: usize) -> bool {
    let known = |stem: &str| stem.len() >= shortest && crate::substrate::dictionary::contains(stem);
    let Some(stem) = word.strip_suffix(suffix) else {
        return false;
    };
    let bytes = stem.as_bytes();
    known(stem)
        || stem
            .strip_suffix('i')
            .is_some_and(|s| known(&format!("{s}y")))
        || suffix.starts_with(['a', 'e', 'i', 'y'])
            && (known(&format!("{stem}e"))
                || bytes.len() > 3
                    && bytes[bytes.len() - 1] == bytes[bytes.len() - 2]
                    && known(&stem[..stem.len() - 1]))
}

/// Archaic words the dictionary leaves out, drawn-out words, and words built from a listed one
/// with an affix that is seldom part of a misspelling: "unsnuffed", "moonlessness", "palely".
fn is_formed_regularly(word: &str) -> bool {
    const ARCHAIC: &[&str] = &[
        "begat", "canst", "didst", "dost", "doth", "dreampt", "durst", "hadst", "hast", "hath",
        "mayst", "mightst", "shalt", "wouldst",
    ];
    const PREFIXES: &[&str] = &[
        "un", "re", "non", "over", "super", "sub", "mis", "mid", "down", "out", "under", "counter",
        "semi",
    ];
    const SUFFIXES: &[&str] = &[
        "less", "ness", "nesses", "like", "ish", "ship", "wise", "ism", "eth", "ward", "wards",
    ];
    // "Shhh", "sooo". Inside a word ("lettter") it is a slip.
    let drawn_out = matches!(word.as_bytes(), [.., a, b, c] if a == b && b == c);
    drawn_out
        || ARCHAIC.contains(&word)
        || PREFIXES.iter().any(|prefix| {
            word.strip_prefix(prefix)
                .is_some_and(|rest| rest.len() >= 5 && crate::substrate::dictionary::contains(rest))
        })
        || SUFFIXES.iter().any(|suffix| has_stem(word, suffix, 4))
        || ["ly", "s"].iter().any(|suffix| {
            word.strip_suffix(suffix)
                .is_some_and(|rest| rest.len() >= 5 && crate::substrate::dictionary::contains(rest))
        })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Edit {
    Transposition,
    RepeatedLetter,
    Single,
    Multiple,
}

fn edit(a: &str, b: &str) -> Edit {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    let start = a.iter().zip(b).take_while(|(a, b)| a == b).count();
    let (left, right) = (&a[start..], &b[start..]);
    let end = left
        .iter()
        .rev()
        .zip(right.iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    match (&left[..left.len() - end], &right[..right.len() - end]) {
        ([a, b], [c, d]) if a == d && b == c => Edit::Transposition,
        ([c], []) | ([], [c]) if start > 0 && a[start - 1] == *c => Edit::RepeatedLetter,
        (a, b) if a.len() <= 1 && b.len() <= 1 => Edit::Single,
        _ => Edit::Multiple,
    }
}

// The frequency trie omits uncommon words. A unique dictionary match for
// a swap or doubled key is useful even for a specialised word.
fn distinctive_slip(word: &str, used: &HashSet<&str>) -> Option<String> {
    let mut letters = word.as_bytes().to_vec();
    let mut best = None;
    for at in 1..word.len() {
        let c = letters[at - 1];
        let doubled = c == letters[at];
        if doubled {
            if at > 1 && letters[at - 2] == c {
                continue;
            }
            letters.remove(at);
        } else {
            letters.swap(at - 1, at);
        }
        if let Ok(candidate) = std::str::from_utf8(&letters)
            && (used.contains(candidate) || word.len() >= 7 && at > 1 && at + 1 < word.len())
            && crate::substrate::dictionary::contains(candidate)
        {
            if best.is_some() {
                return None;
            }
            best = Some(candidate.to_string());
        }
        if doubled {
            letters.insert(at, c);
        } else {
            letters.swap(at - 1, at);
        }
    }
    best
}

/// The words `word` may have been meant for, or none when it is more likely a word of its own.
/// Among other unknown words (`crowded`) it is taken for a foreign or dialect word, unless it is
/// long enough for its likeness to a listed word to be no accident.
fn likely_corrections(word: &str, crowded: bool, local: Option<&HashSet<&str>>) -> Vec<String> {
    const SUFFIXES: &[&str] = &[
        "ing", "ings", "er", "ers", "ed", "es", "est", "able", "ment", "ments", "ful", "fuls", "y",
    ];
    use crate::substrate::wordfreq::{filtered_spelling_suggestions, zipf_frequency};
    let common = |part: &str, minimum| {
        crate::substrate::dictionary::contains(part) && zipf_frequency(part) >= minimum
    };
    // Productive endings are common in fiction. Still catch a missing
    // doubled consonant in an inflection such as "begining".
    let inflected = local.is_some()
        && ["s", "ed", "ing", "y"]
            .iter()
            .any(|ending| has_stem(word, ending, 4));
    // An exact swapped pair or a doubled letter can identify a word of the
    // scene even when it is too rare to be in the frequency trie.
    if let Some(used) = local
        && (4..=24).contains(&word.len())
        && !crowded
        && !inflected
        && let Some(repair) = distinctive_slip(word, used)
    {
        return vec![repair];
    }
    if (local.is_some() && is_formed_regularly(word)) || (crowded && word.len() <= CROWDED_LEN) {
        return Vec::new();
    }
    let observed = local.map_or(0.0, |_| zipf_frequency(word));
    // A frequent unlisted form can be two very common words run together ("a lot").
    if !crowded && word.len() <= 12 && observed >= 3.5 {
        for at in 1..word.len() {
            let (first, last) = word.split_at(at);
            if (first == "a" || common(first, 5.0)) && common(last, 5.0) {
                return vec![format!("{first} {last}")];
            }
        }
    }
    // A swap or doubled key is more distinctive than a short word with
    // one different letter. Two Zipf points give a hundredfold frequency gap.
    let mut corrections = filtered_spelling_suggestions(word, 3, |candidate, frequency| {
        let Some(used) = local else { return true };
        if word.ends_with("in") && candidate.strip_suffix('g') == Some(word) {
            return false;
        }
        let change = edit(word, candidate);
        if inflected && !matches!(change, Edit::Transposition | Edit::RepeatedLetter) {
            return false;
        }
        let attested = used.contains(candidate);
        let minimum = match change {
            Edit::Transposition | Edit::RepeatedLetter if word.len() >= 5 => 3.0,
            Edit::Single if crowded => 5.0,
            Edit::Single if attested => 3.0,
            Edit::Single if word.len() <= 4 && candidate.len() <= word.len() => return false,
            Edit::Single if candidate.starts_with(word) || word.starts_with(candidate) => 5.0,
            Edit::Multiple
                if word.len() < 8
                    || !candidate.starts_with(&word[..2])
                    || (!attested && word.as_bytes().last() != candidate.as_bytes().last()) =>
            {
                return false;
            }
            _ => 4.0,
        };
        let gap = match change {
            Edit::Transposition | Edit::RepeatedLetter => 1.0,
            _ => 2.0,
        };
        frequency >= minimum && frequency >= observed + gap
    });
    // The suggestion trie searches only the branch for the first letter.
    if local.is_some() && word.len() <= 24 && word.as_bytes()[0] != word.as_bytes()[1] {
        let mut flipped = String::with_capacity(word.len());
        flipped.push(char::from(word.as_bytes()[1]));
        flipped.push(char::from(word.as_bytes()[0]));
        flipped.push_str(&word[2..]);
        if common(&flipped, 4.0_f32.max(observed + 1.0)) {
            corrections.insert(0, flipped);
            corrections.truncate(3);
        }
    }
    if let Some(used) = local {
        corrections.sort_by_key(|w| !used.contains(w.as_str()));
    }
    // Two letters away, a short word resembles many others, and a compound or a regular form is
    // likelier than a mistake.
    let one_slip = corrections.iter().any(|c| edit(word, c) != Edit::Multiple);
    if !one_slip
        && (crowded
            || word.len() <= 5
            || SUFFIXES.iter().any(|suffix| has_stem(word, suffix, 4))
            || (4..word.len().saturating_sub(3))
                .any(|at| common(&word[..at], 3.0) && common(&word[at..], 3.0)))
    {
        return Vec::new();
    }
    corrections
}

/// Letters up to which an unknown word among others is not compared with listed ones.
const CROWDED_LEN: usize = 5;

/// Whether `before` ends a sentence, with any closing marks after the stop.
fn ends_sentence(before: &str) -> bool {
    before
        .trim_end_matches(['"', '\'', '”', '’', ')', ']', '*', '_', '»'])
        .ends_with(['.', '!', '?', ':', '…'])
}

/// Whether most sentences are followed by two spaces, a typing convention and no mistake.
fn uses_wide_sentence_gaps(text: &str) -> bool {
    let (mut wide, mut single) = (0usize, 0usize);
    for (at, _) in text.match_indices(' ') {
        if !text[..at].ends_with(' ') && ends_sentence(&text[..at]) {
            let rest = &text[at + 1..];
            if rest.starts_with(' ') {
                wide += usize::from(!rest.trim_start_matches(' ').starts_with(['\n', '\r']));
            } else {
                // "Mr. Crawley" has one space in either convention.
                let token = text[..at].rsplit(char::is_whitespace).next();
                single += usize::from(!token.is_some_and(super::pacing::is_abbreviation));
            }
        }
    }
    wide > single
}

/// Whether a line holds prose: not an ornament such as "*  *  *", and not columns.
fn is_prose_line(line: &str) -> bool {
    line.contains(char::is_alphabetic) && !line.trim().contains("    ")
}

fn finding(
    kind: FindingKind,
    offsets: &crate::substrate::offsets::OffsetIndex<'_>,
    start: usize,
    end: usize,
    message: String,
    replacements: Vec<String>,
) -> GrammarFinding {
    GrammarFinding {
        kind,
        utf16_start: offsets
            .utf16(start)
            .expect("word boundary belongs to original text"),
        utf16_end: offsets
            .utf16(end)
            .expect("word boundary belongs to original text"),
        message,
        replacements,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catches_repetition_spacing_and_misspelling_without_flagging_names() {
        let found = check("Mara saw saw a  qwick fox.");
        assert!(found.iter().any(|f| f.kind == FindingKind::Repetition));
        assert!(found.iter().any(|f| f.kind == FindingKind::Whitespace));
        assert!(
            found.iter().any(
                |f| f.kind == FindingKind::Spelling && f.replacements.contains(&"quick".into())
            )
        );
        assert!(!found.iter().any(|f| f.message.contains("Mara")));
    }

    #[test]
    fn doubled_words_that_are_correct_english_are_not_repetitions() {
        for (text, expected) in [
            ("She had had enough and said that that was all.", 0),
            ("She saw the the gate and and went to to it.", 3),
        ] {
            let found = check(text);
            let repeated = found.iter().filter(|f| f.kind == FindingKind::Repetition);
            assert_eq!(repeated.count(), expected, "{text}");
        }
    }

    /// Repetitions found in `words`, each (form, UPOS, FEATS, head, relation), joined by spaces.
    fn repeated_parsed(words: &[(&str, &str, &str, Option<usize>, &str)]) -> usize {
        let mut text = String::new();
        let mut parse = Vec::new();
        for &(form, upos, feats, head, deprel) in words {
            if !text.is_empty() && upos != "PUNCT" {
                text.push(' ');
            }
            let start = text.len();
            text.push_str(form);
            parse.push(crate::manuscript::ParsedWord {
                span: [start, text.len()],
                lemma: String::new(),
                upos: upos.into(),
                feats: feats.into(),
                head,
                deprel: deprel.into(),
            });
        }
        check_selected(&text, 100, &Selection::default(), Some(&parse))
            .0
            .iter()
            .filter(|f| f.kind == FindingKind::Repetition)
            .count()
    }

    #[test]
    fn outside_english_only_a_function_word_doubled_in_the_same_role_is_a_repetition() {
        let sentence = |second: (
            &'static str,
            &'static str,
            &'static str,
            Option<usize>,
            &'static str,
        )| {
            repeated_parsed(&[
                ("Vio", "VERB", "VerbForm=Fin", None, "root"),
                ("el", "DET", "_", Some(3), "det"),
                second,
                ("perro", "NOUN", "_", Some(0), "obj"),
                (".", "PUNCT", "_", Some(0), "punct"),
            ])
        };
        assert_eq!(sentence(("el", "DET", "_", Some(3), "det")), 1);
        // "von den den Garten umgebenden Feldern": each article has its own noun.
        assert_eq!(sentence(("el", "DET", "_", Some(0), "det")), 0);
        // The parser hangs the second copy on the first.
        assert_eq!(sentence(("el", "DET", "_", Some(1), "det")), 1);
        // A word the author doubles for emphasis, and a subject before its reflexive object.
        let emphasis = [
            ("Venne", "VERB", "VerbForm=Fin", None, "root"),
            ("piano", "ADV", "_", Some(0), "advmod"),
            ("piano", "ADV", "_", Some(0), "advmod"),
        ];
        assert_eq!(repeated_parsed(&emphasis), 0);
        let reflexive = [
            ("nous", "PRON", "Person=1|PronType=Prs", Some(2), "nsubj"),
            ("nous", "PRON", "Person=1|PronType=Prs", Some(2), "nsubj"),
            ("levons", "VERB", "VerbForm=Fin", None, "root"),
        ];
        assert_eq!(repeated_parsed(&reflexive), 0);
    }

    fn repeated(text: &str) -> usize {
        let found = check(text);
        found
            .iter()
            .filter(|f| f.kind == FindingKind::Repetition)
            .count()
    }

    #[test]
    fn words_doubled_on_purpose_are_not_repetitions() {
        for text in [
            "“No no no,” she said. Run run run!",
            "It was a very very long way, far far away.",
            "Knock knock. Kiss kiss, L. Tick tick, went the clock.",
            "Everybody called me Karen Karen. He was in the The Ipcress File.",
            "A loud kaa kaa from the da-dum da-dum of the drums.",
            "EDDARD\n\nEddard\n\neddard went home.",
            "The men came in in the evening. The story they put about about him grew.",
            "She gave her her coat. When she read it it seemed short. I told you you would.",
            "What light there was was gone. Whoever it is is early.",
        ] {
            assert_eq!(repeated(text), 0, "{text}");
        }
        for text in [
            "She was was tired.",
            "She left with her her coat.",
            "And it it was gone.",
            "He opened the door door and left.",
            "He went to the\nthe gate.",
            "Then I I went.",
            "When he he left, nobody spoke.",
            "The cup stood on on the shelf.",
        ] {
            assert_eq!(repeated(text), 1, "{text}");
        }
    }

    #[test]
    fn words_that_are_no_slip_of_another_are_not_misspellings() {
        let coined = "He unsnuffed the candle with a wolflike, moonlessness grin. The beadboard \
            smelled of fishbones. Thou hast a kirpan, and she drew the chloroformed rag palely.";
        assert_eq!(spelling(coined), Vec::<String>::new());
        let foreign = "She sang: des yeux qui font baiser les miens, un rire qui se perd.";
        assert_eq!(spelling(foreign), Vec::<String>::new());
        // Typed wrong, a word resembles the one that was meant, even between two others.
        let typos = "He definately recieved the lettter at the untill of his everbody freind.";
        assert_eq!(
            spelling(typos),
            [
                "definately",
                "recieved",
                "lettter",
                "untill",
                "everbody",
                "freind"
            ]
        );
    }

    #[test]
    fn dialect_is_not_misspelled() {
        for text in [
            "‘I were nobbut lookin’ for th’ maister,’ he said.",
            "“Ain’t you heerd, gal? Dat man done growed old,” she said.",
            "He called ’ere and o’er the watter, and nobody came.",
            "It was sooo late. Shhh, she said.",
        ] {
            assert_eq!(spelling(text), Vec::<String>::new(), "{text}");
        }
        // The closing mark of a quotation drops no letter, and "o’clock" is no dialect.
        for text in [
            "‘Let him in’ she said to the freind at the door.",
            "At six o’clock the freind came.",
        ] {
            assert_eq!(spelling(text), ["freind"], "{text}");
        }
        // Nor does a character's dialect excuse the author's slip in the next paragraph.
        let next = "“I ain’t goin’ up th’ hill,” he said.\n\nThe freind left.";
        assert_eq!(spelling(next), ["freind"]);
        let far = format!(
            "“Aye,” he said. {}The freind left.",
            "It rained on the roof. ".repeat(5)
        );
        assert_eq!(spelling(&far), ["freind"]);
    }

    #[test]
    fn wide_gaps_between_sentences_and_ornaments_are_layout() {
        let spaces = |text: &str| {
            let found = check(text);
            found
                .iter()
                .filter(|f| f.kind == FindingKind::Whitespace)
                .count()
        };
        assert_eq!(spaces("She left.  He stayed.  “Why?”  Nobody knew."), 0);
        assert_eq!(spaces("She left.  He  stayed.  Nobody knew."), 1);
        assert_eq!(spaces("She left.  He stayed. Nobody knew. It rained."), 1);
        assert_eq!(spaces("Mr. Voss and Mrs. Voss left.  He stayed."), 0);
        assert_eq!(spaces("*  *  *\nChapter One     iv"), 0);
    }

    #[test]
    fn offsets_are_utf16() {
        let found = check("😀 go to to it");
        let repeated = found
            .iter()
            .find(|f| f.kind == FindingKind::Repetition)
            .unwrap();
        assert_eq!(repeated.utf16_start, 9);
    }

    #[test]
    fn non_english_scripts_are_not_reported_as_misspelled() {
        for text in [
            "这是一个很长的中文句子。",
            "Привет мир друзья",
            "Das ist schön",
        ] {
            assert!(
                !check(text).iter().any(|f| f.kind == FindingKind::Spelling),
                "{text}"
            );
        }
    }

    #[test]
    fn limit_keeps_the_earliest_findings_in_the_text() {
        let (found, limited) = check_bounded("She  went went to to it. They saw a qwick fox.", 2);
        assert!(limited);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].kind, FindingKind::Whitespace);
        assert!(found[0].utf16_start < found[1].utf16_start);
    }

    fn spelling(text: &str) -> Vec<String> {
        let units = text.encode_utf16().collect::<Vec<_>>();
        check(text)
            .iter()
            .filter(|f| f.kind == FindingKind::Spelling)
            .map(|f| {
                String::from_utf16(&units[f.utf16_start as usize..f.utf16_end as usize]).unwrap()
            })
            .collect()
    }

    #[test]
    fn ordinary_fiction_vocabulary_is_accepted_and_common_misspellings_are_not() {
        let prose = "She murmured, winced and squinted at the fogged windshield. He fidgeted \
            with his hoodie, tiptoed past the mantelpiece, quitted the parlour and beheld \
            the sawn coppice. I daresay the colour of her grey pyjamas endeavoured to please.";
        assert_eq!(spelling(prose), Vec::<String>::new());
        let typos = [
            "recieved",
            "definately",
            "seperate",
            "occured",
            "untill",
            "wierd",
            "beleive",
            "tommorow",
            "accross",
            "thier",
            "freind",
            "becuase",
            "wich",
            "alot",
        ];
        for typo in typos {
            assert_eq!(spelling(&format!("She said the {typo} thing.")), [typo]);
        }
    }

    #[test]
    fn compounds_and_dropped_letters_are_not_misspellings() {
        let text =
            "A high-ceilinged, avant-garde walkie-talkie. He was goin’ up ’ere, talkin' low.";
        assert_eq!(spelling(text), Vec::<String>::new());
        assert_eq!(
            spelling("He stopped--wnat now? ‘qwick’ he said"),
            ["wnat", "qwick"]
        );
    }

    #[test]
    fn suggestions_are_dictionary_words() {
        for typo in ["tehm", "recieve", "definatly"] {
            for word in crate::substrate::wordfreq::spelling_suggestions(typo, 10) {
                assert!(
                    word.len() < 3
                        || !word.bytes().all(|b| b.is_ascii_lowercase())
                        || crate::substrate::dictionary::contains(&word),
                    "{word}"
                );
            }
        }
    }

    #[test]
    fn indentation_and_trailing_spaces_are_layout() {
        let text = "    Indented.  \n      Again, and  here.\r\n\t  Tabbed.   ";
        let found = check(text);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].kind, FindingKind::Whitespace);
        assert!(text[..found[0].utf16_start as usize].ends_with("and "));
    }

    #[test]
    fn closing_single_quotes_do_not_join_the_word() {
        let found = check("She said ‘go to to it’ and left");
        assert!(found.iter().any(|f| f.kind == FindingKind::Repetition));
        let found = check("‘wnat’ she said");
        assert!(found.iter().any(|f| f.kind == FindingKind::Spelling));
    }
}
