use narrative_lens::{manuscript::*, onnx};
use sha2::{Digest, Sha256};

fn book(scenes: &[(&str, &str)]) -> Manuscript {
    Manuscript {
        document_id: "harbor".into(),
        scenes: scenes
            .iter()
            .map(|&(id, text)| Scene::new(id, text))
            .collect(),
        known_characters: vec![],
        configuration: Configuration {
            rules: Some(["NL-NARRATIVE-DEPENDENCY".into()].into()),
            ..Default::default()
        },
    }
}

fn joined(m: &Manuscript) -> String {
    m.scenes
        .iter()
        .map(|s| s.text.as_str())
        .collect::<Vec<_>>()
        .join("\n\n")
}

fn span(m: &Manuscript, text: &str) -> [usize; 2] {
    let start = joined(m).find(text).unwrap();
    [start, start + text.len()]
}

fn fact(thread: &str, role: NarrativeRole, value: bool) -> NarrativeFact {
    NarrativeFact {
        role,
        thread: thread.into(),
        actor: None,
        counterpart: None,
        value,
    }
}

fn clock(t: &str) -> StoryInterval {
    StoryInterval {
        lane: "story".into(),
        earliest: t.into(),
        latest: t.into(),
        valid_through: None,
        perspective: None,
    }
}

fn statement(
    id: &str,
    span: [usize; 2],
    fact: NarrativeFact,
    t: Option<&str>,
) -> NarrativeStatement {
    NarrativeStatement {
        id: id.into(),
        span,
        trigger: None,
        fact,
        semantics: StatementSemantics {
            scope: AssertionScope::Narrated { viewpoint: None },
            replaces: None,
        },
        interval: t.map(clock),
        premises: vec![],
    }
}

fn link(
    id: &str,
    from: &str,
    to: &str,
    cue: [usize; 2],
    kind: NarrativeRelationKind,
) -> NarrativeRelationInput {
    NarrativeRelationInput {
        id: id.into(),
        from: from.into(),
        to: to.into(),
        cue,
        kind,
    }
}

fn input(
    m: &Manuscript,
    statements: Vec<NarrativeStatement>,
    relations: Vec<NarrativeRelationInput>,
) -> NarrativeDocumentEvidence {
    let sha256 = Sha256::digest(joined(m))
        .into_iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    NarrativeDocumentEvidence {
        source: NarrativeEvidenceSource {
            extraction_id: "test-extraction".into(),
            sha256,
            scenes: m
                .scenes
                .iter()
                .map(|s| NarrativeSourceScene {
                    scene_id: s.id.clone(),
                    text_revision: None,
                })
                .collect(),
        },
        statements,
        relations,
    }
}

fn fresh(m: &Manuscript, typed: NarrativeDocumentEvidence) -> Report {
    let report = AnalysisContext::default()
        .analyze_with_document_evidence(m, onnx::backend(), &Default::default(), &[], Some(typed))
        .unwrap();
    report.validate_against(m).unwrap();
    report
}

fn attach(session: &mut ManuscriptSession, typed: &NarrativeDocumentEvidence) -> AnalysisDelta {
    let mut input = typed.clone();
    input.source.scenes = session.narrative_source_scenes(session.revision()).unwrap();
    session
        .set_narrative_evidence(session.revision(), Some(input))
        .unwrap()
}

fn drain(s: &mut ManuscriptSession) -> (Report, usize) {
    let mut evaluated = 0;
    for _ in 0..8 {
        let delta = s
            .step(
                s.revision(),
                &AnalysisRequest {
                    max_millis: 30_000,
                    ..Default::default()
                },
                &Cancellation::default(),
            )
            .unwrap();
        evaluated += delta.narrative_observations_evaluated;
        if delta.priority == AnalysisPriority::Deep {
            return (s.report().unwrap().clone(), evaluated);
        }
    }
    panic!("retained analysis failed to converge")
}

fn at<'a>(r: &'a NarrativeReading, kind: InferenceKind, anchor: &str) -> &'a NarrativeInference {
    r.inferences
        .iter()
        .find(|i| {
            i.kind == kind
                && r.observations[i.anchor as usize]
                    .id
                    .strip_prefix("document/")
                    == Some(anchor)
        })
        .unwrap()
}

fn two_events(m: &Manuscript, a: &str, b: &str, cue: &str) -> NarrativeDocumentEvidence {
    input(
        m,
        vec![
            statement(
                "first",
                span(m, a),
                fact("first act", NarrativeRole::Event, true),
                None,
            ),
            statement(
                "second",
                span(m, b),
                fact("second act", NarrativeRole::Event, true),
                None,
            ),
        ],
        vec![link(
            "order",
            "first",
            "second",
            span(m, cue),
            NarrativeRelationKind::Before,
        )],
    )
}

