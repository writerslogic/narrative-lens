//! Finds a scene told by a different narrator from the rest of the manuscript: one scene with an
//! "I" in a book that has none, or one without in a book told by an "I".

use super::{Configuration, Evidence, EvidenceRole, Finding, Scene, Scope, Severity, semantic};
use crate::Result;
use crate::craft::narration::Person;

pub(super) const RULE: &str = "NL-VOICE-NARRATOR";
/// Coverage reason for a manuscript too short, or too mixed, to have a usual narrator.
pub(super) const TOO_FEW: &str = "too_few_scenes_with_a_clear_narrator";

/// Scenes with a likely narrator needed before one of them can be judged against the others.
const MIN_SCENES: usize = 8;
/// A book that changes narrator more often than this does so by design.
const MAX_SCENES: usize = 3;
const MAX_SHARE: usize = 8;

/// Findings for `scenes`, or `None` when the manuscript cannot be judged.
pub(super) fn judge(
    document: &str,
    config: &Configuration,
    scenes: &[Scene],
    data: &[semantic::SceneData<'_>],
) -> Result<Option<Vec<Finding>>> {
    if !config.selected(RULE) {
        return Ok(None);
    }
    let count = |person| {
        data.iter()
            .filter(|(d, _)| d.narrator.leans == Some(person))
            .count()
    };
    let (first, third) = (count(Person::First), count(Person::Third));
    if first + third < MIN_SCENES {
        return Ok(None);
    }
    let (person, few) = if first < third {
        (Person::First, first)
    } else {
        (Person::Third, third)
    };
    let mut findings = Vec::new();
    if few > MAX_SCENES || few * MAX_SHARE > first + third {
        return Ok(Some(findings));
    }
    let told = |scene: &Scene| !scene.text.trim().is_empty();
    // A prologue or an epilogue often has its own narrator.
    let (opening, closing) = (scenes.iter().position(told), scenes.iter().rposition(told));
    for (index, (scene, (d, _))) in scenes.iter().zip(data).enumerate() {
        if d.narrator.clear != Some(person) || Some(index) == opening || Some(index) == closing {
            continue;
        }
        let (message, suggestion) = if person == Person::First {
            (
                "This scene is told by an \u{201c}I\u{201d}; most of the manuscript is not.",
                "Check that the change of narrator is meant. Otherwise tell the scene in the third person.",
            )
        } else {
            (
                "The narrator never says \u{201c}I\u{201d} in this scene; most of the manuscript is told in the first person.",
                "Check that the narrator is meant to be out of sight here. Otherwise tell the scene through them.",
            )
        };
        let at = d.narrator.first;
        let evidence = d
            .sentences
            .iter()
            .find(|&&(start, end)| (start..end).contains(&at))
            .map(|&(start, end)| {
                let end = scene.text[start..end]
                    .char_indices()
                    .nth(512)
                    .map_or(end, |(offset, _)| start + offset);
                Evidence::new(
                    document,
                    &scene.id,
                    &scene.text,
                    start,
                    end,
                    EvidenceRole::Context,
                )
            })
            .transpose()?;
        findings.push(super::context::finding(
            document,
            RULE,
            "voice",
            Severity::Suggestion,
            message.into(),
            suggestion,
            0.8,
            Scope::Scene {
                scene_id: scene.id.clone(),
            },
            evidence.into_iter().collect(),
        ));
    }
    Ok(Some(findings))
}
