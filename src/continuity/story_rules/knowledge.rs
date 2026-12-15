//! What each character holds about each proposition through the story, and where that record
//! contradicts itself.
//!
//! Every finding is decided in story order. A flashback that shows a character knowing something
//! earlier in the story than the scene that tells it is not a contradiction; a scene that reads
//! in order but sits before the learning in story time is.
//!
//! - `knowledge_before_learned`: a character passes a proposition on before first holding it;
//! - `acted_on_disproved`: a character passes on a value they held before, after learning the
//!   opposite;
//! - `knowledge_scene_conflict`: two characters present in one scene *know* opposite values.
//!   Beliefs may differ freely and are never reported.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::continuity::author_knowledge::{
    AuthorAudience, AuthorKnowledgeAction, AuthorKnowledgeEvent, AuthorProposition, AuthorUptake,
    TruthValue,
};
use crate::manuscript::author_source::AuthorSource;

pub const MAX_KNOWLEDGE_FINDINGS: usize = 200;

/// A scene as the knowledge rules see it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KnowledgeScene {
    pub id: String,
    /// When the scene happens, in any one unit for the whole story. `None` for an undated scene
    /// and for one on another calendar; it stays in the story's present.
    pub story_time: Option<i64>,
    /// Characters in the scene, by the same ids the events use.
    pub present: BTreeSet<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KnowledgeFindingKind {
    KnowledgeBeforeLearned,
    ActedOnDisproved,
    SceneConflict,
}

impl KnowledgeFindingKind {
    pub fn detail(self) -> &'static str {
        match self {
            Self::KnowledgeBeforeLearned => "knowledge_before_learned",
            Self::ActedOnDisproved => "acted_on_disproved",
            Self::SceneConflict => "knowledge_scene_conflict",
        }
    }
}

/// Whether the deciding scenes are both dated, or one had to be placed by reading order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StoryOrder {
    Story,
    Manuscript,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KnowledgeFinding {
    pub kind: KnowledgeFindingKind,
    /// Stable for the same contradiction between runs.
    pub fingerprint: String,
    pub character_id: String,
    /// The other characters in the contradiction.
    pub others: Vec<String>,
    pub proposition_id: String,
    pub proposition: String,
    /// Scenes that carry the evidence, the offending one first.
    pub scenes: Vec<String>,
    pub order: StoryOrder,
    pub evidence: Vec<AuthorSource>,
    /// The event behind each passage in `evidence`, in the same order.
    pub event_ids: Vec<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stance {
    Know,
    Believe,
    Unsettled,
}

#[derive(Clone, Copy)]
struct At {
    position: usize,
    rank: usize,
}

struct Change<'a> {
    at: At,
    sequence: u32,
    stance: Stance,
    value: Option<bool>,
    /// The value is the proposition's truth as of this event.
    agrees: bool,
    event: &'a AuthorKnowledgeEvent,
}

impl Change<'_> {
    fn order(&self) -> (usize, u32) {
        (self.at.rank, self.sequence)
    }
    fn holds(&self) -> bool {
        self.stance != Stance::Unsettled && self.value.is_some()
    }
}

/// A character passing a proposition on.
struct Use<'a> {
    character: &'a str,
    proposition: &'a str,
    value: bool,
    at: At,
    sequence: u32,
    event: &'a AuthorKnowledgeEvent,
}

type Tracks<'a> = BTreeMap<(&'a str, &'a str), Vec<Change<'a>>>;

/// Story position of each scene. An undated scene takes the latest story time read so far, so it
/// stays in the present and a dated flashback moves ahead of it.
fn story_ranks(scenes: &[KnowledgeScene]) -> Vec<usize> {
    let mut present = i64::MIN;
    let keys: Vec<i64> = scenes
        .iter()
        .map(|scene| match scene.story_time {
            Some(time) => {
                present = present.max(time);
                time
            }
            None => present,
        })
        .collect();
    let mut order: Vec<usize> = (0..keys.len()).collect();
    order.sort_by_key(|index| (keys[*index], *index));
    let mut ranks = vec![0; keys.len()];
    for (rank, index) in order.into_iter().enumerate() {
        ranks[index] = rank;
    }
    ranks
}

fn truth(value: TruthValue) -> Option<bool> {
    match value {
        TruthValue::True => Some(true),
        TruthValue::False => Some(false),
        TruthValue::Unknown => None,
    }
}

fn character(audience: &AuthorAudience) -> Option<&str> {
    match audience {
        AuthorAudience::Character { character_id } => Some(character_id),
        AuthorAudience::Reader => None,
    }
}

