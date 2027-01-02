//! Words, narration and the forms of verbs and numbers the fact readers share.

use std::ops::Range;

pub(super) struct Word<'a> {
    /// Lowercase.
    pub text: String,
    pub range: Range<usize>,
    /// The text between the previous word and this one.
    pub gap: &'a str,
}

pub(super) fn words(text: &str) -> Vec<Word<'_>> {
    let mut out = Vec::new();
    let mut from = 0;
    let mut start = None;
    for (at, c) in text.char_indices().chain([(text.len(), ' ')]) {
        match (start, c.is_alphanumeric()) {
            (None, true) => start = Some(at),
            (Some(begin), false) => {
                out.push(Word {
                    text: text[begin..at].to_lowercase(),
                    range: begin..at,
                    gap: &text[from..begin],
                });
                from = at;
                start = None;
            }
            _ => {}
        }
    }
    out
}

/// Whether a name or label may run on over this gap: "St. Anne’s Pier", "O'Brien", "half-elf".
pub(super) fn runs_on(gap: &str) -> bool {
    matches!(gap, " " | "-" | ". " | "." | "'" | "’" | "' " | "’ ")
}

/// `value` in lowercase with single spaces between its words: "Half-Elf" is "half elf".
pub(in crate::continuity::story_rules) fn folded(value: &str) -> String {
    let words: Vec<String> = words(value).into_iter().map(|w| w.text).collect();
    words.join(" ")
}

/// Longest sentence read. Longer ones are lists and run-ons that the readers cannot settle.
const MAX_SENTENCE_BYTES: usize = 512;

/// The sentences of one scene that the narrator states: no speech, no questions. Yields the
/// index and the trimmed sentence with its offset. Speech that runs over several sentences is
/// followed to its closing mark.
pub(in crate::continuity::story_rules) fn narration(
    sentences: &[String],
) -> impl Iterator<Item = (usize, usize, &str)> {
    let mut in_quote = None;
    sentences.iter().enumerate().filter_map(move |(n, part)| {
        let mut quoted = in_quote.is_some();
        let mut chars = part.chars().peekable();
        let mut previous = None;
        while let Some(c) = chars.next() {
            let continues_word = chars.peek().is_some_and(|next| next.is_alphanumeric());
            let apostrophe = previous.is_some_and(char::is_alphanumeric)
                && continues_word
                && matches!(c, '\'' | '’');
            if let Some(close) = in_quote {
                if c == close && !apostrophe {
                    in_quote = None;
                }
            } else {
                in_quote = match c {
                    '"' => Some('"'),
                    '“' => Some('”'),
                    '«' => Some('»'),
                    '‘' => Some('’'),
                    '\'' if !apostrophe && continues_word => Some('\''),
                    _ => None,
                };
                quoted |= in_quote.is_some();
            }
            previous = Some(c);
        }
        let trimmed = part.trim();
        let offset = part.len() - part.trim_start().len();
        (!quoted
            && !trimmed.ends_with('?')
            && !trimmed.is_empty()
            && trimmed.len() <= MAX_SENTENCE_BYTES)
            .then_some((n, offset, trimmed))
    })
}

const UNITS: [&str; 20] = [
    "zero",
    "one",
    "two",
    "three",
    "four",
    "five",
    "six",
    "seven",
    "eight",
    "nine",
    "ten",
    "eleven",
    "twelve",
    "thirteen",
    "fourteen",
    "fifteen",
    "sixteen",
    "seventeen",
    "eighteen",
    "nineteen",
];
const TENS: [&str; 8] = [
    "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety",
];

