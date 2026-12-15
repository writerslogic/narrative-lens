//! Narration cues read from surface grammar: tense, narrator person, agentive
//! past-tense clauses, past perfect and habitual aspect, plus the two scene
//! checks built on them (tense consistency and viewpoint access) and the
//! English-language guard the lexical analyzers share.
//!
//! These are deterministic heuristics over English word forms, not a parser.
//! Quoted speech is masked before any cue is read. A scene that is not
//! recognisably English, or has too little narration, is reported unassessed.

use std::collections::{BTreeMap, HashSet};
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

use super::dialogue::{DialogueExtractionOptions, extract_dialogue_checked};
use super::lexicon::is_word_char;
use crate::Result;
use crate::manuscript::TextRange;
use crate::substrate::utils::sentence_spans;

fn words_of(
    cell: &'static OnceLock<HashSet<&'static str>>,
    list: &'static str,
) -> &'static HashSet<&'static str> {
    cell.get_or_init(|| list.split_whitespace().collect())
}

macro_rules! word_set {
    ($name:ident, $list:literal) => {
        fn $name() -> &'static HashSet<&'static str> {
            static CELL: OnceLock<HashSet<&'static str>> = OnceLock::new();
            words_of(&CELL, $list)
        }
    };
}

word_set!(
    function_words,
    "the and of to a in was he she it that his her i you had with for not but as at on is be by this which have from or were they all one so we him me my there no when what been would their are if will an said them who could do then into more out up now some than only very upon such any your our did may about must before after over shall should has am himself herself where though these those too never again much how here down yet nor us while still through without"
);
word_set!(
    irregular_past,
    "went came took gave got made put ran sat stood rose fell threw drew held kept left led met paid sent set shut struck swung brought caught fled flew laid lay lit rode rang sprang stole strode swept tore wore woke wrote broke began bent bound cut drank drove ate fought hid hit hung knelt leapt lost shook shot slid slept spoke spun stuck crept saw heard found told said thought knew felt understood became grew turned"
);
word_set!(
    not_present_verbs,
    "was is has does always perhaps thus this his its sometimes nevertheless nonetheless afterwards towards besides unless across yes less"
);
word_set!(
    irregular_participles,
    "been gone done come grown known seen shown thrown drawn flown worn torn born sworn begun run rung sung sunk swum drunk become made said"
);
word_set!(
    not_past_verbs,
    "indeed hundred bed red need speed sacred naked wicked beloved aged wretched learned crooked rugged ragged blessed bred seed deed feed weed shed sled"
);
word_set!(
    non_agentive,
    "was were had seemed appeared remained stood lay sat hung thought knew felt wondered remembered realized realised understood supposed imagined believed doubted wished hoped feared recalled noticed decided suspected considered resolved perceived said asked replied answered cried exclaimed whispered muttered murmured returned observed remarked continued added inquired became grew liked loved hated wanted needed"
);
word_set!(
    cognition,
    "thought knew felt wondered remembered realized realised understood supposed imagined believed doubted wished hoped feared recalled suspected resolved thinks knows feels wonders remembers realizes realises understands supposes imagines believes doubts wishes hopes fears recalls suspects"
);
word_set!(
    present_third,
    "says goes comes takes looks turns walks runs sees stands sits makes gives gets knows thinks feels opens closes asks tells puts pulls moves steps reaches watches hears starts stops leaves holds keeps calls smiles nods waits follows rises falls enters laughs shakes stares speaks wants needs finds brings draws lifts drops picks begins tries"
);
word_set!(
    present_base,
    "say go come take look turn walk run see stand sit make give get know think feel open close ask tell put pull move step reach watch hear start stop leave hold keep call smile nod wait follow rise fall enter laugh shake stare speak want need find bring draw lift drop pick begin try"
);
word_set!(
    skip_adverbs,
    "then now soon never always only just still also even at once almost scarcely hardly suddenly"
);
word_set!(
    habitual_markers,
    "always often every sometimes usually each whenever seldom generally frequently"
);
word_set!(
    not_names,
    "mr mrs miss sir lady lord dr captain colonel madame monsieur god heaven oh ah yes no well nothing everything something someone everyone nobody anyone people"
);

