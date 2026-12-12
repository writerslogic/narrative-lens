//! Ekman-7 emotion model configuration over [`crate::onnx`] (the same runtime
//! that serves SBERT and NER).

use crate::onnx;

/// Ekman-7 labels, POSITIONALLY ALIGNED with the model's output logits.
///
/// This order must match the exported model's `config.json` `id2label` (e.g.
/// `j-hartmann/emotion-english-distilroberta-base`). If you swap the model,
/// update this vector to the new model's label order.
pub const EKMAN_LABELS: &[&str] = &[
    "anger", "disgust", "fear", "joy", "neutral", "sadness", "surprise",
];

/// Set the explicit model root containing `emotion-onnx/`.
/// Replaces or retries the native model; a no-op on wasm.
pub fn set_model_directory(path: &str) {
    onnx::set_emotion_model_directory(path);
}

/// One scene's emotion reading, averaged over its passages.
#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EmotionPoint {
    pub scene: usize,
    /// Passages read; 0 for a scene with no text, whose other fields are then empty or zero.
    pub passages: usize,
    /// Mean probability per label, in [`EKMAN_LABELS`] order.
    pub distribution: Vec<f64>,
    pub dominant: Option<String>,
    /// Joy minus anger, disgust, fear and sadness, from -1 to 1.
    pub valence: f64,
    /// One minus the neutral share.
    pub intensity: f64,
}

#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EmotionShift {
    pub from_scene: usize,
    pub to_scene: usize,
    pub valence_change: f64,
}

#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EmotionArc {
    pub points: Vec<EmotionPoint>,
    /// The largest valence change between consecutive scenes that have text.
    pub largest_shift: Option<EmotionShift>,
    /// Highest minus lowest scene valence; near 0 means an emotionally flat sequence.
    pub valence_range: f64,
}

const PASSAGE_BYTES: usize = 600;
const MAX_PASSAGES_PER_SCENE: usize = 48;

fn passages(scene: &str) -> Vec<&str> {
    let mut out: Vec<&str> = Vec::new();
    let mut start: Option<usize> = None;
    let mut end = 0usize;
    for (a, b) in crate::substrate::utils::sentence_spans(scene) {
        match start {
            Some(s) if b - s <= PASSAGE_BYTES => end = b,
            Some(s) => {
                out.push(&scene[s..end]);
                start = Some(a);
                end = b;
            }
            None => {
                start = Some(a);
                end = b;
            }
        }
    }
    if let Some(s) = start {
        out.push(&scene[s..end]);
    }
    let out: Vec<&str> = out
        .into_iter()
        .map(|p| {
            let mut cut = p.len().min(PASSAGE_BYTES * 2);
            while !p.is_char_boundary(cut) {
                cut -= 1;
            }
            &p[..cut]
        })
        .collect();
    if out.len() <= MAX_PASSAGES_PER_SCENE {
        return out;
    }
    (0..MAX_PASSAGES_PER_SCENE)
        .map(|i| out[i * out.len() / MAX_PASSAGES_PER_SCENE])
        .collect()
}

/// The emotional arc across `scenes`, from the emotion model's per-passage
/// output. These are model outputs, not editorial judgments; a long scene is
/// sampled evenly at up to 48 passages.
pub fn emotion_arc(
    backend: &dyn onnx::InferenceBackend,
    scenes: &[&str],
) -> std::result::Result<EmotionArc, onnx::checked::ModelFailure> {
    let mut points = Vec::with_capacity(scenes.len());
    for (scene, text) in scenes.iter().enumerate() {
        let parts = passages(text);
        let mut distribution = vec![0.0; EKMAN_LABELS.len()];
        for chunk in parts.chunks(32) {
            for row in onnx::checked::emotion(backend, chunk)? {
                for (total, value) in distribution.iter_mut().zip(row) {
                    *total += value;
                }
            }
        }
        if parts.is_empty() {
            points.push(EmotionPoint {
                scene,
                passages: 0,
                distribution: Vec::new(),
                dominant: None,
                valence: 0.0,
                intensity: 0.0,
            });
            continue;
        }
        for value in &mut distribution {
            *value /= parts.len() as f64;
        }
        let dominant = distribution
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .map(|(index, _)| EKMAN_LABELS[index].to_string());
        points.push(EmotionPoint {
            scene,
            passages: parts.len(),
            valence: distribution[3]
                - distribution[0]
                - distribution[1]
                - distribution[2]
                - distribution[5],
            intensity: 1.0 - distribution[4],
            dominant,
            distribution,
        });
    }
    let read: Vec<&EmotionPoint> = points.iter().filter(|p| p.passages > 0).collect();
    let largest_shift = read
        .windows(2)
        .map(|pair| EmotionShift {
            from_scene: pair[0].scene,
            to_scene: pair[1].scene,
            valence_change: pair[1].valence - pair[0].valence,
        })
        .max_by(|a, b| a.valence_change.abs().total_cmp(&b.valence_change.abs()));
    let valence_range = if read.is_empty() {
        0.0
    } else {
        read.iter().map(|p| p.valence).fold(f64::MIN, f64::max)
            - read.iter().map(|p| p.valence).fold(f64::MAX, f64::min)
    };
    Ok(EmotionArc {
        points,
        largest_shift,
        valence_range,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::onnx::InferenceBackend;
    use crate::onnx::checked::{ModelFailure, ModelKind};

    struct Keyword;
    impl InferenceBackend for Keyword {
        fn check_model(&self, _kind: ModelKind) -> std::result::Result<(), ModelFailure> {
            Ok(())
        }
        fn classify_checked(
            &self,
            texts: &[&str],
        ) -> std::result::Result<Vec<Vec<f64>>, ModelFailure> {
            Ok(texts
                .iter()
                .map(|t| {
                    if t.contains("laughed") {
                        vec![0.0, 0.0, 0.0, 0.8, 0.2, 0.0, 0.0]
                    } else if t.contains("wept") {
                        vec![0.0, 0.0, 0.1, 0.0, 0.2, 0.7, 0.0]
                    } else {
                        vec![0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0]
                    }
                })
                .collect())
        }
        fn embed(&self, _texts: &[&str]) -> Vec<Vec<f64>> {
            Vec::new()
        }
        fn tag(&self, _text: &str) -> Vec<(String, String, usize, usize)> {
            Vec::new()
        }
    }

    #[test]
    fn arc_averages_passages_and_finds_the_largest_shift() {
        let arc = emotion_arc(
            &Keyword,
            &[
                "They laughed all evening.",
                "",
                "She wept at the gate.",
                "The road ran north.",
            ],
        )
        .unwrap();
        assert_eq!(arc.points.len(), 4);
        assert_eq!(arc.points[0].dominant.as_deref(), Some("joy"));
        assert_eq!(arc.points[1].passages, 0);
        assert!((arc.points[2].valence + 0.8).abs() < 1e-9);
        let shift = arc.largest_shift.unwrap();
        assert_eq!((shift.from_scene, shift.to_scene), (0, 2));
        assert!((shift.valence_change + 1.6).abs() < 1e-9);
        assert!((arc.valence_range - 1.6).abs() < 1e-9);
        assert_eq!(arc.points[3].intensity, 0.0);
    }

    #[test]
    fn long_scene_is_sampled_within_the_passage_cap() {
        let scene =
            "He walked on through the rain and did not look back at the house. ".repeat(600);
        assert_eq!(passages(&scene).len(), MAX_PASSAGES_PER_SCENE);
        assert!(passages("Zoë’s café — très petit. Élodie ran.").len() == 1);
    }
}
