use super::super::{config::validate_id, continuity::argument, upstream::supported_identity};
use super::{Anchor, MAX_TRACKED, Passage, StateReport};
use super::{Cancellation, ManuscriptSession};
use crate::continuity::entity::{MAX_ENTITY_MENTIONS, graph_entity_id};
use narrative_graph::{CandidateKind, group_mentions};
use narrative_graph::{CharacterMention, MentionKind, Proposition, PropositionKind, SemanticRole};
use std::collections::{BTreeMap, BTreeSet};

// Only Graph's surface-derived profiles can be grouped across scenes. Keep
// assigned IDs, supplied aliases and distinct cast members separate.
pub(super) fn names<'a>(
    session: &'a ManuscriptSession,
    assignments: &BTreeMap<&str, Option<String>>,
    cancel: &Cancellation,
    out: &mut StateReport,
) -> crate::Result<BTreeMap<&'a str, &'a str>> {
    let m = session.manuscript();
    let mut fixed: BTreeSet<_> = m
        .known_characters
        .iter()
        .map(|s| graph_entity_id(s))
        .chain(assignments.values().flatten().cloned())
        .collect();
    let mut profiles = BTreeMap::new();
    for (i, scene) in m.scenes.iter().enumerate() {
        if cancel.is_cancelled() {
            return Err(super::context::interrupted());
        }
        let view = session.scene_at(i);
        if view.reading.is_none() || super::super::semantic::barrier(scene) {
            continue;
        }
        let Some(graph) = view.upstream else {
            continue;
        };
        for profile in &graph.characters {
            if let [surface] = profile.aliases.as_slice()
                && validate_id(surface).is_ok()
                && !assignments.contains_key(surface.as_str())
                && profile.id == graph_entity_id(surface)
            {
                profiles.insert(surface.as_str(), profile.id.as_str());
            } else if validate_id(&profile.id).is_ok() {
                fixed.insert(profile.id.clone());
            }
            if profiles.len() > MAX_ENTITY_MENTIONS || fixed.len() > MAX_TRACKED {
                out.truncated = true;
                return Ok(BTreeMap::new());
            }
        }
    }
    let mut names = BTreeMap::new();
    if profiles.len() > 1 {
        let input: Vec<(&str, &[f64])> = profiles.keys().map(|&s| (s, &[][..])).collect();
        let groups = group_mentions(&input, CandidateKind::Person, &cancel.graph_context())
            .map_err(|e| {
                if cancel.is_cancelled() {
                    super::context::interrupted()
                } else {
                    e.into()
                }
            })?;
        for group in groups {
            if group.surfaces.len() < 2 {
                continue;
            }
            let ids = group.surfaces.iter().map(|(s, _)| profiles[s.as_str()]);
            let mut known = ids.clone().filter(|id| fixed.contains(*id));
            let id = known
                .next()
                .or_else(|| ids.clone().next_back())
                .expect("nonempty group");
            if known.next().is_none() {
                for alias in ids.filter(|&s| s != id) {
                    names.insert(alias, id);
                }
            }
        }
    }
    Ok(names)
}

const DOUBT: &[&str] = &[
    "nearly",
    "survived",
    "supposedly",
    "reportedly",
    "allegedly",
    "apparently",
    "mistakenly",
    "almost",
    "not",
    "never",
    "if",
    "would",
    "might",
    "could",
    "feared",
    "rumor",
    "rumored",
    "rumour",
    "rumoured",
    "claimed",
    "believed",
    "thought",
    "pretended",
    "faked",
    "say",
    "said",
    "wished",
    "whether",
    "imagined",
    "perhaps",
];

const NOT_PRESENT: &[&str] = &[
    "remembered",
    "recalled",
    "memory",
    "memories",
    "dream",
    "dreamed",
    "dreamt",
    "imagined",
    "ghost",
    "ghosts",
    "haunted",
    "if",
    "wished",
    "once",
    "years",
    "ago",
    "flashback",
];

const DEATH_NOUN: &[&str] = &["funeral", "grave", "burial", "corpse", "death"];

#[derive(Default)]
pub(super) struct People<'a> {
    // Retain a reported ID with no anchor so a later death cannot reopen the same finding.
    deaths: BTreeMap<&'a str, Option<Anchor<'a>>>,
    not_present: bool,
}