#[test]
fn typed_order_is_independent_of_wording_and_scene_boundaries() {
    for (a, b, cue) in [
        (
            "Iris checked the tally.",
            "Sol sealed the ledger.",
            "🌒 Archive slip.",
        ),
        ("The dial clicked.", "A bell shuddered.", "🪶 Page 38."),
    ] {
        let cue_passage = format!("{cue} {a}");
        let split = book(&[("later", b), ("earlier", &cue_passage)]);
        let combined = joined(&split);
        for m in [split, book(&[("combined", &combined)])] {
            let typed = two_events(&m, a, b, cue);
            let r = fresh(&m, typed).narrative.unwrap();
            let row = at(&r, InferenceKind::TemporalSequence, "second");
            assert_eq!(row.status, SupportStatus::Established);
            assert_eq!(row.proofs[0].relations, [0]);
            assert_eq!(
                r.observations[row.proofs[0].observations[0] as usize]
                    .source
                    .quote,
                a
            );
            assert_eq!(r.relations[0].cue.quote, cue);
            let earlier = &r.observations[r.relations[0].from as usize];
            assert_ne!(
                earlier.source.range.byte_start,
                earlier.source.range.utf16_start as usize
            );
            assert_eq!(r.inferences.len(), 1);
        }
    }
}

#[test]
fn interval_and_relative_constraints_produce_source_complete_conflicts() {
    use InferenceKind::*;
    use NarrativeRelationKind::Before;
    use SupportStatus::*;
    let m = book(&[
        ("a", "A happens."),
        ("b", "B happens."),
        ("c", "C happens."),
        ("proof", "Docket A. Docket B. Docket C."),
    ]);
    let mut typed = input(
        &m,
        ["A happens.", "B happens.", "C happens."]
            .into_iter()
            .enumerate()
            .map(|(i, q)| {
                statement(
                    &i.to_string(),
                    span(&m, q),
                    fact(q, NarrativeRole::Event, true),
                    None,
                )
            })
            .collect(),
        vec![
            link("ab", "0", "1", span(&m, "Docket A."), Before),
            link("bc", "1", "2", span(&m, "Docket B."), Before),
            link("ca", "2", "0", span(&m, "Docket C."), Before),
        ],
    );
    let report = fresh(&m, typed.clone());
    let r = report.narrative.as_ref().unwrap();
    assert_eq!(report.findings.len(), 3);
    for row in &r.inferences {
        assert_eq!((row.kind, row.status), (TemporalSequence, Contradicted));
        assert_eq!(row.counterproofs[0].relations, [0, 1, 2]);
        assert_eq!(row.counterproofs[0].observations.len(), 2);
    }
    typed.relations.pop();
    typed.statements[0].interval = Some(clock("30"));
    typed.statements[2].interval = Some(clock("10"));
    let r = fresh(&m, typed.clone()).narrative.unwrap();
    let reverse = at(&r, TemporalSequence, "2");
    assert_eq!(reverse.status, Contradicted);
    assert_eq!(reverse.counterproofs[0].relations, [0, 1]);
    typed.statements[0].semantics.scope = AssertionScope::Possible;
    let r = fresh(&m, typed).narrative.unwrap();
    assert_eq!(at(&r, TemporalSequence, "1").status, Unresolved);
    assert_eq!(at(&r, TemporalSequence, "2").status, Established);
}

#[test]
fn states_change_in_story_order_and_explicit_validity_can_conflict() {
    use InferenceKind::*;
    use NarrativeRole::*;
    use SupportStatus::*;
    let m = book(&[
        ("change", "The channel went dry."),
        ("older", "The channel held water."),
        ("use", "The supply was tapped."),
    ]);
    let wet = fact("water in the channel", Assertion, true);
    let mut change = statement(
        "drained",
        span(&m, "The channel went dry."),
        fact("dry channel", Assertion, true),
        Some("20"),
    );
    change.semantics.replaces = Some(wet.clone());
    let mut use_water = statement(
        "tap",
        span(&m, "The supply was tapped."),
        fact("tap", Event, true),
        Some("30"),
    );
    use_water.premises.push(NarrativePremise {
        relation: DependencyKind::Prerequisite,
        fact: wet.clone(),
    });
    let wet_span = span(&m, "The channel held water.");
    let older = statement("wet", wet_span, wet.clone(), Some("10"));
    let data = input(&m, vec![change.clone(), older, use_water], vec![]);
    let reading = fresh(&m, data.clone()).narrative.unwrap();
    assert_eq!(at(&reading, StateChange, "drained").status, Established);
    assert_eq!(at(&reading, Dependency, "tap").status, Contradicted);
    assert_eq!(at(&reading, StateConsistency, "wet").status, Established);
    let mut overlap = data.clone();
    overlap.statements[1]
        .interval
        .as_mut()
        .unwrap()
        .valid_through = Some("50".into());
    let reading = fresh(&m, overlap).narrative.unwrap();
    assert_eq!(at(&reading, StateConsistency, "wet").status, Contradicted);
    assert_eq!(at(&reading, Dependency, "tap").status, Unresolved);
    let mut shadow = data;
    shadow.statements[1].span = change.span;
    let reading = fresh(&m, shadow).narrative.unwrap();
    assert_eq!(at(&reading, StateChange, "drained").status, Unresolved);

    let one_sentence = book(&[("change", "The channel went dry, having held water.")]);
    let mut result = change;
    result.span = span(&one_sentence, "The channel went dry");
    let introduced = statement("within", span(&one_sentence, "held water"), wet, Some("10"));
    let same_sentence = input(&one_sentence, vec![result, introduced], vec![]);
    let reading = fresh(&one_sentence, same_sentence).narrative.unwrap();
    assert_eq!(at(&reading, StateChange, "drained").status, Unresolved);
}

