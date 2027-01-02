use bluepencil::analysis::readability::{ReadabilityAnalysis, ReadabilityMethod, measure};
use bluepencil::{Document, Format};
use log::debug;

use crate::substrate::utils::AnalysisAvailability;

fn measure_text(text: &str) -> ReadabilityAnalysis {
    let doc = Document::mechanical("readability", text, Format::Plain);
    measure(&doc, ReadabilityMethod::Lens, true)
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
    pub availability: AnalysisAvailability,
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
    let smog = measure_text(text).smog;
    let mut diagnostics = vec![
        "English sentence and syllable heuristics; numerals and abbreviations are not expanded \
         into spoken forms."
            .into(),
    ];
    let availability = if smog.grade.is_some() {
        AnalysisAvailability::Complete
    } else {
        diagnostics.push("SMOG requires at least 30 complete word-bearing sentences.".into());
        AnalysisAvailability::Unavailable
    };
    SmogAnalysis {
        availability,
        grade: smog.grade,
        method: smog.method.into(),
        total_sentence_count: smog.total_sentence_count,
        eligible_sentence_count: smog.eligible_sentence_count,
        polysyllable_count: smog.polysyllable_count,
        sampled_sentences: smog
            .sampled_sentences
            .into_iter()
            .map(|span| SmogSample {
                byte_start: span.start,
                byte_end: span.end,
            })
            .collect(),
        diagnostics,
    }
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

pub fn compute_readability(text: &str) -> ReadabilityResult {
    debug!(
        "[readability] compute_readability — text_len={}",
        text.len()
    );
    let mut report = measure_text(text);
    let totals = report.totals;
    debug!(
        "[readability] words={}, sentences={}",
        totals.words, totals.sentences
    );

    let scores = report.scores.unwrap_or_default();
    let fkgl = scores.flesch_kincaid_grade;
    let gunning_fog = scores.gunning_fog;
    let ari = scores.automated_readability;
    let coleman_liau = scores.coleman_liau;
    let flesch_ease = scores.flesch_reading_ease;
    let dale_chall = report.dale_chall.unwrap_or_default();
    if report.per_paragraph_fkgl.is_empty() {
        report.per_paragraph_fkgl.push(fkgl);
    }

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
        smog: report.smog.grade.unwrap_or_default(),
        smog_available: report.smog.grade.is_some(),
        ari,
        coleman_liau,
        flesch_ease,
        dale_chall,
        sentence_count: totals.sentences,
        word_count: totals.words,
        syllable_count: totals.syllables,
        char_count: totals.letters,
        polysyllable_count: totals.complex,
        grade_levels,
        per_paragraph_fkgl: report.per_paragraph_fkgl,
        readability_variance: report.readability_variance.unwrap_or_default(),
    }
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
            compute_readability("प्रस्तावना می\u{200C}روم cafe\u{301} au lait").word_count,
            5
        );
        assert_eq!(
            compute_readability("quorvex\u{200C}zyxwv").dale_chall,
            19.48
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
        assert_eq!(r.per_paragraph_fkgl, [0.0]);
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
        let text = "Hello. World. Test";
        let r = compute_readability(text);
        assert_eq!(r.smog, 0.0);
        assert!(!r.smog_available);
        let smog = analyze_smog(text);
        assert_eq!(smog.availability, AnalysisAvailability::Unavailable);
        assert_eq!(smog.grade, None);
        assert_eq!(smog.total_sentence_count, 3);
        assert_eq!(smog.eligible_sentence_count, 2);
        assert!(smog.sampled_sentences.is_empty());
        assert_eq!(
            smog.diagnostics[1],
            "SMOG requires at least 30 complete word-bearing sentences."
        );
    }

    #[test]
    fn test_readability_smog_with_30_sentences() {
        let text = format!("“Tomorrow.”\r\n{}", "The cat sat. ".repeat(29));
        let r = compute_readability(&text);
        assert!(r.smog_available);
        assert_eq!(r.smog, 4.17);
        let smog = analyze_smog(&text);
        assert_eq!(smog.availability, AnalysisAvailability::Complete);
        assert_eq!(smog.grade, Some(r.smog));
        assert_eq!(smog.method, "mclaughlin_1969_equation_d_30_sentence_sample");
        assert_eq!(smog.polysyllable_count, 1);
        assert_eq!(smog.diagnostics.len(), 1);
        assert_eq!(smog.sampled_sentences.len(), 30);
        let first = &smog.sampled_sentences[0];
        assert_eq!(&text[first.byte_start..first.byte_end], "“Tomorrow.”");
    }

    #[test]
    fn test_readability_no_division_by_zero() {
        // Text with no alphabetic characters
        let r = compute_readability("123 456 789");
        assert_eq!(r.word_count, 0);
        assert_eq!(r.sentence_count, 1);
        assert_eq!(r.fkgl, 0.0);
        assert_eq!(r.per_paragraph_fkgl, [0.0]);
    }

    #[test]
    fn test_readability_values_rounded() {
        let text = "The quick brown fox jumps over the lazy dog. It was a simple sentence.";
        let r = compute_readability(text);
        // Check that values are rounded to 2 decimal places
        assert_eq!(r.fkgl, (r.fkgl * 100.0).round() / 100.0);
        assert_eq!(r.flesch_ease, (r.flesch_ease * 100.0).round() / 100.0);
    }

    #[test]
    fn lens_counts_alphabetic_runs_and_all_polysyllables_for_fog() {
        let r = compute_readability("Beautiful robots re-read A7.");
        assert_eq!(r.word_count, 5);
        assert_eq!(r.char_count, 22);
        assert_eq!(r.polysyllable_count, 1);
        assert_eq!(r.gunning_fog, 10.0);
        assert_eq!(r.grade_levels.gunning_fog, "10th grade");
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
            "the", "a", "house", "school", "dogs", "walked", "asked", "houses", "walking",
            "stopped", "bigger", "dog's", "tries", "making",
        ] {
            assert_eq!(compute_readability(word).dale_chall, 0.05, "{word}");
        }
        assert_eq!(compute_readability("quorvexes").dale_chall, 19.48);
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
