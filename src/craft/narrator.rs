//! Who tells a scene: an "I", or someone outside it. Reads the pronouns of the narration only.
//!
//! Every character says "I", so speech is skipped, including speech that runs over several
//! paragraphs. Other languages are read from a Universal Dependencies parse: [`read_parsed`].

use std::collections::BTreeMap;
use std::sync::Arc;

use super::narration::{Person, follows_subject, is_function_word, is_past_verb, may_precede_verb};
use crate::manuscript::ParsedWord;

/// Pronouns of one part of a scene's narration.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Pronouns {
    words: usize,
    /// I, me, my, mine, myself.
    singular: usize,
    /// "I" alone, the narrator as the one who acts.
    subject: usize,
    /// We, us, our, ours, ourselves.
    plural: usize,
    /// He, she, they and their forms.
    third: usize,
}

const PARTS: usize = 4;
/// Marks that open a paragraph of speech in books without quotation marks.
const DASHES: [char; 3] = ['\u{2014}', '\u{2015}', '\u{2013}'];

/// What a scene's narration says about its narrator.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Narrator {
    /// The likely person, for a manuscript's majority.
    pub(crate) leans: Option<Person>,
    /// The person, where the whole scene is clear enough to set against that majority.
    pub(crate) clear: Option<Person>,
    /// Byte offset of the first pronoun that shows the person it leans to.
    pub(crate) first: usize,
    /// Names the narration uses as the subject of a verb, in alphabetical order.
    pub(crate) named: Arc<[Named]>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Named {
    pub(crate) name: String,
    pub(crate) count: usize,
    /// Byte offset of the first use.
    pub(crate) first: usize,
}

/// Names in front of a verb in the narration. `words` are slices of `text`.
fn named(text: &str, words: &[&str]) -> Arc<[Named]> {
    let start = |word: &str| word.as_ptr() as usize - text.as_ptr() as usize;
    let joined = |a: &str, b: &str| {
        let between = &text[start(a) + a.len()..start(b)];
        // "Mr. Holmes"
        let between = if a.len() <= 4 {
            between.strip_prefix('.').unwrap_or(between)
        } else {
            between
        };
        !between.is_empty() && between.chars().all(char::is_whitespace)
    };
    let capital = |word: &str| word.chars().next().is_some_and(char::is_uppercase);
    let mut found = BTreeMap::<String, (usize, usize)>::new();
    let mut index = 0;
    while index < words.len() {
        if !capital(words[index]) {
            index += 1;
            continue;
        }
        let mut end = index + 1;
        while end < words.len() && capital(words[end]) && joined(words[end - 1], words[end]) {
            end += 1;
        }
        // "When Mara crossed": the sentence's first word is not part of the name.
        let mut from = index;
        while from < end && is_function_word(&words[from].to_lowercase()) {
            from += 1;
        }
        index = end;
        let mut last = end - 1;
        let mut verb = words.get(end).filter(|w| joined(words[last], w));
        if verb.is_some_and(|w| may_precede_verb(w)) {
            last = end;
            verb = words.get(end + 1).filter(|w| joined(words[last], w));
        }
        if from < end && verb.is_some_and(|w| follows_subject(w)) {
            found
                .entry(words[from..end].join(" "))
                .or_insert((0, start(words[from])))
                .0 += 1;
        }
    }
    found
        .into_iter()
        .map(|(name, (count, first))| Named { name, count, first })
        .collect()
}

impl Narrator {
    /// How often the narration makes one of `names` the subject of a verb, and where first.
    ///
    /// "Mr. Voss" is not taken for a character named Voss: a family shares its surname, and a
    /// narrator seldom uses a title for themself.
    pub(crate) fn speaks_of(&self, names: &[&str]) -> Option<(usize, usize)> {
        const TITLES: [&str; 14] = [
            "Mr",
            "Mrs",
            "Miss",
            "Ms",
            "Dr",
            "Sir",
            "Lady",
            "Lord",
            "Captain",
            "Colonel",
            "Major",
            "Professor",
            "Sergeant",
            "The",
        ];
        self.named
            .iter()
            .filter(|used| {
                names.iter().any(|name| {
                    let mut words = name.split([' ', '.']).filter(|w| !w.is_empty());
                    words.clone().eq(used.name.split(' '))
                        // "Mara" for Mara Voss.
                        || words
                            .next()
                            .is_some_and(|given| used.name == given && !TITLES.contains(&given))
                })
            })
            .map(|used| (used.count, used.first))
            .reduce(|a, b| (a.0 + b.0, a.1.min(b.1)))
    }

