//! A scene above Narrative Graph's text limit reports `graph_text_limit` only
//! when the graph analysis actually ran on a prefix of it.
use narrative_lens::manuscript::*;

const LIMIT: usize = 1024 * 1024;

fn scene_of(len: usize) -> String {
    let paragraph = "Mara carried the lantern down to the quiet harbour.\n\n";
    let mut text = paragraph.repeat(len / paragraph.len() + 1);
    text.truncate(len);
    text
}

fn limit_diagnostics(text: &str, chronology: bool) -> usize {
    let manuscript = Manuscript {
        document_id: "book".into(),
        scenes: vec![Scene::new("s0", text)],
        known_characters: vec!["Mara".into()],
        configuration: Configuration {
            rules: Some(["NL-GRAMMAR-REPETITION".to_string()].into()),
            chronology,
            ..Configuration::default()
        },
    };
    analyze_manuscript(&manuscript)
        .unwrap()
        .diagnostics
        .iter()
        .filter(|d| d.code == "graph_text_limit")
        .count()
}

#[test]
fn the_diagnostic_needs_both_an_oversized_scene_and_a_graph_analysis() {
    for len in [LIMIT - 1, LIMIT] {
        assert_eq!(limit_diagnostics(&scene_of(len), true), 0, "len {len}");
    }
    let over = scene_of(LIMIT + 1);
    assert_eq!(limit_diagnostics(&over, true), 1);
    assert_eq!(limit_diagnostics(&over, false), 0, "no graph analysis ran");
}
