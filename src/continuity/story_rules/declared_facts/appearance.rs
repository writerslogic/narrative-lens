//! Eye and hair colour: what a sheet records and what a sentence plainly states of a named
//! character. Both readers give nothing for wording they do not fully recognize, and shades that
//! two people could name differently never disagree.

use std::ops::Range;

use super::text::{Word, words};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Feature {
    Eyes,
    Hair,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Colour {
    Blue,
    Green,
    Grey,
    Hazel,
    Brown,
    Black,
    Blond,
    Red,
}

impl Colour {
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Blue => "blue",
            Self::Green => "green",
            Self::Grey => "grey",
            Self::Hazel => "hazel",
            Self::Brown => "brown",
            Self::Black => "black",
            Self::Blond => "blond",
            Self::Red => "red",
        }
    }
}

/// The feature a folded field name records.
pub(super) fn field(name: &str) -> Option<Feature> {
    match name {
        "eyes" | "eye color" | "eye colour" | "eyes color" | "eyes colour" | "color of eyes"
        | "colour of eyes" => Some(Feature::Eyes),
        "hair" | "hair color" | "hair colour" | "color of hair" | "colour of hair" => {
            Some(Feature::Hair)
        }
        _ => None,
    }
}

fn colour(feature: Feature, word: &str) -> Option<Colour> {
    Some(match (feature, word) {
        (Feature::Eyes, "blue") => Colour::Blue,
        (Feature::Eyes, "green") => Colour::Green,
        (Feature::Eyes, "grey" | "gray") => Colour::Grey,
        (Feature::Eyes, "hazel") => Colour::Hazel,
        (_, "brown") => Colour::Brown,
        (Feature::Hair, "chestnut" | "brunette") => Colour::Brown,
        (Feature::Hair, "black" | "raven") => Colour::Black,
        (Feature::Hair, "blond" | "blonde" | "flaxen") => Colour::Blond,
        (Feature::Hair, "red" | "auburn" | "ginger") => Colour::Red,
        _ => return None,
    })
}

/// Whether two colours of one feature cannot both be right.
pub(super) fn differ(a: Colour, b: Colour) -> bool {
    use Colour::*;
    let clash = |x, y| {
        matches!(
            (x, y),
            (Brown, Blue | Green | Grey)
                | (Blue, Green | Hazel)
                | (Blond, Black | Brown | Red)
                | (Red, Black)
        )
    };
    clash(a, b) || clash(b, a)
}

/// Any other colour word, or a word that splits, qualifies or dates the colour.
const UNSETTLED: &[&str] = &[
    "amber",
    "ash",
    "bluish",
    "brownish",
    "copper",
    "dirty",
    "fair",
    "gold",
    "golden",
    "greenish",
    "greying",
    "graying",
    "grizzled",
    "honey",
    "pink",
    "purple",
    "reddish",
    "sandy",
    "silver",
    "strawberry",
    "streaked",
    "tinged",
    "violet",
    "white",
    "yellow",
    "one",
    "or",
    "not",
    "no",
    "never",
    "dye",
    "dyed",
    "bleached",
    "wig",
    "contacts",
    "contact",
    "lenses",
    "was",
    "now",
    "formerly",
    "sometimes",
];

/// The one colour in `words`, when nothing beside it leaves the shade open.
fn single<'a>(feature: Feature, words: impl Iterator<Item = &'a str>) -> Option<Colour> {
    let mut found = None;
    let mut previous = "";
    for word in words {
        if UNSETTLED.contains(&word) {
            return None;
        }
        // "Light brown" and "dark blond" are the same hair to different eyes.
        if matches!(
            (previous, word),
            ("light", "brown") | ("dark", "blond" | "blonde") | ("dark", "red")
        ) && feature == Feature::Hair
        {
            return None;
        }
        if let Some(named) = colour(feature, word)
            && found.replace(named).is_some()
        {
            return None;
        }
        previous = word;
    }
    found
}

/// The colour a sheet value records: "Grey", "dark brown, deep-set". Longer notes are left alone.
pub(super) fn recorded(feature: Feature, value: &str) -> Option<Colour> {
    let value = value.to_lowercase();
    let words: Vec<_> = value
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect();
    if words.len() > 8 {
        return None;
    }
    single(feature, words.into_iter())
}

/// Words that may stand between a name and the feature without changing whose it is.
pub(super) const PLAIN: &[&str] = &[
    "beautiful",
    "big",
    "bright",
    "calm",
    "clear",
    "cold",
    "cool",
    "curly",
    "dark",
    "deep",
    "fine",
    "gentle",
    "great",
    "heavy",
    "keen",
    "kind",
    "large",
    "light",
    "little",
    "long",
    "lovely",
    "narrow",
    "pale",
    "pretty",
    "sharp",
    "shining",
    "short",
    "silky",
    "sleek",
    "small",
    "smooth",
    "soft",
    "steady",
    "straight",
    "thick",
    "thin",
    "tired",
    "tangled",
    "very",
    "warm",
    "wavy",
    "wet",
    "wide",
    "wild",
    "and",
];