    pub(crate) fn retained_bytes(&self) -> usize {
        self.named.len() * std::mem::size_of::<Named>()
            + self.named.iter().map(|n| n.name.capacity()).sum::<usize>()
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Marks {
    Double,
    Single,
    Dash,
}

/// The marks the scene puts around speech. Quotations inside speech use the other kind, so the
/// mark that opens more paragraphs decides, then the more common one.
fn marks(text: &str) -> Marks {
    // (opening a paragraph, anywhere)
    let (mut double, mut single) = ((0usize, 0usize), (0usize, 0usize));
    let mut dashes = 0usize;
    for paragraph in paragraphs(text) {
        let paragraph = paragraph.trim_start();
        dashes += usize::from(paragraph.starts_with(DASHES));
        for (at, byte) in paragraph.bytes().enumerate() {
            // The first bytes of the marks matched below.
            if !matches!(byte, b'"' | b'\'' | 0xc2 | 0xe2) {
                continue;
            }
            let mut rest = paragraph[at..].chars();
            let Some(mark) = rest.next() else {
                break;
            };
            let next = rest.next().unwrap_or(' ');
            let before = paragraph[..at].chars().next_back().unwrap_or(' ');
            let opens = !before.is_alphanumeric() && !next.is_whitespace();
            let count = match mark {
                '"' if opens => &mut double,
                '\u{201c}' | '\u{201e}' | '\u{ab}' => &mut double,
                // An apostrophe that starts a word rarely comes before a capital.
                '\'' | '\u{2018}' if opens && next.is_uppercase() => &mut single,
                _ => continue,
            };
            count.0 += usize::from(at == 0);
            count.1 += 1;
        }
    }
    if double.1 + single.1 == 0 || dashes > double.0 + single.0 {
        Marks::Dash
    } else if single > double {
        Marks::Single
    } else {
        Marks::Double
    }
}

/// Whether a line stops mid-sentence: it is wrapped, not finished.
fn stops_mid_sentence(line: &str) -> bool {
    line.trim_end()
        .ends_with(|c: char| c.is_alphanumeric() || c == ',')
}

/// Whether lines are wrapped to a width, so that only a blank line ends a paragraph. Elsewhere a
/// blank line may mark a section break in text whose every line is a paragraph.
fn hard_wrapped(text: &str) -> bool {
    let (mut blank, mut breaks, mut wrapped) = (false, 0usize, 0usize);
    let mut lines = text.split('\n').peekable();
    while let Some(line) = lines.next() {
        let Some(next) = lines.peek() else { break };
        if line.trim().is_empty() || next.trim().is_empty() {
            blank = true;
        } else {
            breaks += 1;
            wrapped += usize::from(stops_mid_sentence(line));
        }
    }
    blank && wrapped * 3 >= breaks
}

pub(crate) fn paragraphs(text: &str) -> impl Iterator<Item = &str> {
    let blank = hard_wrapped(text);
    let mut rest = Some(text);
    std::iter::from_fn(move || {
        let text = rest?;
        let mut from = 0;
        while let Some(at) = text[from..].find('\n').map(|i| from + i) {
            let ends = if blank {
                text[at + 1..]
                    .trim_start_matches([' ', '\t', '\r'])
                    .starts_with('\n')
            } else {
                !stops_mid_sentence(&text[from..at])
            };
            if ends {
                rest = Some(&text[at + 1..]);
                return Some(&text[..at]);
            }
            from = at + 1;
        }
        rest = None;
        Some(text)
    })
}

fn month(word: &str) -> bool {
    [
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
    ]
    .iter()
    .any(|m| word.eq_ignore_ascii_case(m) || word.eq_ignore_ascii_case(&m[..3]))
        || word.eq_ignore_ascii_case("sept")
}

/// A salutation, a close or a date line, as letters and diaries have them.
fn document_line(paragraph: &str) -> bool {
    let start = paragraph.trim_start_matches(|c: char| !c.is_alphanumeric());
    let line = start.split('\n').next().unwrap_or(start);
    let words = line
        .split(|c: char| !(c.is_alphanumeric() || c == '\'' || c == '\u{2019}'))
        .filter(|w| !w.is_empty());
    let head = words.clone().take(8).collect::<Vec<_>>();
    let Some(&first) = head.first() else {
        return false;
    };
    let dear = |w: &str| ["Dear", "DEAR", "Dearest", "DEAREST"].contains(&w);
    if dear(first)
        || (matches!(first, "My" | "MY")
            && head
                .get(1)
                .is_some_and(|w| dear(w) || ["dear", "dearest", "darling", "beloved"].contains(w)))
    {
        // "Dear me, how late it was" is not a letter.
        return !line.starts_with("Dear me")
            && line
                .find([',', ':', '\u{2014}', '-'])
                .map_or(head.len() < 8, |at| at <= 60);
    }
    if head.len() >= 8 {
        return false;
    }
    let dated = head.iter().any(|w| month(w))
        && head
            .iter()
            .any(|w| w.starts_with(|c: char| c.is_ascii_digit()));
    dated
        || matches!(first, "Yours" | "Sincerely" | "Love")
        || (first == "Your" && line.contains(','))
}

/// A speech after its speaker's name, as scripts, transcripts and chats have them: "AMORY: No."
fn labelled(paragraph: &str) -> bool {
    let start = paragraph.trim_start_matches(['*', '_', ' ', '\t']);
    let Some((name, speech)) = start.split_once(':') else {
        return false;
    };
    name.len() <= 40
        && speech.starts_with(|c: char| c.is_whitespace() || matches!(c, '*' | '_'))
        && !speech.trim().is_empty()
        && name.split_whitespace().count() <= 4
        && name
            .split_whitespace()
            .all(|w| w.starts_with(|c: char| c.is_uppercase() || c.is_ascii_digit() || c == '('))
        && !name.is_empty()
}

/// Labelled speeches a scene needs before they are read as such.
const MIN_LABELLED: usize = 3;

/// Whether `[start, end)` overlaps one of `spans`, which are sorted and do not overlap.
fn overlaps(spans: &[[usize; 2]], start: usize, end: usize) -> bool {
    let after = spans.partition_point(|span| span[0] < end);
    after > 0 && spans[after - 1][1] > start
}

/// Calls `word` with each word of the narration in `text`. Without `speech`, the byte ranges of
/// the speech, quotation marks are read as English sets them.
fn narration_words<'a>(
    text: &'a str,
    speech: Option<&[[usize; 2]]>,
    mut word: impl FnMut(&'a str),
) -> bool {
    let marks = speech.is_none().then(|| marks(text));
    let mut document = false;
    let script = paragraphs(text)
        .filter(|p| labelled(p.trim_start()))
        .nth(MIN_LABELLED - 1)
        .is_some();
    for paragraph in paragraphs(text) {
        let lead = paragraph.trim_start();
        document |= document_line(lead);
        if marks == Some(Marks::Dash) && lead.starts_with(DASHES) || script && labelled(lead) {
            continue;
        }
        let offset = paragraph.as_ptr() as usize - text.as_ptr() as usize;
        let spoken = |from: usize, to: usize| {
            speech.is_some_and(|spans| overlaps(spans, offset + from, offset + to))
        };
        // An open quotation ends with its paragraph; the next one opens its own.
        let mut quoted = false;
        let mut before = ' ';
        let mut start = None;
        let mut end = 0;
        while end < paragraph.len() {
            let at = end;
            // Most of a text is runs of plain letters.
            let run = paragraph.as_bytes()[at..]
                .iter()
                .take_while(|b| b.is_ascii_alphanumeric())
                .count();
            if run > 0 {
                start.get_or_insert(at);
                end += run;
                before = 'a';
                continue;
            }
            let Some(c) = paragraph[at..].chars().next() else {
                break;
            };
            end += c.len_utf8();
            let next = paragraph[end..].chars().next().unwrap_or(' ');
            let apostrophe = matches!(c, '\'' | '\u{2019}')
                && before.is_alphanumeric()
                && next.is_alphanumeric();
            if c.is_alphanumeric() || apostrophe {
                start.get_or_insert(at);
            } else if let Some(from) = start.take()
                && !quoted
                && !spoken(from, at)
            {
                word(&paragraph[from..at]);
            }
            match (marks, c) {
                (Some(Marks::Double), '\u{201c}' | '\u{201e}' | '\u{ab}') => quoted = true,
                (Some(Marks::Double), '\u{201d}' | '\u{bb}') => quoted = false,
                (Some(Marks::Double), '"') => quoted = !quoted,
                (Some(Marks::Single), '\u{2018}') => quoted = true,
                (Some(Marks::Single), '\'') if !quoted => {
                    quoted = !before.is_alphanumeric() && next.is_alphanumeric();
                }
                (Some(Marks::Single), '\'' | '\u{2019}') if !apostrophe => {
                    // After a letter it may be a dropped one or a possessive: "runnin' late".
                    quoted &= before.is_alphanumeric();
                }
                _ => {}
            }
            before = c;
        }
        if let Some(from) = start
            && !quoted
            && !spoken(from, paragraph.len())
        {
            word(&paragraph[from..]);
        }
    }
    document
}

impl Pronouns {
    /// Count `word`; returns the person an "I", "he", "she" or "they" shows.
    fn count(&mut self, word: &str) -> Option<Person> {
        self.words += 1;
        let initial = word.as_bytes().first()?.to_ascii_lowercase();
        if !matches!(
            initial,
            b'i' | b'm' | b'w' | b'u' | b'o' | b'h' | b's' | b't'
        ) {
            return None;
        }
        let mut stem = [0; 9];
        let mut length = 0;
        for byte in word.bytes() {
            // "I'm" and "he'd" count as their pronoun.
            if byte == b'\'' || byte == 0xe2 {
                break;
            }
            *stem.get_mut(length)? = byte.to_ascii_lowercase();
            length += 1;
        }
        match &stem[..length] {
            b"i" if word.starts_with('I') => {
                self.subject += 1;
                self.singular += 1;
                return Some(Person::First);
            }
            b"me" | b"my" | b"mine" | b"myself" => self.singular += 1,
            b"us" if word == "US" => {}
            b"we" | b"us" | b"our" | b"ours" | b"ourselves" => self.plural += 1,
            b"he" | b"she" | b"they" | b"him" | b"her" | b"them" | b"his" | b"hers" | b"their"
            | b"himself" | b"herself" => {
                self.third += 1;
                return Some(Person::Third);
            }
            _ => {}
        }
        None
    }

    fn add(self, other: Self) -> Self {
        Self {
            words: self.words + other.words,
            singular: self.singular + other.singular,
            subject: self.subject + other.subject,
            plural: self.plural + other.plural,
            third: self.third + other.third,
        }
    }
}

/// Verbs told in the past and in the present after one kind of subject.
#[derive(Clone, Copy, Default)]
struct Tenses {
    past: usize,
    present: usize,
}

impl Tenses {
    /// Count the verb of `subject`, an "I", "he" or "she" with the words after it.
    fn count(&mut self, subject: &str, after: &[&str]) {
        let after_pronoun = subject.trim_start_matches(|c: char| c.is_ascii_alphabetic());
        match after_pronoun.trim_start_matches(['\'', '\u{2019}']) {
            "" => {}
            "m" | "ve" | "ll" => return self.present += 1,
            // "He'd" and "she's" may be either.
            _ => return,
        }
        for word in after.iter().take(2) {
            let verb = word
                .strip_suffix("n't")
                .or_else(|| word.strip_suffix("n\u{2019}t"))
                .unwrap_or(word);
            match verb {
                "was" | "were" | "had" | "did" | "began" | "chose" | "forgot" | "meant" | "won"
                | "bought" | "spent" => return self.past += 1,
                "am" | "is" | "have" | "has" | "do" | "does" | "will" | "wo" | "can" | "ca"
                | "cannot" | "shall" => return self.present += 1,
                "could" | "would" | "should" | "might" | "must" | "may" => return,
                _ if is_past_verb(verb) => return self.past += 1,
                _ if may_precede_verb(verb) => {}
                _ if is_function_word(verb) => return,
                _ => return self.present += 1,
            }
        }
    }
}

/// Whether the "I" of a scene is a character thinking, with no marks around the thought: "She
/// shut the door. I have to call him." The story is told in the past and the thoughts are not.
fn thinks(i: Tenses, others: Tenses) -> bool {
    others.past + others.present >= 5
        && others.past >= others.present * 3
        && i.past + i.present >= 5
        && i.past * 5 < (i.past + i.present) * 2
}

/// Read who narrates `text`. Thresholds were set on 27 public-domain novels; see
/// `docs/EVALUATION.md`.
pub(crate) fn read(text: &str) -> Narrator {
    let mut words = Vec::new();
    let document = narration_words(text, None, |w| words.push(w));
    let mut parts = [Pronouns::default(); PARTS];
    let (mut first, mut third) = (None, None);
    let mut i = Tenses::default();
    let mut acts = Tenses::default();
    let size = words.len().div_ceil(PARTS).max(1);
    for (at, word) in words.iter().enumerate() {
        let seen = match parts[at / size].count(word) {
            Some(Person::First) => {
                i.count(word, &words[at + 1..]);
                &mut first
            }
            Some(_) => {
                if matches!(word.get(..2), Some("he" | "He"))
                    && !word[2..].starts_with(|c: char| c.is_alphabetic())
                    || matches!(word.get(..3), Some("she" | "She"))
                {
                    acts.count(word, &words[at + 1..]);
                }
                &mut third
            }
            None => continue,
        };
        seen.get_or_insert(word.as_ptr() as usize - text.as_ptr() as usize);
    }
    let named = named(text, &words);
    decide(named, document, parts, [first, third], [i, acts])
}

/// The narrator that a scene's counts show; `seen` holds the offsets of the first first-person
/// and third-person words, and `tenses` the verbs after "I" and after "he" or "she".
fn decide(
    named: Arc<[Named]>,
    document: bool,
    parts: [Pronouns; PARTS],
    [first, third]: [Option<usize>; 2],
    [i, acts]: [Tenses; 2],
) -> Narrator {
    let all = parts
        .iter()
        .copied()
        .fold(Pronouns::default(), Pronouns::add);
    // A third-person narrator close to a character lets the character's "I" through; there
    // "he" and "she" far outnumber it.
    let says_i = all.singular * 100 >= all.words && all.singular * 5 >= all.third;
    let others = all.third * 50 >= all.words;
    let leans = if all.words < 150 {
        None
    } else if all.subject >= 3 && says_i {
        // A letter or diary entry is written by a character, whoever narrates the book.
        (!document && !thinks(i, acts)).then_some(Person::First)
    } else if others && all.singular * 250 <= all.words && all.plural * 250 <= all.words {
        Some(Person::Third)
    } else {
        None
    };
    let clear = leans.filter(|person| match person {
        // Throughout the scene, not in one quoted tale or document.
        Person::First => {
            all.words >= 300 && all.subject >= 5 && parts.iter().all(|p| p.subject > 0)
        }
        // A narrator who tells of others can go unmentioned for a page or two.
        _ => {
            all.words >= 600
                && all.subject <= 1
                && all.singular * 1000 <= all.words
                && all.plural * 500 <= all.words
        }
    });
    Narrator {
        leans,
        clear,
        first: match leans {
            Some(Person::First) => first,
            _ => third,
        }
        .unwrap_or(0),
        named,
    }
}

/// [`read`] for prose in another language, from the scene's Universal Dependencies parse and the
/// byte ranges of its `speech`, sorted. Personal pronouns count as English ones do. Where the
/// language drops its subjects (`pro_drop`), a finite verb with no subject of its own counts as the
/// pronoun it implies: Spanish "salí" as "I left". Only words of the narration count.
pub(crate) fn read_parsed(
    text: &str,
    parse: &[ParsedWord],
    speech: &[[usize; 2]],
    pro_drop: bool,
) -> Narrator {
    let mut words = Vec::new();
    let document = narration_words(text, Some(speech), |w| words.push(w));
    let narration: Vec<[usize; 2]> = words
        .iter()
        .map(|w| {
            let start = w.as_ptr() as usize - text.as_ptr() as usize;
            [start, start + w.len()]
        })
        .collect();
    let narrated = |w: &ParsedWord| overlaps(&narration, w.span[0], w.span[1]);
    let clause = Clauses::new(parse);
    let mut parts = [Pronouns::default(); PARTS];
    let (mut first, mut third) = (None, None);
    let (mut i, mut acts) = (Tenses::default(), Tenses::default());
    let counted: Vec<usize> = (0..parse.len())
        .filter(|&index| parse[index].upos != "PUNCT" && narrated(&parse[index]))
        .collect();
    let size = counted.len().div_ceil(PARTS).max(1);
    for (at, &index) in counted.iter().enumerate() {
        let w = &parse[index];
        let part = &mut parts[at / size];
        part.words += 1;
        let pronoun = w.upos == "PRON" && w.feature("PronType") == Some("Prs");
        let subject = if pronoun {
            w.deprel.starts_with("nsubj").then_some(w.head).flatten()
        } else if pro_drop {
            clause.dropped(index)
        } else {
            None
        };
        if !pronoun && subject.is_none() {
            continue;
        }
        let tenses = match (w.feature("Person"), w.feature("Number")) {
            (Some("1"), Some("Plur")) => {
                part.plural += 1;
                continue;
            }
            (Some("1"), _) => {
                part.singular += 1;
                part.subject += usize::from(subject.is_some());
                first.get_or_insert(w.span[0]);
                &mut i
            }
            (Some("3"), _) => {
                part.third += 1;
                third.get_or_insert(w.span[0]);
                &mut acts
            }
            _ => continue,
        };
        match subject.and_then(|c| clause.tense(c)) {
            Some("Past" | "Imp" | "Pqp") => tenses.past += 1,
            Some("Pres") => tenses.present += 1,
            _ => {}
        }
    }
    decide(
        named_parsed(text, parse, narrated),
        document,
        parts,
        [first, third],
        [i, acts],
    )
}

/// The clauses of a parse: each word's subjects and the finite verb that carries its person.
struct Clauses<'a> {
    parse: &'a [ParsedWord],
    has_subject: Vec<bool>,
    /// The finite auxiliary or copula of each word, if it has one.
    finite_child: Vec<Option<usize>>,
}

impl<'a> Clauses<'a> {
    fn new(parse: &'a [ParsedWord]) -> Self {
        let mut has_subject = vec![false; parse.len()];
        let mut finite_child = vec![None; parse.len()];
        for (index, w) in parse.iter().enumerate() {
            let Some(head) = w.head else { continue };
            if ["nsubj", "csubj", "expl:subj"]
                .iter()
                .any(|r| w.deprel.starts_with(r))
            {
                has_subject[head] = true;
            }
            if Self::auxiliary(w) && w.feature("VerbForm") == Some("Fin") {
                finite_child[head].get_or_insert(index);
            }
        }
        Self {
            parse,
            has_subject,
            finite_child,
        }
    }

