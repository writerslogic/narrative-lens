#![allow(deprecated)]
use narrative_lens::{manuscript::*, onnx, structure::author_events::AuthorSource};
use std::{collections::BTreeMap, sync::Arc};

fn book(texts: &[&str]) -> Manuscript {
    Manuscript {
        document_id: "ferry".into(),
        scenes: texts
            .iter()
            .enumerate()
            .map(|(i, t)| Scene::new(format!("s{i}"), *t))
            .collect(),
        known_characters: vec!["Alice".into(), "Robert".into()],
        configuration: Configuration {
            rules: Some(["NL-NARRATIVE-DEPENDENCY".into()].into()),
            ..Default::default()
        },
    }
}
fn fact(role: NarrativeRole, thread: &str, actor: Option<&str>, value: bool) -> NarrativeFact {
    NarrativeFact {
        role,
        thread: thread.into(),
        actor: actor.map(str::to_owned),
        counterpart: None,
        value,
    }
}
fn cue(
    m: &Manuscript,
    i: usize,
    id: &str,
    f: NarrativeFact,
    needs: Vec<NarrativeFact>,
) -> NarrativeAnnotation {
    let s = &m.scenes[i];
    NarrativeAnnotation {
        id: id.into(),
        fact: f,
        source: AuthorSource {
            scene_id: s.id.clone(),
            utf16_start: 0,
            utf16_end: s.text.encode_utf16().count() as u32,
            quote: s.text.clone(),
        },
        reader_visible: None,
        interval: None,
        premises: needs
            .into_iter()
            .map(|fact| NarrativePremise {
                relation: DependencyKind::Prerequisite,
                fact,
            })
            .collect(),
    }
}
fn snapshot(m: &Manuscript, cues: &[NarrativeAnnotation]) -> Report {
    AnalysisContext::default()
        .analyze_with_evidence(m, onnx::backend(), &Default::default(), cues)
        .unwrap()
}
fn finish(s: &mut ManuscriptSession) -> Report {
    let request = AnalysisRequest {
        max_millis: 30_000,
        max_work_units: 1000,
        ..Default::default()
    };
    for _ in 0..5 {
        s.step(s.revision(), &request, &Cancellation::default())
            .unwrap();
        if let Some(report) = s.report() {
            return report.clone();
        }
    }
    panic!("report did not converge")
}

#[test]
fn removal_propagates_through_decision_and_consequence_but_independent_witness_survives() {
    use NarrativeRole::*;
    let m = book(&[
        "🗝 The captain showed her the list.",
        "She read the carbon copy.",
        "She struck out her brother’s name.",
        "The ferry sailed without him.",
    ]);
    let know = fact(Knowledge, "the name on the manifest", Some("alice"), true);
    let choice = fact(Decision, "strike the name", Some("alice"), true);
    let cues = vec![
        cue(&m, 0, "first", know.clone(), vec![]),
        cue(&m, 1, "copy", know.clone(), vec![]),
        cue(&m, 2, "decision", choice.clone(), vec![know]),
        cue(
            &m,
            3,
            "sailing",
            fact(Event, "the departure", None, true),
            vec![choice],
        ),
    ];
    let before = snapshot(&m, &cues);
    assert!(before.findings.is_empty());
    let mut session = ManuscriptSession::new(m.clone()).unwrap();
    for c in &cues {
        session
            .update(
                session.revision(),
                ManuscriptEdit::Annotate {
                    scene_id: c.source.scene_id.clone(),
                    text_revision: 1,
                    observations: vec![c.clone()],
                },
            )
            .unwrap();
    }
    assert_eq!(finish(&mut session), before);
    session
        .update(
            session.revision(),
            ManuscriptEdit::Remove {
                scene_id: "s0".into(),
            },
        )
        .unwrap();
    let redundant = finish(&mut session);
    assert!(redundant.findings.is_empty());
    assert!(
        compare_reports(&before, &redundant)
            .narrative_impacts
            .iter()
            .any(|i| i.anchor == "author/decision" && i.change == InferenceChange::Retained)
    );
    session
        .update(
            session.revision(),
            ManuscriptEdit::Remove {
                scene_id: "s1".into(),
            },
        )
        .unwrap();
    let after = finish(&mut session);
    assert_eq!(after, snapshot(session.manuscript(), &cues[2..]));
    assert_eq!(after.findings.len(), 1);
    assert!(
        after.findings[0]
            .evidence
            .iter()
            .any(|e| e.scene_id == "s3")
    );
    let impact = try_compare_reports(&before, &after)
        .unwrap()
        .narrative_impacts;
    assert!(
        impact
            .iter()
            .any(|i| i.anchor == "author/decision" && i.change == InferenceChange::Lost)
    );
    assert!(
        impact
            .iter()
            .any(|i| i.anchor == "author/sailing" && i.via.as_deref() == Some("author/decision"))
    );
}

