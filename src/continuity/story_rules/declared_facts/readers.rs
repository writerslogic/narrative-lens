//! What one sentence plainly states of a named character, read against one recorded value.
//!
//! A reader returns the stated value only when it contradicts the record. Wording it does not
//! fully recognize gives nothing: the sentence has to end, or reach a comma that closes the
//! statement, right after the value.

use std::ops::Range;

use super::appearance::{self, Colour, DATED, Feature, PLAIN};
use super::text::{Word, folded, gerund, narrates, number, runs_on, words};

/// A name in a sentence.
pub(super) struct Mention<'a> {
    pub quote: &'a str,
    pub name: Range<usize>,
    /// The sentence opens with the name and names no other known character.
    pub alone: bool,
}

/// A stated value that contradicts the record, and where it stands in the sentence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Stated {
    pub value: String,
    pub range: Range<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Date {
    pub year: Option<i32>,
    pub month: Option<u32>,
    pub day: Option<u32>,
}

#[derive(Debug)]
pub(super) enum Reader {
    Feature(Feature, Colour),
    Shade {
        noun: String,
        shade: Shade,
    },
    Choice {
        label: String,
        value: String,
        others: Vec<String>,
    },
    Age(u32),
    Count {
        label: String,
        value: u32,
    },
    Date {
        label: String,
        date: Date,
    },
    Entity {
        label: String,
        value: String,
        others: Vec<String>,
    },
    State(Vec<Act>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Shade {
    Blue,
    Green,
    Grey,
    Brown,
    Black,
    White,
    Red,
    Yellow,
    Orange,
    Pink,
    Purple,
}

impl Shade {
    pub(super) fn of(word: &str) -> Option<Self> {
        Some(match word {
            "blue" => Self::Blue,
            "green" => Self::Green,
            "grey" | "gray" => Self::Grey,
            "brown" => Self::Brown,
            "black" => Self::Black,
            "white" => Self::White,
            "red" | "scarlet" | "crimson" => Self::Red,
            "yellow" => Self::Yellow,
            "orange" => Self::Orange,
            "pink" => Self::Pink,
            "purple" => Self::Purple,
            _ => return None,
        })
    }

    /// Whether two people could give one thing these two names.
    fn neighbours(self, other: Self) -> bool {
        use Shade::*;
        let near = |a, b| {
            matches!(
                (a, b),
                (Grey, Blue | Green | Brown | Black | White)
                    | (Brown, Red | Black | Orange | Yellow)
                    | (Orange, Red | Yellow | Pink)
                    | (Pink, Red | Purple | White)
                    | (Purple, Blue | Red | Black)
                    | (Blue, Green | Black)
                    | (Yellow, White | Green)
            )
        };
        self == other || near(self, other) || near(other, self)
    }
}

/// Something a state forbids.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Act {
    Run,
    Limb {
        side: &'static str,
        limb: &'static str,
    },
    Phrase {
        verb: String,
        object: Vec<String>,
    },
}

impl Act {
    /// The act a plain verb phrase names, unless its verb means too much by itself.
    pub(super) fn parse(phrase: &str) -> Option<Self> {
        let phrase = folded(phrase);
        let mut words = phrase.split(' ').map(str::to_owned);
        let verb = words.next().filter(|verb| !verb.is_empty())?;
        let object: Vec<String> = words
            .skip_while(|w| OBJECT_LEADS.contains(&w.as_str()))
            .collect();
        if let ("use", [side, limb]) = (verb.as_str(), object.as_slice()) {
            let side = ["left", "right"].into_iter().find(|s| s == side)?;
            let limb = ["hand", "arm"].into_iter().find(|l| l == limb)?;
            return Some(Self::Limb { side, limb });
        }
        if object.is_empty() {
            if FIGURATIVE.contains(&verb.as_str()) {
                return None;
            }
            if verb == "run" {
                return Some(Self::Run);
            }
        }
        Some(Self::Phrase { verb, object })
    }
}

impl Reader {
    pub(super) fn contradicted(&self, mention: &Mention<'_>) -> Option<Stated> {
        match self {
            Self::Feature(feature, recorded) => {
                let (kind, stated) =
                    appearance::stated(mention.quote, &mention.name, mention.alone)?;
                (kind == *feature && appearance::differ(*recorded, stated)).then(|| Stated {
                    value: stated.name().into(),
                    range: 0..mention.quote.len(),
                })
            }
            Self::Shade { noun, shade } => {
                let (stated, value) = shade_of(noun, mention)?;
                (!shade.neighbours(stated)).then_some(value)
            }
            Self::Choice {
                label,
                value,
                others,
            } => choice(label, value, others, mention),
            Self::Age(known) => age(mention)
                .filter(|(stated, _)| stated != known)
                .map(|f| f.1),
            Self::Count { label, value } => count(label, mention)
                .filter(|(stated, _)| stated != value)
                .map(|f| f.1),
            Self::Date { label, date } => dated(label, mention)
                .filter(|(stated, _)| clash(date, stated))
                .map(|f| f.1),
            Self::Entity {
                label,
                value,
                others,
            } => entity(label, value, others, mention),
            Self::State(acts) => {
                let rest = predicate(mention)?;
                acts.iter().find_map(|act| act.narrated(&rest, mention))
            }
        }
    }
}

/// Byte range of `words` in the sentence, for words taken from its text after `base`.
fn span(base: usize, words: &[Word<'_>]) -> Range<usize> {
    let start = words.first().map_or(0, |w| w.range.start);
    let end = words.last().map_or(start, |w| w.range.end);
    base + start..base + end
}

fn stated(mention: &Mention<'_>, range: Range<usize>) -> Stated {
    Stated {
        value: mention.quote[range.clone()].into(),
        range,
    }
}

/// The text after the name's possessive ending, with its offset in the sentence.
pub(super) fn owned<'a>(mention: &Mention<'a>) -> Option<(usize, &'a str)> {
    let tail = &mention.quote[mention.name.end..];
    let rest = tail.strip_prefix(['\'', '’'])?;
    let rest = rest.strip_prefix('s').unwrap_or(rest);
    rest.starts_with(' ')
        .then(|| (mention.quote.len() - rest.len(), rest))
}

/// The words after a name that opens the sentence, when the name is the subject.
pub(super) fn predicate<'a>(mention: &Mention<'a>) -> Option<Vec<Word<'a>>> {
    let tail = &mention.quote[mention.name.end..];
    (mention.name.start == 0 && tail.starts_with(' ')).then(|| words(tail))
}

