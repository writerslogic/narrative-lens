//! Word frequency lookups using a build-time generated sorted table of 50,000 English words.
//! Data derived from the `wordfreq` Python package (Luminoso's Exquisite Corpus), which for
//! English combines Wikipedia, subtitles (OpenSubtitles 2018, SUBTLEX), news (NewsCrawl 2014,
//! GlobalVoices), books (Google Books Ngrams 2012, via the Google Books Ngram Viewer), web text
//! (OSCAR), Twitter and Reddit, as a snapshot through about 2021. The table is CC BY-SA 4.0
//! independently of the code license; credits are in `THIRD_PARTY_NOTICES`.
//! Frequency lookups use binary search with zero runtime initialization cost.
//! Spelling suggestions search a build-time trie of the eligible lexicon.

// Include the generated frequency table (sorted arrays for binary search)
include!(concat!(env!("OUT_DIR"), "/freq_table.rs"));

/// Look up the Zipf frequency of an English word.
/// Returns 0.0 for unknown words.
/// Zipf scale: 7.0+ = "the", 6.0 = "is", 5.0 = "way", 4.0 = "actually", 3.0 = rare
pub fn zipf_frequency(word: &str) -> f32 {
    let lower = word.to_lowercase();
    let (mut low, mut high) = (0, FREQ_VALUES.len());
    while low < high {
        let middle = low + (high - low) / 2;
        match freq_word(middle).cmp(&lower) {
            std::cmp::Ordering::Less => low = middle + 1,
            std::cmp::Ordering::Equal => return FREQ_VALUES[middle],
            std::cmp::Ordering::Greater => high = middle,
        }
    }
    0.0
}

/// The table's words, in order.
fn freq_word(index: usize) -> &'static str {
    &FREQ_TEXT[FREQ_STARTS[index] as usize..FREQ_STARTS[index + 1] as usize]
}

/// The suggestible words as a trie, written by `build_spelling.rs`.
static SUGGESTIONS: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/spelling_suggestions.bin"));
const MAX_DISTANCE: usize = 2;

struct Node {
    character: u32,
    child: Option<usize>,
    sibling: Option<usize>,
    /// Index into the frequency table, when a word ends here.
    word: Option<usize>,
}

struct SpellingIndex {
    nodes: &'static [[u8; 8]],
    max_length: usize,
}

impl SpellingIndex {
    fn new() -> Self {
        let (max_length, nodes) = SUGGESTIONS.split_first_chunk().expect("embedded trie");
        Self {
            nodes: nodes.as_chunks().0,
            max_length: u32::from_le_bytes(*max_length) as usize,
        }
    }

    fn node(&self, at: usize) -> Node {
        let bits = u64::from_le_bytes(self.nodes[at]);
        let field = |from: u32, to: u32| (bits >> from) as usize & ((1 << (to - from)) - 1);
        let (sibling, word) = (field(22, 42), field(42, 64));
        Node {
            character: field(0, 21) as u32,
            child: (field(21, 22) != 0).then_some(at + 1),
            sibling: (sibling != 0).then_some(sibling),
            word: word.checked_sub(1),
        }
    }

    fn search(
        &self,
        mut next: Option<usize>,
        query: &[u32],
        previous: &[usize],
        rows: &mut [Vec<usize>],
        depth: usize,
        matches: &mut Vec<(usize, usize)>,
    ) {
        let Some((current, remaining_rows)) = rows.split_first_mut() else {
            return;
        };
        let lo = depth.saturating_sub(MAX_DISTANCE).max(1);
        let hi = (depth + MAX_DISTANCE).min(query.len());
        while let Some(at) = next {
            let entry = self.node(at);
            current[0] = depth;
            if lo > 1 {
                current[lo - 1] = MAX_DISTANCE + 1;
            }
            if hi < query.len() {
                current[hi + 1] = MAX_DISTANCE + 1;
            }
            let mut minimum = current[0];
            for column in lo..=hi {
                current[column] = (previous[column] + 1)
                    .min(current[column - 1] + 1)
                    .min(previous[column - 1] + usize::from(entry.character != query[column - 1]));
                minimum = minimum.min(current[column]);
            }
            if depth.abs_diff(query.len()) <= MAX_DISTANCE
                && current[query.len()] <= MAX_DISTANCE
                && let Some(word) = entry.word
            {
                matches.push((word, current[query.len()]));
            }
            if minimum <= MAX_DISTANCE {
                self.search(
                    entry.child,
                    query,
                    current,
                    remaining_rows,
                    depth + 1,
                    matches,
                );
            }
            next = entry.sibling;
        }
    }
}

