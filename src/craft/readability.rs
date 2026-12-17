use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

use log::debug;

use crate::substrate::text::{count_sentences, count_syllables};
use crate::substrate::utils::{round2, safe_div};

/// Familiar-word list from Chall and Dale (1995), The New Dale-Chall Readability
/// Formula. Matching is exact on the normalized word, so unlisted inflections and
/// proper nouns count as difficult; see `THIRD_PARTY_NOTICES`.
fn dale_chall_familiar() -> &'static HashSet<&'static str> {
    static INST: OnceLock<HashSet<&str>> = OnceLock::new();
    INST.get_or_init(|| include_str!("data/dale_chall_1995.txt").lines().collect())
}

// ---------------------------------------------------------------------------
// ReadabilityResult
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct ReadabilityResult {
    pub fkgl: f64,
    pub gunning_fog: f64,
    pub smog: f64,
    pub smog_available: bool,
    pub ari: f64,
    pub coleman_liau: f64,
    pub flesch_ease: f64,
    pub dale_chall: f64,
    pub sentence_count: usize,
    pub word_count: usize,
    pub syllable_count: usize,
    pub char_count: usize,
    pub polysyllable_count: usize,
    pub grade_levels: GradeLevels,
    pub per_paragraph_fkgl: Vec<f64>,
    pub readability_variance: f64,
}

#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SmogSample {
    pub byte_start: usize,
    pub byte_end: usize,
}

#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SmogAnalysis {
    pub availability: crate::substrate::utils::AnalysisAvailability,
    pub grade: Option<f64>,
    pub method: String,
    pub total_sentence_count: usize,
    pub eligible_sentence_count: usize,
    pub polysyllable_count: usize,
    pub sampled_sentences: Vec<SmogSample>,
    pub diagnostics: Vec<String>,
}

/// McLaughlin (1969), equation (d), over beginning/middle/end ten-sentence samples.
/// Sentence boundaries and spoken syllables are English heuristics.
pub fn analyze_smog(text: &str) -> SmogAnalysis {
    smog_from_spans(text, &crate::substrate::utils::sentence_spans(text))
}

fn smog_from_spans(text: &str, spans: &[(usize, usize)]) -> SmogAnalysis {
    let eligible: Vec<_> = spans
        .iter()
        .copied()
        .filter(|&(start, end)| {
            text[start..end].chars().any(char::is_alphabetic)
                && text[start..end]
                    .trim_end_matches(['"', '\'', '\u{2019}', '\u{201d}', ')', ']'])
                    .ends_with(['.', '?', '!'])
        })
        .collect();
    let mut analysis = SmogAnalysis {
        availability: crate::substrate::utils::AnalysisAvailability::Unavailable,
        grade: None,
        method: "mclaughlin_1969_equation_d_30_sentence_sample".into(),
        total_sentence_count: spans.len(),
        eligible_sentence_count: eligible.len(),
        polysyllable_count: 0,
        sampled_sentences: Vec::new(),
        diagnostics: vec!["English sentence and syllable heuristics; numerals and abbreviations are not expanded into spoken forms.".into()],
    };
    if eligible.len() < 30 {
        analysis
            .diagnostics
            .push("SMOG requires at least 30 complete word-bearing sentences.".into());
        return analysis;
    }
    let middle = (eligible.len() - 10) / 2;
    for &(start, end) in eligible[..10]
        .iter()
        .chain(&eligible[middle..middle + 10])
        .chain(&eligible[eligible.len() - 10..])
    {
        analysis.polysyllable_count += word_slices(&text[start..end])
            .filter(|word| count_syllables(word) >= 3)
            .count();
        analysis.sampled_sentences.push(SmogSample {
            byte_start: start,
            byte_end: end,
        });
    }
    analysis.grade = Some(round2(
        1.043 * (analysis.polysyllable_count as f64).sqrt() + 3.1291,
    ));
    analysis.availability = crate::substrate::utils::AnalysisAvailability::Complete;
    analysis
}

#[derive(Clone, Debug)]
pub struct GradeLevels {
    pub fkgl: &'static str,
    pub gunning_fog: &'static str,
    pub ari: &'static str,
    pub coleman_liau: &'static str,
    pub flesch_ease: &'static str,
    pub dale_chall: &'static str,
}