#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tense {
    Past,
    Present,
}

#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Person {
    First,
    Second,
    Third,
}

/// Surface cues of one sentence of narration.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SentenceCues {
    pub tense: Option<Tense>,
    pub person: Option<Person>,
    /// Subject followed by a past-tense verb that is not a state, thought or speech verb.
    pub agentive_past: usize,
    /// Subject followed by a present-tense verb.
    pub narrated_present: usize,
    pub past_markers: usize,
    pub present_markers: usize,
    pub past_perfect: usize,
    pub habitual: bool,
    pub second_person: bool,
}

/// Whether `text` reads as English, from its share of English function words.
/// `None` when there are too few words to tell.
pub fn looks_english(text: &str) -> Option<bool> {
    let mut total = 0usize;
    let mut known = 0usize;
    for word in split_words(text) {
        if !word.chars().any(char::is_alphabetic) {
            continue;
        }
        total += 1;
        if function_words().contains(word.to_lowercase().as_str()) {
            known += 1;
        }
    }
    (total >= 8).then(|| known * 5 >= total)
}

fn split_words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !(is_word_char(c) || c == '\'' || c == '\u{2019}'))
        .map(|w| w.trim_matches(|c| c == '\'' || c == '\u{2019}'))
        .filter(|w| !w.is_empty())
}

pub(super) fn is_past_verb(word: &str) -> bool {
    irregular_past().contains(word)
        || (word.len() > 3 && word.ends_with("ed") && !not_past_verbs().contains(word))
}

/// Whether `word` after a name makes the name its subject: "Mara crossed", "Mara had".
pub(super) fn follows_subject(word: &str) -> bool {
    matches!(
        word,
        "was"
            | "were"
            | "is"
            | "had"
            | "has"
            | "did"
            | "does"
            | "would"
            | "could"
            | "must"
            | "might"
    ) || is_past_verb(word)
        || is_present_third(word)
}

pub(super) fn is_function_word(lower: &str) -> bool {
    function_words().contains(lower)
}

pub(super) fn may_precede_verb(lower: &str) -> bool {
    lower.ends_with("ly") || skip_adverbs().contains(lower)
}

/// A third-person present verb by its ending, for verbs outside the list.
fn is_present_third(word: &str) -> bool {
    present_third().contains(word)
        || (word.len() > 3
            && word.ends_with('s')
            && !word.ends_with("ss")
            && !word.ends_with("us")
            && !word.contains(['\'', '\u{2019}'])
            && !not_present_verbs().contains(word))
}

fn is_name(raw: &str, lower: &str) -> bool {
    raw.chars().next().is_some_and(char::is_uppercase)
        && raw.len() >= 3
        && raw
            .chars()
            .skip(1)
            .all(|c| c.is_lowercase() || c == '\'' || c == '-')
        && !function_words().contains(lower)
        && !not_names().contains(lower)
}