impl<'a> People<'a> {
    pub(super) fn observe(&mut self, p: &Passage<'a, '_>, out: &mut StateReport) {
        if p.index == 0 {
            self.not_present = !self.deaths.is_empty() && p.scene_has(NOT_PRESENT);
        }
        if out.truncated
            || !p.narrated
            || p.claims.is_empty()
            || p.mentions.is_empty()
            || p.has(DOUBT)
        {
            return;
        }
        for &word in p.words {
            if let Some(person) = memorial_name(p, word).and_then(|m| p.identity(m)) {
                self.record(person, p.anchor, out);
                if out.truncated {
                    return;
                }
            }
        }
        for claim in p.claims {
            let prop = &claim.proposition;
            let victim = death_role(p, prop);
            if let Some(role) = victim
                && let Some(person) = participant(p, prop, role).and_then(|m| p.identity(m))
            {
                self.record(person, p.anchor, out);
                if out.truncated {
                    return;
                }
            }
            if !self.not_present
                && !self.deaths.is_empty()
                && prop.kind == PropositionKind::Action
                && victim != Some(SemanticRole::Agent)
                && prop.qualifiers.is_empty()
                && let Some(actor) = participant(p, prop, SemanticRole::Agent)
                && let Some(id) = p.identity(actor)
                && let Some(slot) = self.deaths.get_mut(id)
                && let Some(death) = *slot
                && death.id != p.anchor.id
                && death.precedes(p.anchor)
            {
                out.emit(
                    "dead_character_acts",
                    format!("{id}:{}:{}", death.id, p.anchor.id),
                    vec![p.slice(actor.span).to_owned()],
                    &[death, p.anchor],
                );
                *slot = None;
                if out.truncated {
                    return;
                }
            }
        }
    }

    fn record(&mut self, id: &'a str, anchor: Anchor<'a>, out: &mut StateReport) {
        if self.deaths.contains_key(id) {
            return;
        }
        if self.deaths.len() >= MAX_TRACKED {
            out.truncated = true;
            return;
        }
        self.deaths.insert(id, Some(anchor));
    }
}

fn death_role(p: &Passage<'_, '_>, prop: &Proposition) -> Option<SemanticRole> {
    use PropositionKind::{Action, State, StateChange};
    use SemanticRole::{Agent, Patient, Theme};
    let verb = p.slice(prop.predicate);
    let drowned = verb.eq_ignore_ascii_case("drowned");
    let fatal = drowned
        || [
            "killed", "slain", "murdered", "executed", "buried", "hanged",
        ]
        .iter()
        .any(|v| verb.eq_ignore_ascii_case(v));
    let has = |role| prop.arguments.iter().any(|a| a.role == role);
    match prop.kind {
        State | StateChange if fatal => prop.holder_role().filter(|&role| role != Agent),
        State | StateChange
            if argument(prop, SemanticRole::State)
                .is_some_and(|s| p.slice(s.span).eq_ignore_ascii_case("dead")) =>
        {
            prop.holder_role()
        }
        State | StateChange if verb.eq_ignore_ascii_case("died") => prop.holder_role(),
        Action if verb.eq_ignore_ascii_case("died") => Some(Agent),
        Action if fatal && has(Patient) => Some(Patient),
        Action if fatal && has(Theme) => Some(Theme),
        Action if drowned => Some(Agent),
        _ => None,
    }
}

fn participant<'a>(
    p: &Passage<'a, '_>,
    prop: &Proposition,
    role: SemanticRole,
) -> Option<&'a CharacterMention> {
    let arg = argument(prop, role)?;
    let person = explicit_name(p, arg.span)?;
    (arg.entity.as_ref() == Some(&person.id)).then_some(person)
}

fn memorial_name<'a>(p: &Passage<'a, '_>, word: bluepencil::Span) -> Option<&'a CharacterMention> {
    if !DEATH_NOUN
        .iter()
        .any(|n| p.word(word).eq_ignore_ascii_case(n))
    {
        return None;
    }
    let i = p.mentions.partition_point(|m| m.span[0] < word.start);
    let m = p.mentions[..i].last()?;
    let suffix = p.text.get(m.span[1]..word.start)?.trim_end();
    if !matches!(suffix, "'s" | "’s")
        || !p.claims.iter().any(|claim| {
            let [start, end] = claim.proposition.span;
            start <= m.span[0] && word.end <= end
        })
    {
        return None;
    }
    explicit_name(p, m.span)
}

pub(super) fn explicit_name<'a>(
    p: &Passage<'a, '_>,
    [start, end]: [usize; 2],
) -> Option<&'a CharacterMention> {
    let i = p.mentions.partition_point(|m| m.span[0] < start);
    let m = p.mentions.get(i)?;
    if m.span != [start, end]
        || m.kind != MentionKind::Name
        || !supported_identity(m.confidence)
        || p.mentions[..i]
            .last()
            .is_some_and(|prev| prev.span[1] > start)
        || p.mentions.get(i + 1).is_some_and(|next| next.span[0] < end)
    {
        return None;
    }
    validate_id(&m.id).ok()?;
    Some(m)
}
