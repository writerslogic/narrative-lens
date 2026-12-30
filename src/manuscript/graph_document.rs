use super::{Manuscript, upstream};
use crate::continuity::entity::{CorrectionAction, EntityCorrection};
use crate::{Result, manuscript::reasoning::*};
use narrative_graph::{
    DocumentAnalysis, Factuality, Modality, Polarity, Proposition, PropositionKind,
    PropositionLinkKind, SemanticRole, VoiceEvidence, VoiceMode, VoiceResolution, VoiceRoleKind,
};
use sha2::{Digest, Sha256};
use std::borrow::Cow;
use std::collections::BTreeMap;

fn identifier(value: &str) -> bool {
    !value.trim().is_empty() && value.len() <= 256 && !value.chars().any(char::is_control)
}

fn identity(parts: &[&str]) -> String {
    let mut digest = Sha256::new();
    for part in parts {
        digest.update((part.len() as u64).to_le_bytes());
        digest.update(part.as_bytes());
    }
    digest.finalize()[..16]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

pub(super) fn participant(p: &Proposition, roles: &[SemanticRole]) -> Option<String> {
    let mut arguments = p.arguments.iter().filter(|a| roles.contains(&a.role));
    let first = arguments
        .next()?
        .entity
        .as_deref()
        .filter(|s| identifier(s))?;
    arguments
        .all(|a| a.entity.as_deref() == Some(first))
        .then(|| first.to_owned())
}

pub(super) fn holder_role(p: &Proposition) -> SemanticRole {
    use SemanticRole::{Agent, Patient, Source, State, Subject};
    let has = |role| p.arguments.iter().any(|a| a.role == role);
    let transition = p.kind == PropositionKind::StateChange && has(Source) && has(State);
    if has(Patient) && (!has(Subject) || transition) {
        Patient
    } else if has(Subject) {
        Subject
    } else {
        Agent
    }
}

pub(super) struct StateHolders<'a> {
    surfaces: BTreeMap<&'a str, Option<String>>,
    mentions: BTreeMap<[usize; 2], Option<&'a str>>,
}

impl<'a> StateHolders<'a> {
    pub(super) fn new(graph: &'a DocumentAnalysis, corrections: &'a [EntityCorrection]) -> Self {
        let mut surfaces = BTreeMap::new();
        for correction in corrections {
            let entity = match &correction.action {
                CorrectionAction::Assign { canonical } => {
                    Some(super::context::graph_entity_id(canonical))
                }
                CorrectionAction::Reject => None,
            };
            surfaces.insert(correction.surface.as_str(), entity);
        }
        let mut mentions = BTreeMap::new();
        for mention in &graph.mentions {
            let id = (upstream::supported_identity(mention.confidence) && identifier(&mention.id))
                .then_some(mention.id.as_str());
            mentions
                .entry(mention.span)
                .and_modify(|prior| {
                    if *prior != id {
                        *prior = None;
                    }
                })
                .or_insert(id);
        }
        Self { surfaces, mentions }
    }

    pub(super) fn bind<'p>(&self, p: &'p Proposition, text: &str) -> Cow<'p, Proposition> {
        if self.surfaces.is_empty() && self.mentions.is_empty()
            || !matches!(
                p.kind,
                PropositionKind::State | PropositionKind::StateChange
            )
        {
            return Cow::Borrowed(p);
        }
        let role = holder_role(p);
        let mut holders = p
            .arguments
            .iter()
            .enumerate()
            .filter(|(_, a)| a.role == role);
        let Some((i, holder)) = holders.next() else {
            return Cow::Borrowed(p);
        };
        if holders.next().is_some() {
            return Cow::Borrowed(p);
        }
        let original = holder.entity.as_deref();
        let entity = if let Some(surface) = text.get(holder.span[0]..holder.span[1])
            && let Some(correction) = self.surfaces.get(surface)
        {
            correction.as_deref()
        } else if let Some(mention) = self.mentions.get(&holder.span) {
            mention.filter(|&id| original.is_none_or(|current| current == id))
        } else {
            original
        };
        let mut bound = Cow::Borrowed(p);
        if original != entity {
            bound.to_mut().arguments[i].entity = entity.map(str::to_owned);
        }
        bound
    }
}