/// Read the cues of one sentence. Pass narration with quoted speech masked.
pub fn sentence_cues(sentence: &str) -> SentenceCues {
    let raw: Vec<&str> = split_words(sentence).collect();
    let low: Vec<String> = raw.iter().map(|w| w.to_lowercase()).collect();
    let mut cues = SentenceCues::default();
    let (mut first, mut third) = (0usize, 0usize);
    for i in 0..low.len() {
        let word = low[i].as_str();
        match word {
            "i" | "me" | "my" | "we" | "us" | "our" | "myself" => first += 1,
            "you" | "your" => cues.second_person = true,
            "he" | "she" | "they" | "him" | "her" | "his" | "their" | "them" => third += 1,
            _ => {}
        }
        match word {
            "was" | "were" | "had" | "did" => cues.past_markers += 1,
            "is" | "are" | "am" | "has" | "does" => cues.present_markers += 1,
            _ => {}
        }
        if word == "had" {
            let mut j = i + 1;
            while j < low.len()
                && (low[j] == "not"
                    || skip_adverbs().contains(low[j].as_str())
                    || low[j].ends_with("ly"))
            {
                j += 1;
            }
            if low.get(j).is_some_and(|w| {
                w.as_str() != "had"
                    && (is_past_verb(w)
                        || w.ends_with("en")
                        || irregular_participles().contains(w.as_str()))
            }) {
                cues.past_perfect += 1;
            }
        }
        if (word == "would" && low.iter().any(|w| habitual_markers().contains(w.as_str())))
            || (word == "used" && low.get(i + 1).is_some_and(|w| w == "to"))
        {
            cues.habitual = true;
        }
        let pronoun = matches!(word, "he" | "she" | "they" | "we" | "i" | "it" | "who");
        if !(pronoun || is_name(raw[i], word)) {
            continue;
        }
        let mut j = i + 1;
        if low
            .get(j)
            .is_some_and(|w| skip_adverbs().contains(w.as_str()) || w.ends_with("ly"))
        {
            j += 1;
        }
        let Some(verb) = low.get(j).map(String::as_str) else {
            continue;
        };
        if is_past_verb(verb) {
            cues.past_markers += 1;
            if !non_agentive().contains(verb) {
                cues.agentive_past += 1;
            }
            for k in j + 2..low.len() {
                if matches!(low[k - 1].as_str(), "and" | "then")
                    && is_past_verb(&low[k])
                    && !non_agentive().contains(low[k].as_str())
                {
                    cues.agentive_past += 1;
                }
            }
        } else if (matches!(word, "i" | "we" | "they") && present_base().contains(verb))
            || (matches!(word, "he" | "she" | "it") && is_present_third(verb))
            || (!matches!(word, "i" | "we" | "they") && present_third().contains(verb))
        {
            cues.present_markers += 1;
            cues.narrated_present += 1;
        }
    }
    cues.tense = match cues.past_markers.cmp(&cues.present_markers) {
        std::cmp::Ordering::Greater => Some(Tense::Past),
        std::cmp::Ordering::Less => Some(Tense::Present),
        std::cmp::Ordering::Equal => None,
    };
    cues.person = if first > 0 {
        Some(Person::First)
    } else if cues.second_person {
        Some(Person::Second)
    } else if third > 0 {
        Some(Person::Third)
    } else {
        None
    };
    cues
}

/// Byte spans of quoted speech in one paragraph, sorted and non-overlapping.
/// Adds to the dialogue extractor the forms it leaves open: guillemets, a
/// quotation still open at the paragraph's end (speech that continues in the
/// next paragraph), and a paragraph introduced by a dash with no quotation marks.
pub(crate) fn quote_spans(text: &str) -> Result<Vec<(usize, usize)>> {
    let mut spans: Vec<(usize, usize)> =
        extract_dialogue_checked(text, 0, &[], &DialogueExtractionOptions::default())?
            .lines
            .iter()
            .map(|line| {
                let range = line.quotation_range.as_ref().unwrap_or(&line.range);
                (range.byte_start, range.byte_end)
            })
            .collect();
    let (mut guillemet, mut curly, mut last_straight) = (None, None, None);
    let (mut straight, mut marks) = (0usize, 0usize);
    for (offset, ch) in text.char_indices() {
        match ch {
            '\u{ab}' => {
                marks += 1;
                guillemet.get_or_insert(offset);
            }
            '\u{bb}' => {
                if let Some(open) = guillemet.take() {
                    spans.push((open, offset + ch.len_utf8()));
                }
            }
            '\u{201c}' => {
                marks += 1;
                curly = Some(offset);
            }
            '\u{201d}' => curly = None,
            '"' => {
                marks += 1;
                straight += 1;
                last_straight = Some(offset);
            }
            _ => {}
        }
    }
    if let Some(open) = guillemet.or(curly) {
        spans.push((open, text.len()));
    }
    if straight % 2 == 1
        && let Some(open) = last_straight
    {
        spans.push((open, text.len()));
    }
    let lead = text.trim_start();
    if marks == 0 && (lead.starts_with('\u{2014}') || lead.starts_with('\u{2015}')) {
        spans.push((text.len() - lead.len(), text.len()));
    }
    spans.sort_unstable();
    let mut merged: Vec<(usize, usize)> = Vec::with_capacity(spans.len());
    for (start, end) in spans {
        match merged.last_mut() {
            Some(last) if start <= last.1 => last.1 = last.1.max(end),
            _ => merged.push((start, end)),
        }
    }
    Ok(merged)
}

