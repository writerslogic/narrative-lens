#![no_main]

use libfuzzer_sys::fuzz_target;
use narrative_lens::craft::dialogue::{
    DialogueAttributionMode, DialogueExtractionOptions, extract_dialogue_checked,
};
use narrative_lens::manuscript::{
    Manuscript, ManuscriptEdit, ManuscriptSession, Scene, analyze_manuscript,
};

fuzz_target!(|text: &str| {
    // Paragraph breaks become scene breaks, so one input exercises cross-scene passes.
    let scenes: Vec<Scene> = text
        .split("\n\n")
        .take(8)
        .enumerate()
        .map(|(i, body)| Scene::new(format!("s{i}"), body))
        .collect();
    let manuscript = Manuscript {
        document_id: "fuzz".into(),
        scenes,
        known_characters: vec!["Mara".into(), "Odell".into()],
        configuration: Default::default(),
    };

    let _ = analyze_manuscript(&manuscript);

    if let Ok(mut session) = ManuscriptSession::new(manuscript) {
        // Replace the span from the first char boundary to the midpoint; offsets that
        // fall inside a UTF-8 sequence must be rejected, never panic.
        let end = (text.len() / 2).min(u32::MAX as usize) as u32;
        let _ = session.update(
            session.revision(),
            ManuscriptEdit::Text {
                scene_id: "s0".into(),
                start: 0,
                end,
                replacement: "\"Where?\" Mara asked.".into(),
            },
        );
    }

    let options = DialogueExtractionOptions {
        attribution: DialogueAttributionMode::ConservativeHeuristic,
        include_indirect: true,
    };
    let _ = extract_dialogue_checked(text, 0, &["Mara".to_string()], &options);
});