#[test]
fn irreversible_disclosures_competing_accounts_and_reader_prefix_are_independent() {
    use NarrativeRole::*;
    let mut m = book(&[
        "The sealed orders sent the ferry north.",
        "Alice thought it would sail south.",
        "She had read the northern orders.",
        "She told the porter to expect a southern sailing.",
        "She vowed to keep him ashore.",
        "She took his ticket.",
        "They had sold his berth to another family.",
    ]);
    let north = "the ferry sails north";
    let mut lie = fact(Tell, north, Some("alice"), false);
    lie.counterpart = Some("porter".into());
    let choice = fact(Decision, "keep him ashore", Some("alice"), true);
    let mut cues = vec![
        cue(&m, 0, "hidden", fact(Truth, north, None, true), vec![]),
        cue(
            &m,
            1,
            "thought",
            fact(Belief, north, Some("alice"), false),
            vec![],
        ),
        cue(
            &m,
            2,
            "read",
            fact(Knowledge, north, Some("alice"), true),
            vec![],
        ),
        cue(&m, 3, "speech", lie, vec![]),
        cue(
            &m,
            4,
            "vow",
            fact(Intention, "keep him ashore", Some("alice"), true),
            vec![],
        ),
        cue(&m, 5, "choice", choice.clone(), vec![]),
        cue(
            &m,
            6,
            "thesis",
            fact(Theme, "protection exacts a price", None, true),
            vec![choice],
        ),
    ];
    cues[6].premises[0].relation = DependencyKind::Interpretation;
    let report = snapshot(&m, &cues);
    let r = report.narrative.as_ref().unwrap();
    for kind in [
        InferenceKind::Misconception,
        InferenceKind::Subtext,
        InferenceKind::Trajectory,
        InferenceKind::ThematicDevelopment,
    ] {
        assert!(r.inferences.iter().any(|x| x.kind == kind), "{kind:?}");
    }
    assert!(
        report
            .reader_through("s1")
            .unwrap()
            .iter()
            .all(|s| s.kind == InferenceKind::Disclosure && s.passage.scene_id != "s0")
    );
    cues[0].reader_visible = Some(true);
    let visible = snapshot(&m, &cues).reader_through("s1").unwrap();
    assert_eq!(
        visible
            .iter()
            .filter(|s| s.kind == InferenceKind::InformationAsymmetry)
            .count(),
        1
    );
    m.scenes.truncate(2);
    assert_eq!(
        snapshot(&m, &cues[..2]).reader_through("s1").unwrap(),
        visible
    );
}

#[test]
fn a_speakers_retraction_replaces_their_account_without_inventing_a_second_witness() {
    let m = book(&[
        "Alice said the lamp was lit.",
        "Alice corrected herself. The lamp was dark.",
        "Robert insisted the lamp was lit.",
    ]);
    let report = |cues: &[NarrativeAnnotation]| {
        snapshot(&m, cues)
            .reader_through("s2")
            .unwrap()
            .into_iter()
            .filter(|signal| signal.kind == InferenceKind::Testimony)
            .collect::<Vec<_>>()
    };
    let lamp = |voice, v| fact(NarrativeRole::Tell, "the lamp was lit", Some(voice), v);
    let mut cues = [
        cue(&m, 0, "claim", lamp("alice", true), vec![]),
        cue(&m, 1, "retraction", lamp("alice", false), vec![]),
        cue(&m, 2, "reply", lamp("robert", true), vec![]),
    ];
    assert!(report(&cues[..2]).is_empty());
    let signals = report(&cues);
    assert_eq!(signals.len(), 1);
    assert_eq!(signals[0].passage.scene_id, "s2");
    assert_eq!(signals[0].antecedents[0].scene_id, "s1");
    for (cue, time) in cues.iter_mut().zip(["01", "02", "03"]) {
        cue.interval = Some(StoryInterval {
            lane: "story".into(),
            earliest: time.into(),
            latest: time.into(),
            valid_through: None,
            perspective: None,
        });
    }
    assert!(report(&cues).is_empty());
    cues[0].fact.counterpart = Some("robert".into());
    cues[2].fact.role = NarrativeRole::Knowledge;
    let heard = |cues: &[NarrativeAnnotation]| {
        let reading = snapshot(&m, cues).narrative.unwrap();
        reading.inferences.iter().any(|row| {
            row.kind == InferenceKind::KnowledgeSource
                && reading.observations[row.anchor as usize].id == "author/reply"
                && reading.observations[row.support[0] as usize].id == "author/claim"
        })
    };
    assert!(heard(&cues));
    cues[1].fact.counterpart = Some("robert".into());
    assert!(!heard(&cues));
}