#[test]
fn typed_cause_requires_independent_time_and_act_scopes() {
    use InferenceKind::TextualCause;
    use NarrativeRelationKind::{Before, Cause, Content};
    use SupportStatus::*;
    let m = book(&[
        ("use", "The vessel left."),
        ("bridge", "A seal cracked."),
        ("source", "The ticket tore."),
        ("record", "Slip A. Slip B. Slip C."),
    ]);
    let mut typed = two_events(&m, "The ticket tore.", "The vessel left.", "Slip A.");
    typed.relations[0].kind = Cause;
    assert_eq!(
        at(
            &fresh(&m, typed.clone()).narrative.unwrap(),
            TextualCause,
            "second"
        )
        .status,
        Unresolved
    );
    typed.statements.push(statement(
        "bridge",
        span(&m, "A seal cracked."),
        fact("bridge", NarrativeRole::Event, true),
        None,
    ));
    typed.relations.extend([
        link("first-hop", "first", "bridge", span(&m, "Slip B."), Before),
        link(
            "second-hop",
            "bridge",
            "second",
            span(&m, "Slip C."),
            Before,
        ),
    ]);
    let r = fresh(&m, typed.clone()).narrative.unwrap();
    let proof = &at(&r, TextualCause, "second").proofs[0];
    assert_eq!(proof.observations.len(), 2);
    assert_eq!(proof.relations.len(), 3);
    typed.relations.push(link(
        "embedded",
        "bridge",
        "first",
        span(&m, "Slip B."),
        Content,
    ));
    assert_eq!(
        at(&fresh(&m, typed).narrative.unwrap(), TextualCause, "second").status,
        Unresolved
    );
}

#[test]
fn belief_and_testimony_keep_attribution_and_do_not_become_world_facts() {
    use InferenceKind::*;
    use NarrativeRole::*;
    use SupportStatus::*;
    let m = book(&[
        ("claim", "Jo told Imani the bridge was intact."),
        ("use", "Imani crossed."),
        ("belief", "She trusted the claim."),
        ("world", "The bridge was broken."),
    ]);
    let intact = fact("intact bridge", Assertion, true);
    let mut claim = statement(
        "claim",
        span(&m, "Jo told Imani the bridge was intact."),
        intact.clone(),
        Some("10"),
    );
    claim.semantics.scope = AssertionScope::Testimony {
        speaker: Some("Jo".into()),
        listener: Some("Imani".into()),
    };
    let mut belief = statement(
        "belief",
        span(&m, "She trusted the claim."),
        intact.clone(),
        Some("20"),
    );
    belief.semantics.scope = AssertionScope::Believed {
        holder: "Imani".into(),
    };
    let mut use_bridge = statement(
        "cross",
        span(&m, "Imani crossed."),
        fact("crossing", Event, true),
        Some("30"),
    );
    use_bridge.premises.push(NarrativePremise {
        relation: DependencyKind::Prerequisite,
        fact: intact,
    });
    use_bridge.premises.push(NarrativePremise {
        relation: DependencyKind::Motivation,
        fact: NarrativeFact {
            actor: Some("Imani".into()),
            ..fact("intact bridge", Belief, true)
        },
    });
    let mut world = statement(
        "world",
        span(&m, "The bridge was broken."),
        fact("intact bridge", Assertion, false),
        Some("15"),
    );
    world.semantics.scope = AssertionScope::AuthorConfirmed;
    let mut typed = input(&m, vec![claim, belief, use_bridge, world], vec![]);
    let report = fresh(&m, typed.clone());
    let r = report.narrative.as_ref().unwrap();
    assert_eq!(at(r, Misconception, "belief").status, Established);
    assert_eq!(at(r, KnowledgeSource, "belief").status, Established);
    assert_eq!(at(r, Dependency, "cross").status, Contradicted);
    assert!(
        r.inferences
            .iter()
            .any(|i| i.premise == Some(1) && i.status == Plausible)
    );
    assert!(report.reader_through("belief").unwrap().is_empty());
    typed.statements[3].semantics.scope = AssertionScope::Narrated {
        viewpoint: Some("Jo".into()),
    };
    let r = fresh(&m, typed).narrative.unwrap();
    assert_eq!(at(&r, Misconception, "belief").status, Unresolved);
    assert_eq!(at(&r, Dependency, "cross").status, Unresolved);
}

