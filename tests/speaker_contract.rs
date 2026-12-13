//! Pins the JSON shape of dialogue speaker attribution as StoryLogic receives it
//! (docs/INTEGRATION.md, "Speaker attribution"). Invented names and text; no
//! model file is needed: the model-attributed result is built by hand and the
//! heuristic result comes from the extractor with no model configured.

use narrative_lens::{
    craft::dialogue::{
        DialogueExtractionOptions, DialogueExtractionResult, DialogueKind, DialogueLine,
        LocatedDialogueLine, SpeakerBasis, extract_dialogue_checked,
    },
    manuscript::TextRange,
    onnx::{
        checked::ModelKind,
        model::{ModelIdentity, ModelManifest, ModelProfile, ModelVerification, SpeakerQuantization},
    },
    substrate::utils::AnalysisAvailability,
};
use serde_json::{Value, json};

const TEXT: &str = "\"Where is the lantern?\" asked Odile. \"On the shelf,\" said Brannoc. \"Stay.\"";

fn range(text: &str, quote: &str) -> TextRange {
    let start = text.find(quote).unwrap();
    TextRange::new(text, start, start + quote.len()).unwrap()
}

fn line(
    text: &str,
    quote: &str,
    speaker: &str,
    character: Option<&str>,
    probability: Option<f64>,
    basis: Option<SpeakerBasis>,
) -> LocatedDialogueLine {
    LocatedDialogueLine {
        line: DialogueLine {
            scene_id: 0,
            quote: quote.into(),
            speaker: speaker.into(),
            confidence: probability.unwrap_or(0.0),
            method: match basis {
                Some(SpeakerBasis::SpeakerModel) => "speaker_model",
                Some(SpeakerBasis::NarrativeModel) => "narrative_model",
                _ => "unknown",
            }
            .into(),
            tag_verb: None,
        },
        speaker_character: character.map(Into::into),
        probability,
        basis,
        range: range(text, quote),
        quotation_range: None,
        attribution_range: None,
        kind: DialogueKind::Direct,
    }
}

fn speaker_identity() -> ModelIdentity {
    ModelIdentity {
        kind: ModelKind::SpeakerMultihead,
        verification: ModelVerification::VerifiedManifestV1,
        manifest: Some(ModelManifest {
            schema_version: 1,
            kind: ModelKind::SpeakerMultihead,
            profile: ModelProfile::SpeakerMultiheadV1,
            model_sha256: "ab".repeat(32),
            tokenizer_sha256: "cd".repeat(32),
            max_tokens: 512,
            padding_token_id: 0,
            labels: vec![],
            nominal_labels: vec![],
            window_tokens: None,
            roster_slots: Some(8),
            quantization: Some(SpeakerQuantization::WeightOnlyInt8),
            inputs: vec!["input_ids".into()],
        }),
    }
}

#[test]
fn model_attributed_result_keeps_the_documented_shape() {
    let quotes = ["Where is the lantern?", "On the shelf,", "Stay."];
    let result = DialogueExtractionResult {
        availability: AnalysisAvailability::Partial,
        diagnostics: vec!["speaker_attribution_incomplete".into()],
        lines: vec![
            line(
                TEXT,
                quotes[0],
                "Odile",
                Some("c0"),
                Some(0.875),
                Some(SpeakerBasis::SpeakerModel),
            ),
            line(
                TEXT,
                quotes[1],
                "Brannoc",
                Some("c1"),
                Some(0.5),
                Some(SpeakerBasis::SpeakerModel),
            ),
            line(TEXT, quotes[2], "Unknown", None, None, None),
        ],
        model_identity: Some(speaker_identity()),
        narrative_model_identity: None,
    };
    let lines = serde_json::to_value(&result).unwrap();
    let span = |quote: &str| serde_json::to_value(range(TEXT, quote)).unwrap();
    let expected = json!({
        "availability": "partial",
        "diagnostics": ["speaker_attribution_incomplete"],
        "lines": [
            {
                "line": {"sceneId": 0, "quote": "Where is the lantern?", "speaker": "Odile",
                         "confidence": 0.875, "method": "speaker_model"},
                "speakerCharacter": "c0", "probability": 0.875, "basis": "speaker_model",
                "range": {"byteStart": 1, "byteEnd": 22, "utf16Start": 1, "utf16End": 22},
                "quotationRange": null, "attributionRange": null, "kind": "direct"
            },
            {
                "line": {"sceneId": 0, "quote": "On the shelf,", "speaker": "Brannoc",
                         "confidence": 0.5, "method": "speaker_model"},
                "speakerCharacter": "c1", "probability": 0.5, "basis": "speaker_model",
                "range": span(quotes[1]),
                "quotationRange": null, "attributionRange": null, "kind": "direct"
            },
            {
                "line": {"sceneId": 0, "quote": "Stay.", "speaker": "Unknown",
                         "confidence": 0.0, "method": "unknown"},
                "range": span(quotes[2]),
                "quotationRange": null, "attributionRange": null, "kind": "direct"
            }
        ],
        "modelIdentity": {
            "kind": "speaker_multihead",
            "verification": "verified_manifest_v1",
            "manifest": {
                "schemaVersion": 1, "kind": "speaker_multihead", "profile": "speaker_multihead_v1",
                "modelSha256": "ab".repeat(32), "tokenizerSha256": "cd".repeat(32),
                "maxTokens": 512, "paddingTokenId": 0, "labels": [],
                "rosterSlots": 8, "quantization": "weight_only_int8", "inputs": ["input_ids"]
            }
        }
    });
    assert_eq!(lines, expected);
    // Every range is a byte span of the scene text that selects the quotation.
    for (located, quote) in result.lines.iter().zip(quotes) {
        assert_eq!(
            &TEXT[located.range.byte_start..located.range.byte_end],
            quote
        );
    }
}

#[test]
fn unmodelled_extraction_reports_heuristic_basis_and_no_identity() {
    let cast = ["Odile".to_string(), "Brannoc".to_string()];
    let result =
        extract_dialogue_checked(TEXT, 0, &cast, &DialogueExtractionOptions::default()).unwrap();
    let value: Value = serde_json::to_value(&result).unwrap();
    assert!(value.get("modelIdentity").is_none());
    let lines = value["lines"].as_array().unwrap();
    assert_eq!(lines.len(), 3);
    for line in lines {
        assert!(line.get("speakerCharacter").is_none());
        assert!(line.get("probability").is_none());
    }
    assert_eq!(lines[0]["basis"], "heuristic");
    assert_eq!(lines[0]["line"]["speaker"], "Odile");
    assert_eq!(lines[1]["basis"], "heuristic");
    assert_eq!(lines[1]["line"]["speaker"], "Brannoc");
    assert_eq!(lines[2]["line"]["speaker"], "Unknown");
    assert!(lines[2].get("basis").is_none());
    assert_eq!(value["availability"], "partial");
}