#[test]
fn chronology_intervals_overlap_later_explanation_forgetting_and_subjective_time() {
    use NarrativeRole::*;
    let m = book(&[
        "The tide tables washed ashore.",
        "Alice turned the wheel.",
        "Her memory of the numbers went blank.",
        "She turned it again.",
    ]);
    let k = fact(Knowledge, "tide height", Some("alice"), true);
    let turn = fact(Decision, "set the wheel", Some("alice"), true);
    let mut cues = vec![
        cue(&m, 0, "table", k.clone(), vec![]),
        cue(&m, 1, "turn", turn.clone(), vec![k.clone()]),
        cue(
            &m,
            2,
            "forget",
            fact(Forget, "tide height", Some("alice"), true),
            vec![],
        ),
        cue(&m, 3, "again", turn, vec![k]),
    ];
    let at = |lo: &str, hi: &str| {
        Some(StoryInterval {
            lane: "harbor".into(),
            earliest: lo.into(),
            latest: hi.into(),
            perspective: None,
            valid_through: None,
        })
    };
    for (c, t) in cues.iter_mut().zip(["02", "03", "04", "05"]) {
        c.interval = at(t, t);
    }
    let status = |rows: &[NarrativeAnnotation], id: &str| {
        let r = snapshot(&m, rows).narrative.unwrap();
        r.inferences
            .iter()
            .find(|x| {
                x.kind == InferenceKind::Dependency && r.observations[x.anchor as usize].id == id
            })
            .unwrap()
            .status
    };
    assert_eq!(status(&cues, "author/turn"), SupportStatus::Established);
    assert_eq!(status(&cues, "author/again"), SupportStatus::Contradicted);
    cues[0].interval.as_mut().unwrap().valid_through = Some("03".into());
    assert_eq!(status(&cues, "author/turn"), SupportStatus::Established);
    cues[1].interval = at("03", "04");
    assert_eq!(status(&cues, "author/turn"), SupportStatus::Unknown);
    cues[0].interval.as_mut().unwrap().valid_through = Some("02".into());
    cues[1].interval = at("03", "03");
    assert_eq!(status(&cues, "author/turn"), SupportStatus::Unknown);
    assert!(
        snapshot(&m, &cues)
            .narrative
            .unwrap()
            .inferences
            .iter()
            .any(|r| r.kind == InferenceKind::TemporalConstraint
                && r.status == SupportStatus::Unknown
                && !r.conflict.is_empty())
    );
    cues[0].interval = at("02", "04");
    assert_eq!(status(&cues, "author/turn"), SupportStatus::Unknown);
    cues[0].interval = at("06", "06");
    let report = snapshot(&m, &cues);
    assert!(
        report
            .narrative
            .unwrap()
            .inferences
            .iter()
            .any(|x| x.kind == InferenceKind::TemporalConstraint)
    );
    cues[0].interval.as_mut().unwrap().perspective = Some("dream".into());
    assert_eq!(status(&cues, "author/turn"), SupportStatus::Unknown);
}

#[test]
fn time_limited_corroboration_preserves_independent_applicable_support() {
    use NarrativeRole::*;
    let m = book(&[
        "The recorded deed gave Alice passage for the season.",
        "Her day pass also opened the northern gate.",
        "She crossed the gate at the end of the week.",
    ]);
    let permit = fact(Truth, "Alice has passage", None, true);
    let at = |start: &str, end: &str| StoryInterval {
        lane: "gate".into(),
        earliest: start.into(),
        latest: start.into(),
        valid_through: Some(end.into()),
        perspective: None,
    };
    let mut deed = cue(&m, 0, "deed", permit.clone(), vec![]);
    deed.interval = Some(at("01", "09"));
    let mut pass = cue(&m, 1, "pass", permit.clone(), vec![]);
    pass.interval = Some(at("02", "03"));
    let mut crossing = cue(
        &m,
        2,
        "crossing",
        fact(Event, "cross the gate", Some("alice"), true),
        vec![permit],
    );
    let assess = |rows: &[NarrativeAnnotation]| {
        let reading = snapshot(&m, rows).narrative.unwrap();
        let row = reading
            .inferences
            .iter()
            .find(|r| r.kind == InferenceKind::Dependency)
            .unwrap();
        let witnesses = row
            .support
            .iter()
            .map(|&i| reading.observations[i as usize].id.clone())
            .collect::<Vec<_>>();
        (row.status, witnesses)
    };
    for (time, expected) in [
        ("03", vec!["author/pass", "author/deed"]),
        ("04", vec!["author/deed"]),
        ("09", vec!["author/deed"]),
    ] {
        crossing.interval = Some(at(time, time));
        assert_eq!(
            assess(&[deed.clone(), pass.clone(), crossing.clone()]),
            (
                SupportStatus::Established,
                expected.iter().map(|s| s.to_string()).collect()
            )
        );
    }
    crossing.interval = Some(at("10", "10"));
    assert_eq!(
        assess(&[deed.clone(), pass.clone(), crossing.clone()]),
        (SupportStatus::Unknown, vec![])
    );
    crossing.interval = Some(at("04", "04"));
    pass.fact.value = false;
    assert_eq!(
        assess(&[deed, pass, crossing]),
        (SupportStatus::Unknown, vec![])
    );
}

