//! Shared utility functions for narrative-lens analysis modules.
//!
//! This is the **canonical home** for math, statistics, similarity, and small
//! iterator/collection helpers. Before writing an inline `min`/`max`/clamp,
//! mean, normalization, or similarity computation in an analyzer, use one of
//! these. If the helper you need is missing, add it here rather than locally, so
//! it is shared and tested once.
//!
//! Canonical homes (do not duplicate across modules):
//! - numeric / statistics / similarity / selection -> this module (`utils`)
//! - word/sentence tokenizing, syllables, counting, normalization -> `text`
//! - higher-level linguistic ops (tf-idf, stylometry, NER) -> `nlp`
//! - small shared data types -> `common_types`

// ===========================================================================
// Math helpers
// ===========================================================================

/// Round a float to 1 decimal place.
#[inline]
pub fn round1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

/// Round a float to 2 decimal places.
#[inline]
pub fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

/// Round a float to 3 decimal places.
#[inline]
pub fn round3(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0
}

/// Round a float to 4 decimal places.
#[inline]
pub fn round4(v: f64) -> f64 {
    (v * 10000.0).round() / 10000.0
}

/// Safe division that returns 0.0 when the denominator is zero.
#[inline]
pub fn safe_div(num: f64, den: f64) -> f64 {
    if den == 0.0 { 0.0 } else { num / den }
}

// ===========================================================================
// Statistics
// ===========================================================================

/// Arithmetic mean. Returns 0.0 for empty slices.
pub fn mean(values: &[f64]) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    values.iter().sum::<f64>() / values.len() as f64
}

/// Population standard deviation. Returns 0.0 for empty slices.
pub fn std_dev(values: &[f64]) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    let m = mean(values);
    (values.iter().map(|v| (v - m).powi(2)).sum::<f64>() / values.len() as f64).sqrt()
}

// ===========================================================================
// Similarity / distance
// ===========================================================================

/// Cosine similarity between two f64 slices. Returns 0.0 for empty or mismatched inputs.
pub fn cosine_similarity(a: &[f64], b: &[f64]) -> f64 {
    if a.is_empty() || a.len() != b.len() {
        return 0.0;
    }
    let mut dot = 0.0_f64;
    let mut norm_a = 0.0_f64;
    let mut norm_b = 0.0_f64;
    for (x, y) in a.iter().zip(b.iter()) {
        dot += x * y;
        norm_a += x * x;
        norm_b += y * y;
    }
    let denom = norm_a.sqrt() * norm_b.sqrt();
    if denom == 0.0 { 0.0 } else { dot / denom }
}

/// Euclidean distance between two f64 slices. Returns 0.0 for empty or mismatched inputs.
pub fn euclidean_distance(a: &[f64], b: &[f64]) -> f64 {
    if a.is_empty() || a.len() != b.len() {
        return 0.0;
    }
    a.iter()
        .zip(b.iter())
        .map(|(x, y)| (x - y).powi(2))
        .sum::<f64>()
        .sqrt()
}

// ===========================================================================
// Text processing
// ===========================================================================

/// Path- and id-safe slug from arbitrary text: ASCII alphanumerics lowercased,
/// every other run collapsed to a single `-`, trimmed. Falls back to a stable
/// non-empty default so the result is always a usable identifier.
pub fn slug(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut prev_dash = false;
    for c in text.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash {
            out.push('-');
            prev_dash = true;
        }
    }
    let trimmed = out.trim_matches('-');
    if trimmed.is_empty() {
        "untitled".to_string()
    } else {
        trimmed.to_string()
    }
}

