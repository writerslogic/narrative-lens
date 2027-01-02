use super::{Manuscript, config::validate_id, upstream};
#[cfg(test)]
use crate::continuity::entity::CorrectionAction;
use crate::continuity::entity::{EntityCorrection, identity_decisions};
use crate::{Result, manuscript::reasoning::*};
use narrative_graph::{
    ClaimContext, DocumentAnalysis, Factuality, IdentityDecision, Modality, Polarity, Proposition,
    PropositionEvidence, PropositionKind, PropositionLinkKind, SemanticRole, SourcePassage,
    VoiceMode, VoiceResolution, VoiceRoleKind,
};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

fn identifier(value: &str) -> bool {
    validate_id(value).is_ok()
}

fn identity(parts: &[&str]) -> String {
    let mut digest = Sha256::new();
    for part in parts {
        digest.update((part.len() as u64).to_le_bytes());
        digest.update(part.as_bytes());
    }
    upstream::hex(&digest.finalize()[..16])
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

pub(super) fn with_claims<T>(
    graph: &DocumentAnalysis,
    text: &str,
    corrections: &[EntityCorrection],
    f: impl FnOnce(&[ClaimContext<'_>]) -> Result<T>,
) -> Result<T> {
    let assignments = assignments(corrections);
    let decisions = decisions(&assignments);
    f(&claims(graph, text, &decisions)?)
}

pub(super) fn assignments(corrections: &[EntityCorrection]) -> BTreeMap<&str, Option<String>> {
    identity_decisions(corrections)
        .into_iter()
        .map(|(surface, canonical)| (surface, canonical.map(super::context::graph_entity_id)))
        .collect()
}

pub(super) fn decisions<'a>(map: &'a BTreeMap<&str, Option<String>>) -> Vec<IdentityDecision<'a>> {
    map.iter()
        .map(|(surface, entity)| IdentityDecision {
            surface,
            entity: entity.as_deref(),
        })
        .collect()
}

pub(super) fn claims<'a>(
    graph: &'a DocumentAnalysis,
    text: &str,
    decisions: &'a [IdentityDecision<'a>],
) -> Result<Vec<ClaimContext<'a>>> {
    let mut claims = graph.claim_context(text, decisions)?;
    order_by_predicate(&mut claims, |claim| claim.proposition.predicate);
    Ok(claims)
}

fn order_by_predicate<T>(items: &mut [T], key: impl Fn(&T) -> [usize; 2]) {
    if !items.is_sorted_by_key(&key) {
        items.sort_unstable_by_key(key);
    }
}