#[test]
fn root_finding_excludes_outcomes_with_an_independent_witness() {
    use NarrativeRole::*;
    let m = book(&[
        "Alice left a note without learning where Robert was.",
        "At the far bank, she sent the porter with a second note.",
        "Robert got word to wait on the shore.",
    ]);
    let warning = fact(Event, "send a warning", Some("alice"), true);
    let first = cue(
        &m,
        0,
        "loose-note",
        warning.clone(),
        vec![fact(Knowledge, "where Robert waits", Some("alice"), true)],
    );
    let second = cue(&m, 1, "porter", warning.clone(), vec![]);
    let outcome = cue(
        &m,
        2,
        "receives-word",
        fact(Event, "receive the warning", Some("robert"), true),
        vec![warning],
    );
    let report = snapshot(&m, &[first.clone(), second, outcome.clone()]);
    assert_eq!(report.findings.len(), 1);
    assert!(
        report.findings[0]
            .evidence
            .iter()
            .all(|e| e.scene_id != "s2")
    );
    let single_route = snapshot(&m, &[first, outcome]);
    assert!(
        single_route.findings[0]
            .evidence
            .iter()
            .any(|e| e.scene_id == "s2")
    );
}

#[test]
fn reader_openings_require_earlier_passages_and_revisions_ignore_coordinate_rebases() {
    use NarrativeRole::*;
    let m = book(&["Who moved the lamp?", "It was still warm."]);
    let question = fact(Question, "who moved the lamp", None, true);
    let first = cue(&m, 0, "first", question.clone(), vec![]);
    let duplicate = cue(&m, 0, "second", question.clone(), vec![]);
    let payoff = cue(
        &m,
        1,
        "payoff",
        fact(Payoff, &question.thread, None, true),
        vec![],
    );
    let before = snapshot(&m, &[first.clone(), duplicate.clone(), payoff.clone()]);
    let prefix = before.reader_through("s0").unwrap();
    assert!(!prefix.is_empty());
    assert!(prefix.iter().all(|s| s.antecedents.is_empty()));

    let mut edited = m;
    let insert = "⛴ A gust shook the ferry. ";
    edited.scenes[0].text.insert_str(0, insert);
    let shift = insert.encode_utf16().count() as u32;
    let rebase = |mut o: NarrativeAnnotation| {
        o.source.utf16_start += shift;
        o.source.utf16_end += shift;
        o
    };
    let after = snapshot(&edited, &[rebase(first), rebase(duplicate), payoff]);
    assert!(
        try_compare_reports(&before, &after)
            .unwrap()
            .narrative_impacts
            .is_empty()
    );
}

#[test]
fn graph_public_output_drives_causal_and_expectation_links_and_clean_controls() {
    let mut m = book(&[
        "Alice proposed to Robert.",
        "Robert married Alice.",
        "Alice went to London, so Robert went to Paris.",
        "Alice told Robert that Alice was ready.",
        "Robert learned that Alice was ready.",
    ]);
    for (scene, time) in m.scenes[3..].iter_mut().zip(["01", "02"]) {
        scene.chronology = Some(Chronology {
            lane: "story".into(),
            key: time.into(),
        });
    }
    let reports = |m: &Manuscript| {
        let mut inputs = BTreeMap::new();
        for s in &m.scenes {
            let graph = narrative_graph::analyze_document(&s.text, &Default::default()).unwrap();
            inputs.insert(
                s.id.clone(),
                UpstreamScene {
                    narrative: Some(Arc::new(graph)),
                    readability: None,
                },
            );
        }
        let r = AnalysisContext::default()
            .analyze_with_evidence(m, onnx::backend(), &inputs, &[])
            .unwrap();
        assert_eq!(r, analyze_manuscript(m).unwrap());
        r.validate_against(m).unwrap();
        r
    };
    let report = reports(&m);
    let r = report.narrative.unwrap();
    assert!(
        r.inferences
            .iter()
            .any(|x| x.kind == InferenceKind::TextualCause
                && x.connective.as_ref().unwrap().quote.contains("so"))
    );
    assert!(
        r.inferences
            .iter()
            .any(|x| x.kind == InferenceKind::KnowledgeSource
                && x.status == SupportStatus::Plausible)
    );
    assert!(
        r.inferences
            .iter()
            .any(|x| x.kind == InferenceKind::Anticipation)
    );
    assert!(
        r.inferences
            .iter()
            .any(|x| x.kind == InferenceKind::Expectation
                && x.status == SupportStatus::Plausible
                && !x.support.is_empty())
    );
    let mut clean = m.clone();
    clean.scenes[2].text = clean.scenes[2].text.replace(", so", "; then");
    let r = reports(&clean).narrative.unwrap();
    assert!(
        !r.inferences
            .iter()
            .any(|x| x.kind == InferenceKind::TextualCause)
    );
    assert!(
        r.inferences
            .iter()
            .any(|x| x.kind == InferenceKind::TemporalSequence)
    );
}

