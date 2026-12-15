//! Fast, local writing mechanics checks. This deliberately stays conservative:
//! it reports high-confidence mechanical issues and unknown lowercase words, while
//! leaving names, invented language, dialect, and stylistic choices alone.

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
    check_selected(text, limit, &Selection::default())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Selection {
    pub repetition: bool,
    pub spelling: bool,
    pub whitespace: bool,
    pub dictionary: std::sync::Arc<std::collections::BTreeSet<String>>,
}
impl Default for Selection {
    fn default() -> Self {
        Self {
            repetition: true,
            spelling: true,
            whitespace: true,
            dictionary: Default::default(),
        }
    }
}
pub(crate) fn check_selected(
    text: &str,
    limit: usize,
    selection: &Selection,
) -> (Vec<GrammarFinding>, bool) {
    if !(selection.repetition || selection.spelling || selection.whitespace) {
        return (Vec::new(), false);
    }
    let offsets = crate::substrate::offsets::OffsetIndex::new(text)
        .expect("grammar text fits offset coordinates");
    let words = word_spans(text);

    // Cheap candidates first, so the limit keeps the earliest findings in the
    // text; suggestions are computed only for the ones that survive.
    struct Candidate {
        kind: FindingKind,
        start: usize,
        end: usize,
        message: String,
        misspelled: Option<String>,
    }
    let mut candidates: Vec<Candidate> = Vec::new();

    for pair in words.windows(2) {
        let (a, b) = (&pair[0], &pair[1]);
        if selection.repetition
            && a.word.eq_ignore_ascii_case(b.word)
            && separator_is_only_space(text, a.end, b.start)
            // "She had had enough" and "he said that that was all" are correct English.
            && !["had", "that"].iter().any(|w| b.word.eq_ignore_ascii_case(w))
        {
            candidates.push(Candidate {
                kind: FindingKind::Repetition,
                start: b.start,
                end: b.end,
                message: format!("Repeated word ‘{}’.", b.word),
                misspelled: None,
            });
        }
    }

    for span in &words {
        // The dictionary is English: words in any other script or with non-ASCII letters
        // are left alone rather than reported as misspelled, as are names, possessives
        // and contractions.
        let checked = selection.spelling
            && span.word.len() >= 3
            && span.word.bytes().all(|b| b.is_ascii_alphabetic())
            && !span.word.starts_with(|c: char| c.is_ascii_uppercase());
        if !checked {
            continue;
        }
        let lower = span.word.to_ascii_lowercase();
        if !crate::substrate::dictionary::contains(&lower)
            && !selection.dictionary.contains(&lower)
            && !is_word_fragment(text, span, &lower)
        {
            candidates.push(Candidate {
                kind: FindingKind::Spelling,
                start: span.start,
                end: span.end,
                message: format!("‘{}’ is not in the local dictionary.", span.word),
                misspelled: Some(lower),
            });
        }
    }

    let bytes = text.as_bytes();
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
            if !indents && !trails {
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
    let limited = candidates.len() > limit;
    candidates.truncate(limit);
    let findings = candidates
        .into_iter()
        .map(|c| {
            let replacements = match (&c.kind, &c.misspelled) {
                (FindingKind::Spelling, Some(lower)) => {
                    crate::substrate::wordfreq::spelling_suggestions(lower, 3)
                }
                (FindingKind::Whitespace, _) => vec![String::new()],
                _ => vec![],
            };
            finding(c.kind, &offsets, c.start, c.end, c.message, replacements)
        })
        .collect();
    (findings, limited)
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

fn separator_is_only_space(text: &str, start: usize, end: usize) -> bool {
    let between = &text[start..end];
    !between.is_empty()
        && between.chars().all(char::is_whitespace)
        && !between.contains(['.', '!', '?', ',', ';', ':'])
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

    #[test]
    fn offsets_are_utf16() {
        let found = check("😀 go go");
        let repeated = found
            .iter()
            .find(|f| f.kind == FindingKind::Repetition)
            .unwrap();
        assert_eq!(repeated.utf16_start, 6);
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
        let (found, limited) = check_bounded("a  go go go go. They saw qwick qwack qwock.", 2);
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
        assert_eq!(spelling(&typos.join(" ")), typos);
    }

    #[test]
    fn compounds_and_dropped_letters_are_not_misspellings() {
        let text =
            "A high-ceilinged, avant-garde walkie-talkie. He was goin’ up ’ere, talkin' low.";
        assert_eq!(spelling(text), Vec::<String>::new());
        assert_eq!(
            spelling("He stopped--wnat now? ‘qwin’ he said"),
            ["wnat", "qwin"]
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
        let found = check("She said ‘go go’ and left");
        assert!(found.iter().any(|f| f.kind == FindingKind::Repetition));
        let found = check("‘wnat’ she said");
        assert!(found.iter().any(|f| f.kind == FindingKind::Spelling));
    }
}