/// Whether the byte at `offset` is in quoted speech.
pub(crate) fn in_speech(text: &str, offset: usize) -> Result<bool> {
    for paragraph in super::narrator::paragraphs(text) {
        let start = paragraph.as_ptr() as usize - text.as_ptr() as usize;
        if offset < start + paragraph.len() {
            let within =
                |&(open, close): &(usize, usize)| (start + open..start + close).contains(&offset);
            return Ok(quote_spans(paragraph)?.iter().any(within));
        }
    }
    Ok(false)
}

/// `text` with each of `spans` (sorted, non-overlapping) replaced by spaces of
/// the same byte length, so offsets into the result address the original.
pub(crate) fn mask_spans(text: &str, spans: &[(usize, usize)]) -> String {
    let mut masked = String::with_capacity(text.len());
    let mut next = 0usize;
    for (offset, ch) in text.char_indices() {
        while next < spans.len() && spans[next].1 <= offset {
            next += 1;
        }
        if next < spans.len() && spans[next].0 <= offset {
            for _ in 0..ch.len_utf8() {
                masked.push(' ');
            }
        } else {
            masked.push(ch);
        }
    }
    masked
}

/// `text` with quoted speech masked. Reads one paragraph at a time: a speech over several paragraphs
/// opens a quotation in each and closes only the last.
pub(crate) fn mask_quotes(text: &str) -> Result<String> {
    let mut spans = Vec::new();
    for paragraph in super::narrator::paragraphs(text) {
        let at = paragraph.as_ptr() as usize - text.as_ptr() as usize;
        spans.extend(
            quote_spans(paragraph)?
                .into_iter()
                .map(|(start, end)| (at + start, at + end)),
        );
    }
    Ok(mask_spans(text, &spans))
}

#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TenseShift {
    pub range: TextRange,
    pub tense: Tense,
}

#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TenseReport {
    /// False when the scene is not recognisably English; nothing else is assessed then.
    pub language_supported: bool,
    /// `None` when fewer than six narration sentences carry a tense or neither tense holds three quarters of them.
    pub dominant: Option<Tense>,
    pub past_sentences: usize,
    pub present_sentences: usize,
    pub unassessed_sentences: usize,
    /// Narration sentences that narrate in the other tense. Deliberate shifts are reported too.
    pub shifts: Vec<TenseShift>,
}

