//! Finds a scene told by the wrong narrator. Where the author recorded a viewpoint character, the
//! scene is held to that record and to the character's other scenes. Otherwise it is held to the
//! rest of the manuscript: one scene with an "I" in a book that has none, or the reverse.

use std::collections::BTreeMap;

use super::{Configuration, Evidence, EvidenceRole, Finding, Scene, Scope, Severity, semantic};
use crate::Result;
use crate::continuity::entity::CorrectionAction;
use crate::craft::narration::Person;

pub(super) const RULE: &str = "NL-VOICE-NARRATOR";
/// Coverage reason for a manuscript too short, or too mixed, to have a usual narrator.
pub(super) const TOO_FEW: &str = "too_few_scenes_with_a_clear_narrator";
/// Coverage reason for scenes in a language other than English that came without a parse.
pub(super) const UNPARSED: &str = "scenes_without_a_parse";

/// Scenes with a likely narrator needed before one of them can be judged against the others.
const MIN_SCENES: usize = 8;
/// The same, among the scenes of one viewpoint character.
const MIN_OWN_SCENES: usize = 5;
/// A book that changes narrator more often than this does so by design.
const MAX_SCENES: usize = 3;
const MAX_SHARE: usize = 8;
/// Times the narration speaks of a character before they cannot be the one telling it. Once can be
/// a message, a title or a joke.
const MIN_NAMED: usize = 2;

/// Scenes by likely narrator.
#[derive(Default)]
struct Told {
    first: usize,
    third: usize,
    incomplete: bool,
}

impl Told {
    fn add(&mut self, data: &super::context::Intermediate) {
        self.incomplete |= data.nonempty() && (data.graph_incomplete() || data.ranges.is_none());
        match data.narrator.leans {
            Some(Person::First) => self.first += 1,
            Some(Person::Third) => self.third += 1,
            _ => {}
        }
    }

    /// The person that only a few scenes use, if the rest agree.
    fn unusual(&self) -> Option<Person> {
        let (person, few) = if self.first < self.third {
            (Person::First, self.first)
        } else {
            (Person::Third, self.third)
        };
        (few <= MAX_SCENES && few * MAX_SHARE <= self.first + self.third).then_some(person)
    }

    /// The same for one character's scenes, where a single exception stands out sooner.
    fn unusual_own(&self) -> Option<Person> {
        match (self.first, self.third) {
            (1, third) if third + 1 >= MIN_OWN_SCENES => Some(Person::First),
            (first, 1) if first + 1 >= MIN_OWN_SCENES => Some(Person::Third),
            _ => self.unusual(),
        }
    }

    fn total(&self) -> usize {
        self.first + self.third
    }
}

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
    let mut all = Told::default();
    let mut own = BTreeMap::<&str, Told>::new();
    for (scene, (d, _)) in scenes.iter().zip(data) {
        all.add(d);
        if let Some(name) = &scene.viewpoint {
            own.entry(name).or_default().add(d);
        }
    }
    if all.total() < MIN_SCENES && own.is_empty() {
        return Ok(None);
    }
    let mut names = own
        .keys()
        .map(|&name| (name, vec![name]))
        .collect::<BTreeMap<_, _>>();
    for correction in &config.entity_corrections {
        if let CorrectionAction::Assign { canonical } = &correction.action
            && let Some(names) = names.get_mut(canonical.as_str())
        {
            names.push(&correction.surface);
        }
    }

    let mut findings = Vec::new();
    let told = |scene: &Scene| !scene.text.trim().is_empty();
    // A prologue or an epilogue often has its own narrator.
    let (opening, closing) = (scenes.iter().position(told), scenes.iter().rposition(told));
    for (index, (scene, (d, _))) in scenes.iter().zip(data).enumerate() {
        let recorded = scene.viewpoint.as_deref();
        let named = recorded
            .and_then(|name| d.narrator.speaks_of(&names[name]))
            .filter(|&(count, _)| count >= MIN_NAMED)
            .map(|(_, first)| first);
        if let (Some(name), Some(at), Some(Person::First)) = (recorded, named, d.narrator.leans) {
            findings.push(report(
                document,
                scene,
                d,
                at,
                format!(
                    "This scene is told by an \u{201c}I\u{201d} who speaks of {name}, its viewpoint character, as someone else."
                ),
                "Is this character the narrator here? If not, change the scene's viewpoint character. If so, tell the scene as them.",
            )?);
            continue;
        }
        let Some(clear) = d.narrator.clear else {
            continue;
        };
        if Some(index) == opening || Some(index) == closing {
            continue;
        }
        // Set against the character's own scenes when there are enough of them. Against the whole
        // manuscript only when no other viewpoint is recorded: another character's scene may well
        // be told another way.
        let own = recorded.map(|name| (name, &own[name]));
        let by_character = own.filter(|(_, told)| told.total() >= MIN_OWN_SCENES);
        let unusual = match by_character {
            Some((_, told)) if told.incomplete => None,
            Some((_, told)) => told.unusual_own(),
            None if all.incomplete
                || all.total() < MIN_SCENES
                || recorded.is_some() && names.len() > 1 =>
            {
                None
            }
            None => all.unusual(),
        };
        if unusual != Some(clear) {
            continue;
        }
        // A narrator who is not mentioned at all is only out of sight.
        if clear == Person::Third && recorded.is_some() && named.is_none() {
            continue;
        }
        let rest = by_character.map_or_else(
            || "most of the manuscript".to_owned(),
            |(name, _)| format!("most scenes from {name}\u{2019}s viewpoint"),
        );
        let verb = if by_character.is_some() { "are" } else { "is" };
        let (message, suggestion) = match (clear, recorded) {
            (Person::First, _) => (
                format!("This scene is told by an \u{201c}I\u{201d}; {rest} {verb} not."),
                "Check that the change of narrator is meant. Otherwise tell the scene in the third person.",
            ),
            (_, Some(name)) => (
                format!(
                    "This scene speaks of {name} in the third person; {rest} {verb} told by an \u{201c}I\u{201d}."
                ),
                "Check that the change of narrator is meant. Otherwise tell the scene in the first person.",
            ),
            (_, None) => (
                format!(
                    "The narrator never says \u{201c}I\u{201d} in this scene; {rest} {verb} told in the first person."
                ),
                "Check that the narrator is meant to be out of sight here. Otherwise tell the scene through them.",
            ),
        };
        let at = named.unwrap_or(d.narrator.first);
        findings.push(report(document, scene, d, at, message, suggestion)?);
    }
    Ok(Some(findings))
}

/// A finding on `scene` that quotes the sentence at `at`.
fn report(
    document: &str,
    scene: &Scene,
    d: &super::context::Intermediate,
    at: usize,
    message: String,
    suggestion: &str,
) -> Result<Finding> {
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
    Ok(super::context::finding(
        document,
        RULE,
        "voice",
        Severity::Suggestion,
        message,
        suggestion,
        0.8,
        Scope::Scene {
            scene_id: scene.id.clone(),
        },
        evidence.into_iter().collect(),
    ))
}
