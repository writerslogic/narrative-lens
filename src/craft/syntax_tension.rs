use std::borrow::Cow;
use std::collections::HashSet;
use std::sync::OnceLock;

use bluepencil::Span;
use bluepencil::text::tokenize::unicode_words;
use narrative_graph::prose::{QuoteStyle, quotation_scopes, quoted_content};
use serde::Serialize;

use crate::substrate::text::{count_sentences, split_paragraphs};
use crate::substrate::utils::{round1, round2, round3, sentence_spans};

static SUSPENSE_WORDS: OnceLock<HashSet<&'static str>> = OnceLock::new();

fn suspense_words() -> &'static HashSet<&'static str> {
    SUSPENSE_WORDS.get_or_init(|| {
        [
            "suddenly",
            "froze",
            "silence",
            "waiting",
            "heard",
            "shadow",
            "watched",
            "crept",
            "whispered",
            "darkness",
            "trembled",
            "shuddered",
            "lurked",
            "dread",
            "panic",
            "scream",
            "vanished",
            "motionless",
            "breathless",
            "echoed",
            "stalked",
            "hidden",
            "ominous",
            "looming",
            "creaked",
            "shiver",
            "eerie",
            "loom",
            "creep",
            "lurk",
            "tremble",
            "shudder",
            "whisper",
            "echo",
            "vanish",
            "stalk",
            "creak",
        ]
        .into_iter()
        .collect()
    })
}

/// Upper end of the [`SceneTensionResult::score`] scale, which starts at 0.
pub(crate) const MAX_SCORE: f64 = 10.0;

/// Result of analyzing syntax tension in a single scene.
#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SceneTensionResult {
    pub score: f64,
    pub length_variation: f64,
    pub burst_count: usize,
    pub sentence_count: usize,
    pub avg_sentence_length: f64,
    pub question_density: f64,
    pub dialogue_shift_score: f64,
    pub paragraph_burst_score: f64,
    pub exclamation_density: f64,
    pub suspense_keyword_score: f64,
}

/// Aggregate tension metrics across multiple scenes.
#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TensionSummary {
    pub max_suspense_score: f64,
    pub average_suspense_score: f64,
    pub pacing_style: String,
}

/// Analyze a standalone scene, retaining whitespace-based sentence lengths.
pub fn analyze_scene_text(scene_text: &str) -> SceneTensionResult {
    let text = scene_text.trim();
    let sentences = sentence_spans(text);
    let lengths = sentences
        .iter()
        .map(|&(start, end)| text[start..end].split_whitespace().count());
    let speech: Vec<_> = match quotation_scopes(text) {
        Ok(scopes) => scopes
            .spans
            .into_iter()
            .filter(|&(start, _)| text[start..].starts_with(['"', '“']))
            .map(|(start, end)| [start, end])
            .collect(),
        // This infallible API also accepts scenes beyond Graph's nesting and line limits.
        Err(_) => quoted_content(text, QuoteStyle::Paragraph)
            .filter(|span| text[..span.start].ends_with(['"', '“']))
            .map(|span| [span.start, span.end])
            .collect(),
    };
    score_scene(
        text,
        &sentences,
        lengths,
        unicode_words(text),
        split_paragraphs(text).into_iter().map(count_sentences),
        &speech,
    )
}

/// Each input contains sorted, disjoint UTF-8 byte ranges into the same scene.
pub(crate) fn analyze_ranges(
    text: &str,
    sentences: &[(usize, usize)],
    words: &[Span],
    paragraphs: &[Span],
    speech: &[[usize; 2]],
) -> SceneTensionResult {
    let spans = sentences.iter().map(|&(start, end)| Span::new(start, end));
    score_scene(
        text,
        sentences,
        overlap_counts(spans.clone(), words.iter().copied()),
        words.iter().copied(),
        overlap_counts(paragraphs.iter().copied(), spans),
        speech,
    )
}

fn overlap_counts(
    ranges: impl ExactSizeIterator<Item = Span>,
    parts: impl Iterator<Item = Span>,
) -> impl ExactSizeIterator<Item = usize> {
    let mut parts = parts.peekable();
    ranges.map(move |range| {
        let mut count = 0;
        while let Some(part) = parts.next_if(|part| part.end <= range.end) {
            count += usize::from(part.end > range.start);
        }
        // A sentence can span a blank line and count in both paragraphs.
        count + usize::from(parts.peek().is_some_and(|part| part.start < range.end))
    })
}