/// Measure the narration tense of a scene and list the sentences that leave it.
pub fn tense_consistency(scene: &str) -> Result<TenseReport> {
    let mut report = TenseReport {
        language_supported: looks_english(scene) != Some(false),
        dominant: None,
        past_sentences: 0,
        present_sentences: 0,
        unassessed_sentences: 0,
        shifts: Vec::new(),
    };
    if !report.language_supported {
        return Ok(report);
    }
    let masked = mask_quotes(scene)?;
    let mut read = Vec::new();
    for (start, end) in sentence_spans(&masked) {
        let cues = sentence_cues(&masked[start..end]);
        match cues.tense {
            Some(Tense::Past) => report.past_sentences += 1,
            Some(Tense::Present) => report.present_sentences += 1,
            None => report.unassessed_sentences += 1,
        }
        read.push((start, end, cues));
    }
    let assessed = report.past_sentences + report.present_sentences;
    if assessed >= 6 {
        if report.past_sentences * 4 >= assessed * 3 {
            report.dominant = Some(Tense::Past);
        } else if report.present_sentences * 4 >= assessed * 3 {
            report.dominant = Some(Tense::Present);
        }
    }
    for (start, end, cues) in read {
        let shift = match report.dominant {
            Some(Tense::Past) => {
                (cues.narrated_present > 0 && cues.past_markers == 0).then_some(Tense::Present)
            }
            Some(Tense::Present) => {
                (cues.agentive_past > 0 && cues.present_markers == 0 && cues.past_perfect == 0)
                    .then_some(Tense::Past)
            }
            None => None,
        };
        if let Some(tense) = shift {
            report.shifts.push(TenseShift {
                range: TextRange::new(scene, start, end)?,
                tense,
            });
        }
    }
    Ok(report)
}

#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ViewpointAccess {
    pub character: String,
    /// Narration sentences that report this character's thought or feeling.
    pub sentences: usize,
    pub first: TextRange,
}

#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ViewpointReport {
    pub language_supported: bool,
    /// Narrator person, from pronouns outside quoted speech.
    pub person: Option<Person>,
    /// Named characters whose inner states the narration reports, most frequent first.
    pub interior_access: Vec<ViewpointAccess>,
    /// Two or more named characters each have at least two such sentences.
    /// Omniscient narration does this by design; in limited viewpoint it is a slip.
    pub multiple_viewpoints: bool,
}

