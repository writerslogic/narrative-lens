//! The build script must reject a bad lexicon instead of emitting an empty table.

#[allow(dead_code)]
#[path = "../build_freq_table.rs"]
mod build_freq_table;

use build_freq_table::{EXPECTED_MIN_ENTRIES, generate};
use std::fs;
use std::path::PathBuf;

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nl-freq-{}-{name}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn run(name: &str, data: Option<&str>, min: usize) -> (Result<usize, String>, PathBuf) {
    let dir = scratch(name);
    let input = dir.join("freq.txt");
    if let Some(data) = data {
        fs::write(&input, data).unwrap();
    }
    let dest = dir.join("table.rs");
    (generate(&input, &dest, min), dest)
}

#[test]
fn rejects_missing_malformed_duplicate_and_short_inputs() {
    let (r, _) = run("missing", None, 1);
    assert!(r.unwrap_err().contains("cannot read"));
    for (name, data) in [
        ("no-tab", "alpha\t5.0\nbeta 4.0\n"),
        ("bad-number", "alpha\t5.0\nbeta\tx\n"),
        ("zero", "alpha\t5.0\nbeta\t0.0\n"),
        ("extra-field", "alpha\t5.0\nbeta\t4.0\textra\n"),
        ("duplicate", "alpha\t5.0\nbeta\t4.0\nalpha\t3.0\n"),
    ] {
        let (r, _) = run(name, Some(data), 1);
        assert!(r.is_err(), "{name} must fail");
    }
    let (r, _) = run("short", Some("alpha\t5.0\nbeta\t4.0\n"), 3);
    assert!(r.unwrap_err().contains("expected at least 3"));
    assert_eq!(EXPECTED_MIN_ENTRIES, 50_000);
}

#[test]
fn valid_input_is_sorted_and_escaped() {
    let (r, dest) = run("valid", Some("beta\t4.0\nal\"pha\t5.25\n"), 2);
    assert_eq!(r.unwrap(), 2);
    let out = fs::read_to_string(dest).unwrap();
    assert!(out.starts_with("static FREQ_TEXT: &str = \"al\\\"phabeta\";\n"));
    assert!(out.contains("    0,\n    6,\n    10,\n"));
    assert!(out.contains("    5.25,\n    4.00,\n"));
}