fn score_scene(
    text: &str,
    sentences: &[(usize, usize)],
    lengths: impl Iterator<Item = usize>,
    words: impl Iterator<Item = Span>,
    paragraph_lengths: impl ExactSizeIterator<Item = usize>,
    speech: &[[usize; 2]],
) -> SceneTensionResult {
    if sentences.is_empty() {
        return SceneTensionResult {
            score: 0.0,
            length_variation: 0.0,
            burst_count: 0,
            sentence_count: 0,
            avg_sentence_length: 0.0,
            question_density: 0.0,
            dialogue_shift_score: 0.0,
            paragraph_burst_score: 0.0,
            exclamation_density: 0.0,
            suspense_keyword_score: 0.0,
        };
    }
    let lengths: Vec<_> = lengths.collect();
    let n = lengths.len();
    let mean_len = lengths.iter().sum::<usize>() as f64 / n as f64;

    // Length variation (coefficient of variation, capped at 1.0)
    let length_variation = if n > 1 {
        let variance = lengths
            .iter()
            .map(|&l| (l as f64 - mean_len).powi(2))
            .sum::<f64>()
            / n as f64;
        (variance.sqrt() / mean_len.max(1.0)).min(1.0)
    } else {
        0.0
    };

    // Short sentence bursts: runs of 3+ sentences of at most 8 words, counted once per run
    let mut burst_count: usize = 0;
    let mut streak: usize = 0;
    for &l in &lengths {
        if l <= 8 {
            streak += 1;
            if streak == 3 {
                burst_count += 1;
            }
        } else {
            streak = 0;
        }
    }
    let burst_factor = (burst_count as f64 / (n as f64 / 10.0).max(1.0)).min(1.0);

    // Question density: fraction of sentences ending with '?'
    let sents = sentences.iter().map(|&(start, end)| &text[start..end]);
    let question_count = sents.clone().filter(|s| s.ends_with('?')).count();
    let question_density = (question_count as f64 / n as f64).min(1.0);

    // Exclamation density: fraction of sentences ending with '!'
    let exclamation_count = sents.filter(|s| s.ends_with('!')).count();
    let exclamation_density = (exclamation_count as f64 / n as f64).min(1.0);

    let (dialogue_shift_score, suspense_keyword_score) = word_scores(text, words, speech);
    let paragraph_burst_score = compute_paragraph_burst_score(paragraph_lengths);

    // Combined score with new weights
    // Original: avg_length_factor*2.0 + length_variation*4.0 + burst_factor*4.0 (max 10)
    // New total raw max: 2.0 + 4.0 + 4.0 + 1.5 + 1.0 + 1.5 + 0.5 + 1.5 = 16.0
    // Normalize to 0-10 scale
    let avg_length_factor = (mean_len / 30.0).min(1.0);
    let raw = avg_length_factor * 2.0
        + length_variation * 4.0
        + burst_factor * 4.0
        + question_density * 1.5
        + dialogue_shift_score * 1.0
        + paragraph_burst_score * 1.5
        + exclamation_density * 0.5
        + suspense_keyword_score * 1.5;
    let score = (raw * MAX_SCORE / 16.0).clamp(0.0, MAX_SCORE);

    SceneTensionResult {
        score: round2(score),
        length_variation: round3(length_variation),
        burst_count,
        sentence_count: n,
        avg_sentence_length: round1(mean_len),
        question_density: round3(question_density),
        dialogue_shift_score: round3(dialogue_shift_score),
        paragraph_burst_score: round3(paragraph_burst_score),
        exclamation_density: round3(exclamation_density),
        suspense_keyword_score: round3(suspense_keyword_score),
    }
}

fn word_scores(
    text: &str,
    words: impl Iterator<Item = Span>,
    mut speech: &[[usize; 2]],
) -> (f64, f64) {
    let mut previous = None;
    let mut shifts = 0usize;
    let mut total = 0usize;
    let mut suspense = 0usize;
    for word in words {
        while speech.first().is_some_and(|span| span[1] <= word.start) {
            speech = &speech[1..];
        }
        let spoken = speech.first().is_some_and(|span| span[0] < word.end);
        if previous.is_some_and(|was_spoken| was_spoken != spoken) {
            shifts += 1;
        }
        previous = Some(spoken);
        total += 1;
        suspense += usize::from(is_suspense_word(word.slice(text)));
    }
    // Adjacent segments of the same kind collapse, so two shifts saturate the score.
    let dialogue = if shifts >= 2 { 1.0 } else { 0.0 };
    let per_100 = suspense as f64 / total.max(1) as f64 * 100.0;
    (dialogue, (per_100 / 3.0).min(1.0))
}