fn grade_level_label(score: f64) -> &'static str {
    if score < 1.0 {
        "Kindergarten"
    } else if score < 2.0 {
        "1st grade"
    } else if score < 3.0 {
        "2nd grade"
    } else if score < 4.0 {
        "3rd grade"
    } else if score < 5.0 {
        "4th grade"
    } else if score < 6.0 {
        "5th grade"
    } else if score < 7.0 {
        "6th grade"
    } else if score < 8.0 {
        "7th grade"
    } else if score < 9.0 {
        "8th grade"
    } else if score < 10.0 {
        "9th grade"
    } else if score < 11.0 {
        "10th grade"
    } else if score < 12.0 {
        "11th grade"
    } else if score < 13.0 {
        "12th grade"
    } else if score < 16.0 {
        "College level"
    } else {
        "Graduate level"
    }
}

fn flesch_ease_label(score: f64) -> &'static str {
    if score >= 90.0 {
        "5th grade (very easy)"
    } else if score >= 80.0 {
        "6th grade (easy)"
    } else if score >= 70.0 {
        "7th grade (fairly easy)"
    } else if score >= 60.0 {
        "8th-9th grade (standard)"
    } else if score >= 50.0 {
        "10th-12th grade (fairly difficult)"
    } else if score >= 30.0 {
        "College level (difficult)"
    } else {
        "Graduate level (very difficult)"
    }
}

fn dale_chall_label(score: f64) -> &'static str {
    if score <= 4.9 {
        "4th grade or below (easy)"
    } else if score <= 5.9 {
        "5th-6th grade"
    } else if score <= 6.9 {
        "7th-8th grade"
    } else if score <= 7.9 {
        "9th-10th grade"
    } else if score <= 8.9 {
        "11th-12th grade"
    } else if score <= 9.9 {
        "College level"
    } else {
        "Graduate level"
    }
}

/// Extract words from text (sequences of alphabetic + apostrophe characters).
fn word_slices(text: &str) -> impl Iterator<Item = &str> {
    // Decomposed accents, the Devanagari virama and nukta, and the joiners inside Persian words are
    // part of a word, though not alphabetic.
    let inside = |c: char| {
        matches!(
            c,
            '\'' | '‘' | '’' | '\u{093C}' | '\u{094D}' | '\u{200C}' | '\u{200D}'
        ) || ('\u{0300}'..='\u{036F}').contains(&c)
    };
    text.split(move |c: char| !c.is_alphabetic() && !inside(c))
        .map(|word| word.trim_matches(['\'', '‘', '’']))
        .filter(|w| !w.is_empty() && w.chars().any(char::is_alphabetic))
}

/// True when `word` (lowercased) is on the Dale-Chall list or is a regular
/// inflection of a listed word: plural or possessive, -ed, -ing, -er, -est,
/// with the usual e-drop, y-to-i and doubled-consonant spelling changes.
fn is_dale_chall_familiar(word: &str) -> bool {
    let familiar = dale_chall_familiar();
    if familiar.contains(word) {
        return true;
    }
    let word = word
        .strip_suffix("'s")
        .or_else(|| word.strip_suffix("s'"))
        .unwrap_or(word);
    if familiar.contains(word) {
        return true;
    }
    let mut stems: Vec<String> = Vec::new();
    for suffix in [
        "ies", "es", "s", "ied", "ed", "d", "ing", "ier", "er", "r", "iest", "est", "st",
    ] {
        let Some(stem) = word.strip_suffix(suffix) else {
            continue;
        };
        match suffix {
            "ies" | "ied" | "ier" | "iest" => stems.push(format!("{stem}y")),
            "ing" | "ed" | "er" | "est" => {
                stems.push(stem.to_string());
                stems.push(format!("{stem}e"));
                let mut chars = stem.chars();
                if let (Some(last), Some(prev)) = (chars.next_back(), chars.next_back())
                    && last == prev
                {
                    stems.push(stem[..stem.len() - last.len_utf8()].to_string());
                }
            }
            _ => stems.push(stem.to_string()),
        }
    }
    stems.iter().any(|stem| familiar.contains(stem.as_str()))
}