fn fact(p: &Proposition, text: &str, scene: &str, id: &str, previous: bool) -> NarrativeFact {
    use SemanticRole::*;
    let state = matches!(
        p.kind,
        PropositionKind::State | PropositionKind::StateChange
    );
    let holders = if state && p.arguments.iter().any(|a| a.role == Patient) {
        &[Patient][..]
    } else {
        &[Subject, Agent][..]
    };
    let actor = participant(p, holders);
    let key = if state {
        p.state_key(text, if previous { Source } else { State })
    } else {
        p.canonical_key(text)
    };
    let thread = key
        .map(|key| {
            if state && actor.is_none() {
                format!("scene/{scene}/{key}")
            } else {
                key
            }
        })
        .filter(|key| identifier(key))
        .unwrap_or_else(|| format!("proposition/{id}"));
    NarrativeFact {
        role: if state {
            NarrativeRole::Assertion
        } else {
            NarrativeRole::Event
        },
        thread,
        actor,
        counterpart: None,
        value: previous || p.polarity == Polarity::Asserted,
    }
}

struct RepresentedContent<'a> {
    entries: Vec<([usize; 2], usize, &'a VoiceEvidence)>,
}

impl<'a> RepresentedContent<'a> {
    fn new(voices: &'a [VoiceEvidence]) -> Self {
        let mut entries: Vec<_> = voices
            .iter()
            .filter(|voice| {
                matches!(
                    voice.mode,
                    VoiceMode::DirectThought
                        | VoiceMode::DirectWriting
                        | VoiceMode::ReadAloud
                        | VoiceMode::Inscription
                )
            })
            .flat_map(|voice| voice.content.iter().map(move |&span| (span, 0, voice)))
            .collect();
        entries.sort_unstable_by_key(|entry| entry.0);
        let mut end = 0;
        for (span, prefix, _) in &mut entries {
            end = end.max(span[1]);
            *prefix = end;
        }
        Self { entries }
    }

    fn at(&self, [start, end]: [usize; 2]) -> Option<&'a VoiceEvidence> {
        let first = self.entries.partition_point(|entry| entry.1 < end);
        let mut nearest = None;
        let mut width = usize::MAX;
        for &(span, _, voice) in self.entries[first..]
            .iter()
            .take_while(|entry| entry.0[0] <= start)
        {
            if span[1] < end {
                continue;
            }
            let size = span[1] - span[0];
            if size < width {
                nearest = Some(voice);
                width = size;
            } else if size == width && nearest.is_some_and(|other| !std::ptr::eq(other, voice)) {
                nearest = None;
            }
        }
        nearest
    }
}

fn scope(p: &Proposition, voice: Option<&VoiceEvidence>) -> AssertionScope {
    if !matches!(p.factuality, Factuality::Asserted | Factuality::Reported) {
        AssertionScope::Embedded
    } else if p.modality != Modality::Actual {
        AssertionScope::Possible
    } else if let Some(voice) = voice.filter(|voice| {
        voice
            .content
            .iter()
            .any(|&[start, end]| start <= p.predicate[0] && p.predicate[1] <= end)
    }) {
        let identity = |kind| {
            let mut roles = voice.roles.iter().filter(|role| role.kind == kind);
            let role = roles.next()?;
            if roles.next().is_some() {
                return None;
            }
            match &role.resolution {
                VoiceResolution::Known { characters } => match characters.as_slice() {
                    [person] if identifier(person) => Some(person.clone()),
                    _ => None,
                },
                _ => None,
            }
        };
        match voice.mode {
            VoiceMode::DirectSpeech => AssertionScope::Testimony {
                speaker: identity(VoiceRoleKind::Animator),
                listener: identity(VoiceRoleKind::LiveAddressee),
            },
            VoiceMode::DirectThought | VoiceMode::IndirectThought => {
                identity(VoiceRoleKind::Thinker).map_or(AssertionScope::Embedded, |holder| {
                    AssertionScope::Believed { holder }
                })
            }
            _ => AssertionScope::Embedded,
        }
    } else if p.factuality == Factuality::Reported
        || p.utterance.is_some()
        || p.speaker.is_some()
        || p.listener.is_some()
    {
        AssertionScope::Testimony {
            speaker: p.speaker.clone().filter(|s| identifier(s)),
            listener: p.listener.clone().filter(|s| identifier(s)),
        }
    } else {
        AssertionScope::Narrated { viewpoint: None }
    }
}