/// Replays the events in author sequence, which is also the order the truth changes in.
fn replay<'a>(
    propositions: &HashMap<&'a str, &'a AuthorProposition>,
    events: &'a [AuthorKnowledgeEvent],
    place: &HashMap<&str, At>,
) -> (Tracks<'a>, Vec<Use<'a>>) {
    let mut events: Vec<&AuthorKnowledgeEvent> = events
        .iter()
        .filter(|event| propositions.contains_key(event.proposition_id.as_str()))
        .collect();
    events.sort_by_key(|event| event.sequence);
    let mut canon: HashMap<&str, Option<bool>> = propositions
        .iter()
        .map(|(id, proposition)| (*id, truth(proposition.truth)))
        .collect();
    let mut tracks = Tracks::new();
    let mut uses = Vec::new();
    for event in events {
        let fact = event.proposition_id.as_str();
        let Some(at) = place.get(event.evidence.scene_id.as_str()).copied() else {
            continue;
        };
        let now = canon.get(fact).copied().flatten();
        let mut held = |who: &'a AuthorAudience, stance: Stance, value: Option<bool>| {
            if let Some(who) = character(who) {
                tracks.entry((who, fact)).or_default().push(Change {
                    at,
                    sequence: event.sequence,
                    stance,
                    value,
                    agrees: value.is_some() && value == now,
                    event,
                });
            }
        };
        match &event.action {
            AuthorKnowledgeAction::Truth { value } => {
                canon.insert(fact, truth(*value));
            }
            AuthorKnowledgeAction::Know { actor, value } => held(actor, Stance::Know, Some(*value)),
            AuthorKnowledgeAction::Believe { actor, value } => {
                held(actor, Stance::Believe, Some(*value));
            }
            AuthorKnowledgeAction::Uncertain { actor }
            | AuthorKnowledgeAction::Forget { actor } => held(actor, Stance::Unsettled, None),
            AuthorKnowledgeAction::Communicate {
                sender,
                recipient,
                value,
                uptake,
            } => {
                match uptake {
                    AuthorUptake::Unchanged => {}
                    AuthorUptake::Belief => held(recipient, Stance::Believe, Some(*value)),
                    AuthorUptake::Knowledge => held(recipient, Stance::Know, Some(*value)),
                }
                if let Some(character) = character(sender) {
                    uses.push(Use {
                        character,
                        proposition: fact,
                        value: *value,
                        at,
                        sequence: event.sequence,
                        event,
                    });
                }
            }
        }
    }
    (tracks, uses)
}

/// Checks `events` against each other. `scenes` are the manuscript in reading order; events
/// marked in any other scene are ignored, as are events whose proposition is not given. Leave out
/// an event whose quotation is no longer in the prose.
///
/// Scenes are placed by story time, an undated scene at the latest story time read so far.
/// Events in one scene follow their sequence.
pub fn knowledge_findings(
    propositions: &[AuthorProposition],
    events: &[AuthorKnowledgeEvent],
    scenes: &[KnowledgeScene],
) -> Vec<KnowledgeFinding> {
    let ranks = story_ranks(scenes);
    let place: HashMap<&str, At> = scenes
        .iter()
        .enumerate()
        .map(|(position, scene)| {
            let rank = ranks[position];
            (scene.id.as_str(), At { position, rank })
        })
        .collect();
    let propositions: HashMap<&str, &AuthorProposition> = propositions
        .iter()
        .filter(|p| place.contains_key(p.evidence.scene_id.as_str()))
        .map(|p| (p.id.as_str(), p))
        .collect();
    let order = |a: At, b: At| {
        if scenes[a.position].story_time.is_some() && scenes[b.position].story_time.is_some() {
            StoryOrder::Story
        } else {
            StoryOrder::Manuscript
        }
    };
    let (tracks, uses) = replay(&propositions, events, &place);
    let mut out = Vec::new();

    for used in &uses {
        let Some(changes) = tracks.get(&(used.character, used.proposition)) else {
            continue;
        };
        let used_order = (used.at.rank, used.sequence);
        let finding = |kind: KnowledgeFindingKind, other: At, changes: &[&Change<'_>]| {
            let events: Vec<&AuthorKnowledgeEvent> = std::iter::once(used.event)
                .chain(changes.iter().map(|c| c.event))
                .collect();
            let evidence: Vec<AuthorSource> = events.iter().map(|e| e.evidence.clone()).collect();
            let scenes: Vec<String> = evidence.iter().map(|e| e.scene_id.clone()).collect();
            KnowledgeFinding {
                kind,
                fingerprint: format!(
                    "{}:{}:{}:{}",
                    kind.detail(),
                    used.proposition,
                    used.character,
                    scenes.join(",")
                ),
                character_id: used.character.into(),
                others: Vec::new(),
                proposition_id: used.proposition.into(),
                proposition: propositions[used.proposition].description.clone(),
                scenes,
                order: order(used.at, other),
                evidence,
                event_ids: events.iter().map(|e| e.id.clone()).collect(),
            }
        };
        let first = changes
            .iter()
            .filter(|c| c.holds())
            .min_by_key(|c| c.order());
        if let Some(first) = first.filter(|c| used_order < c.order()) {
            let kind = KnowledgeFindingKind::KnowledgeBeforeLearned;
            out.push(finding(kind, first.at, &[first]));
            continue;
        }
        let before = || changes.iter().filter(|c| c.order() < used_order);
        let Some(latest) = before().max_by_key(|c| c.order()) else {
            continue;
        };
        let disproved = latest.holds()
            && latest.value != Some(used.value)
            && (latest.stance == Stance::Know || latest.agrees);
        if !disproved {
            continue;
        }
        let held_before =
            before().find(|c| c.order() < latest.order() && c.value == Some(used.value));
        if let Some(held) = held_before {
            let kind = KnowledgeFindingKind::ActedOnDisproved;
            out.push(finding(kind, latest.at, &[latest, held]));
        }
    }

    scene_conflicts(&tracks, &propositions, scenes, &ranks, &order, &mut out);
    out.sort_by(|a, b| a.fingerprint.cmp(&b.fingerprint));
    out.dedup_by(|a, b| a.fingerprint == b.fingerprint);
    out.truncate(MAX_KNOWLEDGE_FINDINGS);
    out
}

