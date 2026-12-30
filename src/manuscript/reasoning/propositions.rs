use super::*;
use crate::manuscript::graph_document::{StateHolders, holder_role};
use narrative_graph::{
    Factuality, Modality, Proposition, PropositionKind, PropositionLinkKind, SemanticRole,
};

fn participant(p: &Proposition, roles: &[SemanticRole]) -> Option<String> {
    let mut ids = p
        .arguments
        .iter()
        .filter(|a| roles.contains(&a.role))
        .map(|a| a.entity.as_deref().filter(|id| validate_id(id).is_ok()));
    let id = ids.next()??;
    ids.all(|x| x == Some(id)).then(|| id.to_owned())
}

struct Spans(Vec<[usize; 2]>);

impl Spans {
    fn new(mut spans: Vec<[usize; 2]>) -> Self {
        spans.sort_unstable();
        let mut end = 0;
        for span in &mut spans {
            end = end.max(span[1]);
            span[1] = end;
        }
        Self(spans)
    }

    fn overlaps(&self, [start, end]: [usize; 2]) -> bool {
        let i = self.0.partition_point(|span| span[0] < end);
        start < end && i > 0 && self.0[i - 1][1] > start
    }
}

pub(in crate::manuscript) struct SourceScopes<'a> {
    holders: StateHolders<'a>,
    non_narrated: Spans,
    non_occurrence: Spans,
    non_testimony: Spans,
    content: BTreeMap<[usize; 2], Option<&'a Proposition>>,
    content_parents: Spans,
}

impl<'a> SourceScopes<'a> {
    pub(in crate::manuscript) fn new(
        graph: &'a DocumentAnalysis,
        corrections: &'a [crate::continuity::entity::EntityCorrection],
    ) -> Self {
        let anchors: BTreeMap<_, _> = graph
            .propositions
            .iter()
            .map(|p| (p.predicate, p))
            .collect();
        let mut children = BTreeSet::new();
        let mut content = BTreeMap::<_, Option<&Proposition>>::new();
        for link in graph
            .proposition_links
            .iter()
            .filter(|link| link.kind == PropositionLinkKind::Content)
        {
            children.insert(link.to);
            if content_role(anchors[&link.from].kind).is_some() {
                let child = anchors[&link.to];
                if child.utterance.is_some_and(|span| {
                    graph.dialogue.lines.iter().any(|line| {
                        line.span[0] < span[1]
                            && span[0] < line.span[1]
                            && !super::super::upstream::supported_identity(line.confidence)
                    })
                }) {
                    continue;
                }
                content
                    .entry(link.from)
                    .and_modify(|current| {
                        if current.is_some_and(|p| p.predicate != child.predicate) {
                            *current = None;
                        }
                    })
                    .or_insert(Some(child));
            }
        }
        let content_parents = Spans::new(content.keys().copied().collect());
        let utterances = Spans::new(
            graph
                .dialogue
                .lines
                .iter()
                .flat_map(|line| line.spoken_spans.iter().copied())
                .collect(),
        );
        let mut non_narrated = Vec::new();
        let mut non_occurrence = Vec::new();
        let mut non_testimony = Vec::new();
        for p in &graph.propositions {
            let embedded = children.contains(&p.predicate);
            let actual = p.modality == Modality::Actual;
            let narrated = actual
                && !embedded
                && p.factuality == Factuality::Asserted
                && p.utterance.is_none()
                && p.speaker.is_none()
                && p.listener.is_none()
                && !utterances.overlaps(p.predicate);
            if !narrated {
                non_narrated.push(p.predicate);
            }
            if !narrated || p.polarity != Polarity::Asserted {
                non_occurrence.push(p.predicate);
            }
            if embedded
                || !actual
                || !matches!(p.factuality, Factuality::Asserted | Factuality::Reported)
            {
                non_testimony.push(p.predicate);
            }
        }
        Self {
            holders: StateHolders::new(graph, corrections),
            non_narrated: Spans::new(non_narrated),
            non_occurrence: Spans::new(non_occurrence),
            non_testimony: Spans::new(non_testimony),
            content,
            content_parents,
        }
    }

    pub(in crate::manuscript) fn blocks_narration(&self, span: [usize; 2]) -> bool {
        self.non_narrated.overlaps(span)
    }