#[test]
fn a_belief_replacement_retracts_its_support_even_without_the_original_belief_passage() {
    use NarrativeRole::*;
    let m = book(&[
        ("change", "Jo no longer believed the bridge was intact."),
        ("decision", "Jo set off to cross the bridge."),
    ]);
    let old = fact("intact bridge", Assertion, true);
    let mut change = statement(
        "changed",
        span(&m, "Jo no longer believed the bridge was intact."),
        fact("broken bridge", Assertion, true),
        Some("10"),
    );
    change.semantics = StatementSemantics {
        scope: AssertionScope::Believed {
            holder: "Jo".into(),
        },
        replaces: Some(old.clone()),
    };
    let mut decision = statement(
        "decision",
        span(&m, "Jo set off to cross the bridge."),
        fact("cross", Event, true),
        Some("20"),
    );
    decision.premises.push(NarrativePremise {
        relation: DependencyKind::Motivation,
        fact: NarrativeFact {
            role: Belief,
            actor: Some("Jo".into()),
            ..old
        },
    });
    let report = fresh(&m, input(&m, vec![change, decision], vec![]));
    let r = report.narrative.as_ref().unwrap();
    let cause = at(r, InferenceKind::Dependency, "decision");
    assert_eq!(cause.status, SupportStatus::Contradicted);
    assert_eq!(
        r.observations[cause.counterproofs[0].observations[0] as usize].id,
        "document/changed"
    );
    assert!(report.findings.is_empty());
}

#[test]
fn session_refreshes_ownership_retracts_and_matches_fresh_through_structural_edits() {
    use InferenceKind::TemporalSequence;
    use SupportStatus::*;
    let first = "🦋 First notice. Iris signed the form.";
    let second = "Sol filed it.";
    let m = book(&[
        ("joint", &format!("{second}\n\n{first}")),
        ("other", "The kite fell."),
    ]);
    let mut session = ManuscriptSession::new(m).unwrap();
    let extraction =
        |s: &Manuscript| two_events(s, "Iris signed the form.", second, "First notice.");
    let check = |s: &mut ManuscriptSession, d: &NarrativeDocumentEvidence| {
        attach(s, d);
        let (actual, n) = drain(s);
        let expected = fresh(s.manuscript(), d.clone());
        assert_eq!(actual.narrative, expected.narrative);
        assert_eq!(actual.findings, expected.findings);
        (actual, n)
    };
    let doc = extraction(session.manuscript());
    let (baseline, n) = check(&mut session, &doc);
    assert_eq!(n, 2);
    let mut refreshed = doc.clone();
    refreshed.source.extraction_id = "equivalent evidence from another extraction".into();
    assert_eq!(check(&mut session, &refreshed).1, 0);
    assert_eq!(
        session
            .report()
            .unwrap()
            .narrative
            .as_ref()
            .unwrap()
            .evidence_source
            .as_ref()
            .unwrap()
            .extraction_id,
        refreshed.source.extraction_id
    );
    let mut malformed = doc.clone();
    malformed.source.scenes = session.narrative_source_scenes(session.revision()).unwrap();
    let mut wrong = malformed.clone();
    wrong.statements[0].span[0] = span(session.manuscript(), "🦋")[0] + 1;
    assert!(
        session
            .set_narrative_evidence(session.revision(), Some(wrong))
            .is_err()
    );
    let mut wrong = malformed.clone();
    wrong.relations[0].cue = [0, span(session.manuscript(), "First notice.")[1]];
    wrong.source.sha256.replace_range(0..1, "f");
    if wrong.source.sha256 == malformed.source.sha256 {
        wrong.source.sha256.replace_range(0..1, "e");
    }
    assert!(
        session
            .set_narrative_evidence(session.revision(), Some(wrong))
            .is_err()
    );
    assert!(session.report().is_some());
    for edit in [
        ManuscriptEdit::Replace {
            scene: Scene::new("joint", second),
        },
        ManuscriptEdit::Insert {
            index: 1,
            scene: Scene::new("earlier", first),
        },
        ManuscriptEdit::Move {
            scene_id: "earlier".into(),
            index: 0,
        },
        ManuscriptEdit::Remove {
            scene_id: "other".into(),
        },
    ] {
        session.update(session.revision(), edit).unwrap();
        assert!(session.report().is_none());
        if joined(session.manuscript()).contains(first) {
            let doc = extraction(session.manuscript());
            let read = check(&mut session, &doc).0.narrative.unwrap();
            assert_eq!(at(&read, TemporalSequence, "second").status, Established);
        }
        assert!(
            session
                .set_narrative_evidence(session.revision(), Some(malformed.clone()))
                .is_err()
        );
    }
    // The two passages are merged again with the original characters and exact quote boundaries.
    session
        .update(
            session.revision(),
            ManuscriptEdit::Remove {
                scene_id: "earlier".into(),
            },
        )
        .unwrap();
    session
        .update(
            session.revision(),
            ManuscriptEdit::Replace {
                scene: Scene::new("joint", format!("{second}\n\n{first}")),
            },
        )
        .unwrap();
    let mut merged = extraction(session.manuscript());
    check(&mut session, &merged);
    merged.statements[0].semantics.scope = AssertionScope::Possible;
    attach(&mut session, &merged);
    let cancelled = Cancellation::default();
    cancelled.cancel();
    assert_eq!(
        session
            .step(session.revision(), &AnalysisRequest::default(), &cancelled)
            .unwrap()
            .assessment,
        Assessment::Cancelled
    );
    assert!(session.report().is_none());
    let (report, _) = drain(&mut session);
    assert_eq!(
        at(
            report.narrative.as_ref().unwrap(),
            TemporalSequence,
            "second"
        )
        .status,
        Unresolved
    );
    assert!(
        compare_reports(&baseline, &report)
            .narrative_impacts
            .iter()
            .any(|i| i.relation.as_deref() == Some("order") && i.change == InferenceChange::Lost)
    );
    let mut reopened = ManuscriptSession::new(session.manuscript().clone()).unwrap();
    assert_eq!(check(&mut reopened, &merged).0.narrative, report.narrative);
}