/// Report whose thoughts a scene's narration enters. Only named subjects
/// directly before a thought or feeling verb are counted ("Anna wondered");
/// pronouns are not resolved, so the counts are a lower bound.
pub fn viewpoint_consistency(scene: &str) -> Result<ViewpointReport> {
    let mut report = ViewpointReport {
        language_supported: looks_english(scene) != Some(false),
        person: None,
        interior_access: Vec::new(),
        multiple_viewpoints: false,
    };
    if !report.language_supported {
        return Ok(report);
    }
    let masked = mask_quotes(scene)?;
    let mut access: BTreeMap<String, (usize, usize, usize)> = BTreeMap::new();
    for (start, end) in sentence_spans(&masked) {
        let sentence = &masked[start..end];
        let raw: Vec<&str> = split_words(sentence).collect();
        let mut seen = HashSet::new();
        for i in 0..raw.len() {
            let lower = raw[i].to_lowercase();
            if !is_name(raw[i], &lower) {
                continue;
            }
            let mut j = i + 1;
            if raw.get(j).is_some_and(|w| w.ends_with("ly")) {
                j += 1;
            }
            if raw
                .get(j)
                .is_some_and(|w| cognition().contains(w.to_lowercase().as_str()))
                && seen.insert(raw[i])
            {
                let entry = access.entry(raw[i].to_string()).or_insert((0, start, end));
                entry.0 += 1;
            }
        }
    }
    report.person = super::narrator::person(scene);
    for (character, (count, start, end)) in access {
        report.interior_access.push(ViewpointAccess {
            character,
            sentences: count,
            first: TextRange::new(scene, start, end)?,
        });
    }
    report.interior_access.sort_by(|a, b| {
        b.sentences
            .cmp(&a.sentences)
            .then(a.character.cmp(&b.character))
    });
    report.multiple_viewpoints = report
        .interior_access
        .iter()
        .filter(|a| a.sentences >= 2)
        .count()
        >= 2;
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn language_guard_separates_english_from_french_and_abstains_on_fragments() {
        assert_eq!(
            looks_english("She had not seen him for a week, and the house was quiet without him."),
            Some(true)
        );
        assert_eq!(
            looks_english(
                "Elle ne l'avait pas vu depuis une semaine et la maison était calme sans lui."
            ),
            Some(false)
        );
        assert_eq!(looks_english("Chapter Seven"), None);
    }

    #[test]
    fn cues_read_tense_agency_and_aspect() {
        let action = sentence_cues("Defarge stopped short, and stared at him.");
        assert_eq!(action.tense, Some(Tense::Past));
        assert_eq!(action.agentive_past, 2);
        let state = sentence_cues("The room was narrow and the walls were bare.");
        assert_eq!(state.agentive_past, 0);
        let backstory =
            sentence_cues("She had grown up in Lisbon, where her father had kept a shop.");
        assert_eq!(backstory.past_perfect, 2);
        assert!(sentence_cues("Every morning he would walk to the harbour.").habitual);
        assert_eq!(
            sentence_cues("He jumps the gate and runs.").tense,
            Some(Tense::Present)
        );
    }

    #[test]
    fn tense_shift_is_found_outside_quotes_only() {
        let scene = "Mara walked to the gate. She opened it and looked back. The road was empty. \
            He was late again. She waited and counted the cars. The light had gone. \
            \u{201c}I walk here every day,\u{201d} she said. She turns and sees him at last.";
        let report = tense_consistency(scene).unwrap();
        assert_eq!(report.dominant, Some(Tense::Past));
        assert_eq!(report.shifts.len(), 1);
        let shift = &report.shifts[0];
        assert_eq!(
            &scene[shift.range.byte_start..shift.range.byte_end],
            "She turns and sees him at last."
        );
    }

    #[test]
    fn viewpoint_report_counts_named_interior_access() {
        let scene = "Anna wondered whether he would come. The clock struck nine. Anna feared the answer. \
            Mark thought the room too warm. Mark knew she was angry. \u{201c}Mark thought so,\u{201d} said the clerk.";
        let report = viewpoint_consistency(scene).unwrap();
        assert_eq!(report.person, Some(Person::Third));
        assert!(report.multiple_viewpoints);
        assert_eq!(report.interior_access.len(), 2);
        assert!(report.interior_access.iter().all(|a| a.sentences == 2));
        let single = viewpoint_consistency("Anna wondered whether he would come. She crossed the room. Anna feared the answer. Mark laughed.").unwrap();
        assert!(!single.multiple_viewpoints);
    }

    #[test]
    fn a_long_speech_over_many_paragraphs_is_masked_and_does_not_fail() {
        let speech = "\u{201c}I walked all night and I saw nobody.\n\n".repeat(40);
        let scene = format!(
            "She sat down by him.\n\n{speech}\u{201c}So I came home.\u{201d}\n\nShe nodded."
        );
        assert!(!mask_quotes(&scene).unwrap().contains("walked"));
        let report = viewpoint_consistency(&scene).unwrap();
        assert_eq!(report.person, Some(Person::Third));
        assert!(tense_consistency(&scene).is_ok());
    }

    #[test]
    fn quote_spans_cover_open_guillemet_and_dash_speech() {
        let open = "\u{201c}I will tell you,\u{201d} he said. \u{201c}It began in the spring.";
        let spans = quote_spans(open).unwrap();
        assert_eq!(spans.last().unwrap().1, open.len());
        assert!(mask_spans(open, &spans).contains("he said"));
        assert!(!mask_spans(open, &spans).contains("spring"));
        assert_eq!(mask_spans(open, &spans).len(), open.len());
        let french = "\u{ab} Tu viens ? \u{bb} dit-elle.";
        assert!(!mask_quotes(french).unwrap().contains("viens"));
        let dash = "\u{2014}Is that you, pigeon? Come up.";
        assert_eq!(quote_spans(dash).unwrap(), vec![(0, dash.len())]);
        assert!(
            quote_spans("He ran \u{2014} fast \u{2014} to the door.")
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn non_english_scene_is_unassessed() {
        let scene = "Elle ouvrit la porte et regarda dans la rue. Il ne venait pas. Elle attendit encore une heure, puis elle rentra.";
        assert!(!tense_consistency(scene).unwrap().language_supported);
        assert!(!viewpoint_consistency(scene).unwrap().language_supported);
    }
}