    pub(super) fn blocks_occurrence(&self, span: [usize; 2]) -> bool {
        self.non_occurrence.overlaps(span)
    }

    pub(super) fn blocks_testimony(&self, span: [usize; 2]) -> bool {
        self.non_testimony.overlaps(span)
    }

    pub(super) fn has_linked_content(&self, span: [usize; 2]) -> bool {
        self.content_parents.overlaps(span)
    }
}

fn scoped_key(scene: &Scene, mut key: String, unresolved: bool) -> Option<String> {
    if unresolved {
        let hash = Sha256::digest(scene.id.as_bytes());
        let scope = u128::from_be_bytes(hash[..16].try_into().expect("digest prefix"));
        key = format!("scene/{scope:032x} {key}");
    }
    validate_id(&key).ok()?;
    Some(key)
}

fn state_identity(
    p: &Proposition,
    scene: &Scene,
    read_key: impl FnOnce(&Proposition, &str) -> Option<String>,
) -> Option<String> {
    use SemanticRole::{Agent, Patient, Subject};
    let has = |role| p.arguments.iter().any(|a| a.role == role);
    let holder_role = holder_role(p);
    let mut holders = p.arguments.iter().filter(|a| a.role == holder_role);
    let holder = holders.next()?;
    if holders.next().is_some() {
        return None;
    }
    let key = if holder_role == Subject && (has(Agent) || has(Patient)) {
        let mut scoped = p.clone();
        scoped
            .arguments
            .retain(|a| !matches!(a.role, Agent | Patient));
        read_key(&scoped, &scene.text)?
    } else {
        read_key(p, &scene.text)?
    };
    scoped_key(scene, key, holder.entity.is_none())
}

fn state_fact(
    p: &Proposition,
    scene: &Scene,
    slot: SemanticRole,
    value: bool,
) -> Option<NarrativeFact> {
    if p.kind == PropositionKind::StateChange
        && p.arguments.iter().filter(|a| a.role == slot).count() != 1
    {
        return None;
    }
    let thread = state_identity(p, scene, |p, text| p.state_key(text, slot))?;
    Some(NarrativeFact {
        role: NarrativeRole::Assertion,
        thread,
        actor: None,
        counterpart: None,
        value,
    })
}

fn content_role(kind: PropositionKind) -> Option<(NarrativeRole, SemanticRole)> {
    use NarrativeRole::{Belief, Decision, Intention, Knowledge, Tell};
    use SemanticRole::{Agent, Experiencer, Speaker};
    match kind {
        PropositionKind::Resolution => Some((Decision, Agent)),
        PropositionKind::Communication => Some((Tell, Speaker)),
        PropositionKind::Knowledge => Some((Knowledge, Experiencer)),
        PropositionKind::Belief => Some((Belief, Experiencer)),
        PropositionKind::Intention | PropositionKind::Goal => Some((Intention, Experiencer)),
        _ => None,
    }
}

fn content_fact(p: &Proposition, child: &Proposition, scene: &Scene) -> Option<NarrativeFact> {
    use NarrativeRole::{Decision, Intention, Tell};
    use SemanticRole::*;
    let (role, holder) = content_role(p.kind)?;
    let actor = participant(p, &[holder])?;
    let mut counterpart = if role == Tell {
        participant(p, &[Recipient])
    } else {
        None
    };
    if child.factuality == Factuality::Reported && role == Tell {
        if child.speaker.as_deref() != Some(actor.as_str())
            || !child
                .utterance
                .is_some_and(|span| span[0] <= child.predicate[0] && child.predicate[1] <= span[1])
        {
            return None;
        }
        if let Some(listener) = &child.listener {
            validate_id(listener).ok()?;
            if counterpart.as_ref().is_some_and(|id| id != listener) {
                return None;
            }
            counterpart = Some(listener.clone());
        }
    } else if child.factuality != Factuality::Embedded
        || child.utterance.is_some()
        || child.speaker.is_some()
        || child.listener.is_some()
    {
        return None;
    }
    if child.modality != Modality::Actual
        && !(matches!(role, Intention | Decision) && child.modality == Modality::Intended)
    {
        return None;
    }
    let thread = if child.kind == PropositionKind::State {
        state_identity(child, scene, Proposition::canonical_key)?
    } else {
        let unresolved = child.arguments.iter().any(|a| {
            a.entity.is_none()
                && matches!(
                    a.role,
                    Agent
                        | Subject
                        | Patient
                        | Theme
                        | Experiencer
                        | Speaker
                        | Recipient
                        | Source
                        | Destination
                        | Location
                        | Content
                )
        });
        scoped_key(scene, child.canonical_key(&scene.text)?, unresolved)?
    };
    Some(NarrativeFact {
        role,
        thread,
        actor: Some(actor),
        counterpart,
        value: child.polarity == Polarity::Asserted,
    })
}

