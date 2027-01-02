use super::context::{WorldData, interrupted};
use super::{
    Coverage, Diagnostic, Manuscript, Scene, Status,
    config::Intention,
    finding::{Confidence, Evidence, EvidenceRole, Finding, Scope, Severity},
};
use crate::{Result, continuity::entity::CorrectionAction};
use narrative_graph::{
    BindingBasis, ClaimContext, DocumentAnalysis, LockState, PossessionKind, Proposition,
    PropositionArgument, PropositionKind, SemanticRole,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, Weak},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct EventSelection {
    pub location: bool,
    pub attribute: bool,
    pub object: bool,
    pub presence: bool,
}
impl EventSelection {
    pub fn enabled(&self) -> bool {
        self.location || self.attribute || self.object || self.presence
    }
    fn includes(&self, kind: &EventKind) -> bool {
        match kind {
            EventKind::Location(_) | EventKind::Lock | EventKind::Release => self.location,
            EventKind::Attribute(_) => self.attribute,
            EventKind::Object(..) | EventKind::ObjectTransfer(_) => self.object,
        }
    }
}
#[derive(Debug, Clone)]
pub(crate) struct Event {
    pub start: usize,
    pub end: usize,
    pub character: String,
    pub kind: EventKind,
    pub range: Option<super::TextRange>,
}
#[derive(Debug, Clone)]
pub(crate) enum EventKind {
    Location(String),
    Lock,
    Release,
    Attribute(String),
    Object(String, String),
    ObjectTransfer(String),
}

#[derive(Debug, Clone)]
pub(super) struct Presence {
    pub(super) span: Span,
    pub(super) actor: Box<str>,
    pub(super) place: Box<str>,
    pub(super) present: bool,
}

impl Presence {
    pub(super) fn retained_bytes(&self) -> usize {
        self.actor.len() + self.place.len()
    }
}

pub(super) const PRESENCE_BYTES: usize = 512;
const PLACE_CHARS: usize = 80;
const TRANSFER_CHARS: usize = 256;

fn fits(text: &str, characters: usize) -> bool {
    text.chars().nth(characters).is_none()
}

type Span = [usize; 2];

fn phrase(text: &str, [a, b]: Span) -> &str {
    &text[a..b]
}

fn without_article(value: &str) -> &str {
    value
        .split_once(char::is_whitespace)
        .filter(|(word, _)| word.eq_ignore_ascii_case("the"))
        .map_or(value, |(_, noun)| noun.trim_start())
}

fn place(value: &str) -> Option<String> {
    let value = without_article(value);
    (!value.is_empty() && fits(value, PLACE_CHARS)).then(|| normalize(value))
}

fn location(value: &str) -> Option<String> {
    let (relation, noun) = value.split_once(char::is_whitespace)?;
    match relation.to_ascii_lowercase().as_str() {
        "in" | "inside" | "at" | "on" | "under" => place(noun.trim_start()),
        _ => None,
    }
}

fn object(value: &str) -> Option<String> {
    let noun = without_article(value).to_ascii_lowercase();
    matches!(noun.as_str(), "key" | "sword" | "letter" | "ring" | "book").then_some(noun)
}

fn moved_object(text: &str, p: &Proposition, picked: bool) -> Option<String> {
    let theme = argument(p, SemanticRole::Theme)?;
    let mut noun = phrase(text, theme.span);
    if picked {
        let (up, rest) = noun.split_once(char::is_whitespace)?;
        if !up.eq_ignore_ascii_case("up") {
            return None;
        }
        noun = rest.trim_start();
    }
    let bare = without_article(noun);
    let word = bare.split_whitespace().next()?;
    let end = theme.span[1] - bare.len() + word.len();
    object(word).filter(|_| end <= p.span[1] && fits(&text[end..p.span[1]], TRANSFER_CHARS))
}

fn eye_color(value: &str) -> Option<String> {
    let color = value.to_ascii_lowercase();
    match color.as_str() {
        "grey" => Some("gray".into()),
        "blue" | "brown" | "green" | "gray" | "hazel" | "black" | "amber" | "violet" | "red" => {
            Some(color)
        }
        _ => None,
    }
}

fn doorway(value: &str) -> bool {
    matches!(
        without_article(value).to_ascii_lowercase().as_str(),
        "door" | "gate" | "exit"
    )
}

pub(super) fn asserted(claim: &ClaimContext<'_>) -> bool {
    claim.proposition.is_positive_narrator_assertion()
        && claim.proposition.speaker.is_none()
        && claim.voice.is_none()
        && !claim.disputed_voice
        && !claim.disputed_scope
        && claim.governor.is_none()
        && !matches!(claim.basis, BindingBasis::Rejected | BindingBasis::Disputed)
}