/// Abbreviation-aware sentence segmentation returning trimmed `(start, end)`
/// byte ranges into `text`. The single robust sentence boundary primitive:
/// owned/slice splitters, counting, and start-position lookups all build on it,
/// so nothing re-rolls the fragile `[.!?]\s+` regex (which breaks on "Dr.",
/// "3.14", "U.S.A.", ellipses).
pub fn sentence_spans(text: &str) -> Vec<(usize, usize)> {
    let mut spans = Vec::new();
    let mut start = 0;
    let mut chars = text.char_indices().peekable();
    while let Some((position, ch)) = chars.next() {
        if !is_sentence_terminator(ch) {
            continue;
        }
        let mut end = position + ch.len_utf8();
        let mut unspaced_terminator = is_unspaced_terminator(ch);
        let mut asks_or_exclaims = matches!(ch, '!' | '?' | '\u{FF01}' | '\u{FF1F}');
        while let Some(&(next, punctuation)) = chars.peek() {
            if !is_sentence_terminator(punctuation) {
                break;
            }
            unspaced_terminator |= is_unspaced_terminator(punctuation);
            asks_or_exclaims |= matches!(punctuation, '!' | '?' | '\u{FF01}' | '\u{FF1F}');
            end = next + punctuation.len_utf8();
            chars.next();
        }
        // A lone dot followed by a non-space, non-closer cannot end a sentence
        // either way, so the abbreviation scan is only needed when it could.
        if ch == '.'
            && end == position + 1
            && chars.peek().is_none_or(|&(_, next)| {
                next.is_whitespace()
                    || matches!(next, '\"' | '\'' | '\u{2019}' | '\u{201d}' | ')' | ']')
            })
            && is_abbreviation_before(text, position)
        {
            continue;
        }
        let mut closed_quote = false;
        while let Some(&(next, closing)) = chars.peek() {
            if !matches!(
                closing,
                '\"' | '\''
                    | '\u{2019}'
                    | '\u{201d}'
                    | ')'
                    | ']'
                    | '\u{300D}'
                    | '\u{300F}'
                    | '\u{FF09}'
            ) {
                break;
            }
            closed_quote |= !matches!(closing, ')' | ']' | '\u{FF09}');
            end = next + closing.len_utf8();
            chars.next();
        }
        // `"Where is she?" he asked.` is one sentence: a lowercase word after a
        // closed question or exclamation continues the speech tag.
        if closed_quote && asks_or_exclaims && lowercase_follows(text, end) {
            continue;
        }
        if unspaced_terminator || chars.peek().is_none_or(|(_, next)| next.is_whitespace()) {
            if let Some(span) = trimmed_span(text, start, end) {
                spans.push(span);
            }
            while let Some(&(next, whitespace)) = chars.peek() {
                if !whitespace.is_whitespace() {
                    break;
                }
                end = next + whitespace.len_utf8();
                chars.next();
            }
            start = end;
        }
    }
    if let Some(span) = trimmed_span(text, start, text.len()) {
        spans.push(span);
    }
    spans
}

fn is_sentence_terminator(ch: char) -> bool {
    matches!(
        ch,
        '.' | '!' | '?' | '\u{2026}' | '\u{0964}' | '\u{061F}' | '\u{06D4}'
    ) || is_unspaced_terminator(ch)
}

/// Terminators of scripts written without spaces between sentences.
fn is_unspaced_terminator(ch: char) -> bool {
    matches!(ch, '\u{3002}' | '\u{FF01}' | '\u{FF1F}' | '\u{FF0E}')
}

/// Whether the first non-space character at or after `from` is lowercase.
fn lowercase_follows(text: &str, from: usize) -> bool {
    text[from..]
        .chars()
        .find(|c| !c.is_whitespace())
        .is_some_and(char::is_lowercase)
}

/// Trim leading/trailing whitespace from `text[start..end]` and return the
/// resulting byte range, or `None` if it is empty after trimming.
fn trimmed_span(text: &str, start: usize, end: usize) -> Option<(usize, usize)> {
    let seg = &text[start..end];
    let lead = seg.len() - seg.trim_start().len();
    let trail = seg.len() - seg.trim_end().len();
    let s = start + lead;
    let e = end - trail;
    if s < e { Some((s, e)) } else { None }
}

/// Whether `ch` belongs to a script written without spaces between words, where
/// a regex `\b` never separates a name from the running text around it.
pub(crate) fn is_unspaced_script(ch: char) -> bool {
    matches!(u32::from(ch),
        0x0E00..=0x0EFF | 0x1000..=0x109F | 0x1780..=0x17FF | 0x3040..=0x30FF | 0x3400..=0x4DBF
        | 0x4E00..=0x9FFF | 0xAC00..=0xD7AF | 0xF900..=0xFAFF | 0xFF66..=0xFF9F | 0x20000..=0x2FA1F)
}