/// What people do with their own eyes or hair; "met her green eyes" is someone else's.
const OWN: &[&str] = &[
    "had", "has", "blinked", "closed", "lifted", "lowered", "narrowed", "opened", "raised",
    "rolled", "rubbed", "shut", "squeezed", "widened", "wiped", "brushed", "braided", "combed",
    "pinned", "shook", "smoothed", "tied", "tossed", "twisted",
];

/// Words after "had brown hair" that put it in another time.
pub(super) const DATED: &[&str] = &[
    "then", "once", "child", "girl", "boy", "baby", "birth", "days", "years", "young", "until",
    "before", "when", "if", "used", "dyed",
];

fn feature(word: &str) -> Option<Feature> {
    match word {
        "eyes" => Some(Feature::Eyes),
        "hair" => Some(Feature::Hair),
        _ => None,
    }
}

/// `[plain words] colour eyes|hair` from the start of `words`: the feature, its colour and how
/// many words it took.
fn described(words: &[Word<'_>]) -> Option<(Feature, Colour, usize)> {
    let at = words
        .iter()
        .take(6)
        .position(|w| feature(&w.text).is_some())?;
    let kind = feature(&words[at].text)?;
    let before = &words[..at];
    let joined = |w: &Word<'_>| matches!(w.gap, " " | "-" | ", " | "");
    if !before.iter().skip(1).chain([&words[at]]).all(joined)
        || !before
            .iter()
            .all(|w| PLAIN.contains(&w.text.as_str()) || colour(kind, &w.text).is_some())
    {
        return None;
    }
    let colour = single(kind, before.iter().map(|w| w.text.as_str()))?;
    Some((kind, colour, at + 1))
}

/// The colour `quote` gives to the character named at `subject`. `alone` says that the sentence
/// opens with the name and names no one else, so "her" can only be that character.
pub(super) fn stated(
    quote: &str,
    subject: &Range<usize>,
    alone: bool,
) -> Option<(Feature, Colour)> {
    let tail = &quote[subject.end..];
    // "blue-eyed Mara"
    let lead = words(&quote[..subject.start]);
    if let [.., shade, part] = lead.as_slice() {
        let kind = match part.text.as_str() {
            "eyed" => Some(Feature::Eyes),
            "haired" => Some(Feature::Hair),
            _ => None,
        };
        if let Some(kind) = kind {
            let own = part.gap == "-"
                && quote[part.range.end..subject.start].trim().is_empty()
                && !tail.starts_with(['\'', '’', '-']);
            let qualified = lead.len() > 2 && {
                let before = &lead[lead.len() - 3];
                shade.gap != " "
                    || single(kind, [before.text.as_str(), &shade.text].into_iter()).is_none()
            };
            return (own && !qualified)
                .then(|| colour(kind, &shade.text))
                .flatten()
                .map(|named| (kind, named));
        }
    }
    let possessive = tail
        .strip_prefix(['\'', '’'])
        .map(|rest| rest.strip_prefix('s').unwrap_or(rest))
        .filter(|rest| rest.starts_with(' '));
    if let Some(owned) = possessive {
        let owned = words(owned);
        if let Some((kind, named, _)) = described(&owned) {
            return Some((kind, named));
        }
        // "Mara's eyes were a deep blue."
        let kind = feature(&owned.first()?.text)?;
        if !matches!(owned.get(1)?.text.as_str(), "was" | "were" | "is" | "are") {
            return None;
        }
        let rest = &owned[2..];
        let closed = rest.iter().all(|w| {
            matches!(w.gap, " " | "-")
                && (w.text == "a"
                    || PLAIN.contains(&w.text.as_str())
                    || colour(kind, &w.text).is_some())
        });
        return (closed && rest.len() <= 4)
            .then(|| single(kind, rest.iter().map(|w| w.text.as_str())))
            .flatten()
            .map(|named| (kind, named));
    }
    if !alone || !tail.starts_with(' ') {
        return None;
    }
    // A capital inside the sentence may name someone who has no entry.
    if tail.contains(|c: char| c.is_uppercase()) {
        return None;
    }
    let rest = words(tail);
    acted(&rest)
}

/// "Mara opened her blue eyes", "Mara had long black hair".
fn acted(rest: &[Word<'_>]) -> Option<(Feature, Colour)> {
    let verb = rest.first()?.text.as_str();
    if !OWN.contains(&verb) {
        return None;
    }
    let owner = rest
        .get(1)
        .is_some_and(|w| matches!(w.text.as_str(), "her" | "his" | "their"));
    if !owner && !matches!(verb, "had" | "has") {
        return None;
    }
    let (kind, named, taken) = described(&rest[1 + usize::from(owner)..])?;
    rest[1 + usize::from(owner) + taken..]
        .iter()
        .all(|w| !DATED.contains(&w.text.as_str()))
        .then_some((kind, named))
}

/// Whether the text mentions changing or covering hair, after which a sheet's colour settles
/// nothing.
pub(super) fn changes_hair(text: &str) -> bool {
    words(text).iter().any(|w| {
        matches!(
            w.text.as_str(),
            "dye"
                | "dyed"
                | "dyes"
                | "dyeing"
                | "bleach"
                | "bleached"
                | "wig"
                | "wigs"
                | "henna"
                | "hennaed"
                | "peroxide"
        )
    })
}

#[cfg(test)]
mod tests;