    fn auxiliary(w: &ParsedWord) -> bool {
        w.deprel.starts_with("aux") || w.deprel == "cop"
    }

    /// The finite word that carries the person of `clause`.
    fn finite(&self, clause: usize) -> Option<&ParsedWord> {
        let w = &self.parse[clause];
        if w.feature("VerbForm") == Some("Fin") {
            Some(w)
        } else {
            self.finite_child[clause].map(|c| &self.parse[c])
        }
    }

    fn tense(&self, clause: usize) -> Option<&str> {
        self.parse[clause]
            .feature("Tense")
            .or_else(|| self.finite(clause)?.feature("Tense"))
    }

    /// The clause of `index` when it is a finite verb whose subject the language left out. A verb
    /// joined to one before it shares that verb's subject, and an order has none. Only the forms
    /// that show their person count: Spanish and Portuguese spell "I" and "he" alike in the
    /// imperfect, the conditional and the subjunctive ("estaba", "estaria").
    fn dropped(&self, index: usize) -> Option<usize> {
        let w = &self.parse[index];
        if !matches!(w.upos.as_str(), "VERB" | "AUX")
            || w.feature("VerbForm") != Some("Fin")
            || matches!(w.feature("Mood"), Some("Imp" | "Cnd" | "Sub"))
            || matches!(w.feature("Tense"), Some("Imp" | "Pqp"))
        {
            return None;
        }
        let clause = if Self::auxiliary(w) { w.head? } else { index };
        if self.has_subject[clause] {
            return None;
        }
        let c = &self.parse[clause];
        // A word that a clause uses as a noun or a modifier was mistaken for a verb.
        let relation = c.deprel.split(':').next().unwrap_or("");
        if !matches!(
            relation,
            "root" | "conj" | "parataxis" | "ccomp" | "advcl" | "acl" | "csubj" | "list"
        ) {
            return None;
        }
        let shared = c.deprel.starts_with("conj")
            && c.head
                .and_then(|h| self.finite(h))
                .is_some_and(|f| f.feature("Person") == w.feature("Person"));
        (!shared).then_some(clause)
    }
}

/// Proper names the narration makes the subject of a verb, from the parse.
fn named_parsed(
    text: &str,
    parse: &[ParsedWord],
    narrated: impl Fn(&ParsedWord) -> bool,
) -> Arc<[Named]> {
    let mut found = BTreeMap::<String, (usize, usize)>::new();
    for (index, w) in parse.iter().enumerate() {
        if w.upos != "PROPN" || !w.deprel.starts_with("nsubj") || !narrated(w) {
            continue;
        }
        let mut parts: Vec<&ParsedWord> = std::iter::once(w)
            .chain(
                parse
                    .iter()
                    .filter(|c| c.head == Some(index) && c.deprel.starts_with("flat")),
            )
            .collect();
        parts.sort_by_key(|p| p.span);
        let name = parts
            .iter()
            .map(|p| &text[p.span[0]..p.span[1]])
            .collect::<Vec<_>>()
            .join(" ");
        found.entry(name).or_insert((0, w.span[0])).0 += 1;
    }
    found
        .into_iter()
        .map(|(name, (count, first))| Named { name, count, first })
        .collect()
}

/// The person of a passage of any length: its narration's own pronouns, however few.
pub(crate) fn person(text: &str) -> Option<Person> {
    let mut all = Pronouns::default();
    narration_words(text, None, |w| {
        all.count(w);
    });
    if all.subject > 0 && all.singular * 100 >= all.words {
        Some(Person::First)
    } else {
        (all.third > 0).then_some(Person::Third)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIRST: &str = "I crossed the yard and tried the gate. My brother had left it open, and the rain had come in after him. I looked for a lamp and found none. ";
    const THIRD: &str = "She crossed the yard and tried the gate. Her brother had left it open, and the rain had come in after him. She looked for a lamp and found none. ";

    fn clear(text: &str) -> Option<Person> {
        read(text).clear
    }

    #[test]
    fn narration_decides_and_short_scenes_do_not() {
        assert_eq!(clear(&FIRST.repeat(12)), Some(Person::First));
        assert_eq!(clear(&THIRD.repeat(25)), Some(Person::Third));
        assert_eq!(clear(FIRST), None);
        assert_eq!(read(&THIRD.repeat(8)).leans, Some(Person::Third));
        assert_eq!(clear(&THIRD.repeat(8)), None);
    }

    #[test]
    fn a_tale_told_in_speech_is_not_the_narrator() {
        for (open, inner, close) in [
            ("\u{201c}", "\u{2018}No,\u{2019}", "\u{201d}"),
            ("\"", "'No,'", "\""),
            ("\u{2018}", "\u{201c}No,\u{201d}", "\u{2019}"),
        ] {
            // Each paragraph of a long speech opens a quotation; only the last one closes it.
            let tale = format!(
                "{open}{}{inner} I said. {inner} I said.\n\n",
                FIRST.repeat(3)
            )
            .repeat(9);
            let scene = format!(
                "{}\n\n{tale}{open}So I went home.{close}\n\n{}",
                THIRD.repeat(13),
                THIRD.repeat(13)
            );
            assert_eq!(clear(&scene), Some(Person::Third), "{open}");
        }
    }

    #[test]
    fn speech_marked_by_dashes_is_not_the_narrator() {
        let speech = format!(
            "\u{2014}{}\n\n\u{2014}\u{2018}No,\u{2019} I said.\n\n",
            FIRST.repeat(3)
        );
        let scene = format!("{}\n\n", THIRD.repeat(6)) + &speech;
        assert_eq!(clear(&scene.repeat(5)), Some(Person::Third));
    }

    #[test]
    fn letters_and_diaries_are_left_undecided() {
        let body = FIRST.repeat(12);
        for head in [
            "Dear Anna,",
            "My dearest brother,",
            "3 May. Bistritz.",
            "London, June 5th",
        ] {
            assert_eq!(read(&format!("{head}\n\n{body}")).leans, None, "{head}");
        }
        for head in ["Dear me, how late it was", "Mary, 3", "Chapter 12"] {
            assert_eq!(
                clear(&format!("{head}\n\n{body}")),
                Some(Person::First),
                "{head}"
            );
        }
    }

    #[test]
    fn labelled_speeches_are_not_the_narrator() {
        let script = "SHE: I like you.\n\nHE: (Coldly) I want to go. I have to.\n\nMRS. CONNAGE: I asked you who is coming.\n\n";
        let scene = format!("{}\n\n{}", THIRD.repeat(25), script.repeat(12));
        assert_eq!(clear(&scene), Some(Person::Third));
        assert_eq!(read(&script.repeat(20)).leans, None);
        assert!(!labelled("I had one wish: to leave."));
        // One colon after a name is not a script.
        let once = format!("{}\n\nMara: I never saw her again.", FIRST.repeat(12));
        assert_eq!(clear(&once), Some(Person::First));
    }

    #[test]
    fn a_section_break_does_not_join_the_paragraphs_around_it() {
        // Each line is a paragraph, and the first speech runs on into the next one.
        let text = "He shut the door.\n\n\u{201c}I went home.\n\u{201c}I slept.\u{201d}\nShe nodded.\nHe left.";
        assert_eq!(paragraphs(text).filter(|p| !p.is_empty()).count(), 5);
        let wrapped =
            "He shut the door and went\ndown to the yard, where\nthe car was.\n\nShe nodded.";
        assert_eq!(
            paragraphs(wrapped).filter(|p| !p.trim().is_empty()).count(),
            2
        );
    }

    #[test]
    fn thoughts_in_another_tense_are_a_characters() {
        const THOUGHT: &str = "She crossed the yard and tried the gate. I have to call him, she thought. I want to know. I have to see it. She looked for a lamp and found none. I am so tired of this. ";
        assert_eq!(read(&THOUGHT.repeat(12)).leans, None);
        // A narrator may break off to comment in the present.
        let scene = format!("{}{THOUGHT}", FIRST.repeat(12));
        assert_eq!(clear(&scene), Some(Person::First));
        // Told in the present throughout, "I" is the narrator.
        let present = "She crosses the yard and tries the gate. I watch her and I want to call. She looks for a lamp. I have one. ";
        assert_eq!(clear(&present.repeat(16)), Some(Person::First));
    }

    #[test]
    fn unquoted_thoughts_do_not_make_a_first_person_scene() {
        let scene = format!("{THIRD}{THIRD}I should have known, she thought. ").repeat(12);
        assert_eq!(clear(&scene), None);
        assert_ne!(read(&scene).leans, Some(Person::First));
    }

    #[test]
    fn the_first_pronoun_is_located_in_the_narration() {
        let scene = format!("\u{201c}I know,\u{201d} said Tom. {}", FIRST.repeat(12));
        assert_eq!(read(&scene).first, scene.find("I crossed").unwrap());
    }

    #[test]
    fn names_are_counted_as_subjects_in_the_narration_only() {
        let read = read(
            "Mara Voss crossed the yard. When Mara slowly turned, Mr. Holmes had gone. \
             \u{201c}Mara knew,\u{201d} said Tom. I gave it to Mara. Miss Voss laughed.",
        );
        assert_eq!(read.speaks_of(&["Mara Voss"]), Some((2, 0)));
        assert_eq!(read.speaks_of(&["Mr. Holmes"]).unwrap().0, 1);
        assert_eq!(read.speaks_of(&["Holmes"]), None);
        assert_eq!(read.speaks_of(&["Voss"]), None);
        assert_eq!(read.speaks_of(&["Miss Tey"]), None);
        assert_eq!(read.speaks_of(&["Tom"]), None);
    }

    #[test]
    fn wrapped_lines_do_not_end_a_quotation() {
        let speech = format!(
            "\u{201c}{}\u{201d}",
            FIRST.repeat(12).replace(" and ", "\nand ")
        );
        assert_eq!(read(&speech).leans, None);
    }

    /// `sentence` repeated `times` as one paragraph each, with its parse: words given as
    /// (form, UPOS, FEATS, head within the sentence, relation).
    fn parsed(
        sentence: &[(&str, &str, &str, Option<usize>, &str)],
        times: usize,
    ) -> (String, Vec<ParsedWord>) {
        let (mut text, mut words) = (String::new(), Vec::new());
        for _ in 0..times {
            let base = words.len();
            for &(form, upos, feats, head, deprel) in sentence {
                if !text.is_empty() && !text.ends_with('\n') && upos != "PUNCT" {
                    text.push(' ');
                }
                let start = text.len();
                text.push_str(form);
                words.push(ParsedWord {
                    span: [start, text.len()],
                    lemma: String::new(),
                    upos: upos.into(),
                    feats: feats.into(),
                    head: head.map(|h| base + h),
                    deprel: deprel.into(),
                });
            }
            text.push('\n');
        }
        (text, words)
    }

    const FIN1: &str = "Mood=Ind|Number=Sing|Person=1|Tense=Past|VerbForm=Fin";
    const FIN3: &str = "Mood=Ind|Number=Sing|Person=3|Tense=Past|VerbForm=Fin";

    /// "Salí de casa y miré el cielo.", with a verb form for each person.
    fn left(feats: &str) -> Vec<(&str, &str, &str, Option<usize>, &str)> {
        vec![
            ("Salí", "VERB", feats, None, "root"),
            ("de", "ADP", "_", Some(2), "case"),
            ("casa", "NOUN", "Gender=Fem|Number=Sing", Some(0), "obl"),
            ("y", "CCONJ", "_", Some(4), "cc"),
            ("vi", "VERB", feats, Some(0), "conj"),
            ("a", "ADP", "_", Some(6), "case"),
            ("Marta", "PROPN", "_", Some(4), "obj"),
            ("y", "CCONJ", "_", Some(9), "cc"),
            (
                "ella",
                "PRON",
                "Number=Sing|Person=3|PronType=Prs",
                Some(9),
                "nsubj",
            ),
            ("calló", "VERB", FIN3, Some(0), "conj"),
            (".", "PUNCT", "_", Some(0), "punct"),
        ]
    }

    #[test]
    fn a_verb_without_its_subject_shows_the_narrator_where_the_language_drops_it() {
        let (text, words) = parsed(&left(FIN1), 40);
        let first = read_parsed(&text, &words, &[], true);
        assert_eq!(
            (first.leans, first.clear),
            (Some(Person::First), Some(Person::First))
        );
        // French and German always write the subject: such a verb is an order or a slip.
        assert_eq!(
            read_parsed(&text, &words, &[], false).leans,
            Some(Person::Third)
        );
        // The same "I" inside speech is a character's.
        let speech: Vec<[usize; 2]> = words
            .iter()
            .filter(|w| w.deprel == "root")
            .map(|w| [w.span[0], w.span[0] + 10])
            .collect();
        assert_ne!(
            read_parsed(&text, &words, &speech, true).leans,
            Some(Person::First)
        );
        let (text, words) = parsed(&left(FIN3), 60);
        let third = read_parsed(&text, &words, &[], true);
        assert_eq!(
            (third.leans, third.clear),
            (Some(Person::Third), Some(Person::Third))
        );
    }

    #[test]
    fn forms_that_hide_their_person_and_words_taken_for_verbs_show_no_narrator() {
        // Spanish "estaba" is "I was" and "she was".
        let imperfect = FIN1.replace("Tense=Past", "Tense=Imp");
        let (text, words) = parsed(&left(&imperfect), 60);
        assert_ne!(
            read_parsed(&text, &words, &[], true).leans,
            Some(Person::First)
        );
        // An adjective the tagger took for a first-person verb modifies a noun.
        let mut sentence = left(FIN3);
        sentence.insert(3, ("taciturno", "VERB", FIN1, Some(2), "amod"));
        for word in &mut sentence[4..] {
            word.3 = word.3.map(|h| if h >= 3 { h + 1 } else { h });
        }
        let (text, words) = parsed(&sentence, 60);
        assert_eq!(
            read_parsed(&text, &words, &[], true).clear,
            Some(Person::Third)
        );
    }
}