/// Whether the sentence ends after its first `taken` words.
fn closes(text: &str, words: &[Word<'_>], taken: usize) -> bool {
    let end = taken
        .checked_sub(1)
        .and_then(|last| words.get(last))
        .map_or(0, |w| w.range.end);
    words.len() == taken && !text[end..].contains(|c: char| !matches!(c, '.' | '!' | ';' | ' '))
}

fn spaced(words: &[Word<'_>]) -> bool {
    words.iter().all(|w| matches!(w.gap, " " | "-"))
}

/// Whether `words` can be one name. What they spell is compared separately.
fn named(words: &[Word<'_>]) -> bool {
    words.iter().all(|w| runs_on(w.gap))
}

/// Whether `words` open with the words of `label`, and how many that is.
fn opens(words: &[Word<'_>], label: &str) -> Option<usize> {
    let mut taken = 0;
    for part in label.split(' ') {
        if part.is_empty() || words.get(taken)?.text != part {
            return None;
        }
        taken += 1;
    }
    named(&words[..taken]).then_some(taken)
}

/// What follows "Name's label was", when the sentence opens with it.
fn record<'w, 'a>(words: &'w [Word<'a>], label: &str) -> Option<&'w [Word<'a>]> {
    let taken = opens(words, label)?;
    let verb = words.get(taken)?;
    (verb.gap == " " && matches!(verb.text.as_str(), "was" | "is" | "were" | "are"))
        .then(|| &words[taken + 1..])
}

fn shade_of(noun: &str, mention: &Mention<'_>) -> Option<(Shade, Stated)> {
    let (base, text) = owned(mention)?;
    let all = words(text);
    let read = |part: &[Word<'_>]| {
        let mut found = None;
        for (n, word) in part.iter().enumerate() {
            let joined = n == 0 || matches!(word.gap, " " | ", ");
            match Shade::of(&word.text) {
                Some(shade) if joined && found.is_none() => found = Some((shade, n)),
                None if joined && PLAIN.contains(&word.text.as_str()) => {}
                _ => return None,
            }
        }
        let (shade, n) = found?;
        Some((shade, stated(mention, span(base, &part[n..=n]))))
    };
    // "Mara's cloak was a deep red."
    if let Some(rest) = record(&all, noun) {
        let from = usize::from(rest.first().is_some_and(|w| w.text == "a"));
        let whole = closes(text, &all, all.len());
        return (whole && rest.len() <= 4).then(|| read(&rest[from..]))?;
    }
    // "Mara's red cloak"
    let at = (1..all.len().min(5)).find(|at| {
        all[*at].gap == " "
            && opens(&all[*at..], noun).is_some_and(|taken| {
                // "red cloak pin" is a pin, and so is "red cloak-pin".
                all.get(at + taken).is_none_or(|next| match next.gap {
                    "-" => false,
                    " " => AFTER_NOUN.contains(&next.text.as_str()) || ends_verb(&next.text),
                    _ => true,
                })
            })
    })?;
    read(&all[..at])
}

const AFTER_NOUN: &[&str] = &[
    "and", "was", "were", "is", "had", "in", "on", "at", "to", "from", "with", "over", "under",
    "as", "that", "hung", "lay", "swung", "fell", "caught", "blew", "stood", "shone",
];

fn ends_verb(word: &str) -> bool {
    word.len() > 4 && word.ends_with("ed")
}

fn article(words: &[Word<'_>]) -> usize {
    usize::from(
        words
            .first()
            .is_some_and(|w| matches!(w.text.as_str(), "a" | "an" | "the")),
    )
}

/// Words that name a lasting quality without an article. Any other bare adjective after "was"
/// may be a passing state ("Mara was calm"), which a recorded choice does not forbid.
const LASTING: &[&str] = &[
    "left handed",
    "right handed",
    "ambidextrous",
    "human",
    "immortal",
    "mortal",
    "male",
    "female",
];

fn choice(label: &str, value: &str, others: &[String], mention: &Mention<'_>) -> Option<Stated> {
    let pick = |part: &[Word<'_>], base: usize, bare: bool| {
        let skip = article(part);
        let part = &part[skip..];
        let text: Vec<&str> = part.iter().map(|w| w.text.as_str()).collect();
        let text = text.join(" ");
        (named(part.get(1..)?)
            && text != value
            && (bare || skip == 1 || LASTING.contains(&text.as_str()))
            && others.contains(&text))
        .then(|| stated(mention, span(base, part)))
    };
    if mention.name.start != 0 {
        return None;
    }
    if let Some((base, text)) = owned(mention) {
        let all = words(text);
        let rest = record(&all, label)?;
        return closes(text, &all, all.len()).then(|| pick(rest, base, true))?;
    }
    let base = mention.name.end;
    let text = &mention.quote[base..];
    let all = words(text);
    let first = all.first()?;
    if first.gap == " " && matches!(first.text.as_str(), "was" | "is") {
        return closes(text, &all, all.len()).then(|| pick(&all[1..], base, false))?;
    }
    // "Mara, an elf, ..."; "Mara, the major, and Tom" is a list.
    if first.gap == ", " && matches!(first.text.as_str(), "a" | "an") {
        let end = all.iter().skip(1).position(|w| w.gap.starts_with(','))? + 1;
        return named(&all[1..end]).then(|| pick(&all[..end], base, false))?;
    }
    None
}

/// "Mara was thirty-four years old.", "Mara was thirty-four.", "Mara, thirty-four, ...",
/// "thirty-four-year-old Mara".
pub(super) fn age(mention: &Mention<'_>) -> Option<(u32, Stated)> {
    let in_range = |age: u32| (3..=120).contains(&age);
    let lead = words(&mention.quote[..mention.name.start]);
    if let [before @ .., year, old] = lead.as_slice()
        && old.text == "old"
        && year.text == "year"
        && old.gap == "-"
        && year.gap == "-"
    {
        let plain = &mention.quote[old.range.end..mention.name.end];
        if !plain.starts_with(' ') || mention.quote[mention.name.end..].starts_with(['\'', '’']) {
            return None;
        }
        let from = (before.len().saturating_sub(2)..before.len())
            .find(|from| number(&before[*from..]).is_some_and(|n| from + n.1 == before.len()))?;
        let (age, _) = number(&before[from..])?;
        return in_range(age).then(|| (age, stated(mention, span(0, &lead[from..]))));
    }
    if mention.name.start != 0 {
        return None;
    }
    let base = mention.name.end;
    let text = &mention.quote[base..];
    let all = words(text);
    let first = all.first()?;
    if first.gap == ", " {
        let (age, taken) = number(&all)?;
        return (in_range(age) && all.get(taken)?.gap.starts_with(','))
            .then(|| (age, stated(mention, span(base, &all[..taken]))));
    }
    if first.gap != " " || !matches!(first.text.as_str(), "was" | "is") {
        return None;
    }
    let (age, taken) = number(&all[1..])?;
    let rest: Vec<&str> = all[1 + taken..].iter().map(|w| w.text.as_str()).collect();
    (in_range(age)
        && matches!(
            rest.as_slice(),
            [] | ["now"] | ["years", "old"] | ["years", "old", "now"]
        )
        && closes(text, &all, all.len()))
    .then(|| (age, stated(mention, span(base, &all[1..=taken]))))
}

fn same_noun(a: &str, b: &str) -> bool {
    let stem = |w: &str| match w {
        "children" => "child".to_string(),
        _ => w.strip_suffix('s').unwrap_or(w).to_string(),
    };
    stem(a) == stem(b)
}

/// "Mara had two brothers.", "Mara's badge number was 41."
pub(super) fn count(label: &str, mention: &Mention<'_>) -> Option<(u32, Stated)> {
    if mention.name.start != 0 {
        return None;
    }
    let (base, text, all, from) = match owned(mention) {
        Some((base, text)) => {
            let all = words(text);
            let from = all.len() - record(&all, label)?.len();
            (base, text, all, from)
        }
        None => {
            let base = mention.name.end;
            let text = &mention.quote[base..];
            let all = words(text);
            let first = all.first()?;
            if first.gap != " " || !matches!(first.text.as_str(), "had" | "has") {
                return None;
            }
            (base, text, all, 1)
        }
    };
    let (value, taken) = number(&all[from..])?;
    let rest = &all[from + taken..];
    let named = rest.is_empty() && from > 1 || rest.len() == 1 && same_noun(&rest[0].text, label);
    (named && closes(text, &all, all.len()))
        .then(|| (value, stated(mention, span(base, &all[from..from + taken]))))
}

const MONTHS: [&str; 12] = [
    "january",
    "february",
    "march",
    "april",
    "may",
    "june",
    "july",
    "august",
    "september",
    "october",
    "november",
    "december",
];

fn year(word: &str) -> Option<i32> {
    (word.len() == 4).then(|| word.parse().ok()).flatten()
}

fn day(word: &str) -> Option<u32> {
    let digits = word
        .strip_suffix("st")
        .or_else(|| word.strip_suffix("nd"))
        .or_else(|| word.strip_suffix("rd"))
        .or_else(|| word.strip_suffix("th"))
        .unwrap_or(word);
    digits.parse().ok().filter(|day| (1..=31).contains(day))
}

/// A whole date: "1987-03-12", "March 12, 1987", "12 March 1987", "the 12th of March", "March
/// 1987", "1987".
pub(super) fn date(words: &[Word<'_>]) -> Option<Date> {
    let text: Vec<&str> = words
        .iter()
        .map(|w| w.text.as_str())
        .filter(|w| !matches!(*w, "the" | "of" | "on" | "in"))
        .collect();
    let month = |word: &str| {
        MONTHS
            .iter()
            .position(|m| *m == word)
            .map(|at| at as u32 + 1)
    };
    let numeric = |word: &str, max: u32| word.parse().ok().filter(|n| (1..=max).contains(n));
    let (year, month, day) = match text.as_slice() {
        [y] => (Some(year(y)?), None, None),
        [a, b] if month(a).is_some() => match year(b) {
            Some(y) => (Some(y), month(a), None),
            None => (None, month(a), Some(day(b)?)),
        },
        [a, b] => (None, Some(month(b)?), Some(day(a)?)),
        [y, m, d] if year(y).is_some() => (year(y), Some(numeric(m, 12)?), Some(numeric(d, 31)?)),
        [a, b, y] if month(a).is_some() => (Some(year(y)?), month(a), Some(day(b)?)),
        [a, b, y] => (Some(year(y)?), Some(month(b)?), Some(day(a)?)),
        _ => return None,
    };
    Some(Date { year, month, day })
}

fn clash(a: &Date, b: &Date) -> bool {
    let differ = |a: Option<u32>, b: Option<u32>| a.zip(b).is_some_and(|(a, b)| a != b);
    a.year.zip(b.year).is_some_and(|(a, b)| a != b)
        || differ(a.month, b.month)
        || differ(a.day, b.day)
}

/// "Mara was born on March 12, 1987.", "Mara's birthday was the 12th of March."
pub(super) fn dated(label: &str, mention: &Mention<'_>) -> Option<(Date, Stated)> {
    if mention.name.start != 0 {
        return None;
    }
    let (base, text, all, from) = if let Some((base, text)) = owned(mention) {
        let all = words(text);
        let from = all.len() - record(&all, label)?.len();
        (base, text, all, from)
    } else {
        let base = mention.name.end;
        let text = &mention.quote[base..];
        let all = words(text);
        let verb: &[&str] = match label {
            "birthday" | "birthdate" | "birth date" | "date of birth" | "born" | "birth year"
            | "year of birth" | "dob" => &["was", "born"],
            "died" | "death" | "death date" | "date of death" | "year of death" => &["died"],
            _ => return None,
        };
        if !verb.iter().zip(&all).all(|(a, b)| *a == b.text) || all.len() <= verb.len() {
            return None;
        }
        let from = verb.len();
        (base, text, all, from)
    };
    let rest = &all[from..];
    let found = date(rest)?;
    (rest.iter().all(|w| matches!(w.gap, " " | ", " | "-"))
        && text[all.last()?.range.end..]
            .chars()
            .all(|c| matches!(c, '.' | '!' | ' ')))
    .then(|| (found, stated(mention, span(base, rest))))
}

/// "Mara's mother was Beth.", "Mara's mother, Beth, ...", "Mara was in Rennick.", "Mara was loyal
/// to the Guild."
fn entity(label: &str, value: &str, others: &[String], mention: &Mention<'_>) -> Option<Stated> {
    if mention.name.start != 0 {
        return None;
    }
    let pick = |part: &[Word<'_>], base: usize| {
        let part = &part[article(part)..];
        let text: Vec<&str> = part.iter().map(|w| w.text.as_str()).collect();
        let text = text.join(" ");
        (named(part.get(1..)?) && text != value && others.contains(&text))
            .then(|| stated(mention, span(base, part)))
    };
    if let Some((base, text)) = owned(mention) {
        let all = words(text);
        if let Some(rest) = record(&all, label) {
            return closes(text, &all, all.len()).then(|| pick(rest, base))?;
        }
        let taken = opens(&all, label)?;
        let rest = &all[taken..];
        if rest.first()?.gap != ", " {
            return None;
        }
        let end = rest
            .iter()
            .skip(1)
            .position(|w| w.gap.starts_with([',', ';']))?
            + 1;
        return pick(&rest[..end], base);
    }
    let base = mention.name.end;
    let text = &mention.quote[base..];
    let all = words(text);
    let lead: &[&[&str]] = match label {
        "location" | "current location" => &[&["was", "in"], &["is", "in"]],
        "allegiance" | "loyalty" => &[
            &["was", "loyal", "to"],
            &["is", "loyal", "to"],
            &["belonged", "to"],
            &["belongs", "to"],
        ],
        _ => return None,
    };
    let taken = lead
        .iter()
        .find_map(|phrase| opens(&all, &phrase.join(" ")))?;
    closes(text, &all, all.len()).then(|| pick(&all[taken..], base))?
}

/// Words that make a predicate something other than an act in the scene: a negation, a wish, a
/// memory, an attempt or another time.
const NOT_AN_ACT: &[&str] = &[
    "not",
    "never",
    "no",
    "cannot",
    "couldn",
    "didn",
    "could",
    "would",
    "tried",
    "wished",
    "remembered",
    "used",
    "without",
    "dream",
    "dreams",
    "dreamed",
    "imagined",
    "almost",
    "nearly",
    "ago",
    "defense",
    "defence",
    "aid",
    "rescue",
];

const DIRECTIONS: &[&str] = &[
    "to", "toward", "towards", "across", "along", "through", "down", "up",
];

const OBJECT_LEADS: &[&str] = &["a", "an", "the", "her", "his", "their"];

/// Verbs whose direct object often turns them into another act: "ran the shop", "stood her
/// ground", "saw the point".
const LOOSE: &[&str] = &["run", "stand", "walk", "hold", "touch"];

/// Verbs a narrator uses of so many things that they say nothing without the recorded object:
/// "flew to the window", "jumped to his feet", "cried" for "called out", "drove" for a passenger.
const FIGURATIVE: &[&str] = &[
    "break", "call", "cry", "drive", "fall", "feel", "fly", "go", "have", "hear", "jump", "leap",
    "leave", "make", "move", "see", "take", "turn", "use",
];

/// Words after which a hand may be someone else's: "watched him wave with his left hand".
const OTHER_ACTORS: &[&str] = &[
    "he", "she", "they", "him", "them", "who", "whose", "that", "which", "as", "while", "man",
    "woman", "boy", "girl",
];

impl Act {
    fn narrated(&self, rest: &[Word<'_>], mention: &Mention<'_>) -> Option<Stated> {
        let stop = |word: &Word<'_>| {
            let word = word.text.as_str();
            NOT_AN_ACT.contains(&word) || DATED.contains(&word)
        };
        if rest.first()?.gap != " " || rest.iter().any(stop) {
            return None;
        }
        let shown = match self {
            Self::Limb { side, limb } => {
                let others = |w: &Word<'_>| OTHER_ACTORS.contains(&w.text.as_str());
                let own = rest.iter().position(others).unwrap_or(rest.len());
                rest[..own].windows(4).find(|w| {
                    w[0].text == "with"
                        && matches!(w[1].text.as_str(), "her" | "his" | "their" | "the")
                        && w[2].text == *side
                        && (w[3].text == "hand" || w[3].text == "arm" && *limb == "arm")
                        && spaced(&w[1..])
                })
            }
            Self::Run => act(rest, "run", &[]).or_else(|| act(rest, "sprint", &[])),
            Self::Phrase { verb, object } => act(rest, verb, object),
        }?;
        Some(stated(mention, span(mention.name.end, shown)))
    }
}

/// The words of `rest` that narrate `verb` with `object`, or with no object that could turn the
/// verb into another act.
fn act<'w, 'a>(rest: &'w [Word<'a>], verb: &str, object: &[String]) -> Option<&'w [Word<'a>]> {
    let first = rest.first()?;
    let progressive = matches!(first.text.as_str(), "was" | "is")
        && rest.get(1).is_some_and(|w| gerund(&w.text, verb));
    if !progressive && !narrates(&first.text, verb) {
        return None;
    }
    let verb_at = usize::from(progressive);
    let after = &rest[verb_at + 1..];
    if !object.is_empty() {
        let skip = usize::from(
            after
                .first()
                .is_some_and(|w| OBJECT_LEADS.contains(&w.text.as_str())),
        );
        let named = after.get(skip..skip + object.len())?;
        let same = named.iter().zip(object).all(|(w, o)| same_noun(&w.text, o));
        return (same && spaced(&after[..skip + object.len()]))
            .then(|| &rest[..verb_at + 1 + skip + object.len()]);
    }
    let Some(next) = after.first() else {
        return Some(&rest[..=verb_at]);
    };
    let word = next.text.as_str();
    let fits = next.gap == " "
        && (DIRECTIONS.contains(&word) && after.len() > 1
            || OBJECT_LEADS.contains(&word) && !LOOSE.contains(&verb));
    fits.then(|| &rest[..=verb_at])
}

/// Every value any reader takes as stated at `mention`, under whatever label the sentence itself
/// offers: kind, label, value.
#[cfg(test)]
pub(super) fn claims(
    mention: &Mention<'_>,
    people: &[String],
) -> Vec<(&'static str, String, String)> {
    let mut out = Vec::new();
    if let Some((kind, colour)) = appearance::stated(mention.quote, &mention.name, mention.alone) {
        out.push(("feature", format!("{kind:?}"), colour.name().to_string()));
    }
    let mut labels: Vec<String> = Vec::new();
    if let Some((_, text)) = owned(mention) {
        let all = words(text);
        for at in 0..all.len().min(5) {
            labels.push(all[at].text.clone());
            if let Some(next) = all.get(at + 1) {
                labels.push(format!("{} {}", all[at].text, next.text));
            }
        }
    } else if let Some(last) = words(mention.quote).last() {
        labels.push(last.text.clone());
    }
    labels.push("birthday".into());
    labels.push("died".into());
    labels.push("location".into());
    labels.push("allegiance".into());
    for label in &labels {
        // Every shade is far from one of these, so it is reported against that one.
        let shade = ["red", "green", "white", "black"]
            .into_iter()
            .find_map(|recorded| match super::colour_reader(label, recorded)? {
                reader @ Reader::Shade { .. } => reader.contradicted(mention),
                _ => None,
            });
        if let Some(found) = shade {
            out.push(("shade", label.clone(), found.value));
        }
        if let Some((_, found)) = count(label, mention) {
            out.push(("count", label.clone(), found.value));
        }
        if let Some((_, found)) = dated(label, mention) {
            out.push(("date", label.clone(), found.value));
        }
        if let Some(found) = entity(label, "", people, mention) {
            out.push(("entity", label.clone(), found.value));
        }
    }
    if let Some((_, found)) = age(mention) {
        out.push(("age", "age".into(), found.value));
    }
    let base = mention.name.end;
    let all = words(&mention.quote[base..]);
    let grams: Vec<String> = (1..=3)
        .flat_map(|n| all.windows(n))
        .map(|w| {
            w.iter()
                .map(|w| w.text.as_str())
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect();
    for label in std::iter::once("\u{0}").chain(labels.iter().map(String::as_str)) {
        if let Some(found) = choice(label, "", &grams, mention) {
            out.push(("choice", label.replace('\u{0}', "-"), found.value));
            break;
        }
    }
    if let Some(rest) = predicate(mention) {
        for side in ["left", "right"] {
            if let Some(found) = (Act::Limb { side, limb: "arm" }).narrated(&rest, mention) {
                out.push(("state", "limb".into(), found.value));
            }
        }
        if let Some(found) = Act::Run.narrated(&rest, mention) {
            out.push(("state", "run".into(), found.value));
        }
        for verb in [
            "walk", "stand", "speak", "see", "hear", "read", "write", "ride", "swim", "climb",
            "fly", "eat", "drink", "drive", "dance", "sing", "jump", "fight", "leave", "smile",
            "cry", "kneel",
        ] {
            let act = Act::parse(verb);
            if let Some(found) = act.and_then(|act| act.narrated(&rest, mention)) {
                out.push(("state", verb.into(), found.value));
            }
        }
    }
    out
}