#[test]
fn document_source_span_and_revision_validation_are_atomic() {
    let scene = format!("🌒{}\n\nEnd.", "a".repeat(8193));
    let m = book(&[("scene", &scene), ("second", "Marker.")]);
    let mut session = ManuscriptSession::new(m.clone()).unwrap();
    let id = NarrativeRole::Event;
    for len in [8191, 8192, 8193] {
        let mut d = input(
            &m,
            vec![statement(
                "span",
                [4, 4 + len],
                fact("mark", id, true),
                None,
            )],
            vec![],
        );
        d.source.scenes = session.narrative_source_scenes(session.revision()).unwrap();
        let revision = session.revision();
        assert_eq!(
            session.set_narrative_evidence(revision, Some(d)).is_ok(),
            len <= 8192
        );
        assert_eq!(session.revision(), revision + u32::from(len <= 8192));
    }
    let old = session.narrative_source_scenes(session.revision()).unwrap();
    let mut two = two_events(&m, "End.", "Marker.", "End.");
    two.relations[0].cue = [span(&m, "End.")[0], span(&m, "Marker.")[1]];
    two.source.scenes = old.clone();
    assert!(
        session
            .set_narrative_evidence(session.revision(), Some(two))
            .is_err()
    );
    for (end, replacement) in [(2, "🚦"), (2, "🌒")] {
        session
            .update(
                session.revision(),
                ManuscriptEdit::Text {
                    scene_id: "scene".into(),
                    start: 0,
                    end,
                    replacement: replacement.into(),
                },
            )
            .unwrap();
    }
    let mut stale = two_events(&m, "End.", "Marker.", "End.");
    stale.source.scenes = old;
    assert!(
        session
            .set_narrative_evidence(session.revision(), Some(stale))
            .is_err()
    );
    assert_eq!(session.manuscript().scenes, m.scenes);
}

const NO_ACCESS: &str = "Until the bell stopped, Ada had no way to learn the combination.";
const USE_ACCESS: &str = "With the bell still ringing, Ada dialed the combination from memory.";
const SEAL: &str = "The only spare key remained sealed inside the lockbox.";
const POCKET: &str = "At that same moment Owen put the spare key in his pocket.";

fn commitment(role: NarrativeRole, actor: &str, thread: &str, value: bool) -> NarrativeFact {
    NarrativeFact {
        actor: Some(actor.into()),
        ..fact(thread, role, value)
    }
}

#[test]
fn complete_propositions_preserve_distinct_endings_and_validate_the_full_text_budget() {
    for size in [2047, 2048, 2049] {
        let prefix = "the record connects the people at each prior stop to the report from ";
        let details = "the preceding entries in the captain's log ".repeat(56);
        let ending = "the north harbor";
        let topic = format!(
            "{prefix}{}{ending}",
            &details[..size - prefix.len() - ending.len()]
        );
        let exercises = |second_topic: &str| {
            let denial = format!("Mara did not know {topic}.");
            let assertion = format!("Mara knew {second_topic}.");
            let m = book(&[("before", &denial), ("after", &assertion)]);
            let typed = input(
                &m,
                vec![
                    statement(
                        "denial",
                        span(&m, &denial),
                        commitment(NarrativeRole::Access, "Mara", &topic, false),
                        Some("noon"),
                    ),
                    statement(
                        "affirmation",
                        span(&m, &assertion),
                        commitment(NarrativeRole::Access, "Mara", second_topic, true),
                        Some("noon"),
                    ),
                ],
                vec![],
            );
            let analysis = AnalysisContext::default().analyze_with_document_evidence(
                &m,
                onnx::backend(),
                &Default::default(),
                &[],
                Some(typed),
            );
            (m, analysis)
        };
        let (m, result) = exercises(&topic);
        if size > 2048 {
            assert!(result.unwrap_err().to_string().contains("2048 bytes"));
            continue;
        }
        let report = result.unwrap();
        report.validate_against(&m).unwrap();
        assert!(report.findings.iter().any(|f| f.message.contains(ending)));
        let different = format!("{}the south harbor", &topic[..size - ending.len()]);
        let (m, result) = exercises(&different);
        let report = result.unwrap();
        report.validate_against(&m).unwrap();
        assert!(report.findings.is_empty());
    }
}