fn evidence_clock(scene: &Scene, p: &Proposition) -> StoryInterval {
    let (lane, key, perspective) = if let Some(time) = &scene.chronology {
        (time.lane.clone(), time.key.clone(), None)
    } else if let Some(date) = crate::manuscript::graph_document::date(p, &scene.text) {
        return date;
    } else {
        // The shared bounds express unplaced evidence without ordering its passages.
        (
            "graph/unplaced".into(),
            "unplaced".into(),
            Some(scene.id.clone()),
        )
    };
    StoryInterval {
        lane,
        earliest: key.clone(),
        latest: key,
        valid_through: None,
        perspective,
    }
}

struct ProjectedPredicate {
    observation: NarrativeObservation,
    states: Vec<NarrativeObservation>,
}

impl ProjectedPredicate {
    fn heap_bytes(&self) -> usize {
        self.observation.heap_bytes()
            + self
                .states
                .iter()
                .map(NarrativeObservation::heap_bytes)
                .sum::<usize>()
    }

    fn state_fact(&self) -> Option<&NarrativeFact> {
        let fact = &self.states.first().unwrap_or(&self.observation).fact;
        (fact.role == NarrativeRole::Assertion).then_some(fact)
    }

    fn set_interval(&mut self, interval: Option<StoryInterval>) {
        for state in &mut self.states {
            state.interval.clone_from(&interval);
        }
        self.observation.interval = interval;
    }
}

