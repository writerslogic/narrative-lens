//! Lens's speaker analysis equals Narrative Graph's on the same text. Model
//! weights and text are never in the repository: the test reads a model
//! directory (`manifest.json`, `model.onnx`, `tokenizer.json`) from
//! `LENS_SPEAKER_MODEL` and a text file from `LENS_SPEAKER_TEXT`.
#![cfg(feature = "onnx")]

use narrative_graph::SpeakerModel;
use narrative_lens::{
    continuity::speakers,
    onnx::{self, checked::ModelKind, model::ModelManifest},
};

#[test]
#[ignore = "needs LENS_SPEAKER_MODEL and LENS_SPEAKER_TEXT"]
fn lens_speaker_analysis_equals_graph() {
    let directory = std::path::PathBuf::from(
        std::env::var_os("LENS_SPEAKER_MODEL").expect("LENS_SPEAKER_MODEL"),
    );
    let text =
        std::fs::read_to_string(std::env::var_os("LENS_SPEAKER_TEXT").expect("LENS_SPEAKER_TEXT"))
            .unwrap();

    let graph_manifest = std::fs::read(directory.join("manifest.json")).unwrap();
    let model = std::fs::read(directory.join("model.onnx")).unwrap();
    let tokenizer = std::fs::read(directory.join("tokenizer.json")).unwrap();

    // Lens's manifest also lists entity labels, which a speaker model has none of.
    let mut value: serde_json::Value = serde_json::from_slice(&graph_manifest).unwrap();
    value["labels"] = serde_json::json!([]);
    let manifest = ModelManifest::from_json(&serde_json::to_vec(&value).unwrap()).unwrap();

    let identity =
        onnx::set_model_bytes_verified(ModelKind::SpeakerMultihead, &model, &tokenizer, &manifest)
            .unwrap();
    assert!(speakers::available());
    assert_eq!(speakers::identity().unwrap(), identity);
    assert_eq!(identity.model_id(), Some(manifest.model_sha256.as_str()));

    let graph = SpeakerModel::from_bytes(&graph_manifest, &model, &tokenizer).unwrap();
    let expected = graph.analyze(&text).unwrap();
    assert_eq!(speakers::analyze(&text).unwrap(), expected);

    let plan = speakers::plan(&text).unwrap();
    let results: Vec<_> = (0..plan.windows().len())
        .map(|index| speakers::run_window(&plan, index).unwrap())
        .collect();
    assert_eq!(speakers::decode(&plan, &results).unwrap(), expected);
}