fn histories(m: &Manuscript) -> NarrativeDocumentEvidence {
    let mut statements = Vec::new();
    let mut relations = Vec::new();
    let source = m.scenes.iter().find(|s| s.id == "source").unwrap();
    let combination = "Ada has access to the combination";
    let mut action = statement(
        "dial",
        span(m, USE_ACCESS),
        fact("dial the lock", NarrativeRole::Event, true),
        None,
    );
    action.premises.push(NarrativePremise {
        relation: DependencyKind::Prerequisite,
        fact: commitment(NarrativeRole::Access, "ada", combination, true),
    });
    statements.push(action);
    if source.text.contains("learn the combination") {
        let mut knowledge = statement(
            "access",
            span(m, &source.text),
            commitment(
                NarrativeRole::Access,
                "ada",
                combination,
                !source.text.contains("no way"),
            ),
            None,
        );
        if source.text.starts_with('“') {
            knowledge.semantics.scope = AssertionScope::Testimony {
                speaker: Some("owen".into()),
                listener: None,
            };
        }
        statements.push(knowledge);
        relations.push(link(
            "ringing",
            "access",
            "dial",
            span(m, "bell still ringing"),
            NarrativeRelationKind::During,
        ));
    }
    statements.extend([
        statement(
            "sealed",
            span(m, SEAL),
            commitment(
                NarrativeRole::Custody,
                "spare key",
                "Owen has the spare key in his pocket",
                false,
            ),
            None,
        ),
        statement(
            "pocketed",
            span(m, POCKET),
            commitment(
                NarrativeRole::Custody,
                "spare key",
                "Owen has the spare key in his pocket",
                true,
            ),
            None,
        ),
    ]);
    relations.push(link(
        "same moment",
        "sealed",
        "pocketed",
        span(m, "At that same moment"),
        NarrativeRelationKind::During,
    ));
    input(m, statements, relations)
}

#[test]
fn history_conflicts_require_independent_sources_in_each_reading() {
    let m = book(&[
        ("source", NO_ACCESS),
        ("use", USE_ACCESS),
        ("seal", SEAL),
        ("pocket", POCKET),
    ]);
    let mut d = histories(&m);
    let report = fresh(&m, d.clone());
    let reading = report.narrative.unwrap();
    let row = at(&reading, InferenceKind::HistoryConflict, "dial");
    assert_eq!(row.status, SupportStatus::Contradicted);
    let proof = &row.counterproofs[0];
    assert_eq!(
        reading.observations[proof.observations[0] as usize]
            .source
            .quote,
        NO_ACCESS
    );
    assert_eq!(
        reading.relations[proof.relations[0] as usize].cue.quote,
        "bell still ringing"
    );
    assert_eq!(report.findings.len(), 2);

    let mut other = d
        .statements
        .iter()
        .find(|o| o.id == "access")
        .unwrap()
        .clone();
    other.id = "access other".into();
    other.fact.actor = Some("another ada".into());
    d.statements.push(other.clone());
    d.relations.push(link(
        "referent",
        "access",
        &other.id,
        span(&m, "Ada"),
        NarrativeRelationKind::Alternative,
    ));
    d.relations.push(link(
        "other ringing",
        &other.id,
        "dial",
        span(&m, "bell still ringing"),
        NarrativeRelationKind::During,
    ));
    let alternative = fresh(&m, d.clone());
    assert_eq!(alternative.findings.len(), 1);
    assert_eq!(
        at(
            alternative.narrative.as_ref().unwrap(),
            InferenceKind::HistoryConflict,
            "dial"
        )
        .status,
        SupportStatus::Unresolved
    );

    let last = d.statements.last_mut().unwrap();
    last.fact.actor = Some("ada".into());
    let report = fresh(&m, d.clone());
    let reading = report.narrative.unwrap();
    let row = at(&reading, InferenceKind::HistoryConflict, "dial");
    assert_eq!(row.status, SupportStatus::Contradicted);
    assert_eq!(row.counterproofs.len(), 1);
    assert_eq!(row.counterproofs[0].observations.len(), 2);
    assert_eq!(row.counterproofs[0].relations.len(), 3);
    assert_eq!(report.findings.len(), 2);

    let last = d.statements.last_mut().unwrap();
    last.span = span(&m, USE_ACCESS);
    assert!(
        AnalysisContext::default()
            .analyze_with_document_evidence(&m, onnx::backend(), &Default::default(), &[], Some(d))
            .is_err()
    );
}

