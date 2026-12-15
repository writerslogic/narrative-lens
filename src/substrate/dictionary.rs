//! English word list for the spelling check: SCOWL size 70 with American, British and
//! Canadian spellings and their common variants. Source, command and licence are in
//! `THIRD_PARTY_NOTICES`.

use super::word_hash::bucket;

/// Lowercase ASCII words of three or more letters, one per line, grouped by [`bucket`].
static WORDS: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/spelling_words.txt"));
/// Where each bucket starts in `WORDS`, then its length: little-endian `u32`s.
static STARTS: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/spelling_starts.bin"));

/// True when `word`, already lowercase, is an accepted English spelling.
pub(crate) fn contains(word: &str) -> bool {
    let word = word.as_bytes();
    let (starts, _) = STARTS.as_chunks::<4>();
    let at = bucket(word);
    let [start, end] = [starts[at], starts[at + 1]].map(|s| u32::from_le_bytes(s) as usize);
    !word.is_empty() && WORDS[start..end].split(|&b| b == b'\n').any(|w| w == word)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_every_listed_word_and_nothing_between_them() {
        let words = include_str!("spelling_words.txt")
            .lines()
            .collect::<Vec<_>>();
        assert!(words.len() > 140_000, "{}", words.len());
        assert!(words.windows(2).all(|pair| pair[0] < pair[1]));
        for word in &words {
            assert!(word.len() >= 3 && word.bytes().all(|b| b.is_ascii_lowercase()));
            assert!(contains(word), "{word}");
            assert!(!contains(&format!("{word}\n")));
        }
        for absent in ["", "a", "aa", "\n", "zzzzzz", "recieved", "Murmured"] {
            assert!(!contains(absent), "{absent:?}");
        }
    }
}