/// Regex that finds `name` as a whole word. A `\b` is applied only on sides
/// where the name edge is a word character of a spaced script, so "Smith Jr."
/// (edge `.`) and "李雷" (running CJK text) still match.
pub fn whole_name_pattern(name: &str) -> String {
    let edge = |ch: Option<char>| {
        if ch.is_some_and(|c| (c.is_alphanumeric() || c == '_') && !is_unspaced_script(c)) {
            r"\b"
        } else {
            ""
        }
    };
    format!(
        "{}{}{}",
        edge(name.chars().next()),
        regex::escape(name),
        edge(name.chars().next_back())
    )
}

/// Whether a case-insensitive hit of a capitalised cast name is really a common
/// word: the name starts with an uppercase letter but the text surface starts
/// with a lowercase one ("will", "mark" for characters Will and Mark).
pub fn lowercase_common_word_hit(name: &str, surface: &str) -> bool {
    let first = |text: &str| text.chars().find(|c| c.is_alphabetic());
    first(name).is_some_and(char::is_uppercase) && first(surface).is_some_and(char::is_lowercase)
}

/// Whether `word` is an honorific or title that precedes a personal name
/// without being part of any name (`Mrs.`, `Sir`, `Colonel`). Case-insensitive;
/// a trailing period is ignored.
pub fn is_honorific(word: &str) -> bool {
    const HONORIFICS: &[&str] = &[
        "mr",
        "mrs",
        "miss",
        "ms",
        "mme",
        "mlle",
        "dr",
        "sir",
        "lady",
        "lord",
        "madam",
        "madame",
        "monsieur",
        "colonel",
        "captain",
        "major",
        "general",
        "sergeant",
        "professor",
        "aunt",
        "uncle",
        "king",
        "queen",
        "prince",
        "princess",
        "judge",
        "reverend",
        "rev",
        "st",
        "saint",
    ];
    HONORIFICS.contains(&word.trim_end_matches('.').to_lowercase().as_str())
}

/// Check if the character before position `dot_pos` ends a common abbreviation.
fn is_abbreviation_before(text: &str, dot_pos: usize) -> bool {
    const MAX_ABBREVIATION_BYTES: usize = 6;
    static ABBREVIATIONS: &[&str] = &[
        "Mr", "Mrs", "Ms", "Dr", "Prof", "Sr", "Jr", "St", "Ave", "Blvd", "vs", "etc", "approx",
        "dept", "est", "vol", "Gen", "Gov", "Sgt", "Cpl", "Pvt", "Lt", "Col", "Capt", "Maj", "Rev",
        "Hon", "Inc", "Ltd", "Corp", "Vol", "e.g", "i.e", "a.m", "p.m", "U.S.A", "U.S", "U.K",
    ];
    // Find the word immediately before the dot. `rfind` returns the *start*
    // byte of the delimiter char, so advance to the next char boundary rather
    // than a raw +1 — multibyte whitespace (e.g. NEL `\u{85}` from Windows-1252
    // text, non-breaking spaces) would otherwise leave `word_start` inside a
    // character and panic on the slice below.
    // The longest abbreviation ("approx") is 6 bytes, so a word that fills this window
    // without hitting a delimiter is too long to match.
    let mut window = dot_pos.saturating_sub(MAX_ABBREVIATION_BYTES + 1);
    while !text.is_char_boundary(window) {
        window -= 1;
    }
    let before = &text[window..dot_pos];
    let word_start = before
        .rfind(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '(' | '['))
        .map(|p| crate::substrate::text::ceil_char_boundary(before, p + 1))
        .unwrap_or(0);
    let word = &before[word_start..];
    // A lone capital before a dot is an initial ("J. R. Tolkien") when a capitalised
    // word follows; "I" stays a sentence-final pronoun.
    if word.len() == 1
        && word.as_bytes()[0].is_ascii_uppercase()
        && word != "I"
        && text[dot_pos + 1..]
            .trim_start()
            .chars()
            .next()
            .is_some_and(char::is_uppercase)
    {
        return true;
    }
    let sentence_final_abbreviation = ["a.m", "p.m", "U.S", "U.K", "U.S.A"]
        .iter()
        .any(|abbreviation| word.eq_ignore_ascii_case(abbreviation));
    if sentence_final_abbreviation
        && text[dot_pos + 1..]
            .trim_start()
            .chars()
            .next()
            .is_some_and(char::is_uppercase)
    {
        return false;
    }
    ABBREVIATIONS
        .iter()
        .any(|abbreviation| word.eq_ignore_ascii_case(abbreviation))
}

// ===========================================================================
// Classification
// ===========================================================================