/// Count of words that are not Dale-Chall familiar. Capitalised words that do
/// not start a sentence are proper nouns and are not counted as difficult.
fn dale_chall_difficult_count(text: &str) -> usize {
    let mut count = 0;
    let mut sentence_start = true;
    let mut start: Option<usize> = None;
    let mut check = |word: &str, sentence_start: bool| {
        let word = word.trim_matches(['\'', '\u{2018}', '\u{2019}']);
        if !word.chars().any(char::is_alphabetic) {
            return;
        }
        let proper = !sentence_start && word.chars().next().is_some_and(char::is_uppercase);
        if !proper && !is_dale_chall_familiar(&crate::substrate::text::normalize_word(word)) {
            count += 1;
        }
    };
    let mut word_starts_sentence = true;
    for (i, c) in text.char_indices() {
        let in_word = c.is_alphabetic() || matches!(c, '\'' | '\u{2018}' | '\u{2019}');
        match (start, in_word) {
            (None, true) => {
                start = Some(i);
                word_starts_sentence = sentence_start;
            }
            (Some(begin), false) => {
                check(&text[begin..i], word_starts_sentence);
                start = None;
                sentence_start = false;
            }
            _ => {}
        }
        if !in_word && matches!(c, '.' | '!' | '?' | '\u{2026}') {
            sentence_start = true;
        }
    }
    if let Some(begin) = start {
        check(&text[begin..], word_starts_sentence);
    }
    count
}

pub fn compute_readability(text: &str) -> ReadabilityResult {
    debug!(
        "[readability] compute_readability — text_len={}",
        text.len()
    );
    let words: Vec<_> = word_slices(text).collect();
    let word_count = words.len();
    let sentence_spans = crate::substrate::utils::sentence_spans(text);
    let sentence_count = sentence_spans.len();
    debug!(
        "[readability] words={}, sentences={}",
        word_count, sentence_count
    );

    let mut syllable_count: usize = 0;
    let mut polysyllable_count: usize = 0;
    let mut char_count: usize = 0;

    for w in &words {
        let s = count_syllables(w);
        syllable_count += s;
        if s >= 3 {
            polysyllable_count += 1;
        }
        char_count += w.chars().filter(|c| c.is_alphabetic()).count();
    }

    let wf = word_count as f64;
    let sf = sentence_count as f64;
    let sylf = syllable_count as f64;
    let cf = char_count as f64;
    let pf = polysyllable_count as f64;

    let words_per_sentence = safe_div(wf, sf);

    let fkgl = flesch_kincaid_grade(word_count, sentence_count, syllable_count);

    // Gunning Fog
    let gunning_fog = if word_count == 0 || sentence_count == 0 {
        0.0
    } else {
        0.4 * (words_per_sentence + 100.0 * safe_div(pf, wf))
    };

    let smog_analysis = smog_from_spans(text, &sentence_spans);
    let smog = smog_analysis.grade.unwrap_or(0.0);

    // ARI
    let ari = if word_count == 0 || sentence_count == 0 {
        0.0
    } else {
        4.71 * safe_div(cf, wf) + 0.5 * words_per_sentence - 21.43
    };

    // Coleman-Liau
    let coleman_liau = if word_count == 0 {
        0.0
    } else {
        let l = cf / wf * 100.0; // avg letters per 100 words
        let s = sf / wf * 100.0; // avg sentences per 100 words
        0.0588 * l - 0.296 * s - 15.8
    };

    // Flesch Reading Ease
    let flesch_ease = if word_count == 0 || sentence_count == 0 {
        0.0
    } else {
        206.835 - 1.015 * words_per_sentence - 84.6 * safe_div(sylf, wf)
    };

    // Dale-Chall
    let dale_chall = if word_count == 0 || sentence_count == 0 {
        0.0
    } else {
        let difficult_count = dale_chall_difficult_count(text);
        let pct_difficult = difficult_count as f64 / wf * 100.0;
        let raw = 0.1579 * pct_difficult + 0.0496 * words_per_sentence;
        if pct_difficult > 5.0 {
            raw + 3.6365
        } else {
            raw
        }
    };

    // Paragraph-level FKGL variation
    let paragraphs = crate::substrate::text::split_paragraphs(text);
    // Paragraphs without words (scene breaks such as "* * *") carry no grade level.
    let wordy_paragraphs: Vec<&str> = paragraphs
        .iter()
        .copied()
        .filter(|p| word_slices(p).next().is_some())
        .collect();
    let per_paragraph_fkgl: Vec<f64> = if wordy_paragraphs.len() > 1 {
        wordy_paragraphs
            .iter()
            .map(|p| scene_grade(p, count_sentences(p)).1)
            .collect()
    } else {
        vec![round2(fkgl)]
    };
    let readability_variance = if per_paragraph_fkgl.len() > 1 {
        let mean = per_paragraph_fkgl.iter().sum::<f64>() / per_paragraph_fkgl.len() as f64;
        let var = per_paragraph_fkgl
            .iter()
            .map(|v| (v - mean).powi(2))
            .sum::<f64>()
            / per_paragraph_fkgl.len() as f64;
        round2(var)
    } else {
        0.0
    };

    let fkgl = round2(fkgl);
    let gunning_fog = round2(gunning_fog);
    let ari = round2(ari);
    let coleman_liau = round2(coleman_liau);
    let flesch_ease = round2(flesch_ease);
    let dale_chall = round2(dale_chall);

    let grade_levels = GradeLevels {
        fkgl: grade_level_label(fkgl),
        gunning_fog: grade_level_label(gunning_fog),
        ari: grade_level_label(ari),
        coleman_liau: grade_level_label(coleman_liau),
        flesch_ease: flesch_ease_label(flesch_ease),
        dale_chall: dale_chall_label(dale_chall),
    };

    ReadabilityResult {
        fkgl,
        gunning_fog,
        smog: round2(smog),
        smog_available: smog_analysis.grade.is_some(),
        ari,
        coleman_liau,
        flesch_ease,
        dale_chall,
        sentence_count,
        word_count,
        syllable_count,
        char_count,
        polysyllable_count,
        grade_levels,
        per_paragraph_fkgl,
        readability_variance,
    }
}