#[test]
fn a_marriage_someone_only_dreams_or_supposes_is_not_read_as_narrated() {
    let marriages = |text: &str| {
        let reading = analyze_manuscript(&book(&[text])).unwrap().narrative;
        reading.map_or(0, |r| {
            r.observations
                .iter()
                .filter(|o| o.fact.role == NarrativeRole::Relationship)
                .count()
        })
    };
    assert_eq!(marriages("Robert married Alice."), 1);
    for text in [
        "Clara dreamed that Robert married Alice.",
        "Perhaps Robert married Alice.",
        "According to Clara, Robert married Alice.",
    ] {
        assert_eq!(marriages(text), 0, "{text}");
    }
    let reading = analyze_manuscript(&book(&["According to Clara, Robert married Alice."]))
        .unwrap()
        .narrative
        .unwrap();
    assert!(
        reading.observations.iter().any(
            |o| o.fact.role == NarrativeRole::Tell && o.fact.actor.as_deref() == Some("clara")
        )
    );
}

#[test]
fn graph_proposition_cause_has_a_supported_dependency() {
    let m = book(&["Alice went to London, so Robert went to Paris."]);
    let reading = analyze_manuscript(&m).unwrap().narrative.unwrap();
    assert!(reading.inferences.iter().any(|row| {
        row.kind == InferenceKind::Dependency
            && row.status == SupportStatus::Established
            && row.connective.as_ref().is_some_and(|cue| cue.quote == "so")
            && row.premise.is_some_and(|i| {
                reading.observations[row.anchor as usize].premises[i as usize].relation
                    == DependencyKind::ExplicitCause
            })
            && !row.support.is_empty()
    }));

    for text in [
        "Alice went to London, then Robert went to Paris.",
        "Alice went to London, if Robert went to Paris.",
    ] {
        let reading = analyze_manuscript(&book(&[text]))
            .unwrap()
            .narrative
            .unwrap();
        assert!(!reading.inferences.iter().any(|row| {
            row.kind == InferenceKind::Dependency
                && row.premise.is_some_and(|i| {
                    reading.observations[row.anchor as usize].premises[i as usize].relation
                        == DependencyKind::ExplicitCause
                })
        }));
    }
}

#[test]
fn prefixed_cause_retains_its_cue_without_inventing_sequence_causation() {
    let m = book(&["Because Robert died, Alice went to London."]);
    let reading = analyze_manuscript(&m).unwrap().narrative.unwrap();
    assert!(reading.inferences.iter().any(|row| {
        row.kind == InferenceKind::Dependency
            && row.status == SupportStatus::Established
            && row
                .connective
                .as_ref()
                .is_some_and(|cue| cue.quote == "Because")
            && row.premise.is_some_and(|i| {
                reading.observations[row.anchor as usize].premises[i as usize].relation
                    == DependencyKind::ExplicitCause
            })
    }));
    assert!(
        !reading
            .inferences
            .iter()
            .any(|row| row.kind == InferenceKind::TextualCause)
    );
}

#[test]
fn editing_a_causal_cue_retracts_its_dependency_and_matches_fresh_analysis() {
    let mut session =
        ManuscriptSession::new(book(&["Because Robert died, Alice went to London."])).unwrap();
    let before = finish(&mut session);
    assert!(
        before
            .narrative
            .as_ref()
            .unwrap()
            .inferences
            .iter()
            .any(|row| row
                .connective
                .as_ref()
                .is_some_and(|cue| cue.quote == "Because"))
    );
    session
        .update(
            session.revision(),
            ManuscriptEdit::Text {
                scene_id: "s0".into(),
                start: 0,
                end: 7,
                replacement: "After".into(),
            },
        )
        .unwrap();
    let after = finish(&mut session);
    assert_eq!(after, analyze_manuscript(session.manuscript()).unwrap());
    let reading = after.narrative.as_ref().unwrap();
    assert!(!reading.inferences.iter().any(|row| {
        row.kind == InferenceKind::Dependency
            && row.premise.is_some_and(|i| {
                reading.observations[row.anchor as usize].premises[i as usize].relation
                    == DependencyKind::ExplicitCause
            })
    }));
}