/// Classify a score against descending thresholds.
///
/// # Contract
/// `thresholds` MUST be sorted by threshold value from highest to lowest
/// (non-strictly descending). The function scans front-to-back and returns the
/// label of the FIRST entry whose threshold the score meets (`score >=
/// threshold`), so an unsorted list silently returns the wrong bucket. That
/// misuse panics via `debug_assert!` in debug/test builds; in release builds the
/// scan still runs (the assert is compiled out) and yields whatever the
/// first-match-wins traversal produces over the given order.
///
/// Returns the label of the first threshold the score meets, or `fallback` when
/// it meets none.
///
/// Example:
/// ```
/// use narrative_lens::substrate::utils::classify_descending;
/// let level = classify_descending(0.6, &[(0.7, "high"), (0.4, "medium")], "low");
/// assert_eq!(level, "medium");
/// ```
pub fn classify_descending<'a>(
    score: f64,
    thresholds: &[(f64, &'a str)],
    fallback: &'a str,
) -> &'a str {
    debug_assert!(
        thresholds.windows(2).all(|w| w[0].0 >= w[1].0),
        "classify_descending: thresholds must be sorted from highest to lowest; got {:?}",
        thresholds.iter().map(|&(t, _)| t).collect::<Vec<_>>()
    );
    for &(threshold, label) in thresholds {
        if score >= threshold {
            return label;
        }
    }
    fallback
}

// ===========================================================================
// Normalization & interpolation
// ===========================================================================

/// Rescale `v` from [lo, hi] into [0.0, 1.0], clamped. Returns 0.0 if hi <= lo.
#[inline]
pub fn normalize(v: f64, lo: f64, hi: f64) -> f64 {
    if hi <= lo {
        return 0.0;
    }
    ((v - lo) / (hi - lo)).clamp(0.0, 1.0)
}

pub(crate) fn count_ratio(count: usize, total: usize) -> Option<f64> {
    if total == 0 {
        return None;
    }
    Some(count as f64 / total as f64)
}

#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnalysisAvailability {
    Complete,
    Partial,
    #[default]
    Unavailable,
}

// ===========================================================================
// Tests
// ===========================================================================

#[cfg(test)]
mod tests {
    use super::*;