pub(super) fn project(
    document: &str,
    scene: &Scene,
    graph: &DocumentAnalysis,
    scopes: &SourceScopes<'_>,
    offsets: &OffsetIndex<'_>,
    limit: usize,
    out: &mut Projected,
) {
    let legacy = out
        .observations
        .iter()
        .filter_map(|o| o.trigger.as_ref().map(|r| [r.byte_start, r.byte_end]))
        .collect::<BTreeSet<_>>();
    let mut projected = BTreeMap::new();
    let mut ordinals = BTreeMap::<[u8; 16], usize>::new();
    let mut remaining = (4 * 1024 * 1024usize).saturating_sub(out.bytes);
    let mut count = out.observations.len();
    for p in &graph.propositions {
        if scopes.blocks_narration(p.predicate) || legacy.contains(&p.predicate) {
            continue;
        }
        let value = p.polarity == Polarity::Asserted;
        let claim = if value {
            scopes
                .content
                .get(&p.predicate)
                .copied()
                .flatten()
                .and_then(|child| {
                    let fact = content_fact(p, &scopes.holders.bind(child, &scene.text), scene)?;
                    let span = [p.span[0].min(child.span[0]), p.span[1].max(child.span[1])];
                    Some((fact, span))
                })
        } else {
            None
        };
        if value
            && claim.is_none()
            && scopes
                .content
                .get(&p.predicate)
                .copied()
                .flatten()
                .is_some_and(|child| {
                    child.canonical_key(&scene.text).is_none()
                        && scene.text[child.span[0]..child.span[1]]
                            .chars()
                            .any(char::is_control)
                })
        {
            out.omitted += 1;
            continue;
        }
        let (role, span) = match &claim {
            Some((fact, span)) => (fact.role, *span),
            None => match p.kind {
                PropositionKind::Action | PropositionKind::StateChange if value => {
                    (NarrativeRole::Event, p.span)
                }
                PropositionKind::State => (NarrativeRole::Assertion, p.span),
                _ => continue,
            },
        };
        let quote = &scene.text[span[0]..span[1]];
        let predicate = &scene.text[p.predicate[0]..p.predicate[1]];
        if quote.len() > MAX_QUOTE
            || quote.trim().is_empty()
            || predicate.len() > 160
            || count == limit
        {
            out.omitted += 1;
            continue;
        }
        let mut digest = Sha256::new();
        digest.update((scene.id.len() as u64).to_le_bytes());
        digest.update(scene.id.as_bytes());
        digest.update(((p.predicate[0] - span[0]) as u64).to_le_bytes());
        digest.update(((p.predicate[1] - span[0]) as u64).to_le_bytes());
        digest.update(quote.as_bytes());
        let hash: [u8; 16] = digest.finalize()[..16].try_into().expect("digest prefix");
        let identity = u128::from_be_bytes(hash);
        let order = ordinals.entry(hash).or_default();
        let anchor = format!("{identity:032x}/{order}");
        *order += 1;
        let thread = format!("{predicate} [{anchor}]");
        if validate_id(&thread).is_err() {
            out.omitted += 1;
            continue;
        }
        let p = &*scopes.holders.bind(p, &scene.text);
        let observed_state = if p.kind == PropositionKind::State {
            state_fact(p, scene, SemanticRole::State, value)
        } else {
            None
        };
        let (prior, result) = if p.kind == PropositionKind::StateChange {
            let prior = state_fact(p, scene, SemanticRole::Source, true);
            let result = if p.arguments.iter().any(|a| a.role == SemanticRole::State) {
                state_fact(p, scene, SemanticRole::State, true)
            } else {
                prior.clone().map(|fact| NarrativeFact {
                    value: false,
                    ..fact
                })
            };
            (prior, result)
        } else {
            (None, None)
        };
        let ended = prior
            .as_ref()
            .filter(|old| result.as_ref().is_some_and(|new| new.thread != old.thread))
            .map(|old| NarrativeFact {
                value: false,
                ..old.clone()
            });
        let interval =
            (claim.is_some() || observed_state.is_some() || prior.is_some() || result.is_some())
                .then(|| evidence_clock(scene, p));
        let observation = NarrativeObservation {
            id: format!("graph/predicate/{anchor}"),
            origin: ObservationOrigin::NarrativeGraph,
            trigger: Some(TextRange {
                byte_start: p.predicate[0],
                byte_end: p.predicate[1],
                utf16_start: offsets.utf16(p.predicate[0]).expect("validated predicate"),
                utf16_end: offsets.utf16(p.predicate[1]).expect("validated predicate"),
            }),
            reader_visible: true,
            source: evidence(document, scene, offsets, span),
            fact: claim
                .map(|(fact, _)| fact)
                .or(observed_state)
                .unwrap_or_else(|| NarrativeFact {
                    role,
                    thread,
                    actor: if role == NarrativeRole::Event {
                        participant(
                            p,
                            &[
                                SemanticRole::Agent,
                                SemanticRole::Experiencer,
                                SemanticRole::Subject,
                            ],
                        )
                    } else {
                        None
                    },
                    counterpart: if role == NarrativeRole::Event {
                        participant(p, &[SemanticRole::Patient, SemanticRole::Recipient])
                    } else {
                        None
                    },
                    value,
                }),
            interval,
            semantics: None,
            premises: prior
                .into_iter()
                .map(|fact| NarrativePremise {
                    relation: DependencyKind::Prerequisite,
                    fact,
                })
                .collect(),
        };
        let charge = observation.heap_bytes();
        if charge > remaining {
            out.omitted += 1;
            continue;
        }
        remaining -= charge;
        out.bytes += charge;
        count += 1;
        let mut states = Vec::new();
        let state_count = usize::from(result.is_some()) + usize::from(ended.is_some());
        for (suffix, fact) in [("state", result), ("withdrawn", ended)] {
            let Some(fact) = fact else { continue };
            let state = NarrativeObservation {
                id: format!("{}/{suffix}", observation.id),
                origin: observation.origin,
                trigger: observation.trigger.clone(),
                reader_visible: observation.reader_visible,
                source: observation.source.clone(),
                fact,
                interval: observation.interval.clone(),
                semantics: None,
                premises: Vec::new(),
            };
            let charge = state.heap_bytes();
            if count == limit || charge > remaining {
                out.omitted += state_count - states.len();
                break;
            }
            count += 1;
            remaining -= charge;
            out.bytes += charge;
            states.push(state);
        }
        projected.insert(
            p.predicate,
            ProjectedPredicate {
                observation,
                states,
            },
        );
    }

    let mut before = BTreeMap::<_, BTreeSet<_>>::new();
    let mut overlaps = BTreeSet::new();
    for link in &graph.proposition_links {
        match link.kind {
            PropositionLinkKind::Before => {
                before
                    .entry((link.from, link.to))
                    .or_default()
                    .insert(link.cue);
            }
            PropositionLinkKind::Overlap => {
                overlaps.insert((link.from.min(link.to), link.from.max(link.to)));
            }
            _ => {}
        }
    }
    let compatible_order = |from: [usize; 2], to: [usize; 2]| {
        !before.contains_key(&(to, from)) && !overlaps.contains(&(from.min(to), from.max(to)))
    };
    let mut supported = BTreeMap::new();
    for link in &graph.proposition_links {
        let relation = match link.kind {
            PropositionLinkKind::Cause => DependencyKind::ExplicitCause,
            PropositionLinkKind::Prerequisite => DependencyKind::Prerequisite,
            _ => continue,
        };
        if before
            .get(&(link.from, link.to))
            .is_some_and(|cues| cues.iter().any(|&cue| cue != link.cue))
            && compatible_order(link.from, link.to)
            && projected
                .get(&link.from)
                .is_some_and(|p| p.observation.fact.value)
            && projected
                .get(&link.to)
                .is_some_and(|p| p.observation.fact.value)
        {
            supported
                .entry((link.from, link.to))
                .or_insert_with(BTreeSet::new)
                .insert(relation);
        }
    }
    if scene.chronology.is_none() {
        for &(from, to) in before.keys() {
            if compatible_order(from, to)
                && let Some(state) = projected
                    .get(&from)
                    .and_then(ProjectedPredicate::state_fact)
                && projected.get(&to).is_some_and(|p| {
                    p.observation
                        .premises
                        .iter()
                        .any(|need| need.fact.thread == state.thread)
                })
            {
                supported.entry((from, to)).or_default();
            }
        }
    }
    let mut uses = BTreeMap::new();
    for (a, b) in supported.keys() {
        *uses.entry(*a).or_insert(0) += 1;
        *uses.entry(*b).or_insert(0) += 1;
    }
    for ((a, b), relations) in supported {
        let from = &projected[&a].observation;
        let to = &projected[&b].observation;
        let same_passage = from.source.range.byte_start < to.source.range.byte_end
            && to.source.range.byte_start < from.source.range.byte_end;
        if uses[&a] != 1
            || uses[&b] != 1
            || relations.len() > 1
            || [from, to].iter().any(|o| {
                o.interval
                    .as_ref()
                    .is_some_and(|t| same_passage || t.perspective.is_none())
            })
        {
            continue;
        }
        // One pair per local clock preserves the partial order without comparing unrelated clauses.
        let original = projected[&a].heap_bytes() + projected[&b].heap_bytes();
        let previous = [
            projected[&a].observation.interval.clone(),
            projected[&b].observation.interval.clone(),
        ];
        let cause = projected.get_mut(&a).expect("projected cause");
        let lane = cause.observation.id.clone();
        let clock = |time: &str| {
            Some(StoryInterval {
                lane: lane.clone(),
                earliest: time.into(),
                latest: time.into(),
                valid_through: None,
                perspective: None,
            })
        };
        cause.set_interval(clock("1"));
        let fact = cause.observation.fact.clone();
        let effect = projected.get_mut(&b).expect("projected effect");
        effect.set_interval(clock("2"));
        let premise = relations
            .first()
            .map(|&relation| NarrativePremise { relation, fact })
            .filter(|premise| !effect.observation.premises.contains(premise));
        let added = premise.is_some();
        effect.observation.premises.extend(premise);
        let charge = projected[&a].heap_bytes() + projected[&b].heap_bytes();
        if charge <= remaining + original {
            remaining = remaining + original - charge;
            out.bytes = out.bytes + charge - original;
        } else {
            let [first, second] = previous;
            projected
                .get_mut(&a)
                .expect("projected cause")
                .set_interval(first);
            let effect = projected.get_mut(&b).expect("projected effect");
            effect.set_interval(second);
            if added {
                effect.observation.premises.pop();
                effect.observation.premises.shrink_to_fit();
            }
        }
    }
    out.observations.extend(
        projected
            .into_values()
            .flat_map(|p| std::iter::once(p.observation).chain(p.states))
            .map(Arc::new),
    );
}