fn relation(kind: PropositionLinkKind) -> Option<NarrativeRelationKind> {
    use PropositionLinkKind::*;
    Some(match kind {
        Before => NarrativeRelationKind::Before,
        Overlap => NarrativeRelationKind::Overlap,
        Cause => NarrativeRelationKind::Cause,
        Enables => NarrativeRelationKind::Enables,
        Prevents => NarrativeRelationKind::Prevents,
        Prerequisite => NarrativeRelationKind::Prerequisite,
        Condition => NarrativeRelationKind::Condition,
        Content => NarrativeRelationKind::Content,
        Purpose => NarrativeRelationKind::Purpose,
        _ => return None,
    })
}

pub(super) fn date(p: &Proposition, text: &str) -> Option<StoryInterval> {
    let mut times = p.arguments.iter().filter(|a| a.role == SemanticRole::Time);
    let arg = times.next()?;
    if times.next().is_some() {
        return None;
    }
    let raw = text.get(arg.span[0]..arg.span[1])?.trim();
    let raw = raw
        .split_once(' ')
        .filter(|(prefix, _)| {
            prefix.eq_ignore_ascii_case("in") || prefix.eq_ignore_ascii_case("on")
        })
        .map_or(raw, |(_, date)| date.trim_start());
    let numeric = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    let year = raw.get(..4).filter(|s| numeric(s))?;
    let (earliest, latest) = match raw.len() {
        4 => (format!("{year}-01-01/0"), format!("{year}-12-31/1")),
        10 if raw.as_bytes()[4] == b'-'
            && raw.as_bytes()[7] == b'-'
            && raw.get(5..7).is_some_and(numeric)
            && raw.get(8..10).is_some_and(numeric) =>
        {
            let year = year.parse::<u16>().ok()?;
            let days = match raw.get(5..7)? {
                "01" | "03" | "05" | "07" | "08" | "10" | "12" => 31,
                "04" | "06" | "09" | "11" => 30,
                "02" if year.is_multiple_of(400)
                    || year.is_multiple_of(4) && !year.is_multiple_of(100) =>
                {
                    29
                }
                "02" => 28,
                _ => return None,
            };
            if !(1..=days).contains(&raw.get(8..10)?.parse::<u8>().ok()?) {
                return None;
            }
            (format!("{raw}/0"), format!("{raw}/1"))
        }
        _ => return None,
    };
    Some(StoryInterval {
        lane: "story".into(),
        earliest,
        latest,
        valid_through: None,
        perspective: None,
    })
}