/// Detect bursts of short paragraphs (1-2 sentences each).
/// Returns a 0.0-1.0 score.
fn compute_paragraph_burst_score(sent_counts: impl ExactSizeIterator<Item = usize>) -> f64 {
    let paragraphs = sent_counts.len();
    if paragraphs < 3 {
        return 0.0;
    }

    // Count runs of 3+ consecutive short paragraphs (1-2 sentences)
    let mut burst_runs = 0usize;
    let mut run = 0usize;
    let mut short = 0usize;
    for sc in sent_counts {
        if sc <= 2 {
            short += 1;
            run += 1;
            if run >= 3 {
                burst_runs += 1;
            }
        } else {
            run = 0;
        }
    }
    // Also count fraction of short paragraphs
    let short_frac = short as f64 / paragraphs as f64;
    let burst_frac = burst_runs as f64 / (paragraphs as f64 / 5.0).max(1.0);
    ((short_frac * 0.5 + burst_frac * 0.5) * 1.5).min(1.0)
}

/// True when the word, or the word with a common inflection removed, is a suspense keyword.
fn is_suspense_word(word: &str) -> bool {
    let sw = suspense_words();
    let lower = if word.bytes().all(|b| b.is_ascii_lowercase()) {
        Cow::Borrowed(word)
    } else {
        Cow::Owned(word.to_lowercase())
    };
    let lower = lower.as_ref();
    sw.contains(lower)
        || ["es", "s", "ed", "ing", "d"]
            .into_iter()
            .filter_map(|suffix| lower.strip_suffix(suffix))
            .any(|stem| sw.contains(stem))
        || [("ies", "y"), ("ing", "e")]
            .into_iter()
            .filter_map(|(suffix, ending)| Some(lower.strip_suffix(suffix)?.to_owned() + ending))
            .any(|stem| sw.contains(stem.as_str()))
}