pub(super) fn argument(p: &Proposition, role: SemanticRole) -> Option<&PropositionArgument> {
    let mut matches = p.arguments.iter().filter(|a| a.role == role);
    let first = matches.next()?;
    matches.next().is_none().then_some(first)
}

fn subject<'a>(claim: &'a ClaimContext<'_>) -> Option<&'a PropositionArgument> {
    let p = &claim.proposition;
    if p.holder_role().is_some() {
        return claim.holder.map(|i| &p.arguments[i]);
    }
    argument(p, SemanticRole::Subject).or_else(|| argument(p, SemanticRole::Agent))
}

fn name_key(value: &str) -> String {
    super::context::graph_entity_id(value).to_uppercase()
}

#[derive(Debug)]
pub(crate) struct Parser {
    names: BTreeMap<String, String>,
    corrections: BTreeMap<String, Option<String>>,
}

impl Parser {
    pub(crate) fn new(
        characters: &[String],
        corrections: &[crate::continuity::entity::EntityCorrection],
    ) -> Self {
        let mut decisions = BTreeMap::new();
        for correction in corrections {
            let name = match &correction.action {
                CorrectionAction::Assign { canonical } => Some(canonical.clone()),
                CorrectionAction::Reject => None,
            };
            decisions.insert(name_key(&correction.surface), name);
        }
        let names = characters
            .iter()
            .chain(decisions.values().flatten())
            .map(|name| (name_key(name), name.clone()))
            .collect();
        Self {
            names,
            corrections: decisions,
        }
    }

    fn actor(&self, surface: &str, entity: Option<&str>) -> Option<&str> {
        if !self.corrections.is_empty()
            && let Some(decision) = self.corrections.get(&name_key(surface))
        {
            return decision.as_deref();
        }
        entity
            .and_then(|id| self.names.get(&name_key(id)))
            .or_else(|| self.names.get(&name_key(surface)))
            .map(String::as_str)
    }

    fn rejected(&self, surface: &str) -> bool {
        !self.corrections.is_empty()
            && matches!(self.corrections.get(&name_key(surface)), Some(None))
    }

    fn presence_actor(
        &self,
        text: &str,
        graph: &DocumentAnalysis,
        actor: &PropositionArgument,
    ) -> Option<Box<str>> {
        // Graph binds and verifies state holders. Action agents retain the original ID.
        if actor.role == SemanticRole::Agent {
            if !self.corrections.is_empty()
                && let Some(decision) = self.corrections.get(&name_key(phrase(text, actor.span)))
            {
                return decision
                    .as_deref()
                    .map(|name| super::context::graph_entity_id(name).into());
            }
            let first = graph
                .mentions
                .partition_point(|m| m.span[0] < actor.span[0]);
            if graph.mentions[first..]
                .iter()
                .take_while(|m| m.span[0] == actor.span[0])
                .any(|m| {
                    m.span == actor.span
                        && (actor.entity.as_ref() != Some(&m.id)
                            || !super::upstream::supported_identity(m.confidence))
                })
            {
                return None;
            }
        }
        let id = actor.entity.as_deref()?;
        super::config::validate_id(id).ok()?;
        Some(id.into())
    }

    fn presence(
        &self,
        text: &str,
        graph: &DocumentAnalysis,
        p: &Proposition,
        actor: &PropositionArgument,
        verb: &str,
    ) -> Option<Presence> {
        use SemanticRole::{Agent, Location, Source, State, Subject, Theme};
        let (present, role) = match (p.kind, actor.role, verb) {
            (PropositionKind::Action, Agent, "stayed" | "remained" | "waited") => (true, Location),
            (PropositionKind::Action, Agent, "left") => (false, Theme),
            (PropositionKind::Action, Agent, "departed" | "withdrew") => (false, Source),
            (PropositionKind::State, Subject, "is" | "was")
                if phrase(text, argument(p, State)?.span).eq_ignore_ascii_case("present") =>
            {
                (true, Location)
            }
            _ => return None,
        };
        if p.listener.is_some()
            || !p.qualifiers.is_empty()
            || p.span[1] - p.span[0] > PRESENCE_BYTES
        {
            return None;
        }
        let mut site = None;
        for a in &p.arguments {
            if a.span[0] < p.span[0] || a.span[1] > p.span[1] {
                return None;
            }
            if a.role == actor.role || (a.role == State && p.kind == PropositionKind::State) {
                continue;
            }
            if a.role != role || site.replace(phrase(text, a.span)).is_some() {
                return None;
            }
        }
        let place = if let Some(mut noun) = site {
            if role == Location {
                let (relation, rest) = noun.split_once(char::is_whitespace)?;
                if !matches!(
                    relation.to_ascii_lowercase().as_str(),
                    "in" | "inside" | "at" | "near"
                ) {
                    return None;
                }
                noun = rest.trim_start();
            }
            let noun = without_article(noun);
            if noun.is_empty() || noun.split_whitespace().nth(4).is_some() {
                return None;
            }
            normalize(noun).into_boxed_str()
        } else {
            Box::default()
        };
        Some(Presence {
            span: p.span,
            actor: self.presence_actor(text, graph, actor)?,
            place,
            present,
        })
    }