#[test]
fn insert_rebase_and_supersede_unicode_annotations_atomically() {
    let m = book(&["Her promise."]);
    let c = cue(
        &m,
        0,
        "promise",
        fact(NarrativeRole::Question, "who owns the berth?", None, true),
        vec![],
    );
    let mut session = ManuscriptSession::new(m).unwrap();
    let annotation = ManuscriptEdit::Annotate {
        scene_id: "s0".into(),
        text_revision: 1,
        observations: vec![c.clone()],
    };
    session.update(1, annotation).unwrap();
    session
        .update(
            2,
            ManuscriptEdit::Text {
                scene_id: "s0".into(),
                start: 0,
                end: 0,
                replacement: "🛶 ".into(),
            },
        )
        .unwrap();
    let report = finish(&mut session);
    report.validate_against(session.manuscript()).unwrap();
    assert_eq!(
        session.scene_observations(3, "s0").unwrap()[0]
            .source
            .range
            .utf16_start,
        3
    );
    assert!(
        session
            .update(
                3,
                ManuscriptEdit::Annotate {
                    scene_id: "s0".into(),
                    text_revision: 1,
                    observations: vec![c]
                }
            )
            .is_err()
    );
    session
        .update(
            3,
            ManuscriptEdit::Text {
                scene_id: "s0".into(),
                start: 4,
                end: 5,
                replacement: "i".into(),
            },
        )
        .unwrap();
    assert!(session.scene_observations(4, "s0").unwrap().is_empty());
}

#[test]
fn graph_death_precondition_localizes_the_conflict_and_respects_supernatural_intent() {
    let mut m = book(&[
        "Alice died.",
        "Alice went to London.",
        "Alice went to Paris.",
    ]);
    let report = analyze_manuscript(&m).unwrap();
    assert_eq!(report.findings.len(), 1);
    assert!(
        report.findings[0]
            .evidence
            .iter()
            .any(|e| e.role == EvidenceRole::Conflict && e.quote == "Alice died")
    );
    assert!(
        report.findings[0]
            .evidence
            .iter()
            .any(|e| e.role == EvidenceRole::Context && e.scene_id == "s2")
    );
    m.scenes[0].intentions.push(Intention::Supernatural);
    assert!(analyze_manuscript(&m).unwrap().findings.is_empty());
}

#[test]
fn explicit_scene_boundary_connectives_survive_fresh_and_cached_revision() {
    let m = book(&["Alice died.", "Consequently, Robert went to London."]);
    let mut session = ManuscriptSession::new(m.clone()).unwrap();
    let initial = finish(&mut session);
    let reading = initial.narrative.as_ref().unwrap();
    let row = reading
        .inferences
        .iter()
        .find(|r| r.kind == InferenceKind::TextualCause)
        .unwrap();
    assert_eq!(
        reading.observations[row.support[0] as usize]
            .source
            .scene_id,
        "s0"
    );
    assert_eq!(row.connective.as_ref().unwrap().quote, "Consequently, ");
    let last = session.manuscript().scenes[1].text.encode_utf16().count() as u32;
    session
        .update(
            session.revision(),
            ManuscriptEdit::Text {
                scene_id: "s1".into(),
                start: last,
                end: last,
                replacement: " A hush.".into(),
            },
        )
        .unwrap();
    loop {
        let delta = session
            .step(
                session.revision(),
                &AnalysisRequest::default(),
                &Cancellation::default(),
            )
            .unwrap();
        assert_eq!(delta.narrative_observations_evaluated, 0);
        if delta.priority == AnalysisPriority::Deep {
            break;
        }
    }
    assert_eq!(session.report(), Some(&snapshot(session.manuscript(), &[])));
    for prefix in ["Afterwards", "Therefore", "Meanwhile"] {
        let old_length = session.manuscript().scenes[1].text.find(',').unwrap() as u32;
        session
            .update(
                session.revision(),
                ManuscriptEdit::Text {
                    scene_id: "s1".into(),
                    start: 0,
                    end: old_length,
                    replacement: prefix.into(),
                },
            )
            .unwrap();
        let edited = finish(&mut session);
        assert_eq!(edited, snapshot(session.manuscript(), &[]));
        let rows = &edited.narrative.unwrap().inferences;
        assert_eq!(
            rows.iter().any(|r| r.kind == InferenceKind::TextualCause),
            prefix == "Therefore"
        );
        assert_eq!(
            rows.iter()
                .any(|r| r.kind == InferenceKind::TemporalSequence),
            prefix == "Afterwards"
        );
    }
}