pub(super) fn content_target(
    claims: &[ClaimContext<'_>],
    parent: &ClaimContext<'_>,
) -> Option<usize> {
    let link = parent.content?;
    let i = claims
        .binary_search_by_key(&link.to, |claim| claim.proposition.predicate)
        .ok()?;
    let child = &claims[i];
    (!child.disputed_voice && child.governor == Some(link)).then_some(i)
}

pub(super) fn state_key(
    claim: &ClaimContext<'_>,
    text: &str,
    slot: SemanticRole,
) -> Option<String> {
    let p = &claim.proposition;
    claim.holder?;
    if p.kind == PropositionKind::StateChange
        && p.arguments.iter().filter(|a| a.role == slot).count() != 1
    {
        return None;
    }
    p.state_key(text, slot)
}

fn fact(claim: &ClaimContext<'_>, scene: &str, id: &str, key: Option<String>) -> NarrativeFact {
    let p = &claim.proposition;
    let state = matches!(
        p.kind,
        PropositionKind::State | PropositionKind::StateChange
    );
    let actor = if state {
        claim
            .holder
            .and_then(|i| p.arguments[i].entity.as_ref())
            .filter(|id| identifier(id))
            .cloned()
    } else {
        participant(p, &[SemanticRole::Subject, SemanticRole::Agent])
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
        value: p.polarity == Polarity::Asserted,
    }
}

fn scope(claim: &ClaimContext<'_>) -> AssertionScope {
    let p = &claim.proposition;
    if claim.disputed_voice
        || claim.disputed_scope
        || !matches!(p.factuality, Factuality::Asserted | Factuality::Reported)
    {
        AssertionScope::Embedded
    } else if p.modality != Modality::Actual {
        AssertionScope::Possible
    } else if let Some(voice) = claim.voice {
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
    } else if claim.governor.is_some() {
        AssertionScope::Embedded
    } else {
        AssertionScope::Narrated { viewpoint: None }
    }
}

pub(super) fn reported_speech(
    parent: &Proposition,
    target: &ClaimContext<'_>,
) -> Option<(String, Option<String>)> {
    let child = &target.proposition;
    let AssertionScope::Testimony {
        speaker: Some(speaker),
        listener,
    } = scope(target)
    else {
        return None;
    };
    if child.speaker.as_ref() != Some(&speaker)
        || participant(parent, &[SemanticRole::Speaker]).as_ref() != Some(&speaker)
        || !child
            .utterance
            .is_some_and(|[a, b]| a <= child.predicate[0] && child.predicate[1] <= b)
    {
        return None;
    }
    let recipient = participant(parent, &[SemanticRole::Recipient]);
    if recipient
        .as_ref()
        .zip(listener.as_ref())
        .is_some_and(|(a, b)| a != b)
        || child.listener.as_ref().is_some_and(|id| {
            !identifier(id)
                || recipient.as_ref().is_some_and(|other| other != id)
                || listener.as_ref().is_some_and(|other| other != id)
        })
    {
        return None;
    }
    let addressed = target.voice.is_some_and(|v| {
        v.roles
            .iter()
            .any(|r| r.kind == VoiceRoleKind::LiveAddressee)
    });
    let listener = if addressed {
        listener
    } else {
        recipient.or(listener)
    };
    Some((speaker, listener))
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

pub(super) fn date(claim: &ClaimContext<'_>) -> Option<StoryInterval> {
    let (_, [first, last]) = claim.calendar?;
    let day = |d: u32, edge| {
        format!(
            "{:04}-{:02}-{:02}/{edge}",
            d / 10_000,
            d / 100 % 100,
            d % 100
        )
    };
    Some(StoryInterval {
        lane: "story".into(),
        earliest: day(first, 0),
        latest: day(last, 1),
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
    let mut passages = Vec::with_capacity(manuscript.scenes.len());
    for (i, scene) in manuscript.scenes.iter().enumerate() {
        if i > 0 {
            text.push_str("\n\n");
        }
        let start = text.len();
        text.push_str(&scene.text);
        if !scene.text.is_empty() {
            passages.push(SourcePassage {
                id: scene.id.clone(),
                revision: source
                    .scenes
                    .get(i)
                    .and_then(|s| s.text_revision)
                    .map_or(0, u64::from),
                span: [start, text.len()],
            });
        }
    }
    upstream::validate_graph(graph, &text)?;
    let mut evidence = graph.proposition_evidence(&text, &passages)?;
    order_by_predicate(&mut evidence.propositions, |owned| owned.predicate.span);
    with_claims(
        graph,
        &text,
        &manuscript.configuration.entity_corrections,
        |claims| Ok(project_claims(source, &text, &evidence, claims)),
    )
}

fn project_claims(
    source: NarrativeEvidenceSource,
    text: &str,
    evidence: &PropositionEvidence<'_>,
    claims: &[ClaimContext<'_>],
) -> NarrativeDocumentEvidence {
    let mut anchors = BTreeMap::new();
    let mut statements = Vec::new();
    let mut statement_ordinals = BTreeMap::<String, usize>::new();
    for (index, claim) in claims.iter().enumerate() {
        let p = &claim.proposition;
        let owned = &evidence.propositions[index];
        let Some(owner) = owned.predicate.owner else {
            continue;
        };
        let scene = evidence.passages[owner].id.as_str();
        let span = if owned.clause.owner == Some(owner) && p.span[1] - p.span[0] <= 8192 {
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
        let current = |i: usize, scene: &str| {
            let claim = &claims[i];
            let key = match claim.proposition.kind {
                PropositionKind::State | PropositionKind::StateChange => {
                    state_key(claim, text, SemanticRole::State)
                }
                _ => evidence.propositions[i].content_key.clone(),
            };
            fact(claim, scene, &id, key)
        };
        let mut assertion = scope(claim);
        let mut meaning = current(index, scene);
        let target = content_target(claims, claim).map(|i| (i, &claims[i].proposition));
        if matches!(assertion, AssertionScope::Narrated { .. })
            && meaning.value
            && let Some((i, child)) = target
            && child.modality == Modality::Actual
            && matches!(
                child.factuality,
                Factuality::Embedded | Factuality::Reported
            )
            && let Some(child_owner) = evidence.propositions[i].predicate.owner
        {
            let holder = participant(p, &[SemanticRole::Experiencer]);
            let attribution = match (p.kind, holder) {
                (PropositionKind::Belief, Some(holder)) => {
                    Some(AssertionScope::Believed { holder })
                }
                (PropositionKind::Knowledge, Some(holder)) => {
                    Some(AssertionScope::Known { holder })
                }
                (PropositionKind::Communication, _) if child.factuality == Factuality::Reported => {
                    reported_speech(p, &claims[i]).map(|(speaker, listener)| {
                        AssertionScope::Testimony {
                            speaker: Some(speaker),
                            listener,
                        }
                    })
                }
                (PropositionKind::Communication, _) if claims[i].voice.is_none() => {
                    Some(AssertionScope::Testimony {
                        speaker: participant(p, &[SemanticRole::Speaker]),
                        listener: participant(p, &[SemanticRole::Recipient])
                            .or_else(|| child.listener.clone().filter(|id| identifier(id))),
                    })
                }
                _ => None,
            };
            if let Some(attribution) = attribution {
                assertion = attribution;
                meaning = current(i, &evidence.passages[child_owner].id);
            }
        }
        let replaces = (p.kind == PropositionKind::StateChange && p.polarity == Polarity::Asserted)
            .then(|| state_key(claim, text, SemanticRole::Source))
            .flatten()
            .map(|key| fact(claim, scene, &id, Some(key)))
            .filter(|old| old.thread != meaning.thread);
        anchors.insert(p.predicate, id.clone());
        statements.push(NarrativeStatement {
            id,
            span,
            trigger: Some(p.predicate),
            fact: meaning,
            semantics: StatementSemantics {
                scope: assertion,
                replaces,
            },
            interval: date(claim),
            premises: Vec::new(),
        });
    }
    let mut relations = Vec::new();
    let mut relation_ordinals = BTreeMap::<String, usize>::new();
    for owned in &evidence.relations {
        let link = owned.link;
        let Some(kind) = relation(link.kind) else {
            continue;
        };
        let (Some(from), Some(to)) = (anchors.get(&link.from), anchors.get(&link.to)) else {
            continue;
        };
        if owned.cue.owner.is_none() || link.cue[1] - link.cue[0] > 8192 || from == to {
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
    NarrativeDocumentEvidence {
        source,
        statements,
        relations,
    }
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
            let mut graph = narrative_graph::analyze_document(text, &Default::default()).unwrap();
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
            let evidence = project(&manuscript, source.clone(), &graph).unwrap();
            let statement = evidence
                .statements
                .iter()
                .find(|item| item.trigger == Some([start, start + 6]))
                .unwrap();
            assert_eq!(statement.semantics.scope, expected, "{text}");
            if matches!(expected, AssertionScope::Testimony { .. }) {
                let i = graph
                    .story
                    .voices
                    .iter()
                    .position(|v| v.mode == VoiceMode::DirectSpeech)
                    .unwrap();
                graph.story.voices.insert(i, graph.story.voices[i].clone());
                let disputed = project(&manuscript, source, &graph).unwrap();
                assert!(!disputed.statements.iter().any(|item| {
                    matches!(item.semantics.scope, AssertionScope::Testimony { .. })
                }));
            }
        }
    }

    #[test]
    fn rejected_or_disputed_holders_do_not_restore_unbound_document_keys() {
        let text = "Nora was quiet.";
        let mut graph = narrative_graph::analyze_document(text, &Default::default()).unwrap();
        let mut manuscript = Manuscript {
            document_id: "book".into(),
            scenes: vec![Scene::new("scene", text)],
            known_characters: Vec::new(),
            configuration: Default::default(),
        };
        let state = |manuscript: &Manuscript, graph: &DocumentAnalysis| {
            let source = NarrativeEvidenceSource {
                extraction_id: "graph".into(),
                sha256: String::new(),
                scenes: Vec::new(),
            };
            project(manuscript, source, graph)
                .unwrap()
                .statements
                .remove(0)
                .fact
        };
        let original = state(&manuscript, &graph);
        assert_eq!(original.actor.as_deref(), Some("nora"));
        manuscript
            .configuration
            .entity_corrections
            .push(EntityCorrection {
                surface: "Nora".into(),
                action: CorrectionAction::Reject,
            });
        let rejected = state(&manuscript, &graph);
        assert_eq!(rejected.actor, None);
        assert_ne!(rejected.thread, original.thread);
        manuscript.configuration.entity_corrections.clear();
        let holder = graph.propositions[0]
            .arguments
            .iter_mut()
            .find(|a| a.span == [0, 4])
            .unwrap();
        holder.entity = Some("robin".into());
        graph.mentions.push(narrative_graph::CharacterMention {
            id: "jane".into(),
            span: [0, 4],
            kind: narrative_graph::MentionKind::Name,
            confidence: None,
        });
        assert_eq!(state(&manuscript, &graph), rejected);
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
        let ordered = project(session.manuscript(), source.clone(), &graph).unwrap();
        graph.propositions.reverse();
        let projected = project(session.manuscript(), source, &graph).unwrap();
        assert_eq!(projected, ordered);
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
        for (day, valid) in [
            ("1900-02-28", true),
            ("1900-02-29", false),
            ("2000-02-29", true),
            ("2000-02-30", false),
            ("2000-00-01", false),
            ("2000-13-01", false),
            ("2000-01-00", false),
        ] {
            let claims = graph
                .claim_context(&text.replace("1901-03-04", day), &[])
                .unwrap();
            let interval = date(&claims[0]);
            assert_eq!(interval.is_some(), valid, "{day}");
            if let Some(interval) = interval {
                assert_eq!(interval.earliest, format!("{day}/0"));
                assert_eq!(interval.latest, format!("{day}/1"));
            }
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
                Scene::new("empty", ""),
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
        assert_eq!(
            before,
            project_ids(&changed, "Rain fell.\n\n\n\nNora left.")
        );
    }
}
