//! Places the spelling dictionary's words in buckets. Shared with `build.rs`, which writes them.

/// Four or five words a bucket.
pub const BUCKETS: usize = 1 << 15;

pub fn bucket(word: &[u8]) -> usize {
    let hash = word.iter().fold(0xcbf2_9ce4_8422_2325u64, |hash, &byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3)
    });
    (hash >> 32) as usize % BUCKETS
}