#[test]
fn single_component_revision_reuses_independent_evidence_and_obeys_an_immediate_budget() {
    let m = book(&["The ledger page."; 64]);
    let mut session = ManuscriptSession::new(m.clone()).unwrap();
    let mut cues = Vec::new();
    for i in 0..64 {
        let name = format!("entry-{i}");
        let role = if i == 0 {
            NarrativeRole::Question
        } else {
            NarrativeRole::Assertion
        };
        let c = cue(&m, i, &name, fact(role, &name, None, true), vec![]);
        session
            .update(
                session.revision(),
                ManuscriptEdit::Annotate {
                    scene_id: m.scenes[i].id.clone(),
                    text_revision: 1,
                    observations: vec![c.clone()],
                },
            )
            .unwrap();
        cues.push(c);
    }
    let req = AnalysisRequest {
        max_millis: 30_000,
        max_work_units: 1024,
        ..Default::default()
    };
    let step = |s: &mut ManuscriptSession, req: &AnalysisRequest| {
        s.step(s.revision(), req, &Cancellation::default()).unwrap()
    };
    let evaluated = |s: &mut ManuscriptSession| {
        let mut total = 0;
        loop {
            let delta = step(s, &req);
            total += delta.narrative_observations_evaluated;
            if delta.priority == AnalysisPriority::Deep {
                return total;
            }
            assert!(delta.work_units > 0);
        }
    };
    assert_eq!(evaluated(&mut session), 64);
    cues[32].fact.value = false;
    session
        .update(
            session.revision(),
            ManuscriptEdit::Annotate {
                scene_id: "s32".into(),
                text_revision: 1,
                observations: vec![cues[32].clone()],
            },
        )
        .unwrap();
    assert_eq!(evaluated(&mut session), 1);
    assert_eq!(step(&mut session, &req).work_units, 0);
    assert_eq!(session.report(), Some(&snapshot(&m, &cues)));
    let mut scene = m.scenes.last().unwrap().clone();
    scene.intentions.push(Intention::OpenEnding);
    session
        .update(session.revision(), ManuscriptEdit::Replace { scene })
        .unwrap();
    assert_eq!(evaluated(&mut session), 1);
    let expected = snapshot(session.manuscript(), &cues);
    assert_eq!(session.report(), Some(&expected));
    assert!(expected.narrative.unwrap().inferences.iter().any(|row| {
        row.kind == InferenceKind::Expectation && row.status == SupportStatus::DeliberatelyOpen
    }));
    let limited = step(
        &mut session,
        &AnalysisRequest {
            priority: AnalysisPriority::Immediate,
            retained_bytes: 0,
            ..req
        },
    );
    assert_eq!(limited.assessment, Assessment::Incomplete);
    assert!(
        limited
            .diagnostics
            .iter()
            .any(|d| d.code == "retained_budget_exhausted")
    );
}

#[test]
fn earlier_thematic_agreement_cannot_replace_the_choice_grounding_this_passage() {
    use NarrativeRole::*;
    let m = book(&[
        "She paid the toll.",
        "It cost her a meal.",
        "They showed her his name.",
        "She surrendered her ticket.",
        "She too was left ashore.",
    ]);
    let first = fact(Decision, "pay the toll", Some("alice"), true);
    let knows = fact(Knowledge, "the passenger name", Some("alice"), true);
    let second = fact(Decision, "surrender her ticket", Some("alice"), true);
    let theme = fact(Theme, "protection costs its giver", None, true);
    let evidence = [
        cue(&m, 0, "toll", first.clone(), vec![]),
        cue(&m, 1, "first-cost", theme.clone(), vec![first]),
        cue(&m, 2, "name", knows.clone(), vec![]),
        cue(&m, 3, "surrender", second.clone(), vec![knows]),
        cue(&m, 4, "second-cost", theme, vec![second]),
    ];
    let original = snapshot(&m, &evidence);
    let retained: Vec<_> = evidence.into_iter().filter(|c| c.id != "name").collect();
    let changed = snapshot(&m, &retained);
    let impacts = try_compare_reports(&original, &changed)
        .unwrap()
        .narrative_impacts;
    assert!(impacts.iter().any(|i| i.anchor == "author/second-cost"
        && i.kind == InferenceKind::ThematicDevelopment
        && i.via.as_deref() == Some("author/surrender")
        && i.change == InferenceChange::Revised));
}

#[test]
fn a_shared_action_name_does_not_join_independent_actors_requirements() {
    use NarrativeRole::*;
    let m = book(&["A checkpoint permit."; 128]);
    let mut s = ManuscriptSession::new(m.clone()).unwrap();
    let mut observations = Vec::new();
    let set = |s: &mut ManuscriptSession, row: &NarrativeAnnotation| {
        s.update(
            s.revision(),
            ManuscriptEdit::Annotate {
                scene_id: row.source.scene_id.clone(),
                text_revision: 1,
                observations: vec![row.clone()],
            },
        )
        .unwrap();
    };
    for i in 0..64 {
        let a = format!("person-{i}");
        let (requirement, action) = if i < 2 {
            (Knowledge, Decision)
        } else {
            (Truth, Event)
        };
        let pass = fact(requirement, "has a pass", Some(&a), true);
        let cross = fact(action, "crosses the checkpoint", Some(&a), true);
        for row in [
            cue(&m, 2 * i, &format!("permit-{i}"), pass.clone(), vec![]),
            cue(&m, 2 * i + 1, &format!("cross-{i}"), cross, vec![pass]),
        ] {
            set(&mut s, &row);
            observations.push(row);
        }
    }
    finish(&mut s);
    for (expected_findings, index) in [(1, 34), (2, 0)] {
        observations[index].fact.value = false;
        set(&mut s, &observations[index]);
        let delta = s
            .step(
                s.revision(),
                &AnalysisRequest {
                    max_millis: 30000,
                    max_work_units: 1024,
                    ..Default::default()
                },
                &Cancellation::default(),
            )
            .unwrap();
        assert_eq!(delta.narrative_observations_evaluated, 2);
        let report = finish(&mut s);
        assert_eq!(report, snapshot(&m, &observations));
        assert_eq!(report.findings.len(), expected_findings);
    }
}