/// Conservative Levenshtein-distance suggestions, ordered by distance, descending
/// frequency, then lexical order. The query is lowercased, like `zipf_frequency`, and
/// candidates retain its first character.
pub fn spelling_suggestions(word: &str, limit: usize) -> Vec<String> {
    filtered_spelling_suggestions(word, limit, |_, _| true)
}

pub(crate) fn filtered_spelling_suggestions(
    word: &str,
    limit: usize,
    accept: impl Fn(&str, f32) -> bool,
) -> Vec<String> {
    if limit == 0 || word.is_empty() {
        return Vec::new();
    }
    let word = word.to_lowercase();
    let word = word.as_str();
    let index = SpellingIndex::new();
    let length = word.chars().count();
    if length > index.max_length + MAX_DISTANCE {
        return Vec::new();
    }
    let query: Vec<u32> = word.chars().map(u32::from).collect();
    let mut first = index.node(0);
    while first.character != query[0] {
        let Some(sibling) = first.sibling else {
            return Vec::new();
        };
        first = index.node(sibling);
    }
    let suffix = &query[1..];
    let previous: Vec<usize> = (0..=suffix.len()).collect();
    let mut rows = vec![
        vec![MAX_DISTANCE + 1; suffix.len() + 1];
        (suffix.len() + MAX_DISTANCE).min(index.max_length.saturating_sub(1))
    ];
    let mut candidates = Vec::new();
    if suffix.len() <= MAX_DISTANCE
        && let Some(word) = first.word
    {
        candidates.push((word, suffix.len()));
    }
    index.search(
        first.child,
        suffix,
        &previous,
        &mut rows,
        1,
        &mut candidates,
    );
    candidates.retain(|&(i, _)| accept(freq_word(i), FREQ_VALUES[i]));
    candidates.sort_by(|&(a, da), &(b, db)| {
        da.cmp(&db)
            .then_with(|| FREQ_VALUES[b].total_cmp(&FREQ_VALUES[a]))
            .then_with(|| a.cmp(&b))
    });
    candidates
        .into_iter()
        .take(limit)
        .map(|(index, _)| freq_word(index).to_string())
        .collect()
}