fn flesch_kincaid_grade(words: usize, sentences: usize, syllables: usize) -> f64 {
    if words == 0 || sentences == 0 {
        return 0.0;
    }
    0.39 * (words as f64 / sentences as f64) + 11.8 * (syllables as f64 / words as f64) - 15.59
}

pub(crate) fn scene_grade(text: &str, sentences: usize) -> (usize, f64) {
    // Most words repeat, and a syllable lookup costs far more than finding the word here.
    let mut counts = HashMap::new();
    let (words, syllables) = word_slices(text).fold((0, 0), |(words, syllables), word| {
        let count = *counts.entry(word).or_insert_with(|| count_syllables(word));
        (words + 1, syllables + count)
    });
    (
        words,
        round2(flesch_kincaid_grade(words, sentences, syllables)),
    )
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_and_joiners_inside_a_word_do_not_split_it() {
        // Devanagari with a virama, Persian with a ZWNJ, and a decomposed é.
        assert_eq!(
            scene_grade("प्रस्तावना می\u{200C}روم cafe\u{301} au lait", 1).0,
            5
        );
    }

    // -- ReadabilityResult tests --

    #[test]
    fn test_readability_empty() {
        let r = compute_readability("");
        assert_eq!(r.word_count, 0);
        assert_eq!(r.sentence_count, 0);
        assert_eq!(r.fkgl, 0.0);
        assert_eq!(r.gunning_fog, 0.0);
        assert_eq!(r.smog, 0.0);
        assert_eq!(r.ari, 0.0);
        assert_eq!(r.coleman_liau, 0.0);
        assert_eq!(r.flesch_ease, 0.0);
        assert_eq!(r.dale_chall, 0.0);
        assert_eq!(r.readability_variance, 0.0);
    }

    #[test]
    fn test_readability_single_word() {
        let r = compute_readability("Hello");
        assert_eq!(r.word_count, 1);
        assert_eq!(r.sentence_count, 1); // no punctuation, counts as 1
        assert_eq!(r.syllable_count, 2);
        assert_eq!(r.polysyllable_count, 0);
        // Formulas should produce some value without panicking
        assert!(r.fkgl.is_finite());
        assert!(r.flesch_ease.is_finite());
    }

    #[test]
    fn test_readability_simple_text() {
        let text = "The cat sat on the mat. The dog ran fast.";
        let r = compute_readability(text);
        assert_eq!(r.sentence_count, 2);
        assert_eq!(r.word_count, 10);
        assert!(r.fkgl.is_finite());
        assert!(
            r.flesch_ease > 0.0,
            "Simple text should have positive Flesch ease"
        );
    }

    #[test]
    fn test_readability_polysyllables() {
        let text = "The extraordinary communication demonstrated sophisticated understanding.";
        let r = compute_readability(text);
        assert!(r.polysyllable_count > 0);
        assert!(r.gunning_fog > 0.0);
    }

    #[test]
    fn test_readability_smog_needs_30_sentences() {
        // Fewer than 30 sentences: SMOG should be 0
        let text = "Hello. World. Test.";
        let r = compute_readability(text);
        assert_eq!(r.smog, 0.0);
    }

    #[test]
    fn test_readability_smog_with_30_sentences() {
        let mut sentences = Vec::new();
        for i in 0..30 {
            if i % 3 == 0 {
                sentences.push("The extraordinary communication demonstrated understanding.");
            } else {
                sentences.push("The cat sat.");
            }
        }
        let text = sentences.join(" ");
        let r = compute_readability(&text);
        assert!(r.smog > 0.0, "SMOG should be > 0 with 30+ sentences");
    }

    #[test]
    fn test_readability_no_division_by_zero() {
        // Text with no alphabetic characters
        let r = compute_readability("123 456 789");
        assert_eq!(r.word_count, 0);
        assert_eq!(r.fkgl, 0.0);
    }

    #[test]
    fn test_readability_values_rounded() {
        let text = "The quick brown fox jumps over the lazy dog. It was a simple sentence.";
        let r = compute_readability(text);
        // Check that values are rounded to 2 decimal places
        assert_eq!(r.fkgl, (r.fkgl * 100.0).round() / 100.0);
        assert_eq!(r.flesch_ease, (r.flesch_ease * 100.0).round() / 100.0);
    }

    // -- PacingResult tests --

    #[test]
    fn scene_grade_matches_the_full_measurement() {
        for text in [
            "",
            "😀",
            "Anne's well-read friend waved.",
            "“Wait!” she cried. Go.",
        ] {
            let full = compute_readability(text);
            assert_eq!(
                scene_grade(text, full.sentence_count),
                (full.word_count, full.fkgl)
            );
        }
    }

    #[test]
    fn test_safe_div() {
        assert_eq!(safe_div(10.0, 0.0), 0.0);
        assert_eq!(safe_div(10.0, 2.0), 5.0);
    }

    #[test]
    fn test_round2() {
        assert_eq!(round2(1.23456), 1.23);
        assert_eq!(round2(2.005), 2.01); // IEEE rounding
        assert_eq!(round2(0.0), 0.0);
    }

    // -- Dale-Chall tests --

    #[test]
    fn test_dale_chall_simple_text() {
        let text = "The cat sat on the mat. The dog ran fast.";
        let r = compute_readability(text);
        assert!(r.dale_chall.is_finite());
        assert!(
            r.dale_chall > 0.0,
            "Simple text should have positive Dale-Chall"
        );
    }

    #[test]
    fn test_dale_chall_difficult_text() {
        let simple = compute_readability("The cat sat on the mat. The dog ran home.");
        let hard = compute_readability(
            "The epistemological ramifications necessitate comprehensive \
             deliberation. Phenomenological considerations exacerbate \
             the hermeneutical predicament substantially.",
        );
        assert!(
            hard.dale_chall > simple.dale_chall,
            "Difficult text should score higher: {} vs {}",
            hard.dale_chall,
            simple.dale_chall
        );
    }

    #[test]
    fn test_dale_chall_familiar_list() {
        let familiar = dale_chall_familiar();
        assert!(familiar.contains("the"));
        assert!(familiar.contains("a"));
        assert!(familiar.contains("house"));
        assert!(familiar.contains("school"));
        assert!(
            familiar.len() >= 500,
            "Expected >= 500 familiar words, got {}",
            familiar.len()
        );
    }

    // -- Grade level tests --

    #[test]
    fn test_grade_levels_populated() {
        let text = "The cat sat on the mat. The dog ran fast.";
        let r = compute_readability(text);
        assert!(!r.grade_levels.fkgl.is_empty());
        assert!(!r.grade_levels.gunning_fog.is_empty());
        assert!(!r.grade_levels.ari.is_empty());
        assert!(!r.grade_levels.coleman_liau.is_empty());
        assert!(!r.grade_levels.flesch_ease.is_empty());
        assert!(!r.grade_levels.dale_chall.is_empty());
    }

    #[test]
    fn test_grade_level_label_values() {
        assert_eq!(grade_level_label(0.5), "Kindergarten");
        assert_eq!(grade_level_label(5.0), "5th grade");
        assert_eq!(grade_level_label(12.5), "12th grade");
        assert_eq!(grade_level_label(14.0), "College level");
        assert_eq!(grade_level_label(17.0), "Graduate level");
    }

    #[test]
    fn test_flesch_ease_label_values() {
        assert_eq!(flesch_ease_label(95.0), "5th grade (very easy)");
        assert_eq!(flesch_ease_label(65.0), "8th-9th grade (standard)");
        assert_eq!(flesch_ease_label(20.0), "Graduate level (very difficult)");
    }

    #[test]
    fn test_dale_chall_label_values() {
        assert_eq!(dale_chall_label(4.0), "4th grade or below (easy)");
        assert_eq!(dale_chall_label(7.5), "9th-10th grade");
        assert_eq!(dale_chall_label(10.5), "Graduate level");
    }

    // -- Paragraph-level variance tests --

    #[test]
    fn test_paragraph_variance_single_paragraph() {
        let text = "The cat sat on the mat. The dog ran fast.";
        let r = compute_readability(text);
        assert_eq!(r.readability_variance, 0.0);
        assert_eq!(r.per_paragraph_fkgl.len(), 1);
    }

    #[test]
    fn test_paragraph_variance_multiple() {
        let text = "The cat sat. The dog ran.\n\n\
                     The extraordinary communication demonstrated \
                     sophisticated understanding of epistemological matters.";
        let r = compute_readability(text);
        assert_eq!(r.per_paragraph_fkgl.len(), 2);
        assert!(
            r.readability_variance > 0.0,
            "Mixed difficulty paragraphs should have variance > 0"
        );
        // Simple paragraph should have lower FKGL than complex one
        assert!(
            r.per_paragraph_fkgl[0] < r.per_paragraph_fkgl[1],
            "Simple paragraph should score lower: {:?}",
            r.per_paragraph_fkgl
        );
    }

    #[test]
    fn test_paragraph_variance_uniform() {
        let text = "The cat sat on the mat.\n\n\
                     The dog ran to the door.\n\n\
                     The bird flew in the sky.";
        let r = compute_readability(text);
        assert_eq!(r.per_paragraph_fkgl.len(), 3);
        // All similar difficulty; variance should be low
        assert!(
            r.readability_variance < 5.0,
            "Uniform paragraphs should have low variance: {}",
            r.readability_variance
        );
    }

    #[test]
    fn dale_chall_counts_inflections_of_listed_words_as_familiar() {
        for word in [
            "dogs", "walked", "asked", "houses", "walking", "stopped", "bigger", "dog's", "tries",
            "making",
        ] {
            assert!(is_dale_chall_familiar(word), "{word}");
        }
        assert!(!is_dale_chall_familiar("quorvexes"));
        let r = compute_readability("The dogs walked and asked.");
        assert!(r.dale_chall < 2.0, "{}", r.dale_chall);
    }

    #[test]
    fn dale_chall_skips_proper_nouns_but_not_sentence_initial_words() {
        let names = compute_readability("The dog saw Quorvex and Zyxwv at home.");
        let plain = compute_readability("The dog saw him and her at home.");
        assert_eq!(names.dale_chall, plain.dale_chall);
        let initial = compute_readability("Quorvex saw the dog.");
        assert!(initial.dale_chall > plain.dale_chall);
    }

    #[test]
    fn scene_breaks_do_not_enter_paragraph_grades() {
        let r = compute_readability("The cat sat down.\n\n* * *\n\nThe dog ran home.");
        assert_eq!(r.per_paragraph_fkgl.len(), 2);
        assert_eq!(r.readability_variance, 0.0);
    }

    #[test]
    fn classic_formulas_match_hand_computed_values() {
        // 12 words, 2 sentences, 12 syllables, 35 letters.
        let r = compute_readability("The cat sat on the mat. The dog ran to the park.");
        assert_eq!(r.word_count, 12);
        assert_eq!(r.sentence_count, 2);
        for (name, got, want) in [
            ("fkgl", r.fkgl, 0.39 * 6.0 + 11.8 * 1.0 - 15.59),
            ("ari", r.ari, 4.71 * 35.0 / 12.0 + 0.5 * 6.0 - 21.43),
            (
                "coleman_liau",
                r.coleman_liau,
                0.0588 * 35.0 / 12.0 * 100.0 - 0.296 * 2.0 / 12.0 * 100.0 - 15.8,
            ),
            ("flesch_ease", r.flesch_ease, 206.835 - 1.015 * 6.0 - 84.6),
        ] {
            assert!((got - want).abs() <= 0.0051, "{name}: {got} vs {want}");
        }
    }
}