/// The whole number at the start of `words`, in digits or spelled out below one hundred, and how
/// many words it took. A number that goes on ("two hundred", "3.5") gives nothing.
pub(super) fn number(words: &[Word<'_>]) -> Option<(u32, usize)> {
    let first = words.first()?;
    let position = |list: &[&str], word: &str| list.iter().position(|n| *n == word);
    let (value, taken) = if first.text.bytes().all(|b| b.is_ascii_digit()) {
        (first.text.parse().ok()?, 1)
    } else if let Some(value) = position(&UNITS, &first.text) {
        (value as u32, 1)
    } else {
        let tens = (position(&TENS, &first.text)? as u32 + 2) * 10;
        let unit = words
            .get(1)
            .filter(|w| matches!(w.gap, "-" | " "))
            .and_then(|w| position(&UNITS, &w.text))
            .filter(|unit| (1..10).contains(unit));
        unit.map_or((tens, 1), |unit| (tens + unit as u32, 2))
    };
    let goes_on = words.get(taken).is_some_and(|next| {
        matches!(
            next.text.as_str(),
            "hundred" | "thousand" | "million" | "dozen" | "score" | "and" | "or" | "to" | "odd"
        ) || (!next.gap.chars().any(char::is_whitespace)
            && next.text.starts_with(|c: char| c.is_ascii_digit()))
    });
    (!goes_on).then_some((value, taken))
}

const IRREGULAR: &[(&str, &str)] = &[
    ("bear", "bore"),
    ("beat", "beat"),
    ("bite", "bit"),
    ("blow", "blew"),
    ("break", "broke"),
    ("bring", "brought"),
    ("build", "built"),
    ("buy", "bought"),
    ("catch", "caught"),
    ("climb", "climbed"),
    ("come", "came"),
    ("cut", "cut"),
    ("dig", "dug"),
    ("draw", "drew"),
    ("drink", "drank"),
    ("drive", "drove"),
    ("eat", "ate"),
    ("enter", "entered"),
    ("fall", "fell"),
    ("feed", "fed"),
    ("feel", "felt"),
    ("fight", "fought"),
    ("fly", "flew"),
    ("forget", "forgot"),
    ("give", "gave"),
    ("go", "went"),
    ("grow", "grew"),
    ("hear", "heard"),
    ("hide", "hid"),
    ("hit", "hit"),
    ("hold", "held"),
    ("keep", "kept"),
    ("kneel", "knelt"),
    ("leave", "left"),
    ("lift", "lifted"),
    ("lose", "lost"),
    ("make", "made"),
    ("meet", "met"),
    ("open", "opened"),
    ("pay", "paid"),
    ("put", "put"),
    ("read", "read"),
    ("remember", "remembered"),
    ("ride", "rode"),
    ("rise", "rose"),
    ("run", "ran"),
    ("say", "said"),
    ("see", "saw"),
    ("sell", "sold"),
    ("send", "sent"),
    ("shoot", "shot"),
    ("sing", "sang"),
    ("sit", "sat"),
    ("sleep", "slept"),
    ("speak", "spoke"),
    ("stand", "stood"),
    ("steal", "stole"),
    ("swim", "swam"),
    ("swing", "swung"),
    ("take", "took"),
    ("teach", "taught"),
    ("tell", "told"),
    ("throw", "threw"),
    ("visit", "visited"),
    ("wear", "wore"),
    ("win", "won"),
    ("write", "wrote"),
];

/// Whether `word` is `verb` in the past or the present, as a narrator uses it of a character.
pub(super) fn narrates(word: &str, verb: &str) -> bool {
    if let Some((_, past)) = IRREGULAR.iter().find(|(base, _)| *base == verb) {
        return word == *past || present(verb) == word;
    }
    let past = |stem: &str, ending: &str| word.strip_prefix(stem) == Some(ending);
    let doubled = verb
        .chars()
        .last()
        .filter(|c| !matches!(c, 'a' | 'e' | 'i' | 'o' | 'u' | 'w' | 'x' | 'y'))
        .is_some_and(|last| word == format!("{verb}{last}ed"));
    let regular = match verb.strip_suffix('y') {
        Some(stem) if !stem.ends_with(['a', 'e', 'i', 'o', 'u']) => past(stem, "ied"),
        _ if verb.ends_with('e') => past(verb, "d"),
        _ => past(verb, "ed"),
    };
    regular || doubled || present(verb) == word
}

fn present(verb: &str) -> String {
    if let Some(stem) = verb
        .strip_suffix('y')
        .filter(|stem| !stem.ends_with(['a', 'e', 'i', 'o', 'u']))
    {
        return format!("{stem}ies");
    }
    let es = ["s", "x", "z", "ch", "sh", "o"]
        .iter()
        .any(|end| verb.ends_with(end));
    format!("{verb}{}", if es { "es" } else { "s" })
}

/// Whether `word` is the "-ing" form of `verb`.
pub(super) fn gerund(word: &str, verb: &str) -> bool {
    let Some(stem) = word.strip_suffix("ing") else {
        return false;
    };
    stem == verb
        || verb.strip_suffix('e') == Some(stem)
        || (verb.chars().last())
            .is_some_and(|last| stem.strip_suffix(last).is_some_and(|rest| rest == verb))
}