/// Knowledge must match the truth, so when two characters in one scene know opposite values one
/// record is stale or wrong. Each pair is reported once per proposition.
fn scene_conflicts<'a>(
    tracks: &Tracks<'a>,
    propositions: &HashMap<&str, &AuthorProposition>,
    scenes: &'a [KnowledgeScene],
    ranks: &[usize],
    order: &impl Fn(At, At) -> StoryOrder,
    out: &mut Vec<KnowledgeFinding>,
) {
    let mut facts_of: HashMap<&str, Vec<&str>> = HashMap::new();
    for (who, fact) in tracks.keys() {
        facts_of.entry(who).or_default().push(fact);
    }
    let kind = KnowledgeFindingKind::SceneConflict;
    let mut seen: HashSet<(&str, &str, &str)> = HashSet::new();
    for (position, scene) in scenes.iter().enumerate() {
        let here = At {
            position,
            rank: ranks[position],
        };
        let names: Vec<&str> = scene.present.iter().map(String::as_str).collect();
        for (index, a) in names.iter().enumerate() {
            for b in &names[index + 1..] {
                for fact in facts_of.get(a).into_iter().flatten() {
                    let (Some(left), Some(right)) = (
                        known_at(tracks, a, fact, here.rank),
                        known_at(tracks, b, fact, here.rank),
                    ) else {
                        continue;
                    };
                    if left.value == right.value || !seen.insert((fact, a, b)) {
                        continue;
                    }
                    let mut at = vec![scene.id.clone()];
                    for id in [
                        &left.event.evidence.scene_id,
                        &right.event.evidence.scene_id,
                    ] {
                        if !at.contains(id) {
                            at.push(id.clone());
                        }
                    }
                    out.push(KnowledgeFinding {
                        kind,
                        fingerprint: format!("{}:{fact}:{a}:{b}:{}", kind.detail(), scene.id),
                        character_id: (*a).into(),
                        others: vec![(*b).into()],
                        proposition_id: (*fact).into(),
                        proposition: propositions[fact].description.clone(),
                        scenes: at,
                        order: order(here, left.at),
                        evidence: vec![left.event.evidence.clone(), right.event.evidence.clone()],
                        event_ids: vec![left.event.id.clone(), right.event.id.clone()],
                    });
                }
            }
        }
    }
}

/// The change that sets what `who` holds about `fact` as of a story rank, when it is knowledge.
fn known_at<'t, 'a>(
    tracks: &'t Tracks<'a>,
    who: &'a str,
    fact: &'a str,
    rank: usize,
) -> Option<&'t Change<'a>> {
    tracks
        .get(&(who, fact))?
        .iter()
        .filter(|c| c.at.rank <= rank)
        .max_by_key(|c| c.order())
        .filter(|c| c.stance == Stance::Know)
}

#[cfg(test)]
mod tests;
