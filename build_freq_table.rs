//! Build-time generation of the sorted word-frequency table (`freq_table.rs`).
//! Shared by `build.rs` and `tests/build_freq_table.rs`.

use std::fs;
use std::io::Write;
use std::path::Path;

/// The embedded lexicon has 50,000 entries; fewer means a truncated or wrong file.
pub const EXPECTED_MIN_ENTRIES: usize = 50_000;

/// Reads `word<TAB>zipf` lines, writes the sorted table to `dest`, and returns the entry count.
/// Fails on an unreadable file, a malformed line, a duplicate key, or too few entries.
pub fn generate(freq_path: &Path, dest: &Path, min_entries: usize) -> Result<usize, String> {
    let text = read(freq_path)?;
    let entries = entries(&text, freq_path, min_entries)?;
    write(&entries, dest)?;
    Ok(entries.len())
}

pub fn read(freq_path: &Path) -> Result<String, String> {
    fs::read_to_string(freq_path).map_err(|e| format!("cannot read {}: {e}", freq_path.display()))
}

/// The table's words, sorted, with their frequencies.
pub fn entries<'a>(
    text: &'a str,
    freq_path: &Path,
    min_entries: usize,
) -> Result<Vec<(&'a str, f32)>, String> {
    let mut entries: Vec<(&str, f32)> = Vec::new();
    for (number, line) in text.lines().enumerate() {
        let number = number + 1;
        let (word, freq) = line.split_once('\t').ok_or_else(|| {
            format!(
                "{}:{number}: expected word<TAB>frequency",
                freq_path.display()
            )
        })?;
        let freq: f32 = freq.parse().map_err(|_| {
            format!(
                "{}:{number}: invalid frequency {freq:?}",
                freq_path.display()
            )
        })?;
        if word.is_empty() || !freq.is_finite() || freq <= 0.0 {
            return Err(format!(
                "{}:{number}: empty word or non-positive frequency",
                freq_path.display()
            ));
        }
        entries.push((word, freq));
    }
    if entries.len() < min_entries {
        return Err(format!(
            "{} has {} entries, expected at least {min_entries}",
            freq_path.display(),
            entries.len()
        ));
    }
    entries.sort_by(|a, b| a.0.cmp(b.0));
    if let Some(pair) = entries.windows(2).find(|pair| pair[0].0 == pair[1].0) {
        return Err(format!(
            "{} has duplicate key {:?}",
            freq_path.display(),
            pair[0].0
        ));
    }
    Ok(entries)
}

fn write(entries: &[(&str, f32)], dest: &Path) -> Result<(), String> {
    let io = |e: std::io::Error| format!("cannot write {}: {e}", dest.display());
    let mut out = std::io::BufWriter::new(fs::File::create(dest).map_err(io)?);
    // One string and the offsets into it: a table of `&str` would need a load-time
    // relocation for every word.
    let text: String = entries.iter().map(|(word, _)| *word).collect();
    writeln!(out, "static FREQ_TEXT: &str = {text:?};").map_err(io)?;
    writeln!(out, "static FREQ_STARTS: &[u32] = &[\n    0,").map_err(io)?;
    let mut end = 0;
    for (word, _) in entries {
        end += word.len();
        writeln!(out, "    {end},").map_err(io)?;
    }
    writeln!(out, "];").map_err(io)?;
    writeln!(out, "#[allow(clippy::approx_constant)]").map_err(io)?;
    writeln!(out, "static FREQ_VALUES: &[f32] = &[").map_err(io)?;
    for (_, freq) in entries {
        writeln!(out, "    {freq:.2},").map_err(io)?;
    }
    writeln!(out, "];").map_err(io)?;
    out.flush().map_err(io)
}