#[test]
fn inferred_correspondence_is_a_required_part_of_the_conflict_proof() {
    let m = book(&[
        ("source", NO_ACCESS),
        ("use", USE_ACCESS),
        ("seal", SEAL),
        ("pocket", POCKET),
    ]);
    let mut d = histories(&m);
    let access = d.statements.iter_mut().find(|o| o.id == "access").unwrap();
    access.fact.thread = "Ada is acquainted with the code".into();
    let out = fresh(&m, d.clone());
    assert_eq!(out.findings.len(), 1);
    let alignment = link(
        "code reference",
        "access",
        "dial",
        span(&m, "the combination"),
        NarrativeRelationKind::Correspondence,
    );
    d.relations.push(alignment);
    let out = fresh(&m, d.clone());
    let reading = out.narrative.unwrap();
    let row = at(&reading, InferenceKind::HistoryConflict, "dial");
    assert_eq!(row.status, SupportStatus::Contradicted);
    assert!(row.explanation.contains("inferred correspondence"));
    assert!(
        row.counterproofs[0]
            .relations
            .iter()
            .any(|&i| reading.relations[i as usize].kind == NarrativeRelationKind::Correspondence)
    );
    assert_eq!(out.findings.len(), 2);
    let inferred = out
        .findings
        .iter()
        .filter(|f| f.confidence.method.contains("inferred correspondence"))
        .count();
    assert_eq!(inferred, 1, "only the correspondence-based conflict names the inference");

    let mut alternate = d.statements[1].clone();
    alternate.id = "second reading".into();
    alternate.semantics.scope = AssertionScope::Possible;
    let quote = alternate.span;
    d.statements.push(alternate);
    d.relations.push(link(
        "access readings",
        "access",
        "second reading",
        quote,
        NarrativeRelationKind::Alternative,
    ));
    d.relations.push(link(
        "causal context",
        "access",
        "sealed",
        quote,
        NarrativeRelationKind::Purpose,
    ));
    let out = fresh(&m, d);
    assert_eq!(out.findings.len(), 1);
    assert!(out.findings[0].message.contains("spare key"));
}

#[test]
fn simultaneous_exclusive_placements_are_conflicts_between_affirmations() {
    let left = "At noon Marisol was outside the north gate.";
    let right = "Marisol was inside the sealed south tower at that same moment.";
    let m = book(&[("gate", left), ("tower", right)]);
    let presence = |place: &str, phrase: &str| {
        let mut f = commitment(NarrativeRole::Presence, "marisol", phrase, true);
        f.counterpart = Some(place.into());
        f
    };
    let here = statement(
        "outside",
        span(&m, left),
        presence("gate", "Marisol is outside the north gate"),
        None,
    );
    let there = statement(
        "inside",
        span(&m, right),
        presence("tower", "Marisol is inside the south tower"),
        None,
    );
    let same = link(
        "simultaneous",
        "outside",
        "inside",
        span(&m, "at that same moment"),
        NarrativeRelationKind::During,
    );
    let disjoint = link(
        "disjoint places",
        "outside",
        "inside",
        span(&m, left),
        NarrativeRelationKind::Exclusive,
    );
    for relation in [same.clone(), disjoint.clone()] {
        let report = fresh(
            &m,
            input(&m, vec![here.clone(), there.clone()], vec![relation]),
        );
        assert!(report.findings.is_empty());
    }
    let d = input(&m, vec![here, there], vec![same, disjoint]);
    let report = fresh(&m, d.clone());
    let reading = report.narrative.unwrap();
    let row = at(&reading, InferenceKind::HistoryConflict, "inside");
    assert_eq!(row.status, SupportStatus::Contradicted);
    assert_eq!(row.counterproofs[0].relations.len(), 2);
    assert_eq!(report.findings.len(), 1);
    let mut overlapping_places = d.clone();
    overlapping_places.statements[1].fact.counterpart = Some("gate".into());
    assert!(fresh(&m, overlapping_places).findings.is_empty());
    let mut report_only = d;
    report_only.statements[0].semantics.scope = AssertionScope::Testimony {
        speaker: Some("antonio".into()),
        listener: None,
    };
    assert!(fresh(&m, report_only).findings.is_empty());
}