/// Compute aggregate tension metrics from per-scene scores.
pub fn get_tension_metrics(scene_scores: &[f64]) -> TensionSummary {
    if scene_scores.is_empty() {
        return TensionSummary {
            max_suspense_score: 0.0,
            average_suspense_score: 0.0,
            pacing_style: "direct".to_string(),
        };
    }

    let max_s = scene_scores
        .iter()
        .copied()
        .fold(f64::NEG_INFINITY, f64::max);
    let avg_s = scene_scores.iter().sum::<f64>() / scene_scores.len() as f64;

    let pacing_style = if avg_s > 5.0 {
        "periodic"
    } else if avg_s > 3.0 {
        "balanced"
    } else {
        "direct"
    };

    TensionSummary {
        max_suspense_score: round2(max_s),
        average_suspense_score: round2(avg_s),
        pacing_style: pacing_style.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_empty_text() {
        let r = analyze_scene_text("");
        assert_eq!(r.score, 0.0);
        assert_eq!(r.sentence_count, 0);
        assert_eq!(r.burst_count, 0);
    }

    #[test]
    fn test_whitespace_only() {
        let r = analyze_scene_text("   \n\t  ");
        assert_eq!(r.score, 0.0);
        assert_eq!(r.sentence_count, 0);
    }

    #[test]
    fn supplied_words_and_speech_control_tension_across_paragraphs() {
        let text = "Été. Go. We\n\nrun. Wait. Stop!\n\nDread?";
        let sentences = [(0, 6), (7, 10), (11, 19), (20, 25), (26, 31), (33, 39)];
        let paragraphs = [0..13, 15..31, 33..39].map(Span::from);
        let words = [0..5, 7..9, 11..13, 15..18, 20..24, 26..30].map(Span::from);
        let speech = [[11, 13], [15, 18]];
        let r = analyze_ranges(text, &sentences, &words, &paragraphs, &speech);
        assert_eq!(r.dialogue_shift_score, 1.0);
        assert_eq!(r.suspense_keyword_score, 0.0);
        assert_eq!(r.avg_sentence_length, 1.0);
        assert_eq!(r.paragraph_burst_score, 0.25);
        assert_eq!(r.question_density, 0.167);
        assert_eq!(r.exclamation_density, 0.167);
    }

    #[test]
    fn standalone_preserves_whitespace_lengths_for_joined_words() {
        let text = "Rain—snow.";
        let words: Vec<_> = unicode_words(text).collect();
        let r = analyze_ranges(text, &[(0, text.len())], &words, &[], &[]);
        assert_eq!(analyze_scene_text(text).avg_sentence_length, 1.0);
        assert_eq!(r.avg_sentence_length, 2.0);
    }

    #[test]
    fn test_single_short_sentence() {
        let r = analyze_scene_text("He ran.");
        assert_eq!(r.sentence_count, 1);
        assert_eq!(r.length_variation, 0.0);
        assert_eq!(r.burst_count, 0);
        // avg_sentence_length = 2.0, factor = 2/30 ~ 0.067, score = 0.067*2 = 0.13
        assert!(r.score < 1.0, "single short sentence should score low");
    }

    #[test]
    fn test_action_scene_high_burst() {
        // Many short sentences in a row should trigger bursts
        let text = "He ran. She ducked. Glass shattered. \
                     He dove. She screamed. Shots rang. \
                     He rolled. She fired. Smoke rose. \
                     He gasped. She froze. Silence fell.";
        let r = analyze_scene_text(text);
        assert_eq!(r.sentence_count, 12);
        assert!(
            r.burst_count > 0,
            "expected burst_count > 0, got {}",
            r.burst_count
        );
        assert!(
            r.score > 2.0,
            "action scene should score above 2, got {}",
            r.score
        );
    }

    #[test]
    fn test_contemplative_scene_uniform_long() {
        // Long uniform sentences; low variation, no bursts
        let s = "The morning light filtered through the heavy curtains casting long pale shadows across the wooden floor of the old library. \
                  She sat quietly in the worn leather chair thinking about all the years that had slowly and inevitably slipped away from her grasp. \
                  The clock on the mantel ticked with a steady and almost hypnotic rhythm that seemed to measure out the silence in careful equal portions.";
        let r = analyze_scene_text(s);
        assert_eq!(r.sentence_count, 3);
        assert_eq!(r.burst_count, 0, "no short bursts expected");
        // High avg length, some variation, but no bursts
        assert!(r.avg_sentence_length > 15.0);
    }

    #[test]
    fn test_mixed_scene() {
        let text = "The old house stood silent on the hill overlooking the grey and restless sea below. \
                     He stopped. He listened. Nothing moved. \
                     Then the wind picked up and howled through the broken shutters of the second floor windows.";
        let r = analyze_scene_text(text);
        assert_eq!(r.sentence_count, 5);
        assert!(r.length_variation > 0.0);
        // 3 short sentences in a row should create a burst
        assert!(
            r.burst_count >= 1,
            "expected at least 1 burst, got {}",
            r.burst_count
        );
    }

    #[test]
    fn test_tension_metrics_empty() {
        let m = get_tension_metrics(&[]);
        assert_eq!(m.max_suspense_score, 0.0);
        assert_eq!(m.average_suspense_score, 0.0);
        assert_eq!(m.pacing_style, "direct");
    }

    #[test]
    fn test_tension_metrics_direct() {
        let m = get_tension_metrics(&[1.0, 2.0, 3.0]);
        assert_eq!(m.max_suspense_score, 3.0);
        assert_eq!(m.average_suspense_score, 2.0);
        assert_eq!(m.pacing_style, "direct");
    }

    #[test]
    fn test_tension_metrics_balanced() {
        let m = get_tension_metrics(&[3.5, 4.0, 3.5]);
        assert_eq!(m.pacing_style, "balanced");
    }

    #[test]
    fn test_tension_metrics_periodic() {
        let m = get_tension_metrics(&[6.0, 7.0, 8.0]);
        assert_eq!(m.max_suspense_score, 8.0);
        assert_eq!(m.pacing_style, "periodic");
    }

    #[test]
    fn test_question_density() {
        let text = "Where was he? What happened? Who did this? She looked around. Nothing.";
        let r = analyze_scene_text(text);
        assert!(
            r.question_density > 0.4,
            "expected high question density, got {}",
            r.question_density
        );
    }

    #[test]
    fn test_exclamation_density() {
        let text = "Stop! Run! Get down! The building exploded. Fire everywhere!";
        let r = analyze_scene_text(text);
        assert!(
            r.exclamation_density > 0.5,
            "expected high exclamation density, got {}",
            r.exclamation_density
        );
    }

    #[test]
    fn test_suspense_keywords() {
        let text = "She suddenly froze. The silence was deafening. \
                     A shadow crept across the wall. She heard whispered voices in the darkness.";
        let r = analyze_scene_text(text);
        assert!(
            r.suspense_keyword_score > 0.3,
            "expected suspense keyword score > 0.3, got {}",
            r.suspense_keyword_score
        );
    }

    #[test]
    fn test_no_suspense_in_calm_text() {
        let text = "The morning was pleasant. She ate breakfast. The garden looked beautiful. \
                     They walked along the path together.";
        let r = analyze_scene_text(text);
        assert!(
            r.suspense_keyword_score < 0.1,
            "calm text should have low suspense, got {}",
            r.suspense_keyword_score
        );
    }

    #[test]
    fn test_dialogue_shifts() {
        let text = "She stared at the door.\n\
                     \"Who's there?\" she called.\n\
                     No answer came.\n\
                     \"I said, who's there?\" she repeated.\n\
                     The handle turned slowly.\n\
                     \"Stay back!\" she warned.";
        let r = analyze_scene_text(text);
        assert!(
            r.dialogue_shift_score > 0.3,
            "expected dialogue shift score > 0.3, got {}",
            r.dialogue_shift_score
        );
    }

    #[test]
    fn test_paragraph_bursts() {
        let text = "He ran.\n\nShe screamed.\n\nGlass shattered.\n\nDarkness fell.\n\n\
                     The long hallway stretched before them, silent and empty, \
                     as they crept forward into the unknown depths of the ancient building.";
        let r = analyze_scene_text(text);
        assert!(
            r.paragraph_burst_score > 0.0,
            "expected paragraph burst score > 0, got {}",
            r.paragraph_burst_score
        );
    }

    #[test]
    fn test_high_tension_scene_scores_higher() {
        let calm = "The morning was quiet. She sat reading. The birds sang outside. \
                     Everything was peaceful and still.";
        let tense = "Where was he? She suddenly froze. \"Who's there?\" she whispered. \
                      Silence. A shadow crept past! She heard footsteps. Run!";
        let r_calm = analyze_scene_text(calm);
        let r_tense = analyze_scene_text(tense);
        assert!(
            r_tense.score > r_calm.score,
            "tense scene ({}) should score higher than calm scene ({})",
            r_tense.score,
            r_calm.score
        );
    }

    #[test]
    fn burst_counts_once_per_run() {
        let twelve = "Go now. Run far. Hide low. Be calm. Stay put. Look up. Wait here. Move on. Do it. Not yet. See him. Go on.";
        assert_eq!(analyze_scene_text(twelve).burst_count, 1);
        let two = "Go now. Run far. Hide low. This sentence is long enough to end the earlier streak for sure. Be calm. Stay put. Look up.";
        assert_eq!(analyze_scene_text(two).burst_count, 2);
    }

    #[test]
    fn suspense_keywords_split_dashes_and_match_inflections() {
        let score = |text: &str| analyze_scene_text(text).suspense_keyword_score;
        assert!(score("silence\u{2014}and darkness\u{2014}waiting") > 0.9);
        assert_eq!(score("shadows screamed trembling"), 1.0);
        assert_eq!(score("a calm bright morning walk"), 0.0);
    }

    #[test]
    fn dialogue_shift_uses_paired_quotes_not_lines() {
        let score = |text: &str| analyze_scene_text(text).dialogue_shift_score;
        assert_eq!(
            score("He was 5'6\" tall.\nShe sat.\nThe room was dark."),
            0.0
        );
        assert_eq!(score("\"I am\nstill talking\nhere,\" he said."), 0.0);
        assert_eq!(score("She saw 'one' mark."), 0.0);
        assert_eq!(score("She said \"Hi.\" He replied \"Bye."), 1.0);
        let one_paragraph =
            "\"Hi,\" she said. \"Go,\" he said. \"Why?\" she asked. \"Now,\" he said.";
        assert!(score(one_paragraph) > 0.9);
    }
}