    pub(super) fn extract_bounded(
        &self,
        text: &str,
        graph: &DocumentAnalysis,
        claims: &[ClaimContext<'_>],
        limit: usize,
        selection: EventSelection,
    ) -> (Vec<Event>, Vec<Presence>) {
        let mut events = Vec::new();
        let mut presence = Vec::new();
        let mut covered = BTreeSet::new();
        let locks = graph.locks.iter().filter_map(|lock| {
            if !selection.location || !doorway(&lock.object) {
                return None;
            }
            let kind = match lock.state {
                LockState::Locked => EventKind::Lock,
                LockState::Unlocked => EventKind::Release,
            };
            Some((lock.trigger, lock.span, None, kind))
        });
        let transfers = graph.transfers.iter().filter_map(|transfer| {
            if !selection.object {
                return None;
            }
            Some((
                transfer.trigger,
                transfer.span,
                None,
                EventKind::ObjectTransfer(object(&transfer.object)?),
            ))
        });
        let possessions = graph.story.possessions.iter().filter_map(|change| {
            if !selection.object
                || !matches!(
                    change.kind,
                    PossessionKind::Takes
                        | PossessionKind::Gives
                        | PossessionKind::Loses
                        | PossessionKind::Hides
                )
            {
                return None;
            }
            let span = [
                change.trigger[0].min(change.thing[0]),
                change.trigger[1].max(change.thing[1]),
            ];
            Some((
                change.trigger,
                span,
                None,
                EventKind::ObjectTransfer(object(phrase(text, change.thing))?),
            ))
        });
        let attributes = graph.attributes.iter().filter_map(|attribute| {
            if !selection.attribute || attribute.attribute != "eyes" {
                return None;
            }
            Some((
                attribute.span,
                attribute.span,
                Some(attribute.subject.as_str()),
                EventKind::Attribute(eye_color(&attribute.value)?),
            ))
        });
        // A typed observation and its predicate describe a single transition. The
        // predicate also carries any denial, reported speech or hypothetical scope.
        for (cue, span, actor, kind) in locks.chain(transfers).chain(possessions).chain(attributes)
        {
            if events.len() > limit {
                break;
            }
            let index = claims.partition_point(|c| c.proposition.predicate[0] < cue[0]);
            let claim = claims
                .get(index)
                .filter(|c| c.proposition.predicate[0] < cue[1]);
            if claim.is_some_and(|c| !asserted(c)) {
                continue;
            }
            let passage = claim.map_or(span, |c| c.proposition.span);
            let anchor = claim.map_or(cue, |c| c.proposition.predicate);
            let source = claim.and_then(subject).map(|a| phrase(text, a.span));
            if source.is_some_and(|s| self.rejected(s)) {
                continue;
            }
            let character = if let Some(id) = actor {
                let Some(name) = self.actor(source.unwrap_or(id), Some(id)) else {
                    continue;
                };
                name
            } else {
                ""
            };
            if matches!(kind, EventKind::ObjectTransfer(_))
                && !fits(&text[span[1]..passage[1].max(span[1])], TRANSFER_CHARS)
            {
                continue;
            }
            if covered.insert(anchor) {
                events.push(Event::new(text, passage, character, kind));
            }
        }

        for claim in claims {
            if events.len() > limit {
                break;
            }
            let p = &claim.proposition;
            if !asserted(claim) || covered.contains(&p.predicate) {
                continue;
            }
            let Some(arg) = subject(claim) else {
                continue;
            };
            let surface = phrase(text, arg.span);
            if self.rejected(surface) {
                continue;
            }
            let actor = || self.actor(surface, arg.entity.as_deref());
            let verb = phrase(text, p.predicate).to_ascii_lowercase();
            if selection.presence
                && presence.len() <= limit
                && let Some(item) = self.presence(text, graph, p, arg, &verb)
            {
                presence.push(item);
            }
            let value = |role| argument(p, role).map(|a| phrase(text, a.span));
            let mut push = |character: &str, kind| {
                if events.len() <= limit && selection.includes(&kind) {
                    events.push(Event::new(text, p.span, character, kind));
                }
            };
            use SemanticRole::{Destination, Location, Source, Theme};
            match verb.as_str() {
                "was" | "is" | "trapped" | "locked" if value(Location).is_some() => {
                    let Some(place) = value(Location).and_then(location) else {
                        continue;
                    };
                    if let Some(character) = actor() {
                        push(character, EventKind::Location(place));
                        if matches!(verb.as_str(), "locked" | "trapped") {
                            push(character, EventKind::Lock);
                        }
                    } else if let Some(object) = object(surface) {
                        push("", EventKind::Object(object, place));
                    }
                }
                "entered" | "walked" => {
                    let target = if verb == "entered" {
                        Theme
                    } else {
                        Destination
                    };
                    if let Some(character) = actor()
                        && let Some(place) = value(target).and_then(place)
                    {
                        push(character, EventKind::Location(place));
                    }
                }
                "escaped" | "released" if value(Source).and_then(place).is_some() => {
                    if let Some(character) = actor() {
                        push(character, EventKind::Release);
                    }
                }
                "locked" | "unlocked" | "bolted" | "unbolted" | "barred" | "unbarred"
                | "sealed" | "unsealed"
                    if value(Theme).is_some_and(doorway) || doorway(surface) =>
                {
                    let kind = if verb.starts_with("un") {
                        EventKind::Release
                    } else {
                        EventKind::Lock
                    };
                    push("", kind);
                }
                "moved" | "carried" | "took" | "picked" | "gave" | "handed"
                    if selection.object && actor().is_some() =>
                {
                    if let Some(item) = moved_object(text, p, verb == "picked") {
                        push("", EventKind::ObjectTransfer(item));
                    }
                }
                _ if selection.attribute
                    && value(Theme).is_some_and(|v| v.eq_ignore_ascii_case("eyes")) =>
                {
                    if let Some(color) = eye_color(&verb)
                        && let Some(character) = actor()
                    {
                        push(character, EventKind::Attribute(color));
                    }
                }
                _ => {}
            }
        }
        if !events.is_empty() {
            let offsets = crate::substrate::offsets::OffsetIndex::new(text)
                .expect("scene fits offset coordinates");
            for e in &mut events {
                e.range = Some(
                    super::TextRange::indexed(&offsets, e.start, e.end)
                        .expect("validated Graph event span"),
                );
            }
        }
        events.sort_by_key(|e| (e.start, e.end));
        (events, presence)
    }
}

impl Event {
    fn new(text: &str, [start, mut end]: Span, character: &str, kind: EventKind) -> Self {
        // Graph clauses end at the final token. Preserve the original terminal
        // punctuation in reader-facing evidence when it immediately follows.
        if matches!(text.as_bytes().get(end).copied(), Some(b'.' | b'!' | b';')) {
            end += 1;
        }
        Self {
            start,
            end,
            character: character.to_owned(),
            kind,
            range: None,
        }
    }
}

fn normalize(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReaderKnowledge {
    pub after_scene_id: String,
    pub introduced: Vec<Evidence>,
}
#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChronologyReport {
    pub lanes: BTreeMap<String, Vec<String>>,
    pub ambiguous_scene_ids: Vec<String>,
    pub reader_knowledge: Vec<ReaderKnowledge>,
}

fn evidence(manuscript: &Manuscript, scene: &Scene, event: &Event, role: EvidenceRole) -> Evidence {
    let range = event
        .range
        .as_ref()
        .expect("indexed original event")
        .clone();
    Evidence {
        document_id: manuscript.document_id.clone(),
        scene_id: scene.id.clone(),
        quote: scene.text[event.start..event.end].into(),
        role,
        range,
        context: Some(super::finding::context(&scene.text, event.start, event.end)),
    }
}
fn conflict(
    rule: &str,
    message: String,
    current: Evidence,
    prior: &Evidence,
    score: f64,
) -> Finding {
    let scene_id = current.scene_id.clone();
    let mut prior = prior.clone();
    prior.role = EvidenceRole::Conflict;
    Finding {
        document_id: current.document_id.clone(),
        rule_id: rule.into(),
        analyzer: "continuity".into(),
        severity: Severity::Warning,
        message,
        suggestion: "Check both passages; show the transition or record the intended exception."
            .into(),
        confidence: Confidence::heuristic(
            score,
            "explicit-state-v1; absence of an observed transition is not proof of an error",
        ),
        scope: Scope::Passage { scene_id },
        evidence: vec![current, prior],
        fingerprint: String::new(),
    }
}

type StateEntry = (String, Evidence);
type LockEntry = (String, Evidence, Evidence);

#[derive(Debug, Clone, Default, PartialEq)]
struct State {
    locations: BTreeMap<String, StateEntry>,
    locks: BTreeMap<String, LockEntry>,
    attributes: BTreeMap<String, StateEntry>,
    objects: BTreeMap<String, StateEntry>,
}
impl State {
    fn retained_bytes(&self) -> usize {
        use super::finding::evidence_heap_bytes;
        [&self.locations, &self.attributes, &self.objects]
            .into_iter()
            .flat_map(|map| map.iter())
            .map(|(key, (value, source))| {
                key.len()
                    + value.len()
                    + evidence_heap_bytes(source)
                    + size_of::<(String, StateEntry)>()
                    + 64
            })
            .sum::<usize>()
            + self
                .locks
                .iter()
                .map(|(key, (value, a, b))| {
                    key.len()
                        + value.len()
                        + evidence_heap_bytes(a)
                        + evidence_heap_bytes(b)
                        + size_of::<(String, LockEntry)>()
                        + 64
                })
                .sum::<usize>()
    }
}

#[derive(Debug)]
struct Checkpoint {
    inputs: Vec<(String, Weak<WorldData>, bool)>,
    before: Arc<State>,
    after: Arc<State>,
    findings: Vec<Finding>,
    diagnostics: Vec<Diagnostic>,
    charge: usize,
}

#[derive(Debug, Default)]
pub(super) struct Checkpoints {
    entries: BTreeMap<String, Checkpoint>,
    pub(super) budget: usize,
    pub(super) bytes: usize,
}

pub(crate) fn analyze(
    manuscript: &Manuscript,
    data: &[super::semantic::SceneData<'_>],
    eligible: usize,
    emit: &mut dyn FnMut(Finding),
    diagnostics: &mut Vec<Diagnostic>,
    cancelled: &dyn Fn() -> bool,
    cache: &mut Checkpoints,
) -> Result<(ChronologyReport, Coverage)> {
    let mut report = ChronologyReport::default();
    let mut seen = BTreeSet::new();
    for (scene, (local, supplied)) in manuscript.scenes.iter().zip(data) {
        let mut introduced = Vec::new();
        if cancelled() {
            return Err(interrupted());
        }
        if local.world.limited {
            diagnostics.push(Diagnostic {
                code: "world_candidate_limit".into(),
                message: format!(
                    "Scene world events exceed {}.",
                    manuscript.configuration.limits.scene_candidates * 2
                ),
                scene_ids: vec![scene.id.clone()],
            });
        }
        if manuscript.configuration.chronology
            && let Some(graph) = supplied.or_else(|| local.graph())
            && !graph.knowledge.is_empty()
        {
            let offsets = crate::substrate::offsets::OffsetIndex::new(&scene.text)?;
            for fact in &graph.knowledge {
                let [start, end] = fact.content;
                let text = &scene.text[start..end];
                if !text.trim().is_empty() && seen.insert(normalize(text)) {
                    introduced.push(Evidence {
                        document_id: manuscript.document_id.clone(),
                        scene_id: scene.id.clone(),
                        range: super::TextRange::indexed(&offsets, start, end)?,
                        quote: text.into(),
                        role: EvidenceRole::Context,
                        context: Some(super::finding::context(&scene.text, start, end)),
                    });
                }
            }
        }
        report.reader_knowledge.push(ReaderKnowledge {
            after_scene_id: scene.id.clone(),
            introduced,
        });
    }
    let mut lanes: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    if manuscript.configuration.chronology {
        let mut keys = BTreeMap::<(String, String), Vec<usize>>::new();
        let mut missing_lanes = BTreeSet::new();
        let mut unknown_lane = false;
        for (i, scene) in manuscript.scenes.iter().enumerate() {
            if let Some(c) = &scene.chronology {
                keys.entry((c.lane.clone(), c.key.clone()))
                    .or_default()
                    .push(i);
            } else {
                report.ambiguous_scene_ids.push(scene.id.clone());
                if let Some(lane) = &scene.chronology_lane {
                    missing_lanes.insert(lane.clone());
                } else {
                    unknown_lane = true;
                }
            }
        }
        if unknown_lane {
            keys.clear();
            report.ambiguous_scene_ids = manuscript.scenes.iter().map(|s| s.id.clone()).collect();
        }
        for ((lane, _), indices) in keys {
            if missing_lanes.contains(&lane) {
                report
                    .ambiguous_scene_ids
                    .extend(indices.iter().map(|i| manuscript.scenes[*i].id.clone()));
                continue;
            }
            if indices.len() > 1 {
                report
                    .ambiguous_scene_ids
                    .extend(indices.iter().map(|i| manuscript.scenes[*i].id.clone()));
            }
            lanes.entry(lane).or_default().extend(indices);
        }
        if !report.ambiguous_scene_ids.is_empty() {
            diagnostics.push(Diagnostic { code: "chronology_ambiguous".into(), message: "Missing keys prevent comparisons in the affected lane, or across all lanes when the lane is unknown; ties form local uncertainty barriers. No order or cross-lane state is inferred.".into(), scene_ids: report.ambiguous_scene_ids.clone() });
        }
    } else {
        lanes.insert(
            "presentation".into(),
            (0..manuscript.scenes.len()).collect(),
        );
    }
    let mut analyzed = 0;
    let ambiguous = report
        .ambiguous_scene_ids
        .iter()
        .map(String::as_str)
        .collect::<BTreeSet<_>>();
    let mut next = Checkpoints {
        budget: cache.budget,
        ..Default::default()
    };
    for (lane, indices) in lanes {
        report.lanes.insert(
            lane,
            indices
                .iter()
                .map(|i| manuscript.scenes[*i].id.clone())
                .collect(),
        );
        let mut state = Arc::new(State::default());
        for chunk in indices.chunks(32) {
            if cancelled() {
                *cache = next;
                return Err(interrupted());
            }
            let key = &manuscript.scenes[chunk[0]].id;
            let blocked = |i: usize| {
                data[i].0.world.limited
                    || data[i].0.graph_incomplete()
                    || ambiguous.contains(manuscript.scenes[i].id.as_str())
                    || manuscript.scenes[i]
                        .intentions
                        .contains(&Intention::Supernatural)
            };
            analyzed += chunk
                .iter()
                .filter(|&&i| !blocked(i) && data[i].0.nonempty())
                .count();
            if let Some(old) = cache.entries.remove(key)
                && old.inputs.len() == chunk.len()
                && old
                    .inputs
                    .iter()
                    .zip(chunk)
                    .all(|((id, world, barrier), &i)| {
                        id == &manuscript.scenes[i].id
                            && *barrier == blocked(i)
                            && Weak::ptr_eq(world, &Arc::downgrade(&data[i].0.world))
                    })
                && (Arc::ptr_eq(&state, &old.before) || *state == *old.before)
            {
                state = Arc::clone(&old.after);
                for finding in &old.findings {
                    emit(finding.clone());
                }
                diagnostics.extend(old.diagnostics.iter().cloned());
                if old.charge <= next.budget.saturating_sub(next.bytes) {
                    next.bytes += old.charge;
                    next.entries.insert(key.clone(), old);
                }
                continue;
            }
            let track = next.bytes < next.budget;
            let before = track.then(|| Arc::clone(&state));
            let mut chunk_findings = Vec::new();
            let mut chunk_diagnostics = Vec::new();
            for &i in chunk {
                if cancelled() {
                    *cache = next;
                    return Err(interrupted());
                }
                if blocked(i) {
                    state = Arc::new(State::default());
                    continue;
                }
                if !data[i].0.world.events.is_empty()
                    && let Err(error) = apply(
                        manuscript,
                        &manuscript.scenes[i],
                        &data[i].0.world.events,
                        Arc::make_mut(&mut state),
                        &mut |finding| {
                            if track {
                                chunk_findings.push(finding.clone());
                            }
                            emit(finding);
                        },
                        &mut chunk_diagnostics,
                        cancelled,
                    )
                {
                    *cache = next;
                    return Err(error);
                }
            }
            diagnostics.extend(chunk_diagnostics.iter().cloned());
            if let Some(before) = before {
                let charge = before.retained_bytes()
                    + state.retained_bytes()
                    + size_of::<Checkpoint>()
                    + 512
                    + chunk
                        .iter()
                        .map(|&i| 64 + manuscript.scenes[i].id.len())
                        .sum::<usize>()
                    + chunk_findings
                        .iter()
                        .map(|f| size_of::<Finding>() + super::finding::finding_heap_bytes(f))
                        .sum::<usize>()
                        * 2
                    + chunk_diagnostics.len() * 1024;
                if charge <= next.budget.saturating_sub(next.bytes) {
                    next.entries.insert(
                        key.clone(),
                        Checkpoint {
                            inputs: chunk
                                .iter()
                                .map(|&i| {
                                    (
                                        manuscript.scenes[i].id.clone(),
                                        Arc::downgrade(&data[i].0.world),
                                        blocked(i),
                                    )
                                })
                                .collect(),
                            before,
                            after: Arc::clone(&state),
                            findings: chunk_findings,
                            diagnostics: chunk_diagnostics,
                            charge,
                        },
                    );
                    next.bytes += charge;
                }
            }
        }
    }
    *cache = next;
    let status = if eligible == 0 {
        Status::InsufficientInput
    } else if analyzed < eligible {
        Status::HeuristicFallback
    } else {
        Status::Complete
    };
    Ok((
        report,
        Coverage {
            analyzer: "continuity".into(),
            status,
            total_units: manuscript.scenes.len(),
            analyzed_units: analyzed,
            unit: "scenes".into(),
            diagnostics: vec![
                "Comparisons use explicit Graph evidence for constrained locations, eye colors and object locations. Other states remain unknown.".into(),
            ],
        },
    ))
}
fn apply(
    manuscript: &Manuscript,
    scene: &Scene,
    events: &[Event],
    state: &mut State,
    emit: &mut dyn FnMut(Finding),
    diagnostics: &mut Vec<Diagnostic>,
    cancelled: &dyn Fn() -> bool,
) -> Result<()> {
    let State {
        locations,
        locks,
        attributes,
        objects,
    } = state;
    let mut present = BTreeSet::new();
    for (i, event) in events.iter().enumerate() {
        if i % 256 == 0 && cancelled() {
            return Err(interrupted());
        }
        let current = evidence(manuscript, scene, event, EvidenceRole::Primary);
        match &event.kind {
            EventKind::Location(place) => {
                if let Some((locked, prior, constraint)) = locks.get(&event.character)
                    && locked != place
                {
                    let mut finding = conflict(
                        "NL-CONTINUITY-LOCKED",
                        format!(
                            "{} moves from a constrained location without an observed release.",
                            event.character
                        ),
                        current.clone(),
                        prior,
                        0.8,
                    );
                    if constraint.range != prior.range || constraint.scene_id != prior.scene_id {
                        let mut supporting = constraint.clone();
                        supporting.role = EvidenceRole::Context;
                        finding.evidence.push(supporting);
                    }
                    emit(finding);
                }
                locations.insert(event.character.clone(), (place.clone(), current.clone()));
                present.insert(event.character.clone());
            }
            EventKind::Lock => {
                let targets = if event.character.is_empty() {
                    let places = present
                        .iter()
                        .filter_map(|c| locations.get(c).map(|(place, _)| place))
                        .collect::<BTreeSet<_>>();
                    if places.len() > 1 {
                        diagnostics.push(Diagnostic{code:"ambiguous_constraint".into(),message:"An unscoped door constraint cannot identify which of several locations it affects.".into(),scene_ids:vec![scene.id.clone()]});
                        Vec::new()
                    } else {
                        present.iter().cloned().collect::<Vec<_>>()
                    }
                } else {
                    vec![event.character.clone()]
                };
                for c in targets {
                    if let Some((place, location)) = locations.get(&c) {
                        locks.insert(c, (place.clone(), location.clone(), current.clone()));
                    }
                }
            }
            EventKind::Release => {
                if event.character.is_empty() {
                    if locks
                        .values()
                        .map(|(place, _, _)| place)
                        .collect::<BTreeSet<_>>()
                        .len()
                        > 1
                    {
                        diagnostics.push(Diagnostic {
                            code: "ambiguous_constraint".into(),
                            message:
                                "An unscoped release makes several active constraints uncertain."
                                    .into(),
                            scene_ids: vec![scene.id.clone()],
                        });
                    }
                    locks.clear();
                } else {
                    locks.remove(&event.character);
                }
            }
            EventKind::Attribute(value) => {
                if let Some((before, prior)) = attributes.get(&event.character)
                    && before != value
                {
                    emit(conflict(
                        "NL-CONTINUITY-ATTRIBUTE",
                        format!("{} has conflicting eye colors.", event.character),
                        current.clone(),
                        prior,
                        0.8,
                    ));
                }
                attributes.insert(event.character.clone(), (value.clone(), current));
            }
            EventKind::Object(object, place) => {
                if let Some((before, prior)) = objects.get(object)
                    && before != place
                {
                    emit(conflict(
                        "NL-CONTINUITY-OBJECT",
                        format!("The {object} changes location without an observed transfer."),
                        current.clone(),
                        prior,
                        0.5,
                    ));
                }
                objects.insert(object.clone(), (place.clone(), current));
            }
            EventKind::ObjectTransfer(object) => {
                objects.remove(object);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::continuity::entity::EntityCorrection;
    use crate::manuscript::{TextRange, extract_graph, graph_document::with_claims};

    const ALL: EventSelection = EventSelection {
        location: true,
        attribute: true,
        object: true,
        presence: true,
    };

    fn projections(
        text: &str,
        graph: &DocumentAnalysis,
        corrections: &[EntityCorrection],
        limit: usize,
    ) -> (Vec<Event>, Vec<Presence>) {
        let parser = Parser::new(&["Ann".into(), "Zoë".into()], corrections);
        with_claims(graph, text, corrections, |claims| {
            Ok(parser.extract_bounded(text, graph, claims, limit, ALL))
        })
        .unwrap()
    }

    fn project(
        text: &str,
        graph: &DocumentAnalysis,
        corrections: &[EntityCorrection],
        limit: usize,
    ) -> Vec<Event> {
        projections(text, graph, corrections, limit).0
    }

    #[test]
    fn presence_requires_supported_claims_and_keeps_a_separate_limit() {
        let text = "Alice stayed in the cellar. Alice left the cellar. Alice was present in the cellar. Ann entered the hall.";
        let mut graph = extract_graph(text, &Default::default()).unwrap();
        let (events, presence) = projections(text, &graph, &[], 1);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].character, "Ann");
        assert_eq!(presence.len(), 2);
        assert!(presence[0].present && !presence[1].present);
        assert!(
            presence
                .iter()
                .all(|p| p.actor.as_ref() == "alice" && p.place.as_ref() == "cellar")
        );

        let mut decision = EntityCorrection {
            surface: "Alice".into(),
            action: CorrectionAction::Assign {
                canonical: "Mary Ann".into(),
            },
        };
        let (_, corrected) = projections(text, &graph, std::slice::from_ref(&decision), 3);
        assert_eq!(corrected.len(), 3);
        assert!(corrected.iter().all(|p| p.actor.as_ref() == "mary_ann"));
        decision.action = CorrectionAction::Reject;
        assert!(projections(text, &graph, &[decision], 3).1.is_empty());

        graph.propositions[1].polarity = narrative_graph::Polarity::Denied;
        graph.propositions[2].modality = narrative_graph::Modality::Possible;
        for (confidence, count) in [(0.849, 0), (0.85, 1), (0.851, 1)] {
            graph.mentions[0].confidence = Some(confidence);
            assert_eq!(projections(text, &graph, &[], 3).1.len(), count);
        }
        graph.proposition_links.clear();
        graph.propositions.clear();
        assert!(projections(text, &graph, &[], 3).1.is_empty());
    }

    #[test]
    fn places_and_transfers_match_up_to_their_length_limit() {
        let events = |text: &str| {
            let graph = extract_graph(text, &Default::default()).unwrap();
            project(text, &graph, &[], 10).len()
        };
        for (characters, expected) in [(79, 1), (80, 1), (81, 0)] {
            let place = "é".repeat(characters);
            assert_eq!(events(&format!("Ann was in the {place}.")), expected);
            assert_eq!(events(&format!("The key was on {place}!")), expected);
        }
        for (characters, expected) in [(255, 1), (256, 1), (257, 0)] {
            let rest = format!(" {}", "é".repeat(characters - 1));
            assert_eq!(events(&format!("Ann took the key{rest}.")), expected);
        }
    }

    #[test]
    fn one_transition_per_observation_respects_scope_corrections_and_sources() {
        let text = "Zoë had blue eyes.";
        let mut graph = extract_graph(text, &Default::default()).unwrap();
        assert_eq!(graph.attributes.len(), 1);
        assert_eq!(graph.propositions.len(), 1);
        let reject = EntityCorrection {
            surface: "Zoë".into(),
            action: CorrectionAction::Reject,
        };
        let assign = EntityCorrection {
            surface: "Zoë".into(),
            action: CorrectionAction::Assign {
                canonical: "Ann".into(),
            },
        };
        let events = project(text, &graph, &[reject.clone(), assign.clone()], 1);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].character, "Ann");
        assert_eq!(
            events[0].range,
            Some(TextRange::new(text, 0, text.len()).unwrap())
        );
        assert!(project(text, &graph, &[assign, reject], 1).is_empty());
        graph.propositions[0].polarity = narrative_graph::Polarity::Denied;
        assert!(project(text, &graph, &[], 1).is_empty());
        graph.propositions.clear();
        assert_eq!(project(text, &graph, &[], 1).len(), 1);
        graph.attributes.clear();
        assert!(project(text, &graph, &[], 1).is_empty());
    }

    #[test]
    fn locks_keep_the_location_first_and_return_one_overflow_event() {
        let text = "Ann was trapped in the cellar. Ann walked into the hall.";
        let graph = extract_graph(text, &Default::default()).unwrap();
        for limit in [0, 1, 2, 3] {
            let events = project(text, &graph, &[], limit);
            assert_eq!(events.len(), (limit + 1).min(3));
            assert!(matches!(&events[0].kind, EventKind::Location(place) if place == "cellar"));
            if limit >= 1 {
                assert!(matches!(&events[1].kind, EventKind::Lock));
            }
        }
    }
}
