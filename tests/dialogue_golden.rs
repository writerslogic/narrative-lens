#![allow(deprecated)]
//! Golden snapshot of dialogue extraction and pattern analysis for a fixed
//! multi-speaker fixture (invented names and text), so later dialogue changes can
//! be checked against "unchanged output". Regenerate after an intended change with
//! `NL_UPDATE_GOLDEN=1 cargo test --locked --test dialogue_golden` and review the diff.

use narrative_lens::craft::dialogue::{analyze_dialogue_patterns, extract_dialogue};
use serde_json::json;

const SCENES: &[&str] = &[
    "\"Where is the lantern?\" Odile asked. \"On the shelf,\" Brannoc said. \"Did you check twice?\" \
     Odile whispered. Brannoc shrugged. \"I did not need to.\"",
    "\"We leave at dawn,\" said Ferris Vane. Odile nodded. \"Then I will pack.\" \"Don't forget the rope,\" \
     Brannoc muttered, \"it's still wet.\"",
    "\"Who goes there?\" \"A friend.\" Ferris Vane laughed, and Odile said, \"Never trust a friend at midnight.\"",
];

fn names() -> Vec<String> {
    ["Odile", "Brannoc", "Ferris Vane"]
        .iter()
        .map(|n| (*n).to_string())
        .collect()
}

#[test]
fn dialogue_output_matches_the_golden_snapshot() {
    let names = names();
    let lines: Vec<_> = SCENES
        .iter()
        .enumerate()
        .flat_map(|(i, text)| extract_dialogue(text, i, &names))
        .collect();
    assert!(lines.len() >= 8, "fixture should yield several quotes");
    let actual = json!({
        "lines": serde_json::to_value(&lines).unwrap(),
        "analysis": serde_json::to_value(analyze_dialogue_patterns(&lines, &names)).unwrap(),
    });
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/dialogue-golden.json"
    );
    // Compare text, not parsed values: serde_json does not round-trip every f64 exactly.
    let actual = serde_json::to_string_pretty(&actual).unwrap() + "\n";
    if std::env::var_os("NL_UPDATE_GOLDEN").is_some() {
        std::fs::write(path, &actual).unwrap();
    }
    assert_eq!(actual, std::fs::read_to_string(path).unwrap());
}