    /// Pre-optimization segmentation: unbounded backward word scan on every lone dot.
    fn reference_sentence_spans(text: &str) -> Vec<(usize, usize)> {
        fn abbreviation(text: &str, dot_pos: usize) -> bool {
            let before = &text[..dot_pos];
            let word_start = before
                .rfind(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '(' | '['))
                .map(|p| crate::substrate::text::ceil_char_boundary(before, p + 1))
                .unwrap_or(0);
            let word = &before[word_start..];
            if word.len() == 1
                && word.as_bytes()[0].is_ascii_uppercase()
                && word != "I"
                && text[dot_pos + 1..]
                    .trim_start()
                    .chars()
                    .next()
                    .is_some_and(char::is_uppercase)
            {
                return true;
            }
            let list = [
                "Mr", "Mrs", "Ms", "Dr", "Prof", "Sr", "Jr", "St", "Ave", "Blvd", "vs", "etc",
                "approx", "dept", "est", "vol", "Gen", "Gov", "Sgt", "Cpl", "Pvt", "Lt", "Col",
                "Capt", "Maj", "Rev", "Hon", "Inc", "Ltd", "Corp", "Vol", "e.g", "i.e", "a.m",
                "p.m", "U.S.A", "U.S", "U.K",
            ];
            if ["a.m", "p.m", "U.S", "U.K", "U.S.A"]
                .iter()
                .any(|a| word.eq_ignore_ascii_case(a))
                && text[dot_pos + 1..]
                    .trim_start()
                    .chars()
                    .next()
                    .is_some_and(char::is_uppercase)
            {
                return false;
            }
            list.iter().any(|a| word.eq_ignore_ascii_case(a))
        }
        let mut spans = Vec::new();
        let mut start = 0;
        let mut chars = text.char_indices().peekable();
        while let Some((position, ch)) = chars.next() {
            if !matches!(ch, '.' | '!' | '?' | '\u{2026}') {
                continue;
            }
            let mut end = position + ch.len_utf8();
            while let Some(&(next, p)) = chars.peek() {
                if !matches!(p, '.' | '!' | '?' | '\u{2026}') {
                    break;
                }
                end = next + p.len_utf8();
                chars.next();
            }
            if ch == '.' && end == position + 1 && abbreviation(text, position) {
                continue;
            }
            let mut closed_quote = false;
            while let Some(&(next, c)) = chars.peek() {
                if !matches!(c, '\"' | '\'' | '\u{2019}' | '\u{201d}' | ')' | ']') {
                    break;
                }
                closed_quote |= !matches!(c, ')' | ']');
                end = next + c.len_utf8();
                chars.next();
            }
            let asks_or_exclaims = text[position..end].contains(['!', '?']);
            if closed_quote
                && asks_or_exclaims
                && text[end..]
                    .chars()
                    .find(|c| !c.is_whitespace())
                    .is_some_and(char::is_lowercase)
            {
                continue;
            }
            if chars.peek().is_none_or(|(_, next)| next.is_whitespace()) {
                if let Some(span) = trimmed_span(text, start, end) {
                    spans.push(span);
                }
                while let Some(&(next, w)) = chars.peek() {
                    if !w.is_whitespace() {
                        break;
                    }
                    end = next + w.len_utf8();
                    chars.next();
                }
                start = end;
            }
        }
        if let Some(span) = trimmed_span(text, start, text.len()) {
            spans.push(span);
        }
        spans
    }

    #[test]
    fn sentence_spans_match_unbounded_reference_on_dense_dot_text() {
        let atoms = [
            ".", "a", "Dr", "U", "S", "e", "g", "i", "p", "m", "\"", ")", "'", " ", "\u{85}", "é",
            "\u{2019}", "!", "etc", "Mr", "\n", "Zoë", "approx", "x", "1",
        ];
        let mut state = 0x2545_F491_4F6C_DD1Du64;
        let mut rng = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        for _ in 0..4000 {
            let len = 1 + (rng() % 40) as usize;
            let text: String = (0..len)
                .map(|_| atoms[(rng() % atoms.len() as u64) as usize])
                .collect();
            assert_eq!(
                sentence_spans(&text),
                reference_sentence_spans(&text),
                "{text:?}"
            );
        }
        for text in ["a.".repeat(50), "abcdefgh.".repeat(20), "U.S.A.".repeat(20)] {
            assert_eq!(sentence_spans(&text), reference_sentence_spans(&text));
        }
    }

    #[test]
    #[ignore = "timing: run with --ignored --nocapture"]
    fn sentence_spans_whitespace_free_text_stays_linear() {
        let text = "a.".repeat(250_000);
        let start = std::time::Instant::now();
        let spans = sentence_spans(&text);
        let elapsed = start.elapsed();
        eprintln!("sentence_spans worst case: {elapsed:?}");
        assert_eq!(spans.len(), 1);
        assert!(elapsed < std::time::Duration::from_secs(5), "{elapsed:?}");
    }

    #[test]
    fn test_sentence_spans_multibyte_whitespace_before_period() {
        // Regression: NEL (`\u{85}`, a 2-byte Windows-1252 control) immediately
        // before an abbreviation made the word-boundary scan slice inside the
        // character and panic, blocking real manuscripts from loading.
        let text = "See the list.\u{85}Dr. Smith arrived. The end.";
        let spans = sentence_spans(text);
        assert!(!spans.is_empty());
        assert!(
            spans
                .iter()
                .any(|&(s, e)| text[s..e].contains("Dr. Smith arrived"))
        );
    }

    #[test]
    fn test_sentence_spans_keep_a_speech_tag_with_its_quote() {
        let text = "\"Where is she?\" he asked. \"Gone!\" she said. \"Stay.\" Then he left.";
        let spans: Vec<&str> = sentence_spans(text)
            .iter()
            .map(|&(a, b)| &text[a..b])
            .collect();
        assert_eq!(
            spans,
            vec![
                "\"Where is she?\" he asked.",
                "\"Gone!\" she said.",
                "\"Stay.\"",
                "Then he left."
            ]
        );
    }

    #[test]
    fn test_sentence_spans_initials_and_parenthesised_abbreviations() {
        let text = "J. R. Ward wrote it. (Mr. Hale agreed.) I left. I. Then home.";
        let spans: Vec<&str> = sentence_spans(text)
            .iter()
            .map(|&(a, b)| &text[a..b])
            .collect();
        assert_eq!(spans[0], "J. R. Ward wrote it.");
        assert_eq!(spans[1], "(Mr. Hale agreed.)");
        assert_eq!(spans[2], "I left.");
    }

    #[test]
    fn test_sentence_spans_split_unspaced_and_non_latin_terminators() {
        let text = "\u{4ECA}\u{65E5}\u{306F}\u{96E8}\u{3067}\u{3059}\u{3002}\u{660E}\u{65E5}\u{306F}\u{6674}\u{308C}\u{307E}\u{3059}\u{3002}";
        assert_eq!(sentence_spans(text).len(), 2);
        assert_eq!(
            sentence_spans(
                "\u{0645}\u{0627}\u{0630}\u{0627}\u{061F} \u{0646}\u{0639}\u{0645}\u{06D4}"
            )
            .len(),
            2
        );
    }

    #[test]
    fn test_sentence_spans_basic_and_abbreviation() {
        let text = "Hello world. How are you? I'm fine!";
        let spans = sentence_spans(text);
        assert_eq!(spans.len(), 3);
        assert_eq!(&text[spans[0].0..spans[0].1], "Hello world.");
        assert_eq!(&text[spans[1].0..spans[1].1], "How are you?");
        assert_eq!(
            sentence_spans("Mr. Smith went home. He was tired.").len(),
            2
        );
    }

    #[test]
    fn test_slug() {
        assert_eq!(slug("My Novel"), "my-novel");
        assert_eq!(slug("  A B  C "), "a-b-c");
        assert_eq!(slug("Café/Bar #1"), "caf-bar-1");
        assert_eq!(slug("***"), "untitled");
    }

    #[test]
    fn test_normalize() {
        assert_eq!(normalize(5.0, 0.0, 10.0), 0.5);
        assert_eq!(normalize(20.0, 0.0, 10.0), 1.0);
        assert_eq!(normalize(5.0, 5.0, 5.0), 0.0);
    }

    #[test]
    fn test_round2() {
        assert_eq!(round2(0.12345), 0.12);
        assert_eq!(round2(0.999), 1.0);
        assert_eq!(round2(0.005), 0.01);
    }

    #[test]
    fn test_round4() {
        assert_eq!(round4(0.123456), 0.1235);
    }

    #[test]
    fn test_safe_div() {
        assert_eq!(safe_div(10.0, 2.0), 5.0);
        assert_eq!(safe_div(10.0, 0.0), 0.0);
    }

    #[test]
    fn test_mean() {
        assert_eq!(mean(&[1.0, 2.0, 3.0]), 2.0);
        assert_eq!(mean(&[]), 0.0);
    }

    #[test]
    fn test_std_dev() {
        let sd = std_dev(&[2.0, 4.0, 4.0, 4.0, 5.0, 5.0, 7.0, 9.0]);
        assert!((sd - 2.0).abs() < 0.01);
        assert_eq!(std_dev(&[]), 0.0);
        assert_eq!(std_dev(&[5.0, 5.0, 5.0]), 0.0);
    }

    #[test]
    fn test_cosine_similarity() {
        assert_eq!(cosine_similarity(&[], &[]), 0.0);
        let sim = cosine_similarity(&[1.0, 0.0], &[1.0, 0.0]);
        assert!((sim - 1.0).abs() < 1e-10);
        let sim2 = cosine_similarity(&[1.0, 0.0], &[0.0, 1.0]);
        assert!(sim2.abs() < 1e-10);
    }

    #[test]
    fn test_euclidean_distance() {
        let d = euclidean_distance(&[0.0, 0.0], &[3.0, 4.0]);
        assert!((d - 5.0).abs() < 1e-10);
    }

    #[test]
    fn test_classify_descending() {
        assert_eq!(
            classify_descending(0.8, &[(0.7, "high"), (0.4, "medium")], "low"),
            "high"
        );
        assert_eq!(
            classify_descending(0.5, &[(0.7, "high"), (0.4, "medium")], "low"),
            "medium"
        );
        assert_eq!(
            classify_descending(0.2, &[(0.7, "high"), (0.4, "medium")], "low"),
            "low"
        );
    }

    #[test]
    #[cfg(debug_assertions)]
    #[should_panic(expected = "highest to lowest")]
    fn test_classify_descending_unsorted_panics_in_debug() {
        let _ = classify_descending(0.5, &[(0.4, "medium"), (0.7, "high")], "low");
    }
}
