//! BluePencil writing mechanics with the standalone Lens UTF-16 response format.

use bluepencil::analysis::grammar as mechanics;
pub(crate) use bluepencil::analysis::grammar::Selection;
use bluepencil::{CancellationToken, Document, Format, Span};
use serde::{Deserialize, Serialize};

/// The categories supported by the Lens grammar response.
#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FindingKind {
    Spelling,
    Repetition,
    Whitespace,
    Capitalization,
}

impl From<mechanics::FindingKind> for FindingKind {
    fn from(kind: mechanics::FindingKind) -> Self {
        match kind {
            mechanics::FindingKind::Spelling => Self::Spelling,
            mechanics::FindingKind::Repetition => Self::Repetition,
            mechanics::FindingKind::Whitespace => Self::Whitespace,
        }
    }
}

/// A suggested edit with a half-open UTF-16 range in the original text.
#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GrammarFinding {
    pub kind: FindingKind,
    pub utf16_start: u32,
    pub utf16_end: u32,
    pub message: String,
    #[serde(default)]
    pub replacements: Vec<String>,
}

/// Check plain text for spelling, repetition and whitespace issues.
///
/// # Panics
/// Panics if the input exceeds the legacy coordinate limit of `u32::MAX` bytes.
pub fn check(text: &str) -> Vec<GrammarFinding> {
    assert!(
        u32::try_from(text.len()).is_ok(),
        "grammar text exceeds the legacy coordinate limit"
    );
    let doc = Document::mechanical("grammar", text, Format::Plain);
    let (findings, _) = mechanics::check_selected(
        &doc,
        usize::MAX,
        &Selection::default(),
        None,
        &CancellationToken::default(),
    )
    .expect("standalone grammar has no supplied parse or cancellation source");
    let utf16 = |byte| doc.source_index().position(text, byte).utf16 as u32;
    findings
        .into_iter()
        .map(|finding| GrammarFinding {
            kind: finding.kind.into(),
            utf16_start: utf16(finding.span.start),
            utf16_end: utf16(finding.span.end),
            message: finding.message,
            replacements: finding.replacements,
        })
        .collect()
}

pub(crate) fn parsed(words: &[crate::manuscript::ParsedWord]) -> Vec<mechanics::ParsedWord<'_>> {
    words
        .iter()
        .map(|word| mechanics::ParsedWord {
            span: Span::new(word.span[0], word.span[1]),
            upos: &word.upos,
            head: word.head,
            deprel: &word.deprel,
            pron_type: word.feature("PronType"),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manuscript::{
        Configuration, Finding, Intention, Manuscript, ParsedWord, Scene, analyze_manuscript,
    };

    #[test]
    fn standalone_edits_use_document_utf16_offsets() {
        let found = check("😀 e\u{301}\nZoë saw saw a  qwick fox.");
        let [repeat, space, typo] = found.as_slice() else {
            panic!("unexpected findings: {found:?}");
        };
        assert_eq!(repeat.kind, FindingKind::Repetition);
        assert_eq!((repeat.utf16_start, repeat.utf16_end), (14, 17));
        assert_eq!(repeat.message, "Repeated word ‘saw’.");
        assert!(repeat.replacements.is_empty());
        assert_eq!(space.kind, FindingKind::Whitespace);
        assert_eq!((space.utf16_start, space.utf16_end), (20, 21));
        assert_eq!(space.message, "Multiple spaces.");
        assert_eq!(space.replacements, [""]);
        assert_eq!(typo.kind, FindingKind::Spelling);
        assert_eq!((typo.utf16_start, typo.utf16_end), (21, 26));
        assert_eq!(typo.message, "‘qwick’ is not in the local dictionary.");
        assert!(typo.replacements.iter().any(|s| s == "quick"));
    }

    fn review(scene: Scene, language: &str, rules: &[&str]) -> Vec<Finding> {
        analyze_manuscript(&Manuscript {
            document_id: "book".into(),
            scenes: vec![scene],
            known_characters: vec![],
            configuration: Configuration {
                language: language.into(),
                rules: Some(rules.iter().map(|s| (*s).into()).collect()),
                ..Configuration::default()
            },
        })
        .unwrap()
        .findings
    }

    #[test]
    fn dialect_and_repetition_intentions_are_independent() {
        let rules = ["NL-GRAMMAR-REPETITION", "NL-GRAMMAR-SPELLING"];
        for (intent, expected) in [
            (Intention::Dialect, "saw"),
            (Intention::Repetition, "qwick"),
        ] {
            let mut scene = Scene::new("s", "“Ain’t you heerd, gal?”\n\nZoë saw saw a qwick fox.");
            scene.intentions.push(intent);
            let found = review(scene, "en", &rules);
            assert_eq!(found.len(), 1, "{found:?}");
            assert_eq!(found[0].evidence[0].quote, expected);
        }
    }

    #[test]
    fn parsed_scene_preserves_byte_spans_and_personal_pronouns() {
        let mut scene = Scene::new("s", "Élodie lit le le livre. Nous nous levons.");
        scene.words = [
            ([12, 14], "DET", "det", Some(2), "PronType=Art"),
            ([15, 17], "DET", "det:art", Some(2), "PronType=Art"),
            ([18, 23], "NOUN", "root", None, "_"),
            ([25, 29], "PRON", "nsubj", Some(5), "Person=1|PronType=Prs"),
            ([30, 34], "PRON", "nsubj", Some(5), "Person=1|PronType=Prs"),
            ([35, 41], "VERB", "root", None, "_"),
        ]
        .into_iter()
        .map(|(span, upos, deprel, head, feats)| ParsedWord {
            span,
            upos: upos.into(),
            deprel: deprel.into(),
            head,
            feats: feats.into(),
            lemma: String::new(),
        })
        .collect();
        let found = review(scene, "fr", &["NL-GRAMMAR-REPETITION"]);
        assert_eq!(found.len(), 1, "{found:?}");
        let evidence = &found[0].evidence[0];
        assert_eq!(evidence.quote, "le");
        let range = &evidence.range;
        assert_eq!((range.byte_start, range.byte_end), (15, 17));
        assert_eq!((range.utf16_start, range.utf16_end), (14, 16));
    }
}