pub(super) fn project(
    manuscript: &Manuscript,
    source: NarrativeEvidenceSource,
    graph: &DocumentAnalysis,
) -> Result<NarrativeDocumentEvidence> {
    let mut text = String::new();
    let mut map = Vec::new();
    for scene in &manuscript.scenes {
        if !map.is_empty() {
            text.push_str("\n\n");
        }
        let start = text.len();
        text.push_str(&scene.text);
        map.push((start, text.len(), scene.id.as_str()));
    }
    upstream::validate_graph(graph, &text)?;
    let holders = StateHolders::new(graph, &manuscript.configuration.entity_corrections);
    let owner = |[start, end]: [usize; 2]| {
        let i = map.partition_point(|&(at, _, _)| at <= start);
        let &(_, limit, id) = map.get(i.checked_sub(1)?)?;
        (start < end && end <= limit && text.get(start..end).is_some()).then_some(id)
    };
    let mut targets = BTreeMap::<_, Option<[usize; 2]>>::new();
    for link in graph
        .proposition_links
        .iter()
        .filter(|r| r.kind == PropositionLinkKind::Content)
    {
        targets
            .entry(link.from)
            .and_modify(|value| {
                if *value != Some(link.to) {
                    *value = None;
                }
            })
            .or_insert(Some(link.to));
    }
    let propositions: BTreeMap<_, _> = graph
        .propositions
        .iter()
        .map(|p| (p.predicate, p))
        .collect();
    let mut anchors = BTreeMap::new();
    let mut voices = BTreeMap::new();
    for voice in &graph.story.voices {
        voices
            .entry(voice.span)
            .and_modify(|entry| *entry = None)
            .or_insert(Some(voice));
    }
    let represented = RepresentedContent::new(&graph.story.voices);
    let mut statements = Vec::new();
    let mut statement_ordinals = BTreeMap::<String, usize>::new();
    for p in &graph.propositions {
        let Some(scene) = owner(p.predicate) else {
            continue;
        };
        let span = if owner(p.span) == Some(scene) && p.span[1] - p.span[0] <= 8192 {
            p.span
        } else {
            p.predicate
        };
        let hash = identity(&[
            scene,
            &text[span[0]..span[1]],
            &text[p.predicate[0]..p.predicate[1]],
        ]);
        let ordinal = statement_ordinals.entry(hash.clone()).or_default();
        let id = format!("g/{hash}/{}", *ordinal);
        *ordinal += 1;
        let voice = p
            .utterance
            .and_then(|span| voices.get(&span).copied().flatten())
            .or_else(|| represented.at(p.predicate));
        let mut assertion = scope(p, voice);
        let p = &*holders.bind(p, &text);
        let mut meaning = fact(p, &text, scene, &id, false);
        if matches!(assertion, AssertionScope::Narrated { .. })
            && meaning.value
            && let Some(child) = targets
                .get(&p.predicate)
                .and_then(|a| a.and_then(|a| propositions.get(&a)))
            && child.modality == Modality::Actual
            && matches!(
                child.factuality,
                Factuality::Embedded | Factuality::Reported
            )
            && let Some(child_scene) = owner(child.predicate)
        {
            let holder = participant(p, &[SemanticRole::Experiencer]);
            let attribution = match (p.kind, holder) {
                (PropositionKind::Belief, Some(holder)) => {
                    Some(AssertionScope::Believed { holder })
                }
                (PropositionKind::Knowledge, Some(holder)) => {
                    Some(AssertionScope::Known { holder })
                }
                (PropositionKind::Communication, _) => {
                    let speaker = participant(p, &[SemanticRole::Speaker]);
                    let recipient = participant(p, &[SemanticRole::Recipient]);
                    let listener = child.listener.clone().filter(|s| identifier(s));
                    let matched = speaker.is_some()
                        && child.speaker == speaker
                        && child.utterance.is_some_and(|[a, b]| {
                            a <= child.predicate[0] && child.predicate[1] <= b
                        })
                        && recipient
                            .as_ref()
                            .zip(listener.as_ref())
                            .is_none_or(|(a, b)| a == b);
                    (child.factuality == Factuality::Embedded || matched).then_some(
                        AssertionScope::Testimony {
                            speaker,
                            listener: recipient.or(listener),
                        },
                    )
                }
                _ => None,
            };
            if let Some(attribution) = attribution {
                assertion = attribution;
                meaning = fact(&holders.bind(child, &text), &text, child_scene, &id, false);
            }
        }
        let replaces = (p.kind == PropositionKind::StateChange
            && p.polarity == Polarity::Asserted
            && p.state_key(&text, SemanticRole::Source).is_some())
        .then(|| fact(p, &text, scene, &id, true))
        .filter(|old| old.thread != meaning.thread);
        anchors.insert(p.predicate, (id.clone(), scene));
        statements.push(NarrativeStatement {
            id,
            span,
            trigger: Some(p.predicate),
            fact: meaning,
            semantics: StatementSemantics {
                scope: assertion,
                replaces,
            },
            interval: date(p, &text),
            premises: Vec::new(),
        });
    }
    let mut relations = Vec::new();
    let mut relation_ordinals = BTreeMap::<String, usize>::new();
    for link in &graph.proposition_links {
        let Some(kind) = relation(link.kind) else {
            continue;
        };
        let (Some((from, _)), Some((to, _))) = (anchors.get(&link.from), anchors.get(&link.to))
        else {
            continue;
        };
        if owner(link.cue).is_none() || link.cue[1] - link.cue[0] > 8192 || from == to {
            continue;
        }
        let hash = identity(&[
            from,
            to,
            &format!("{kind:?}"),
            &text[link.cue[0]..link.cue[1]],
        ]);
        let ordinal = relation_ordinals.entry(hash.clone()).or_default();
        relations.push(NarrativeRelationInput {
            id: format!("g/{hash}/{}", *ordinal),
            kind,
            from: from.clone(),
            to: to.clone(),
            cue: link.cue,
        });
        *ordinal += 1;
    }
    Ok(NarrativeDocumentEvidence {
        source,
        statements,
        relations,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manuscript::{
        AnalysisContext, AnalysisPriority, AnalysisRequest, Cancellation, ManuscriptEdit,
        ManuscriptSession, Scene,
    };
    use narrative_graph::PropositionLink;

    #[test]
    fn represented_content_keeps_thought_and_embedded_text_out_of_testimony() {
        for (text, expected) in [
            (
                "Mara thought, “The bridge is closed.”",
                AssertionScope::Believed {
                    holder: "mara".into(),
                },
            ),
            (
                "Mara wrote, “The bridge is closed.”",
                AssertionScope::Embedded,
            ),
            (
                "Mara read aloud, “The bridge is closed.”",
                AssertionScope::Embedded,
            ),
            (
                "Mara met Inez. “Inez, the bridge is closed,” Mara said.",
                AssertionScope::Testimony {
                    speaker: Some("mara".into()),
                    listener: Some("inez".into()),
                },
            ),
        ] {
            let graph = narrative_graph::analyze_document(text, &Default::default()).unwrap();
            let start = text.find("closed").unwrap();
            let manuscript = Manuscript {
                document_id: "book".into(),
                scenes: vec![Scene::new("scene", text)],
                known_characters: Vec::new(),
                configuration: Default::default(),
            };
            let source = NarrativeEvidenceSource {
                extraction_id: "graph".into(),
                sha256: String::new(),
                scenes: Vec::new(),
            };
            let evidence = project(&manuscript, source, &graph).unwrap();
            let statement = evidence
                .statements
                .iter()
                .find(|item| item.trigger == Some([start, start + 6]))
                .unwrap();
            assert_eq!(statement.semantics.scope, expected, "{text}");
        }
    }

    #[test]
    fn scene_graph_feedback_is_revision_bound() {
        let text = "Mara met Inez. “Wait.”";
        let manuscript = Manuscript {
            document_id: "book".into(),
            scenes: vec![Scene::new("test", text)],
            known_characters: vec![],
            configuration: Default::default(),
        };
        let mut session = ManuscriptSession::new(manuscript).unwrap();
        let version = session.scene("test").unwrap().version;
        let revision = session.revision();
        let feedback = narrative_graph::Context::default();
        assert!(
            session
                .set_graph_feedback(revision, "test", version.text_revision + 1, &feedback)
                .is_err()
        );
        assert!(session.scene("test").unwrap().upstream.is_none());
        session
            .set_graph_feedback(revision, "test", version.text_revision, &feedback)
            .unwrap();
        assert!(session.scene("test").unwrap().upstream.is_some());
    }

    #[test]
    fn keeps_cross_scene_link_and_rejects_stale_revision() {
        let manuscript = Manuscript {
            document_id: "book".into(),
            scenes: vec![
                Scene::new("one", "Nora left."),
                Scene::new("two", "Bob arrived."),
            ],
            known_characters: Vec::new(),
            configuration: Default::default(),
        };
        let text = "Nora left.\n\nBob arrived.";
        let mut graph = narrative_graph::analyze_document(text, &Default::default()).unwrap();
        assert!(graph.propositions.len() >= 2);
        let first = graph.propositions[0].predicate;
        let second = graph.propositions[1].predicate;
        let expected = [
            (PropositionLinkKind::Before, NarrativeRelationKind::Before),
            (PropositionLinkKind::Enables, NarrativeRelationKind::Enables),
            (
                PropositionLinkKind::Prevents,
                NarrativeRelationKind::Prevents,
            ),
        ];
        for (graph_kind, _) in expected {
            graph.proposition_links.push(PropositionLink {
                kind: graph_kind,
                from: first,
                to: second,
                cue: first,
            });
        }
        let mut session = ManuscriptSession::new(manuscript).unwrap();
        let source = NarrativeEvidenceSource {
            extraction_id: "graph-v1".into(),
            sha256: NarrativeEvidenceSource::text_digest(session.manuscript()),
            scenes: session.narrative_source_scenes(session.revision()).unwrap(),
        };
        let projected = project(session.manuscript(), source, &graph).unwrap();
        assert!(
            projected
                .statements
                .iter()
                .any(|s| s.trigger == Some(first))
        );
        assert!(
            projected
                .statements
                .iter()
                .any(|s| s.trigger == Some(second))
        );
        for (_, kind) in expected {
            let matching = projected
                .relations
                .iter()
                .find(|row| row.kind == kind)
                .unwrap();
            assert_eq!(matching.cue, first);
            assert_eq!(
                matching.from,
                projected
                    .statements
                    .iter()
                    .find(|s| s.trigger == Some(first))
                    .unwrap()
                    .id
            );
            assert_eq!(
                matching.to,
                projected
                    .statements
                    .iter()
                    .find(|s| s.trigger == Some(second))
                    .unwrap()
                    .id
            );
        }
        let revision = session.revision();
        let digest = NarrativeEvidenceSource::text_digest(session.manuscript());
        assert!(
            session
                .set_graph_document(revision, "graph-v1", &"0".repeat(64), &graph)
                .is_err()
        );
        assert_eq!(session.revision(), revision);
        session
            .set_graph_document(revision, "graph-v1", &digest, &graph)
            .unwrap();
        for _ in 0..8 {
            let delta = session
                .step(
                    session.revision(),
                    &AnalysisRequest {
                        max_millis: 30_000,
                        ..Default::default()
                    },
                    &Cancellation::default(),
                )
                .unwrap();
            if delta.priority == AnalysisPriority::Deep {
                break;
            }
        }
        let report = session.report().unwrap();
        let fresh = AnalysisContext::default()
            .analyze_with_document_evidence(
                session.manuscript(),
                crate::onnx::backend(),
                &Default::default(),
                &[],
                Some(projected),
            )
            .unwrap();
        assert_eq!(report.narrative, fresh.narrative);
        assert_eq!(report.findings, fresh.findings);
        assert!(
            session
                .set_graph_document(revision, "graph-v1", &digest, &graph)
                .is_err()
        );
        session
            .update(
                session.revision(),
                ManuscriptEdit::Replace {
                    scene: Scene::new("one", "Nora waited."),
                },
            )
            .unwrap();
        assert!(
            session
                .set_graph_document(session.revision(), "graph-v1", &digest, &graph)
                .is_err()
        );
        let refreshed_text = "Nora waited.\n\nBob arrived.";
        let refreshed =
            narrative_graph::analyze_document(refreshed_text, &Default::default()).unwrap();
        let refreshed_digest = NarrativeEvidenceSource::text_digest(session.manuscript());
        session
            .set_graph_document(
                session.revision(),
                "graph-v1",
                &refreshed_digest,
                &refreshed,
            )
            .unwrap();
    }

    #[test]
    fn invalid_dates_cannot_order_states() {
        let text = "On 1901-03-04 Robert inspected the gate.";
        let graph = narrative_graph::analyze_document(text, &Default::default()).unwrap();
        let p = &graph.propositions[0];
        for (day, valid) in [
            ("1900-02-28", true),
            ("1900-02-29", false),
            ("2000-02-29", true),
            ("2000-02-30", false),
            ("2000-00-01", false),
            ("2000-13-01", false),
            ("2000-01-00", false),
        ] {
            assert_eq!(
                date(p, &text.replace("1901-03-04", day)).is_some(),
                valid,
                "{day}"
            );
        }
    }

    #[test]
    fn registry_graph_preserves_dated_cross_scene_order() {
        let manuscript = Manuscript {
            document_id: "dated".into(),
            scenes: vec![
                Scene::new("one", "In 1904 Alice opened the gate."),
                Scene::new("two", "On 1901-03-04 Robert inspected the gate."),
            ],
            known_characters: Vec::new(),
            configuration: Default::default(),
        };
        let text = "In 1904 Alice opened the gate.\n\nOn 1901-03-04 Robert inspected the gate.";
        let graph = narrative_graph::analyze_document(text, &Default::default()).unwrap();
        let mut session = ManuscriptSession::new(manuscript).unwrap();
        let digest = NarrativeEvidenceSource::text_digest(session.manuscript());
        session
            .set_graph_document(session.revision(), "registry-graph", &digest, &graph)
            .unwrap();
        for _ in 0..8 {
            let delta = session
                .step(
                    session.revision(),
                    &AnalysisRequest {
                        max_millis: 30_000,
                        ..Default::default()
                    },
                    &Cancellation::default(),
                )
                .unwrap();
            if delta.priority == AnalysisPriority::Deep {
                break;
            }
        }
        let reading = session.report().unwrap().narrative.as_ref().unwrap();
        assert!(reading.relations.iter().any(|relation| {
            relation.kind == NarrativeRelationKind::Before
                && reading.observations[relation.from as usize].source.scene_id == "two"
                && reading.observations[relation.to as usize].source.scene_id == "one"
        }));
        assert!(reading.inferences.iter().any(|inference| {
            inference.kind == InferenceKind::TemporalSequence
                && inference.status == SupportStatus::Established
        }));
    }

    #[test]
    fn assigned_state_holders_match_across_scenes_and_follow_corrections() {
        use crate::manuscript::Chronology;

        let mut manuscript = Manuscript {
            document_id: "valves".into(),
            scenes: vec![
                Scene::new("start", "The valve was closed in 1990."),
                Scene::new("change", "The hatch changed from closed to open in 1991."),
            ],
            known_characters: vec![],
            configuration: Default::default(),
        };
        for (scene, key) in manuscript.scenes.iter_mut().zip(["01", "02"]) {
            scene.chronology = Some(Chronology {
                lane: "story".into(),
                key: key.into(),
            });
        }
        let mut context = AnalysisContext::default();
        let mut check = |m: &Manuscript, matched: bool| {
            let text = m
                .scenes
                .iter()
                .map(|s| s.text.as_str())
                .collect::<Vec<_>>()
                .join("\n\n");
            let graph = narrative_graph::analyze_document(&text, &Default::default()).unwrap();
            let session = ManuscriptSession::new(m.clone()).unwrap();
            let evidence = project(
                m,
                NarrativeEvidenceSource {
                    extraction_id: "valves".into(),
                    sha256: NarrativeEvidenceSource::text_digest(m),
                    scenes: session.narrative_source_scenes(session.revision()).unwrap(),
                },
                &graph,
            )
            .unwrap();
            let prior = evidence
                .statements
                .iter()
                .find_map(|s| s.semantics.replaces.as_ref())
                .unwrap();
            assert_eq!(&evidence.statements[0].fact == prior, matched);
            let report = context.analyze(m).unwrap();
            let reading = report.narrative.unwrap();
            let row = reading
                .inferences
                .iter()
                .find(|r| r.kind == InferenceKind::Dependency)
                .unwrap();
            assert_eq!(
                row.status,
                if matched {
                    SupportStatus::Established
                } else {
                    SupportStatus::Unsupported
                }
            );
            assert_eq!(row.support.len(), usize::from(matched));
            if matched {
                assert_eq!(
                    reading.observations[row.support[0] as usize]
                        .source
                        .scene_id,
                    "start"
                );
                assert_eq!(prior.actor.as_deref(), Some("main_valve"));
            }
        };
        let mut unassigned = manuscript.clone();
        unassigned.scenes[1].text = "The valve changed from closed to open in 1991.".into();
        check(&unassigned, false);
        check(&manuscript, false);
        for surface in ["The valve", "The hatch"] {
            manuscript
                .configuration
                .entity_corrections
                .push(EntityCorrection {
                    surface: surface.into(),
                    action: CorrectionAction::Assign {
                        canonical: "main valve".into(),
                    },
                });
        }
        check(&manuscript, true);
        manuscript
            .configuration
            .entity_corrections
            .push(EntityCorrection {
                surface: "The hatch".into(),
                action: CorrectionAction::Assign {
                    canonical: "side valve".into(),
                },
            });
        check(&manuscript, false);
        manuscript
            .configuration
            .entity_corrections
            .push(EntityCorrection {
                surface: "The hatch".into(),
                action: CorrectionAction::Reject,
            });
        check(&manuscript, false);
    }

    #[test]
    fn registry_graph_preserves_modal_and_transition_controls() {
        let analyze = |id: &str, scenes: Vec<Scene>| {
            let manuscript = Manuscript {
                document_id: id.into(),
                scenes,
                known_characters: Vec::new(),
                configuration: Default::default(),
            };
            let text = manuscript
                .scenes
                .iter()
                .map(|scene| scene.text.as_str())
                .collect::<Vec<_>>()
                .join("\n\n");
            let graph = narrative_graph::analyze_document(&text, &Default::default()).unwrap();
            let mut session = ManuscriptSession::new(manuscript).unwrap();
            let digest = NarrativeEvidenceSource::text_digest(session.manuscript());
            session
                .set_graph_document(session.revision(), "registry-graph", &digest, &graph)
                .unwrap();
            for _ in 0..8 {
                if session
                    .step(
                        session.revision(),
                        &AnalysisRequest {
                            max_millis: 30_000,
                            ..Default::default()
                        },
                        &Cancellation::default(),
                    )
                    .unwrap()
                    .priority
                    == AnalysisPriority::Deep
                {
                    break;
                }
            }
            session.report().unwrap().narrative.clone().unwrap()
        };
        let modal_text = "The alarm rang.\n\nTwo hours earlier, Nora might have closed the hatch.";
        for scenes in [
            vec![Scene::new("all", modal_text)],
            vec![
                Scene::new("alarm", "The alarm rang."),
                Scene::new(
                    "hatch",
                    "Two hours earlier, Nora might have closed the hatch.",
                ),
            ],
        ] {
            let reading = analyze("modal", scenes);
            let relation = reading
                .relations
                .iter()
                .find(|r| r.kind == NarrativeRelationKind::Before)
                .unwrap();
            assert!(matches!(
                reading.observations[relation.from as usize]
                    .semantics
                    .as_ref()
                    .unwrap()
                    .scope,
                AssertionScope::Possible
            ));
            assert!(reading.inferences.iter().any(|row| {
                row.kind == InferenceKind::TemporalSequence
                    && row.relation.is_some()
                    && row.status == SupportStatus::Unresolved
            }));
        }
        for (year, status, support) in [
            ("1990", SupportStatus::Established, true),
            ("1992", SupportStatus::Unresolved, false),
        ] {
            let reading = analyze(
                year,
                vec![
                    Scene::new("change", "Nora changed from quiet to restless in 1991."),
                    Scene::new("state", format!("Nora was quiet in {year}.")),
                ],
            );
            let row = reading
                .inferences
                .iter()
                .find(|row| row.kind == InferenceKind::StateChange)
                .unwrap();
            assert_eq!(row.status, status);
            assert_eq!(
                row.support
                    .iter()
                    .any(|&index| reading.observations[index as usize].source.scene_id == "state"),
                support
            );
        }
    }

    #[test]
    fn unrelated_scene_insertion_preserves_occurrence_identity() {
        let original = Manuscript {
            document_id: "book".into(),
            scenes: vec![Scene::new("one", "Nora left.")],
            known_characters: Vec::new(),
            configuration: Default::default(),
        };
        let changed = Manuscript {
            scenes: vec![
                Scene::new("prefix", "Rain fell."),
                original.scenes[0].clone(),
            ],
            ..original.clone()
        };
        let project_ids = |manuscript: &Manuscript, text: &str| {
            let session = ManuscriptSession::new(manuscript.clone()).unwrap();
            let graph = narrative_graph::analyze_document(text, &Default::default()).unwrap();
            let evidence = project(
                manuscript,
                NarrativeEvidenceSource {
                    extraction_id: "graph-v1".into(),
                    sha256: NarrativeEvidenceSource::text_digest(manuscript),
                    scenes: session.narrative_source_scenes(session.revision()).unwrap(),
                },
                &graph,
            )
            .unwrap();
            evidence
                .statements
                .into_iter()
                .filter(|statement| text[statement.span[0]..statement.span[1]].contains("Nora"))
                .map(|statement| statement.id)
                .collect::<Vec<_>>()
        };
        let before = project_ids(&original, "Nora left.");
        assert!(!before.is_empty());
        assert_eq!(before, project_ids(&changed, "Rain fell.\n\nNora left."));
    }
}
