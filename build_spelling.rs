//! Build-time tables for the spelling check: the dictionary's words in hash buckets, and a
//! trie of the words it may suggest.

use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::Path;

#[path = "src/substrate/word_hash.rs"]
mod word_hash;

/// `words` lists the dictionary one word a line; `frequencies` is the sorted frequency table.
pub fn generate(words: &Path, frequencies: &[(&str, f32)], out_dir: &Path) -> io::Result<()> {
    let words = fs::read_to_string(words)?;
    write_dictionary(&words, out_dir)?;
    let dictionary: HashSet<&str> = words.lines().collect();
    // The frequency table ranks web text, so it also lists common misspellings. Words the
    // dictionary covers must be in it to be suggested.
    let suggestible = |word: &str| {
        word.len() < 3 || !word.bytes().all(|b| b.is_ascii_lowercase()) || dictionary.contains(word)
    };
    let suggestions = frequencies
        .iter()
        .enumerate()
        .filter(|(_, (word, frequency))| *frequency >= 3.0 && suggestible(word))
        .map(|(index, (word, _))| (index as u64, *word));
    write_suggestions(suggestions, out_dir)
}

/// Writes the words grouped by bucket, one per line, and where each bucket starts.
fn write_dictionary(words: &str, out_dir: &Path) -> io::Result<()> {
    let mut buckets = vec![String::new(); word_hash::BUCKETS];
    for word in words.lines() {
        let bucket = &mut buckets[word_hash::bucket(word.as_bytes())];
        bucket.push_str(word);
        bucket.push('\n');
    }
    let mut starts = Vec::new();
    let mut start = 0u32;
    for bucket in &buckets {
        starts.extend(start.to_le_bytes());
        start += bucket.len() as u32;
    }
    starts.extend(start.to_le_bytes());
    fs::write(out_dir.join("spelling_words.txt"), buckets.concat())?;
    fs::write(out_dir.join("spelling_starts.bin"), starts)
}

/// Writes the trie `wordfreq::Node` reads: the longest word's length in characters, then the
/// nodes in depth-first order, so a node's first child follows it. Words arrive sorted.
/// Each node is a `u64`: 21 bits of character, 1 set when it has a child, 20 for its next
/// sibling's position (0 for none) and 22 for its word's index plus one (0 for none).
fn write_suggestions<'a>(
    words: impl Iterator<Item = (u64, &'a str)>,
    out_dir: &Path,
) -> io::Result<()> {
    const HAS_CHILD: u64 = 1 << 21;
    let mut nodes: Vec<u64> = Vec::new();
    let mut path: Vec<(char, usize)> = Vec::new();
    let mut longest = 0u32;
    for (index, word) in words {
        let shared = path
            .iter()
            .zip(word.chars())
            .take_while(|((a, _), b)| a == b)
            .count();
        if let Some(&(_, previous)) = path.get(shared) {
            assert!(nodes.len() < 1 << 20, "too many trie nodes");
            nodes[previous] |= (nodes.len() as u64) << 22;
        }
        path.truncate(shared);
        for character in word.chars().skip(shared) {
            if let Some(&(_, parent)) = path.last() {
                nodes[parent] |= HAS_CHILD;
            }
            path.push((character, nodes.len()));
            nodes.push(u64::from(u32::from(character)));
        }
        let (_, last) = path[path.len() - 1];
        nodes[last] |= (index + 1) << 42;
        longest = longest.max(path.len() as u32);
    }
    let mut bytes = longest.to_le_bytes().to_vec();
    bytes.extend(nodes.iter().flat_map(|node| node.to_le_bytes()));
    fs::write(out_dir.join("spelling_suggestions.bin"), bytes)
}