#[test]
fn comparing_reports_with_out_of_range_indices_does_not_panic() {
    use NarrativeRole::*;
    let m = book(&[
        "The lamplighter counted the brass keys.",
        "He hid the spare key under the pump.",
        "The gate stayed shut until dawn.",
    ]);
    let know = fact(Knowledge, "the spare key", Some("alice"), true);
    let choice = fact(Decision, "hide the key", Some("alice"), true);
    let cues = vec![
        cue(&m, 0, "count", know.clone(), vec![]),
        cue(&m, 1, "hide", choice.clone(), vec![know]),
        cue(
            &m,
            2,
            "gate",
            fact(Event, "the gate", None, true),
            vec![choice],
        ),
    ];
    let base = snapshot(&m, &cues);
    let reading = base.narrative.as_ref().unwrap();
    let row = reading
        .inferences
        .iter()
        .position(|r| !r.support.is_empty())
        .expect("an inference with support");
    type Corruption = (&'static str, fn(&mut NarrativeInference));
    let corruptions: [Corruption; 4] = [
        ("support index", |r| r.support = vec![9999]),
        ("anchor index", |r| r.anchor = 9999),
        ("group end", |r| r.support_groups = vec![200]),
        ("relation index", |r| r.relation = Some(9999)),
    ];
    for (name, corrupt) in corruptions {
        for corrupt_before in [false, true] {
            let mut broken = base.clone();
            corrupt(&mut broken.narrative.as_mut().unwrap().inferences[row]);
            let (before, after) = if corrupt_before {
                (&broken, &base)
            } else {
                (&base, &broken)
            };
            let result = std::panic::catch_unwind(|| compare_reports(before, after));
            assert!(
                result.is_ok(),
                "{name} (corrupt before: {corrupt_before}) panicked"
            );
        }
    }
}

#[test]
fn control_characters_in_a_recognized_sentence_do_not_fail_the_analysis() {
    let manuscript = |text: &str| Manuscript {
        document_id: "pier".into(),
        scenes: vec![Scene::new("s0", text)],
        known_characters: vec!["Mara".into()],
        configuration: Configuration {
            rules: Some(["NL-NARRATIVE-DEPENDENCY".into()].into()),
            ..Default::default()
        },
    };
    let clean = analyze_manuscript(&manuscript("Mara learned that the gate was locked.")).unwrap();
    let observed = |r: &Report| r.narrative.as_ref().map_or(0, |n| n.observations.len());
    assert!(observed(&clean) > 0, "sentence must project an observation");
    for control in ['\u{1b}', '\u{0}', '\u{7}', '\u{7f}'] {
        let text = format!("Mara learned that the gate was locked{control}.");
        let report = analyze_manuscript(&manuscript(&text))
            .unwrap_or_else(|e| panic!("{control:?} failed the manuscript: {e}"));
        report.validate_against(&manuscript(&text)).unwrap();
        assert_eq!(
            report
                .narrative
                .as_ref()
                .map_or(0, |n| n.omitted_observations),
            1
        );
    }
}

#[test]
fn long_propositions_keep_the_explanation_within_the_report_limit() {
    use NarrativeRole::*;
    let m = book(&[
        "The ferrywoman read the tide table aloud.",
        "She untied the bow line.",
    ]);
    let explanation = |need_len: usize, act_len: usize| {
        let need = fact(Knowledge, &"n".repeat(need_len), Some("alice"), true);
        let act = fact(Decision, &"a".repeat(act_len), Some("alice"), true);
        let cues = vec![
            cue(&m, 0, "need", need.clone(), vec![]),
            cue(&m, 1, "act", act, vec![need]),
        ];
        let report = AnalysisContext::default()
            .analyze_with_evidence(&m, onnx::backend(), &Default::default(), &cues)
            .unwrap_or_else(|e| panic!("{need_len}+{act_len} failed: {e}"));
        report.validate_against(&m).unwrap();
        report
            .narrative
            .unwrap()
            .inferences
            .into_iter()
            .find(|row| row.premise.is_some())
            .expect("declared requirement row")
            .explanation
    };
    let overhead = explanation(1, 1).len() - 2;
    for total in [4095, 4096, 4097] {
        let rest = total - overhead;
        let text = explanation(rest / 2, rest - rest / 2);
        if total <= 4096 {
            assert_eq!(text.len(), total, "explanations that fit stay verbatim");
        } else {
            assert!(text.len() <= 4096);
        }
    }
    let text = explanation(2048, 2048);
    assert!(text.len() <= 4096 && text.is_char_boundary(text.len()));
}