#[test]
fn history_time_windows_and_stated_restoration_constrain_prerequisites() {
    let learned = "The bell stopped, and Owen told Ada the combination.";
    let forgotten = "Ada forgot the entire combination.";
    let m = book(&[
        ("source", NO_ACCESS),
        ("learned", learned),
        ("forgotten", forgotten),
        ("use", USE_ACCESS),
        ("seal", SEAL),
        ("pocket", POCKET),
    ]);
    let mut d = histories(&m);
    let unavailable = d.statements.iter_mut().find(|o| o.id == "access").unwrap();
    unavailable.interval = Some(clock("01"));
    let mut acquired = statement(
        "learned",
        span(&m, learned),
        NarrativeFact {
            value: true,
            ..unavailable.fact.clone()
        },
        Some("02"),
    );
    acquired.semantics.replaces = Some(unavailable.fact.clone());
    let mut reversed = statement(
        "forgotten",
        span(&m, forgotten),
        unavailable.fact.clone(),
        Some("025"),
    );
    reversed.semantics.replaces = Some(acquired.fact.clone());
    d.statements
        .iter_mut()
        .find(|o| o.id == "dial")
        .unwrap()
        .interval = Some(clock("03"));
    let mut gap = d.clone();
    gap.relations.retain(|r| r.id != "ringing");
    let report = fresh(&m, gap);
    assert_eq!(
        at(
            report.narrative.as_ref().unwrap(),
            InferenceKind::Dependency,
            "dial"
        )
        .status,
        SupportStatus::Unresolved
    );
    assert_eq!(report.findings.len(), 1);
    d.statements.push(acquired);
    let report = fresh(&m, d.clone());
    assert_eq!(
        at(
            report.narrative.as_ref().unwrap(),
            InferenceKind::HistoryConflict,
            "dial"
        )
        .status,
        SupportStatus::Unresolved
    );
    let mut expired = d.clone();
    expired
        .statements
        .last_mut()
        .unwrap()
        .interval
        .as_mut()
        .unwrap()
        .valid_through = Some("02".into());
    assert_eq!(
        at(
            fresh(&m, expired).narrative.as_ref().unwrap(),
            InferenceKind::HistoryConflict,
            "dial"
        )
        .status,
        SupportStatus::Contradicted
    );
    let mut superseded = d.clone();
    superseded.statements.push(reversed);
    assert_eq!(
        at(
            fresh(&m, superseded).narrative.as_ref().unwrap(),
            InferenceKind::HistoryConflict,
            "dial"
        )
        .status,
        SupportStatus::Contradicted
    );
    let unavailable = d.statements.iter_mut().find(|o| o.id == "access").unwrap();
    unavailable.interval.as_mut().unwrap().valid_through = Some("01".into());
    d.statements.retain(|o| o.id != "learned");
    let report = fresh(&m, d);
    assert_eq!(
        at(
            report.narrative.as_ref().unwrap(),
            InferenceKind::HistoryConflict,
            "dial"
        )
        .status,
        SupportStatus::Unresolved
    );
}

#[test]
fn history_edits_retract_exact_support_and_reuse_unchanged_findings() {
    let m = book(&[
        ("source", NO_ACCESS),
        ("use", USE_ACCESS),
        ("seal", SEAL),
        ("pocket", POCKET),
    ]);
    let mut s = ManuscriptSession::new(m).unwrap();
    let check = |s: &mut ManuscriptSession| {
        let d = histories(s.manuscript());
        attach(s, &d);
        let (retained, evaluated) = drain(s);
        let fresh = fresh(s.manuscript(), d);
        assert_eq!(retained.narrative, fresh.narrative);
        assert_eq!(retained.findings, fresh.findings);
        (retained, evaluated)
    };
    let (initial, evaluated) = check(&mut s);
    assert_eq!(evaluated, 4);
    let unaffected = initial
        .findings
        .iter()
        .find(|f| f.evidence[0].scene_id == "pocket")
        .unwrap()
        .fingerprint
        .clone();
    let edits = [
        (
            ManuscriptEdit::Replace {
                scene: Scene::new("source", "The bell rang."),
            },
            1,
        ),
        (
            ManuscriptEdit::Replace {
                scene: Scene::new(
                    "source",
                    "Until the bell stopped Ada could learn the combination.",
                ),
            },
            1,
        ),
        (
            ManuscriptEdit::Replace {
                scene: Scene::new("source", format!("“{NO_ACCESS}” Owen claimed.")),
            },
            1,
        ),
        (
            ManuscriptEdit::Move {
                scene_id: "use".into(),
                index: 0,
            },
            1,
        ),
        (
            ManuscriptEdit::Replace {
                scene: Scene::new("source", NO_ACCESS),
            },
            2,
        ),
    ];
    for (edit, expected) in edits {
        s.update(s.revision(), edit).unwrap();
        let (edited, evaluated) = check(&mut s);
        assert_eq!(edited.findings.len(), expected);
        assert!(edited.findings.iter().any(|f| f.fingerprint == unaffected));
        assert!(evaluated <= 2);
        if expected == 1 {
            assert!(
                compare_reports(&initial, &edited)
                    .narrative_impacts
                    .iter()
                    .any(|i| i.anchor == "document/dial"
                        && i.kind == InferenceKind::HistoryConflict
                        && i.change == InferenceChange::Lost)
            );
        }
    }
    let (latest, _) = drain(&mut s);
    let mut reopened = ManuscriptSession::new(s.manuscript().clone()).unwrap();
    assert_eq!(check(&mut reopened).0.narrative, latest.narrative);
}
