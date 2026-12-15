//! English word list for the spelling check: SCOWL size 70 with American, British and
//! Canadian spellings and their common variants. Source, command and licence are in
//! `THIRD_PARTY_NOTICES`.

/// Sorted, lowercase ASCII words of three or more letters, one per line.
static WORDS: &str = include_str!("spelling_words.txt");

/// True when `word`, already lowercase, is an accepted English spelling.
pub(crate) fn contains(word: &str) -> bool {
    let bytes = WORDS.as_bytes();
    let (mut low, mut high) = (0, bytes.len());
    while low < high {
        let middle = low + (high - low) / 2;
        let start = bytes[low..middle]
            .iter()
            .rposition(|&b| b == b'\n')
            .map_or(low, |i| low + i + 1);
        let end = bytes[middle..]
            .iter()
            .position(|&b| b == b'\n')
            .map_or(bytes.len(), |i| middle + i);
        match bytes[start..end].cmp(word.as_bytes()) {
            std::cmp::Ordering::Equal => return true,
            std::cmp::Ordering::Less => low = end + 1,
            std::cmp::Ordering::Greater => high = start,
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_every_listed_word_and_nothing_between_them() {
        let words = WORDS.lines().collect::<Vec<_>>();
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