#[cfg(test)]
fn edit_distance_bounded(a: &str, b: &str, maximum: usize) -> Option<usize> {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    if a.len().abs_diff(b.len()) > maximum {
        return None;
    }
    let mut previous: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.iter().enumerate() {
        let mut current = vec![i + 1; b.len() + 1];
        let mut row_min = current[0];
        for (j, cb) in b.iter().enumerate() {
            current[j + 1] = (previous[j + 1] + 1)
                .min(current[j] + 1)
                .min(previous[j] + usize::from(ca != cb));
            row_min = row_min.min(current[j + 1]);
        }
        if row_min > maximum {
            return None;
        }
        previous = current;
    }
    (previous[b.len()] <= maximum).then_some(previous[b.len()])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn freq_words() -> Vec<&'static str> {
        (0..FREQ_VALUES.len()).map(freq_word).collect()
    }

    fn suggestible(word: &str) -> bool {
        word.len() < 3
            || !word.bytes().all(|b| b.is_ascii_lowercase())
            || crate::substrate::dictionary::contains(word)
    }

    fn reference_suggestions(word: &str) -> Vec<String> {
        let word = word.to_lowercase();
        let word = word.as_str();
        let first = word.chars().next();
        let length = word.chars().count();
        let mut matches: Vec<_> = freq_words()
            .iter()
            .zip(FREQ_VALUES)
            .filter_map(|(&candidate, &frequency)| {
                if candidate.chars().next() != first
                    || candidate.chars().count().abs_diff(length) > MAX_DISTANCE
                    || frequency < 3.0
                    || !suggestible(candidate)
                {
                    return None;
                }
                edit_distance_bounded(word, candidate, MAX_DISTANCE)
                    .map(|distance| (candidate, distance, frequency))
            })
            .collect();
        matches.sort_by(|a, b| {
            a.1.cmp(&b.1)
                .then_with(|| b.2.total_cmp(&a.2))
                .then_with(|| a.0.cmp(b.0))
        });
        matches
            .into_iter()
            .map(|(word, _, _)| word.into())
            .collect()
    }

    #[test]
    fn component_performance_spelling_matches_scan_at_boundaries_and_ties() {
        let queries = [
            "teh",
            "recieve",
            "seperate",
            "acommodate",
            "definately",
            "occurence",
            "thier",
            "ca",
            "a",
            "café",
            "résumé",
            "éé",
            "The",
            "zzzzzzzzzzzzzzzzzz",
        ];
        let mut saw_frequency_tie = false;
        for query in queries {
            let expected = reference_suggestions(query);
            for limit in [0, 1, 3, usize::MAX] {
                assert_eq!(
                    spelling_suggestions(query, limit),
                    expected.iter().take(limit).cloned().collect::<Vec<_>>(),
                    "{query:?}, limit {limit}"
                );
            }
            let query = query.to_lowercase();
            for pair in expected.windows(2) {
                let a = edit_distance_bounded(&query, &pair[0], MAX_DISTANCE).unwrap();
                let b = edit_distance_bounded(&query, &pair[1], MAX_DISTANCE).unwrap();
                if a == b && zipf_frequency(&pair[0]) == zipf_frequency(&pair[1]) {
                    saw_frequency_tie = true;
                    assert!(pair[0] < pair[1]);
                }
            }
        }
        assert!(saw_frequency_tie);
        assert_eq!(edit_distance_bounded("cat", "cats", 2), Some(1));
        assert_eq!(edit_distance_bounded("cat", "catss", 2), Some(2));
        assert_eq!(edit_distance_bounded("cat", "catsss", 2), None);
        assert_eq!(edit_distance_bounded("teh", "the", 2), Some(2));
        assert!(spelling_suggestions("", 3).is_empty());
    }

    #[test]
    fn component_performance_spelling_matches_scan_for_dictionary_mutations() {
        for word in freq_words()
            .iter()
            .step_by(997)
            .filter(|w| w.len() >= 4)
            .take(20)
        {
            let chars: Vec<_> = word.chars().collect();
            let middle = chars.len() / 2;
            for operation in 0..4 {
                let mut mutated = chars.clone();
                match operation {
                    0 => {
                        mutated.remove(middle);
                    }
                    1 => mutated.insert(middle, 'q'),
                    2 => mutated[middle] = 'q',
                    _ => mutated.swap(middle - 1, middle),
                }
                let query: String = mutated.iter().collect();
                assert_eq!(
                    spelling_suggestions(&query, usize::MAX),
                    reference_suggestions(&query),
                    "{query:?}"
                );
            }
        }
        let longest = freq_words()
            .into_iter()
            .zip(FREQ_VALUES)
            .filter(|(word, frequency)| **frequency >= 3.0 && suggestible(word))
            .max_by_key(|(word, _)| word.chars().count())
            .unwrap()
            .0;
        for added in 1..=3 {
            let query = format!("{longest}{}", "q".repeat(added));
            assert_eq!(
                spelling_suggestions(&query, usize::MAX),
                reference_suggestions(&query)
            );
        }
    }

    #[test]
    fn spelling_suggestions_ignore_query_case() {
        let lower = spelling_suggestions("teh", 3);
        assert!(!lower.is_empty());
        assert_eq!(spelling_suggestions("Teh", 3), lower);
        assert_eq!(spelling_suggestions("TEH", 3), lower);
    }

    #[test]
    fn table_is_complete_and_strictly_sorted() {
        let words = freq_words();
        assert!(words.len() >= 49_000, "{}", words.len());
        assert_eq!(words.len() + 1, FREQ_STARTS.len());
        assert_eq!(words.concat(), FREQ_TEXT);
        assert!(words.windows(2).all(|pair| pair[0] < pair[1]));
        assert!(zipf_frequency("the") > 7.0);
    }

    #[test]
    fn test_common_word() {
        let z = zipf_frequency("the");
        assert!(z > 7.0, "Expected 'the' > 7.0, got {z}");
    }

    #[test]
    fn test_medium_word() {
        let z = zipf_frequency("beautiful");
        assert!(z > 4.0, "Expected 'beautiful' > 4.0, got {z}");
    }

    #[test]
    fn test_unknown_word() {
        assert_eq!(zipf_frequency("xyzzynonword"), 0.0);
    }

    #[test]
    fn test_case_insensitive() {
        assert_eq!(zipf_frequency("The"), zipf_frequency("the"));
    }
}
