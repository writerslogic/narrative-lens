use narrative_lens::{
    manuscript::*,
    onnx::{
        InferenceBackend,
        checked::{ModelFailure, ModelKind},
    },
};
use std::collections::BTreeSet;
fn manuscript(texts: &[&str], rules: &[&str]) -> Manuscript {
    Manuscript {
        document_id: "book".into(),
        scenes: texts
            .iter()
            .enumerate()
            .map(|(i, t)| Scene::new(format!("s{i}"), *t))
            .collect(),
        known_characters: vec!["Zoë".into()],
        configuration: Configuration {
            rules: Some(rules.iter().map(|s| (*s).into()).collect()),
            ..Configuration::default()
        },
    }
}
#[test]
fn unicode_ranges_preserve_original_text_and_reject_surrogate_splits() {
    let text = "😀 e\u{301} 雪 Zoë saw saw the gate.";
    let m = manuscript(&[text], &["NL-GRAMMAR-REPETITION"]);
    let r = analyze_manuscript(&m).unwrap();
    let e = &r.findings[0].evidence[0];
    assert_eq!(&text[e.range.byte_start..e.range.byte_end], e.quote);
    let utf16: Vec<_> = text.encode_utf16().collect();
    assert_eq!(
        String::from_utf16(&utf16[e.range.utf16_start as usize..e.range.utf16_end as usize])
            .unwrap(),
        "saw"
    );
    assert!(TextRange::from_utf16(text, 1, 2).is_err());
    for offset in [text.len() - 1, text.len(), text.len() + 1] {
        assert_eq!(
            TextRange::new(text, 0, offset).is_ok(),
            offset <= text.len() && text.is_char_boundary(offset)
        );
    }
}
#[test]
fn contradictions_have_both_original_passages_and_release_is_respected() {
    let m = manuscript(
        &[
            "😀 Zoë was in the cellar. Someone locked the door.",
            "Zoë entered the garden.",
        ],
        &["NL-CONTINUITY-LOCKED"],
    );
    let r = analyze_manuscript(&m).unwrap();
    assert_eq!(r.findings.len(), 1);
    let f = &r.findings[0];
    assert_eq!(f.evidence.len(), 3);
    assert_eq!(f.evidence[0].scene_id, "s1");
    assert!(f.evidence[1].quote.contains("Zoë was in the cellar."));
    assert_eq!(f.evidence[2].quote, "Someone locked the door.");
    let mut released = m.clone();
    released.scenes[1].text = "Zoë escaped from the cellar. Zoë entered the garden.".into();
    assert!(analyze_manuscript(&released).unwrap().findings.is_empty());
}
#[test]
fn eye_color_and_object_conflicts_are_evidenced_and_intentions_clear_state() {
    let mut m = manuscript(
        &[
            "Zoë had blue eyes. The key was on the desk.",
            "Zoë had brown eyes. The key was on the shelf.",
        ],
        &["NL-CONTINUITY-ATTRIBUTE", "NL-CONTINUITY-OBJECT"],
    );
    assert_eq!(analyze_manuscript(&m).unwrap().findings.len(), 2);
    m.scenes[0].intentions.push(Intention::Supernatural);
    assert!(analyze_manuscript(&m).unwrap().findings.is_empty());
}
#[test]
fn controls_affect_findings_and_roundtrip() {
    let mut m = manuscript(
        &["Zoë saw saw a qwick bird. Very cold."],
        &[
            "NL-GRAMMAR-REPETITION",
            "NL-GRAMMAR-SPELLING",
            "NL-PROSE-LEXICON",
        ],
    );
    m.configuration.dictionary.push("qwick".into());
    m.configuration.lexicon.push("very".into());
    m.scenes[0].intentions.push(Intention::Repetition);
    let r = analyze_manuscript(&m).unwrap();
    assert_eq!(r.findings.len(), 1);
    assert_eq!(r.findings[0].evidence[0].quote, "Very");
    m.configuration.suppressions.push(Suppression {
        rule_id: None,
        scene_id: Some("s0".into()),
        fingerprint: Some(r.findings[0].fingerprint.clone()),
        reason: "Intentional emphasis".into(),
    });
    let r = analyze_manuscript(&m).unwrap();
    assert!(r.findings.is_empty());
    assert_eq!(r.suppressed.len(), 1);
    let json = serde_json::to_string(&m).unwrap();
    assert_eq!(serde_json::from_str::<Manuscript>(&json).unwrap(), m);
    m.configuration.rules = Some(BTreeSet::new());
    assert!(analyze_manuscript(&m).unwrap().findings.is_empty());
    m.configuration.rules = Some(["bogus".into()].into());
    assert!(m.validate().is_err());
}
#[test]
fn configuration_boundaries_are_validated_and_used() {
    for n in [0, 1, 2, 99_999, 100_000, 100_001] {
        let mut c = Configuration::default();
        c.thresholds.min_scene_words = Some(n);
        assert_eq!(c.validate().is_ok(), (1..=100_000).contains(&n));
    }
    for grade in [-0.1, 0.0, 0.1, 29.9, 30.0, 30.1, f64::NAN] {
        let mut c = Configuration::default();
        c.thresholds.max_grade = Some(grade);
        assert_eq!(
            c.validate().is_ok(),
            grade.is_finite() && (0.0..=30.0).contains(&grade)
        );
    }
    let mut m = manuscript(
        &[
            "The institutionalization of interplanetary communication necessitated constitutional reconsideration.",
        ],
        &["NL-READABILITY-COMPLEX"],
    );
    m.configuration.thresholds.min_scene_words = Some(1);
    m.configuration.thresholds.max_grade = Some(0.0);
    assert_eq!(analyze_manuscript(&m).unwrap().findings.len(), 1);
    m.scenes[0].intentions.push(Intention::ComplexProse);
    assert!(analyze_manuscript(&m).unwrap().findings.is_empty());
    for length in [127, 128, 129] {
        m.configuration.dictionary = vec!["x".repeat(length)];
        assert_eq!(m.validate().is_ok(), length <= 128);
    }
}
#[test]
fn chronology_is_opt_in_and_presentation_order_and_reader_knowledge_are_preserved() {
    let mut m = manuscript(
        &[
            "Zoë entered the garden. Zoë learned that the key was lost.",
            "Zoë was in the cellar. Someone locked the door.",
        ],
        &["NL-CONTINUITY-LOCKED"],
    );
    m.configuration.chronology = true;
    m.scenes[0].chronology = Some(Chronology {
        key: "02".into(),
        lane: "main".into(),
    });
    m.scenes[1].chronology = Some(Chronology {
        key: "01".into(),
        lane: "main".into(),
    });
    let r = analyze_manuscript(&m).unwrap();
    assert_eq!(r.scene_ids, vec!["s0", "s1"]);
    assert_eq!(r.chronology.lanes["main"], vec!["s1", "s0"]);
    assert_eq!(r.findings.len(), 1);
    assert_eq!(
        r.chronology.reader_knowledge[0].introduced[0].scene_id,
        "s0"
    );
    m.scenes[0].chronology.as_mut().unwrap().lane = "parallel".into();
    assert!(analyze_manuscript(&m).unwrap().findings.is_empty());
    m.scenes[0].chronology.as_mut().unwrap().lane = "main".into();
    m.scenes[0].chronology.as_mut().unwrap().key = "01".into();
    let r = analyze_manuscript(&m).unwrap();
    assert!(r.findings.is_empty());
    assert_eq!(r.chronology.ambiguous_scene_ids.len(), 2);
    m.scenes[0].chronology = None;
    assert_eq!(
        analyze_manuscript(&m).unwrap().diagnostics[0].code,
        "chronology_ambiguous"
    );
}
#[test]
fn incremental_matches_fresh_for_all_mutations_and_cross_scene_dependencies() {
    let mut m = manuscript(
        &[
            "Zoë was in the cellar. Someone locked the door.",
            "Zoë entered the garden.",
            "Zoë saw saw a bird.",
        ],
        &["NL-GRAMMAR-REPETITION", "NL-CONTINUITY-LOCKED"],
    );
    let mut context = AnalysisContext::new(1024 * 1024).unwrap();
    let check = |c: &mut AnalysisContext, m: &Manuscript| {
        assert_eq!(c.analyze(m).unwrap(), analyze_manuscript(m).unwrap());
        assert!(c.stats().retained_bytes <= c.stats().budget_bytes);
    };
    check(&mut context, &m);
    check(&mut context, &m);
    assert_eq!(context.stats().reused_scenes, 3);
    m.scenes[0].text = "Zoë was in the cellar.".into();
    check(&mut context, &m);
    assert_eq!(context.stats().recomputed_scenes, 1);
    assert!(
        context
            .analyze(&m)
            .unwrap()
            .findings
            .iter()
            .all(|f| f.rule_id != "NL-CONTINUITY-LOCKED")
    );
    m.scenes
        .insert(1, Scene::new("inserted", "Zoë had green eyes."));
    check(&mut context, &m);
    m.scenes.remove(0);
    check(&mut context, &m);
    m.scenes.swap(0, 2);
    check(&mut context, &m);
    assert_eq!(context.stats().recomputed_scenes, 0);
    m.scenes[0].intentions.push(Intention::Repetition);
    check(&mut context, &m);
    m.configuration.chronology = true;
    check(&mut context, &m);
    m.configuration.model_revision = "replacement".into();
    check(&mut context, &m);
    assert_eq!(context.stats().recomputed_scenes, 0);
    m.known_characters.push("Mara".into());
    check(&mut context, &m);
    m.document_id = "new-document".into();
    check(&mut context, &m);
    for budget in [0, 1, 1024, 4096] {
        let mut c = AnalysisContext::new(budget).unwrap();
        check(&mut c, &m);
    }
}
struct TestBackend {
    failure: Option<ModelFailure>,
    output: Vec<f64>,
}
impl InferenceBackend for TestBackend {
    fn embed(&self, texts: &[&str]) -> Vec<Vec<f64>> {
        vec![vec![]; texts.len()]
    }
    fn tag(&self, _: &str) -> Vec<(String, String, usize, usize)> {
        vec![]
    }
    fn check_model(&self, _: ModelKind) -> Result<(), ModelFailure> {
        self.failure.clone().map_or(Ok(()), Err)
    }
    fn classify_pairs(&self, pairs: &[(&str, &str)]) -> Vec<Vec<f64>> {
        vec![self.output.clone(); pairs.len()]
    }
}
#[test]
fn required_model_policy_is_satisfied_when_there_is_nothing_to_score() {
    let mut m = manuscript(&["Zoë had blue eyes."], &["NL-CONTINUITY-NLI"]);
    m.configuration.nli = ModelPolicy::Required;
    let backend = TestBackend {
        failure: None,
        output: vec![0.95, 0.03, 0.02],
    };
    let r = analyze_with_backend(&m, &backend).unwrap();
    let c = r.coverage.iter().find(|c| c.analyzer == "nli").unwrap();
    assert_eq!(c.status, Status::InsufficientInput);
    assert_eq!(c.total_units, 0);
    assert!(r.findings.is_empty());
}
#[test]
fn chronology_keys_order_bytewise_within_a_lane() {
    let mut m = manuscript(
        &["Zoë entered the garden.", "Zoë was in the cellar."],
        &["NL-CONTINUITY-LOCKED"],
    );
    m.configuration.chronology = true;
    for (scene, key) in m.scenes.iter_mut().zip(["2", "10"]) {
        scene.chronology = Some(Chronology {
            key: key.into(),
            lane: "main".into(),
        });
    }
    let r = analyze_manuscript(&m).unwrap();
    assert_eq!(r.chronology.lanes["main"], vec!["s1", "s0"]);
}
#[test]
fn nli_candidate_limit_diagnostic_reports_the_model_input_bytes_limit() {
    let mut m = manuscript(
        &[
            "Zoë had blue eyes.",
            "Zoë had brown eyes.",
            "Zoë had green eyes.",
        ],
        &["NL-CONTINUITY-NLI"],
    );
    m.configuration.nli = ModelPolicy::Fallback;
    m.configuration.limits.nli_pairs = 1;
    m.configuration.limits.model_input_bytes = 4096;
    let backend = TestBackend {
        failure: None,
        output: vec![0.95, 0.03, 0.02],
    };
    let r = analyze_with_backend(&m, &backend).unwrap();
    let c = r.coverage.iter().find(|c| c.analyzer == "nli").unwrap();
    assert_eq!(
        c.diagnostics.last().unwrap(),
        &format!(
            "candidate_limit; max_pairs=1, candidates_per_scene={}, model_input_bytes=4096",
            m.configuration.limits.nli_sentences_per_scene
        )
    );
}
#[test]
fn model_missing_incompatible_and_execution_failures_are_distinct_and_strict() {
    let mut m = manuscript(
        &["Zoë had blue eyes.", "Zoë had brown eyes."],
        &["NL-CONTINUITY-NLI"],
    );
    m.configuration.nli = ModelPolicy::Fallback;
    for (failure, output, status, code) in [
        (
            Some(ModelFailure::unavailable("missing_local_fixture")),
            vec![],
            Status::Unavailable,
            "missing_local_fixture",
        ),
        (
            None,
            vec![0.5, 0.5],
            Status::ExecutionFailure,
            "nli_expected_three_classes",
        ),
        (
            None,
            vec![],
            Status::ExecutionFailure,
            "nli_empty_inference",
        ),
        (
            Some(ModelFailure::execution("test_backend_failed")),
            vec![],
            Status::ExecutionFailure,
            "test_backend_failed",
        ),
    ] {
        let backend = TestBackend { failure, output };
        let r = analyze_with_backend(&m, &backend).unwrap();
        let c = r.coverage.iter().find(|c| c.analyzer == "nli").unwrap();
        assert_eq!(c.status, status);
        assert_eq!(c.diagnostics[0], code);
        m.configuration.nli = ModelPolicy::Required;
        assert!(analyze_with_backend(&m, &backend).is_err());
        m.configuration.nli = ModelPolicy::Fallback;
    }
    let mut context = AnalysisContext::default();
    let first = TestBackend {
        failure: None,
        output: vec![0.95, 0.03, 0.02],
    };
    assert_eq!(
        context
            .analyze_with_backend(&m, &first)
            .unwrap()
            .findings
            .len(),
        1
    );
    let replacement = TestBackend {
        failure: None,
        output: vec![0.02, 0.03, 0.95],
    };
    assert!(
        context
            .analyze_with_backend(&m, &replacement)
            .unwrap()
            .findings
            .is_empty()
    );
    assert_eq!(context.stats().reused_scenes, 2);
}
#[test]
fn revisions_tolerate_offset_shifts_reordering_and_preserve_duplicate_multiplicity() {
    let m = manuscript(
        &[
            "Zoë saw saw a bird. Zoë saw saw a bird.",
            "Zoë saw saw a bird.",
        ],
        &["NL-GRAMMAR-REPETITION"],
    );
    let before = analyze_manuscript(&m).unwrap();
    assert_eq!(before.findings.len(), 3);
    assert_eq!(
        before
            .findings
            .iter()
            .map(|f| &f.fingerprint)
            .collect::<BTreeSet<_>>()
            .len(),
        3
    );
    let mut changed = m.clone();
    changed.scenes[0].text.insert_str(0, "😀 Snow fell. ");
    changed.scenes.swap(0, 1);
    let after = analyze_manuscript(&changed).unwrap();
    let diff = compare_reports(&before, &after);
    assert_eq!(diff.persistent.len(), 3);
    assert!(diff.introduced.is_empty());
    assert!(diff.resolved.is_empty());
    changed
        .scenes
        .iter_mut()
        .find(|s| s.id == "s0")
        .unwrap()
        .text = "Zoë saw saw a bird.".into();
    let diff = compare_reports(&before, &analyze_manuscript(&changed).unwrap());
    assert_eq!(diff.persistent.len(), 2);
    assert_eq!(diff.resolved.len(), 1);
    changed
        .scenes
        .push(Scene::new("new", "Zoë saw saw a bird."));
    assert_eq!(
        compare_reports(&before, &analyze_manuscript(&changed).unwrap())
            .introduced
            .len(),
        1
    );
}
#[test]
fn explicit_object_transfers_unlocks_and_negations_do_not_create_false_conflicts() {
    for bridge in ["Zoë carried the key to the garden.", "Zoë moved the key."] {
        let m = manuscript(
            &[
                "The key was on the desk.",
                bridge,
                "The key was on the shelf.",
            ],
            &["NL-CONTINUITY-OBJECT"],
        );
        assert!(analyze_manuscript(&m).unwrap().findings.is_empty());
    }
    for lock in [
        "Someone did not lock the door.",
        "Someone had not locked the door.",
        "Someone unlocked the door.",
    ] {
        let text = format!("Zoë was in the cellar. {lock}");
        let m = manuscript(
            &[&text, "Zoë entered the garden."],
            &["NL-CONTINUITY-LOCKED"],
        );
        assert!(analyze_manuscript(&m).unwrap().findings.is_empty());
    }
    let m = manuscript(
        &[
            "Zoë was in the cellar. Someone locked the door.",
            "Someone unlocked the door. Zoë entered the garden.",
        ],
        &["NL-CONTINUITY-LOCKED"],
    );
    assert!(analyze_manuscript(&m).unwrap().findings.is_empty());
}
#[test]
fn bounded_candidates_are_reported_as_partial_instead_of_clean() {
    let text = "the the cat. ".repeat(4100);
    let m = manuscript(&[&text], &["NL-GRAMMAR-REPETITION"]);
    let r = analyze_manuscript(&m).unwrap();
    assert_eq!(r.findings.len(), 4096);
    assert!(
        r.diagnostics
            .iter()
            .any(|d| d.code == "grammar_candidate_limit")
    );
    assert_eq!(
        r.coverage
            .iter()
            .find(|c| c.analyzer == "grammar")
            .unwrap()
            .status,
        Status::HeuristicFallback
    );
}
#[test]
fn malformed_model_distributions_and_partial_coverage_fail_strict_requirements() {
    let mut m = manuscript(
        &["Zoë had blue eyes.", "Zoë had brown eyes."],
        &["NL-CONTINUITY-NLI"],
    );
    m.configuration.nli = ModelPolicy::Required;
    for output in [
        vec![f64::NAN, 0.0, 1.0],
        vec![1.1, -0.1, 0.0],
        vec![0.5, 0.5, 0.5],
    ] {
        let b = TestBackend {
            failure: None,
            output,
        };
        assert!(analyze_with_backend(&m, &b).is_err());
    }
    m.scenes.push(Scene::new("third", "Zoë had green eyes."));
    m.configuration.limits.nli_pairs = 1;
    let b = TestBackend {
        failure: None,
        output: vec![0.01, 0.98, 0.01],
    };
    assert!(analyze_with_backend(&m, &b).is_err());
    m.configuration.nli = ModelPolicy::Fallback;
    let r = analyze_with_backend(&m, &b).unwrap();
    let c = r.coverage.iter().find(|c| c.analyzer == "nli").unwrap();
    assert_eq!(c.total_units, 2);
    assert_eq!(c.analyzed_units, 1);
    assert_eq!(c.status, Status::HeuristicFallback);
}
#[test]
fn cached_metadata_changes_recompute_chronology_and_structure_dependencies() {
    let mut m = manuscript(
        &[
            "Zoë was in the cellar. Someone locked the door.",
            "Zoë entered the garden.",
            "Zoë saw a bird.",
        ],
        &["NL-CONTINUITY-LOCKED", "NL-STRUCTURE-MISSING-BEAT"],
    );
    m.configuration.chronology = true;
    for (i, s) in m.scenes.iter_mut().enumerate() {
        s.chronology = Some(Chronology {
            key: format!("{i:02}"),
            lane: "main".into(),
        });
    }
    let mut c = AnalysisContext::default();
    assert_eq!(c.analyze(&m).unwrap(), analyze_manuscript(&m).unwrap());
    m.scenes[1].chronology.as_mut().unwrap().lane = "parallel".into();
    assert_eq!(c.analyze(&m).unwrap(), analyze_manuscript(&m).unwrap());
    assert_eq!(c.stats().reused_scenes, 3);
    m.scenes[0].purpose = "setup inciting incident".into();
    m.scenes[1].purpose = "confrontation midpoint".into();
    m.scenes[2].purpose = "climax resolution".into();
    assert_eq!(c.analyze(&m).unwrap(), analyze_manuscript(&m).unwrap());
    assert_eq!(c.stats().reused_scenes, 3);
    m.scenes[0].chronology.as_mut().unwrap().key = "99".into();
    assert_eq!(c.analyze(&m).unwrap(), analyze_manuscript(&m).unwrap());
}
#[test]
fn unicode_case_folding_and_regex_characters_preserve_subject_identity() {
    for (canonical, surface) in [("Σ", "ς"), ("A+B", "A+B")] {
        let mut m = manuscript(
            &[
                &format!("{surface} had blue eyes."),
                &format!("{surface} had brown eyes."),
            ],
            &["NL-CONTINUITY-ATTRIBUTE"],
        );
        m.known_characters = vec![canonical.into()];
        let r = analyze_manuscript(&m).unwrap();
        assert_eq!(r.findings.len(), 1);
        assert!(r.findings[0].evidence[0].quote.starts_with(surface));
    }
}

fn finish(session: &mut ManuscriptSession) -> &Report {
    let request = AnalysisRequest {
        max_work_units: 128,
        max_millis: 60_000,
        ..Default::default()
    };
    for _ in 0..128 {
        let delta = session
            .step(session.revision(), &request, &Cancellation::default())
            .unwrap();
        if delta.priority == AnalysisPriority::Deep && delta.pending_scenes == 0 {
            return session.report().unwrap();
        }
    }
    panic!("analysis did not finish");
}

#[test]
fn session_matches_fresh_across_edits_and_invalidates_only_intersecting_physical_findings() {
    let mut m = manuscript(
        &[
            "Zoë had blue eyes.",
            "Zoë had green eyes.",
            "😀 Rain fell.",
            "Mara had blue eyes.",
            "Mara had green eyes.",
        ],
        &["NL-CONTINUITY-ATTRIBUTE", "NL-GRAMMAR-REPETITION"],
    );
    m.known_characters.push("Mara".into());
    let mut session = ManuscriptSession::new(m.clone()).unwrap();
    let priority = AnalysisRequest {
        priority: AnalysisPriority::Local,
        visible_scenes: vec!["s4".into()],
        max_work_units: 1,
        max_millis: 60_000,
        ..Default::default()
    };
    let local = session
        .step(1, &priority, &Cancellation::default())
        .unwrap();
    assert_eq!(local.metrics[0].scene_id, "s4");
    assert_eq!(local.pending_scenes, 4);
    assert_eq!(finish(&mut session), &analyze_manuscript(&m).unwrap());

    let zoe = session
        .findings()
        .find(|f| f.message.contains("Zoë"))
        .unwrap()
        .fingerprint
        .clone();
    let mara = session
        .findings()
        .find(|f| f.message.contains("Mara"))
        .unwrap()
        .fingerprint
        .clone();
    let key = session.scene("s2").unwrap().version.key;
    let bad = ManuscriptEdit::Text {
        scene_id: "s2".into(),
        start: 1,
        end: 2,
        replacement: String::new(),
    };
    assert!(session.update(1, bad).is_err());
    assert_eq!(session.revision(), 1);
    let valid = ManuscriptEdit::Text {
        scene_id: "s2".into(),
        start: 0,
        end: 2,
        replacement: "🌙".into(),
    };
    assert!(session.update(1, valid).unwrap().removed.is_empty());
    assert_eq!(session.scene("s2").unwrap().version.key, key);
    assert_eq!(session.scene("s2").unwrap().version.text_revision, 2);
    assert_eq!(session.findings().count(), 2);
    m.scenes[2].text = "🌙 Rain fell.".into();
    assert_eq!(finish(&mut session), &analyze_manuscript(&m).unwrap());

    m.scenes[0].text = "Zoë had green eyes.".into();
    let changed = session
        .update(
            2,
            ManuscriptEdit::Replace {
                scene: m.scenes[0].clone(),
            },
        )
        .unwrap();
    assert_eq!(changed.removed, [zoe]);
    assert_eq!(session.findings().next().unwrap().fingerprint, mara);
    assert_eq!(finish(&mut session), &analyze_manuscript(&m).unwrap());

    let new_scene = Scene::new("added", "Zoë had blue eyes.");
    m.scenes.insert(1, new_scene.clone());
    session
        .update(
            3,
            ManuscriptEdit::Insert {
                index: 1,
                scene: new_scene,
            },
        )
        .unwrap();
    let last = m.scenes.pop().unwrap();
    m.scenes.insert(0, last);
    session
        .update(
            4,
            ManuscriptEdit::Move {
                scene_id: "s4".into(),
                index: 0,
            },
        )
        .unwrap();
    m.scenes.retain(|s| s.id != "s2");
    session
        .update(
            5,
            ManuscriptEdit::Remove {
                scene_id: "s2".into(),
            },
        )
        .unwrap();
    m.configuration.suppressions.push(Suppression {
        scene_id: Some("added".into()),
        fingerprint: None,
        rule_id: Some("NL-CONTINUITY-ATTRIBUTE".into()),
        reason: "Author confirmed the change".into(),
    });
    session
        .update(
            6,
            ManuscriptEdit::Controls {
                configuration: m.configuration.clone(),
                known_characters: m.known_characters.clone(),
            },
        )
        .unwrap();
    assert_eq!(finish(&mut session), &analyze_manuscript(&m).unwrap());
    let idle = session
        .step(7, &AnalysisRequest::default(), &Cancellation::default())
        .unwrap();
    assert_eq!(idle.work_units, 0);
    assert!(idle.upserted.is_empty());
}

#[test]
fn session_cooperates_with_cancellation_memory_and_backend_revision() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let mut m = manuscript(
        &[
            "Zoë had blue eyes.",
            "A storm rolled through the valley.",
            "Zoë had green eyes.",
        ],
        &["NL-CONTINUITY-NLI"],
    );
    m.configuration.nli = ModelPolicy::Required;
    let mut session = ManuscriptSession::new(m).unwrap();
    let request = AnalysisRequest {
        max_millis: 60_000,
        ..Default::default()
    };
    let job_cancelled = std::sync::Arc::new(AtomicBool::new(false));
    let cancelled = Cancellation::from_flag(job_cancelled.clone());
    job_cancelled.store(true, Ordering::Relaxed);
    assert_eq!(
        session.step(1, &request, &cancelled).unwrap().assessment,
        Assessment::Cancelled
    );
    let small = AnalysisRequest {
        retained_bytes: 0,
        ..request.clone()
    };
    let paused = session.step(1, &small, &Cancellation::default()).unwrap();
    assert_eq!(paused.assessment, Assessment::Incomplete);
    assert_eq!(paused.pending_scenes, 3);
    assert_eq!(paused.retained_bytes, 0);
    assert_eq!(
        session
            .step(0, &request, &Cancellation::default())
            .unwrap()
            .assessment,
        Assessment::Superseded
    );
    let first = TestBackend {
        failure: None,
        output: vec![0.95, 0.03, 0.02],
    };
    let second = TestBackend {
        failure: None,
        output: vec![0.02, 0.03, 0.95],
    };
    for _ in 0..3 {
        session
            .step_with_backend(1, &request, &Cancellation::default(), &first, 7)
            .unwrap();
    }
    let report = session.report().unwrap();
    assert_eq!(report.findings.len(), 1);
    assert_eq!(report.findings[0].evidence[1].scene_id, "s0");
    assert_eq!(
        report
            .coverage
            .iter()
            .find(|c| c.analyzer == "nli")
            .unwrap()
            .analyzed_units,
        1
    );
    let changed = session
        .step_with_backend(1, &request, &Cancellation::default(), &second, 8)
        .unwrap();
    assert_eq!(changed.removed.len(), 1);
    assert_eq!(session.findings().count(), 0);
    assert!(session.report().unwrap().findings.is_empty());
    let deep = session
        .step_with_backend(1, &request, &Cancellation::default(), &second, 8)
        .unwrap();
    assert_eq!(deep.priority, AnalysisPriority::Deep);
    assert_eq!(
        deep.coverage
            .iter()
            .find(|c| c.analyzer == "nli")
            .unwrap()
            .analyzed_units,
        1
    );
    assert!(session.report().unwrap().findings.is_empty());

    let mut configuration = session.manuscript().configuration.clone();
    configuration.model_revision = "replacement".into();
    let changed = session
        .update(
            1,
            ManuscriptEdit::Controls {
                configuration,
                known_characters: session.manuscript().known_characters.clone(),
            },
        )
        .unwrap();
    assert_eq!(changed.pending_scenes, 0);
    for _ in 0..2 {
        let delta = session
            .step_with_backend(2, &request, &Cancellation::default(), &first, 8)
            .unwrap();
        assert_eq!((delta.graph_runs, delta.semantic_scenes_refreshed), (0, 0));
    }
    assert_eq!(session.report().unwrap().findings.len(), 1);
}

#[test]
fn visible_only_step_leaves_the_global_report_pending_when_all_scenes_are_local() {
    let mut session = ManuscriptSession::new(manuscript(
        &["The glass fell.", "The porter ran."],
        &["NL-NARRATIVE-DEPENDENCY"],
    ))
    .unwrap();
    let request = AnalysisRequest {
        visible_only: true,
        visible_scenes: vec!["s0".into(), "s1".into()],
        max_millis: 30_000,
        ..Default::default()
    };
    let stop = Cancellation::default();
    let local = session.step(1, &request, &stop).unwrap();
    assert_eq!(local.work_units, 2);
    assert_eq!(local.pending_scenes, 0);
    let idle = session.step(1, &request, &stop).unwrap();
    assert_eq!(idle.work_units, 0);
    assert_eq!(idle.priority, AnalysisPriority::Local);
    assert!(session.report().is_none());
    let fresh = analyze_manuscript(session.manuscript()).unwrap();
    assert_eq!(finish(&mut session), &fresh);
}

#[test]
fn upstream_evidence_is_shared_and_bound_to_the_exact_scene_revision() {
    use std::sync::Arc;
    let mut m = manuscript(&["Zoë learned that the bridge had fallen."], &[]);
    m.configuration.chronology = true;
    m.scenes[0].chronology = Some(Chronology {
        key: "a".into(),
        lane: "main".into(),
    });
    let graph = Arc::new(
        narrative_graph::analyze_document(&m.scenes[0].text, &Default::default()).unwrap(),
    );
    let measurement = BluePencilReadability {
        words: 7,
        sentences: 1,
        flesch_kincaid_grade: 9.5,
        ..Default::default()
    };
    let mut session = ManuscriptSession::new(m).unwrap();
    session
        .set_upstream(
            1,
            "s0",
            1,
            UpstreamScene {
                narrative: Some(Arc::clone(&graph)),
                readability: Some(measurement),
            },
        )
        .unwrap();
    assert!(std::ptr::eq(
        session.scene("s0").unwrap().upstream.unwrap(),
        Arc::as_ptr(&graph)
    ));
    assert_eq!(finish(&mut session).metrics[0].grade, 9.5);
    let repeated = session
        .set_upstream(
            2,
            "s0",
            1,
            UpstreamScene {
                narrative: Some(Arc::clone(&graph)),
                readability: Some(measurement),
            },
        )
        .unwrap();
    assert_eq!(repeated.revision, 2);
    assert_eq!(repeated.pending_scenes, 0);
    assert!(session.report().is_some());
    session
        .update(
            2,
            ManuscriptEdit::Text {
                scene_id: "s0".into(),
                start: 0,
                end: 3,
                replacement: "Mara".into(),
            },
        )
        .unwrap();
    assert!(session.scene("s0").unwrap().upstream.is_none());
    assert!(
        session
            .set_upstream(
                3,
                "s0",
                1,
                UpstreamScene {
                    narrative: Some(graph),
                    readability: None
                }
            )
            .is_err()
    );
}

#[test]
fn patched_upstream_inputs_are_independent_and_match_a_fresh_session() {
    use std::sync::Arc;
    let mut m = manuscript(
        &[
            "Zoë learned that the bridge had fallen.",
            "Zoë crossed the river.",
        ],
        &[
            "NL-NARRATIVE-DEPENDENCY",
            "NL-READABILITY-COMPLEX",
            "NL-PACING-LONG",
        ],
    );
    m.configuration.chronology = true;
    m.configuration.thresholds.min_scene_words = Some(1);
    let graph = Arc::new(
        narrative_graph::analyze_document(&m.scenes[0].text, &Default::default()).unwrap(),
    );
    let measurement = BluePencilReadability {
        words: 7,
        sentences: 1,
        flesch_kincaid_grade: 30.0,
        ..Default::default()
    };
    let set_graph = || UpstreamPatch {
        narrative: UpstreamChange::Set(Arc::clone(&graph)),
        ..Default::default()
    };
    let measure = |value| UpstreamPatch {
        readability: UpstreamChange::Set(value),
        ..Default::default()
    };
    let fresh = |narrative, readability| {
        let mut session = ManuscriptSession::new(m.clone()).unwrap();
        session
            .set_upstream(
                1,
                "s0",
                1,
                UpstreamScene {
                    narrative,
                    readability,
                },
            )
            .unwrap();
        finish(&mut session).clone()
    };
    let both = fresh(Some(Arc::clone(&graph)), Some(measurement));
    assert!(
        both.findings
            .iter()
            .any(|f| f.rule_id == "NL-READABILITY-COMPLEX")
    );

    for patches in [
        [set_graph(), measure(measurement)],
        [measure(measurement), set_graph()],
    ] {
        let mut session = ManuscriptSession::new(m.clone()).unwrap();
        finish(&mut session);
        for patch in patches {
            let revision = session.revision();
            let delta = session
                .patch_upstream(revision, "s0", 1, patch.clone())
                .unwrap();
            assert_eq!(delta.revision, revision + 1);
            finish(&mut session);
            let repeated = session
                .patch_upstream(revision + 1, "s0", 1, patch)
                .unwrap();
            assert_eq!(
                (repeated.revision, repeated.pending_scenes),
                (revision + 1, 0)
            );
        }
        assert!(std::ptr::eq(
            session.scene("s0").unwrap().upstream.unwrap(),
            Arc::as_ptr(&graph)
        ));
        assert_eq!(finish(&mut session), &both);

        let invalid = BluePencilReadability {
            flesch_kincaid_grade: f64::NAN,
            ..measurement
        };
        assert!(
            session
                .patch_upstream(3, "s0", 1, measure(invalid))
                .is_err()
        );
        assert!(
            session
                .patch_upstream(2, "s0", 1, measure(measurement))
                .is_err()
        );
        assert!(
            session
                .patch_upstream(3, "s0", 2, measure(measurement))
                .is_err()
        );
        assert_eq!(session.revision(), 3);
        assert_eq!(finish(&mut session), &both);

        let clear = UpstreamPatch {
            narrative: UpstreamChange::Clear,
            ..Default::default()
        };
        session.patch_upstream(3, "s0", 1, clear).unwrap();
        assert_eq!(finish(&mut session), &fresh(None, Some(measurement)));
    }
}

#[test]
fn new_measurements_keep_the_scenes_own_graph_reading() {
    let mut m = manuscript(
        &[
            "Zoë learned that the bridge had fallen.",
            "Zoë left for Paris.",
        ],
        &["NL-NARRATIVE-DEPENDENCY"],
    );
    m.configuration.chronology = true;
    let mut session = ManuscriptSession::new(m).unwrap();
    let before = finish(&mut session).narrative.clone().unwrap();
    assert!(!before.observations.is_empty());
    let own = std::ptr::from_ref(session.scene("s0").unwrap().upstream.unwrap());
    let patch = UpstreamPatch {
        readability: UpstreamChange::Set(BluePencilReadability {
            words: 7,
            sentences: 1,
            flesch_kincaid_grade: 9.5,
            ..Default::default()
        }),
        ..Default::default()
    };
    let delta = session.patch_upstream(1, "s0", 1, patch).unwrap();
    assert!(delta.removed.is_empty());
    assert_eq!(delta.affected_scenes.len(), 1);
    assert_eq!(
        delta.affected_scenes["s0"].as_ref().unwrap().readability,
        InputStatus::Supplied
    );
    assert!(session.scene("s0").unwrap().metrics.is_none());
    let source = session
        .continuity_source(2, &Cancellation::default())
        .unwrap();
    assert_eq!(source.graph_runs, 0);
    for _ in 0..3 {
        let step = session
            .step(
                2,
                &AnalysisRequest {
                    max_millis: 30_000,
                    ..Default::default()
                },
                &Cancellation::default(),
            )
            .unwrap();
        assert_eq!(
            (
                step.graph_runs,
                step.semantic_scenes_refreshed,
                step.narrative_observations_evaluated
            ),
            (0, 0, 0)
        );
        if step.priority == AnalysisPriority::Deep {
            break;
        }
    }
    let report = session.report().unwrap();
    assert_eq!(report.metrics[0].grade, 9.5);
    assert_eq!(report.narrative.as_ref(), Some(&before));
    assert!(std::ptr::eq(
        session.scene("s0").unwrap().upstream.unwrap(),
        own
    ));
}

#[test]
fn dated_state_checks_stop_at_missing_evidence_and_keep_exact_passage_ranges() {
    let m = manuscript(
        &[
            "The noon sun beat on the square. Old Hedda died before the first frost.",
            "Three days later, the crate was gone. Corin tossed the oak ledger into the fire.",
            "Mara handed the silver key to Joe.",
            "Hedda walked into the hall. Corin carried the ledger across the yard. Mara unlocked the gate with the silver key.",
        ],
        &["NL-NARRATIVE-DEPENDENCY"],
    );
    let times = [
        (
            "s0".into(),
            StoryTime {
                day: Some(4),
                minute: Some(23 * 60),
            },
        ),
        (
            "s1".into(),
            StoryTime {
                day: Some(5),
                minute: None,
            },
        ),
    ]
    .into();
    let check = |s: &ManuscriptSession| {
        s.state_findings(s.revision(), &times, &Cancellation::default())
            .unwrap()
    };
    let mut session = ManuscriptSession::new(m).unwrap();
    finish(&mut session);
    let report = check(&session);
    let details: BTreeSet<_> = report.findings.iter().map(|f| f.finding.detail).collect();
    assert_eq!(
        details,
        [
            "dead_character_acts",
            "time_of_day_conflict",
            "relative_time_conflict",
            "destroyed_object_used",
            "given_object_used"
        ]
        .into()
    );
    for StateFinding { finding, spans } in report.findings {
        assert_eq!(finding.evidence.len(), spans.len());
        for ((id, quote), [a, b]) in finding.evidence.iter().zip(spans) {
            assert_eq!(&session.scene(id).unwrap().scene.text[a..b], quote);
        }
    }
    let configuration = session.manuscript().configuration.clone();
    session
        .update(
            1,
            ManuscriptEdit::Controls {
                configuration,
                known_characters: vec!["Old Hedda".into(), "Hedda".into()],
            },
        )
        .unwrap();
    finish(&mut session);
    assert!(
        !check(&session)
            .findings
            .iter()
            .any(|f| f.finding.detail == "dead_character_acts")
    );
    session
        .update(
            session.revision(),
            ManuscriptEdit::Text {
                scene_id: "s2".into(),
                start: 0,
                end: 0,
                replacement: "🌑 ".into(),
            },
        )
        .unwrap();
    let pending = check(&session);
    assert_eq!(pending.unassessed, ["s2"]);
    assert!(
        pending
            .findings
            .iter()
            .all(|f| f.finding.evidence.iter().all(|(id, _)| id != "s3"))
    );
}

#[test]
fn sparse_offsets_round_trip_at_checkpoints_and_reject_interior_coordinates() {
    use narrative_lens::substrate::offsets::OffsetIndex;
    let text = "a".repeat(63) + &"😀é e\u{301} 雪abc".repeat(22);
    let index = OffsetIndex::new(&text).unwrap();
    for byte in 0..=text.len() + 1 {
        if text.is_char_boundary(byte) {
            let units = text[..byte].encode_utf16().count() as u32;
            assert_eq!(index.utf16(byte), Some(units));
            assert_eq!(index.byte(units), Some(byte));
        } else {
            assert_eq!(index.utf16(byte), None);
        }
    }
    for (byte, ch) in text.char_indices().filter(|(_, ch)| ch.len_utf16() == 2) {
        assert_eq!(ch, '😀');
        assert_eq!(index.byte(index.utf16(byte).unwrap() + 1), None);
    }
}

#[test]
fn cancelled_model_batch_resumes_without_publishing_or_inferring_twice() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct Interrupt<'a> {
        token: &'a Cancellation,
        calls: AtomicUsize,
    }
    impl InferenceBackend for Interrupt<'_> {
        fn embed(&self, _: &[&str]) -> Vec<Vec<f64>> {
            Vec::new()
        }
        fn tag(&self, _: &str) -> Vec<(String, String, usize, usize)> {
            Vec::new()
        }
        fn check_model(&self, _: ModelKind) -> Result<(), ModelFailure> {
            Ok(())
        }
        fn classify_pairs(&self, pairs: &[(&str, &str)]) -> Vec<Vec<f64>> {
            self.calls.fetch_add(1, Ordering::Relaxed);
            self.token.cancel();
            vec![vec![0.95, 0.03, 0.02]; pairs.len()]
        }
    }

    let mut m = manuscript(
        &["Zoë had blue eyes.", "Zoë had green eyes."],
        &["NL-CONTINUITY-NLI"],
    );
    m.configuration.nli = ModelPolicy::Required;
    let mut session = ManuscriptSession::new(m).unwrap();
    let cancellation = Cancellation::default();
    let backend = Interrupt {
        token: &cancellation,
        calls: AtomicUsize::new(0),
    };
    let request = AnalysisRequest {
        max_millis: 60_000,
        ..Default::default()
    };
    for _ in 0..2 {
        session
            .step_with_backend(1, &request, &cancellation, &backend, 1)
            .unwrap();
    }
    let interrupted = session
        .step_with_backend(1, &request, &cancellation, &backend, 1)
        .unwrap();
    assert_eq!(interrupted.assessment, Assessment::Cancelled);
    assert!(interrupted.upserted.is_empty());
    assert!(session.findings().next().is_none());

    let resumed = session
        .step_with_backend(1, &request, &Cancellation::default(), &backend, 1)
        .unwrap();
    assert_eq!(resumed.priority, AnalysisPriority::Deep);
    assert_eq!(resumed.upserted.len(), 1);
    assert_eq!(backend.calls.load(Ordering::Relaxed), 1);
}

#[test]
fn a_slow_model_delivers_its_findings_over_several_steps() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    struct Slow {
        inner: TestBackend,
        pairs: AtomicUsize,
    }
    impl InferenceBackend for Slow {
        fn embed(&self, texts: &[&str]) -> Vec<Vec<f64>> {
            self.inner.embed(texts)
        }
        fn tag(&self, text: &str) -> Vec<(String, String, usize, usize)> {
            self.inner.tag(text)
        }
        fn check_model(&self, kind: ModelKind) -> Result<(), ModelFailure> {
            self.inner.check_model(kind)
        }
        fn classify_pairs(&self, pairs: &[(&str, &str)]) -> Vec<Vec<f64>> {
            std::thread::sleep(std::time::Duration::from_millis(1_100));
            self.pairs.fetch_add(pairs.len(), Ordering::Relaxed);
            self.inner.classify_pairs(pairs)
        }
    }

    let texts = ["Zoë had blue eyes.", "Zoë had green eyes."].repeat(20);
    let mut m = manuscript(&texts, &["NL-CONTINUITY-NLI", "NL-CONTINUITY-ATTRIBUTE"]);
    m.configuration.nli = ModelPolicy::Required;
    let backend = || Slow {
        inner: TestBackend {
            failure: None,
            output: vec![0.95, 0.03, 0.02],
        },
        pairs: AtomicUsize::new(0),
    };
    let fresh = analyze_with_backend(&m, &backend().inner).unwrap();
    let nli = |report: &Report| {
        report
            .coverage
            .iter()
            .find(|c| c.analyzer == "nli")
            .unwrap()
            .clone()
    };
    let total = nli(&fresh).analyzed_units;
    assert!(total > 32, "{total}");
    let step = |session: &mut ManuscriptSession, backend: &Slow, revision| {
        let request = AnalysisRequest {
            max_work_units: 64,
            max_millis: 1_000,
            ..Default::default()
        };
        let before = session.report().is_some();
        let delta = session
            .step_with_backend(1, &request, &Cancellation::default(), backend, revision)
            .unwrap();
        (before, delta)
    };

    let mut session = ManuscriptSession::new(m.clone()).unwrap();
    let slow = backend();
    let mut scored = 0;
    let mut partial = 0;
    for _ in 0..total + 8 {
        let (had_report, delta) = step(&mut session, &slow, 1);
        if !had_report {
            continue;
        }
        let coverage = nli(session.report().unwrap());
        assert!(coverage.analyzed_units > scored);
        scored = coverage.analyzed_units;
        assert!(delta.removed.is_empty());
        assert!(!delta.upserted.is_empty());
        if delta.priority == AnalysisPriority::Deep {
            break;
        }
        partial += 1;
        assert_eq!(delta.priority, AnalysisPriority::Global);
        assert_eq!(delta.assessment, Assessment::Provisional);
        assert!(
            coverage
                .diagnostics
                .contains(&"deep_analysis_pending".into())
        );
    }
    assert!(partial >= 2);
    assert_eq!(slow.pairs.load(Ordering::Relaxed), total);
    assert_eq!(session.report(), Some(&fresh));

    // The scenes on screen come first.
    let mut session = ManuscriptSession::new(m.clone()).unwrap();
    let request = AnalysisRequest {
        max_work_units: 64,
        max_millis: 1_000,
        visible_scenes: vec!["s39".into()],
        ..Default::default()
    };
    let slow_steps = (0..8).map(|_| {
        session
            .step_with_backend(1, &request, &Cancellation::default(), &slow, 1)
            .unwrap()
    });
    let first = slow_steps.flat_map(|delta| delta.upserted).find(|f| {
        f.confidence.source == ConfidenceSource::Model && f.evidence[0].scene_id == "s39"
    });
    assert!(first.is_some());
    let coverage = nli(session.report().unwrap());
    assert!(coverage.analyzed_units < total);

    // Findings of a model that is replaced halfway do not outlive it.
    let mut session = ManuscriptSession::new(m.clone()).unwrap();
    for _ in 0..8 {
        if session
            .findings()
            .any(|f| f.confidence.source == ConfidenceSource::Model)
        {
            break;
        }
        step(&mut session, &slow, 1);
    }
    let mut other = backend();
    other.inner.output = vec![0.02, 0.03, 0.95];
    let (_, changed) = step(&mut session, &other, 2);
    assert!(!changed.removed.is_empty());
    assert!(
        session
            .findings()
            .all(|f| f.confidence.source != ConfidenceSource::Model)
    );

    // Without room to keep the scores, one step checks every pair.
    let mut session = ManuscriptSession::new(m).unwrap();
    let mut request = AnalysisRequest {
        priority: AnalysisPriority::Local,
        max_work_units: 64,
        max_millis: 60_000,
        ..Default::default()
    };
    let stop = Cancellation::default();
    let local = session
        .step_with_backend(1, &request, &stop, &slow, 1)
        .unwrap();
    assert_eq!(local.pending_scenes, 0);
    // A further local step reads the scenes' Graph evidence.
    let read = session
        .step_with_backend(1, &request, &stop, &slow, 1)
        .unwrap();
    assert_eq!(read.priority, AnalysisPriority::Local);
    request.priority = AnalysisPriority::Deep;
    request.max_millis = 1_000;
    request.retained_bytes = read.retained_bytes + 64 * 1024;
    let global = session
        .step_with_backend(1, &request, &stop, &slow, 1)
        .unwrap();
    assert_eq!(global.priority, AnalysisPriority::Global);
    let deep = session
        .step_with_backend(1, &request, &stop, &slow, 1)
        .unwrap();
    assert_eq!(deep.priority, AnalysisPriority::Deep);
    assert_eq!(session.report(), Some(&fresh));
}

#[test]
fn semantic_index_repairs_only_changed_postings_and_matches_fresh_through_barriers() {
    let mut m = manuscript(
        &[
            "Zoë had blue eyes.",
            "A storm rolled in.",
            "Zoë had green eyes.",
            "Mara had gray eyes.",
            "The road narrowed.",
            "Mara had brown eyes.",
        ],
        &[
            "NL-CONTINUITY-NLI",
            "NL-CONTINUITY-ATTRIBUTE",
            "NL-GRAMMAR-REPETITION",
        ],
    );
    m.known_characters.push("Mara".into());
    m.configuration.nli = ModelPolicy::Fallback;
    m.configuration.limits.max_findings = 1;
    m.configuration.suppressions.push(Suppression {
        reason: "Author confirms the eye color changed".into(),
        scene_id: Some("s2".into()),
        rule_id: Some("NL-CONTINUITY-ATTRIBUTE".into()),
        fingerprint: None,
    });
    let mut session = ManuscriptSession::new(m.clone()).unwrap();
    let backend = TestBackend {
        failure: None,
        output: vec![0.95, 0.03, 0.02],
    };
    let request = AnalysisRequest {
        max_millis: 60_000,
        ..Default::default()
    };
    let compare = |session: &mut ManuscriptSession, manuscript: &Manuscript, refreshed| {
        let revision = session.revision();
        for _ in 0..4 {
            let delta = session
                .step_with_backend(revision, &request, &Cancellation::default(), &backend, 1)
                .unwrap();
            if delta.priority == AnalysisPriority::Deep {
                assert_eq!(delta.semantic_scenes_refreshed, refreshed);
                assert_eq!(
                    session.report(),
                    Some(&analyze_with_backend(manuscript, &backend).unwrap())
                );
                return;
            }
        }
        panic!("deep report did not complete");
    };
    compare(&mut session, &m, 6);

    m.scenes[1].intentions.push(Intention::Supernatural);
    session
        .update(
            1,
            ManuscriptEdit::Replace {
                scene: m.scenes[1].clone(),
            },
        )
        .unwrap();
    compare(&mut session, &m, 1);

    m.scenes[1].intentions.clear();
    session
        .update(
            2,
            ManuscriptEdit::Replace {
                scene: m.scenes[1].clone(),
            },
        )
        .unwrap();
    compare(&mut session, &m, 1);

    m.scenes[2].text = "Zoë had blue eyes.".into();
    session
        .update(
            3,
            ManuscriptEdit::Replace {
                scene: m.scenes[2].clone(),
            },
        )
        .unwrap();
    compare(&mut session, &m, 1);

    let first = m.scenes.remove(0);
    m.scenes.push(first);
    session
        .update(
            4,
            ManuscriptEdit::Move {
                scene_id: "s0".into(),
                index: 5,
            },
        )
        .unwrap();
    compare(&mut session, &m, 6);
}

#[test]
fn editorial_feedback_remembers_exact_decisions_without_carrying_them_over_changed_evidence() {
    let mut m = manuscript(
        &[
            "She was was tired. The room was quiet.",
            "The train arrived.",
        ],
        &["NL-GRAMMAR-REPETITION"],
    );
    let mut session = ManuscriptSession::new(m.clone()).unwrap();
    finish(&mut session);
    let request = EditorialRequest::default();
    let first = session.editorial_review(1, &request).unwrap();
    let note = &first.notes[0];
    assert_eq!(note.method, RuleMethod::ExactPattern);
    assert!(!note.why_it_matters.is_empty());
    assert!(!note.revision_option.is_empty());
    let input = FeedbackInput {
        fingerprint: note.finding.fingerprint.clone(),
        stage: DraftStage::Revision,
        verdict: FeedbackVerdict::Intentional,
        note: "The repetition is part of her speech.".into(),
    };
    let record = session.record_feedback(1, input.clone()).unwrap();
    assert_eq!(session.record_feedback(1, input.clone()).unwrap(), record);
    assert!(
        session
            .editorial_review(1, &request)
            .unwrap()
            .notes
            .is_empty()
    );
    assert_eq!(session.findings().count(), 1);

    m.scenes[1].text.push_str(" Rain fell.");
    session
        .update(
            1,
            ManuscriptEdit::Replace {
                scene: m.scenes[1].clone(),
            },
        )
        .unwrap();
    finish(&mut session);
    let current = session.editorial_review(2, &request).unwrap();
    assert!(current.notes.is_empty());
    assert_eq!(current.reviewed[0].sequence, record.sequence);
    assert!(session.record_feedback(1, input.clone()).is_err());

    let snapshot = session.feedback_snapshot();
    let mut resumed = ManuscriptSession::new(m.clone()).unwrap();
    resumed.restore_feedback(1, snapshot.clone()).unwrap();
    finish(&mut resumed);
    assert!(
        resumed
            .editorial_review(1, &request)
            .unwrap()
            .notes
            .is_empty()
    );
    assert!(resumed.forget_feedback(1, record.sequence).unwrap());
    assert_eq!(
        resumed.editorial_review(1, &request).unwrap().notes.len(),
        1
    );
    assert!(resumed.restore_feedback(1, snapshot.clone()).is_err());

    m.scenes[0].text.push_str(" A violin played upstairs.");
    session
        .update(
            2,
            ManuscriptEdit::Replace {
                scene: m.scenes[0].clone(),
            },
        )
        .unwrap();
    finish(&mut session);
    let changed = session.editorial_review(3, &request).unwrap();
    assert_eq!(changed.notes[0].finding.fingerprint, input.fingerprint);
    assert!(changed.reviewed.is_empty());
    assert_eq!(changed.diagnostics[0].code, "editorial_feedback_recheck");
    let mut invalid = snapshot;
    invalid.document_id = "different-project".into();
    assert!(session.restore_feedback(3, invalid).is_err());
}

#[test]
fn editorial_learning_transfers_to_later_scenes_in_the_same_stage_and_preserves_continuity_priority()
 {
    let mut m = manuscript(
        &[
            "I was was there.",
            "We were were there.",
            "He saw saw light.",
            "It has has a key.",
            "They got got time.",
            "Mara actually left. Zoë had blue eyes.",
            "Zoë had green eyes.",
        ],
        &[
            "NL-GRAMMAR-REPETITION",
            "NL-PROSE-LEXICON",
            "NL-CONTINUITY-ATTRIBUTE",
        ],
    );
    m.configuration.lexicon.push("actually".into());
    let mut session = ManuscriptSession::new(m).unwrap();
    finish(&mut session);
    let request = EditorialRequest {
        stage: DraftStage::Copyedit,
        max_notes: 3,
        ..Default::default()
    };
    let before = session.editorial_review(1, &request).unwrap();
    assert_eq!(before.notes[0].finding.rule_id, "NL-CONTINUITY-ATTRIBUTE");
    assert_eq!(before.notes[1].finding.rule_id, "NL-GRAMMAR-REPETITION");

    let taught = session
        .findings()
        .filter(|f| f.rule_id == "NL-GRAMMAR-REPETITION")
        .map(|f| f.fingerprint.clone())
        .collect::<Vec<_>>();
    for fingerprint in taught {
        session
            .record_feedback(
                1,
                FeedbackInput {
                    fingerprint,
                    stage: DraftStage::Copyedit,
                    verdict: FeedbackVerdict::TooBroad,
                    note: String::new(),
                },
            )
            .unwrap();
    }
    let after = session.editorial_review(1, &request).unwrap();
    assert_eq!(after.notes[0].finding.rule_id, "NL-CONTINUITY-ATTRIBUTE");
    assert_eq!(after.notes[1].finding.rule_id, "NL-PROSE-LEXICON");

    session
        .update(
            1,
            ManuscriptEdit::Insert {
                index: 7,
                scene: Scene::new("later", "I know know the answer."),
            },
        )
        .unwrap();
    finish(&mut session);
    let held_out = EditorialRequest {
        visible_scenes: vec!["later".into()],
        max_notes: 2,
        ..request.clone()
    };
    let later = session.editorial_review(2, &held_out).unwrap();
    assert_eq!(later.notes[0].finding.rule_id, "NL-CONTINUITY-ATTRIBUTE");
    assert!(
        later.notes[1]
            .finding
            .evidence
            .iter()
            .any(|e| e.scene_id == "later")
    );
    assert!(later.notes[1].priority_adjustment < 0);
    assert_eq!(later.notes[1].preference_samples, 5);
    let different_stage = session
        .editorial_review(
            2,
            &EditorialRequest {
                stage: DraftStage::Development,
                ..held_out
            },
        )
        .unwrap();
    assert_eq!(different_stage.notes[1].preference_samples, 0);
}

#[test]
fn editorial_review_prefers_specific_evidence_when_two_authorized_analyzers_flag_the_same_pair() {
    let mut m = manuscript(
        &["Zoë had blue eyes.", "Zoë had green eyes."],
        &["NL-CONTINUITY-NLI", "NL-CONTINUITY-ATTRIBUTE"],
    );
    m.configuration.nli = ModelPolicy::Required;
    let mut session = ManuscriptSession::new(m).unwrap();
    let backend = TestBackend {
        failure: None,
        output: vec![0.95, 0.03, 0.02],
    };
    let step = AnalysisRequest {
        max_millis: 60_000,
        ..Default::default()
    };
    for _ in 0..3 {
        session
            .step_with_backend(1, &step, &Cancellation::default(), &backend, 10)
            .unwrap();
    }
    assert_eq!(session.findings().count(), 2);
    let review = session
        .editorial_review(1, &EditorialRequest::default())
        .unwrap();
    assert_eq!(review.notes.len(), 1);
    assert_eq!(review.notes[0].finding.rule_id, "NL-CONTINUITY-ATTRIBUTE");
    assert_eq!(review.notes[0].method, RuleMethod::ExplicitStateMachine);
    let focused = EditorialRequest {
        focus_rules: vec![RuleId::ContinuityNli],
        ..Default::default()
    };
    assert_eq!(
        session.editorial_review(1, &focused).unwrap().notes.len(),
        2
    );
}

#[test]
fn diagnostics_are_capped_at_the_report_limit() {
    let setup = "Anna was in the hall. Ben was in the kitchen. ";
    let lock = "Someone locked the door. ".repeat(8190);
    let scenes = (0..13)
        .map(|i| Scene::new(format!("s{i}"), format!("{setup}{lock}")))
        .collect();
    let m = Manuscript {
        document_id: "keep".into(),
        scenes,
        known_characters: vec!["Anna".into(), "Ben".into()],
        configuration: Configuration {
            rules: Some(["NL-CONTINUITY-LOCKED".into()].into()),
            ..Default::default()
        },
    };
    let report = analyze_manuscript(&m).expect("a valid manuscript must analyze");
    assert!(report.diagnostics.len() <= 100_000);
    assert!(
        report
            .diagnostics
            .iter()
            .any(|d| d.code == "ambiguous_constraint")
    );
    report.validate_against(&m).unwrap();
}

#[test]
fn a_failed_analysis_does_not_leave_stale_local_data_valid_for_the_old_configuration() {
    use std::sync::Arc;
    let mut a = manuscript(
        &["The dusty lantern swung twice.", "Rain."],
        &["NL-PROSE-LEXICON"],
    );
    a.configuration.lexicon = vec!["lantern".into()];
    let mut b = a.clone();
    b.configuration.lexicon = vec!["dusty".into()];
    let mut context = AnalysisContext::default();
    context.analyze(&a).unwrap();
    // A graph built for other text fails validation on the second scene, after
    // the first scene was already recomputed for configuration `b`.
    let mismatched = Arc::new(
        narrative_graph::analyze_document(
            "Zoë learned that the bridge had fallen.",
            &Default::default(),
        )
        .unwrap(),
    );
    let upstream = std::collections::BTreeMap::from([(
        "s1".to_owned(),
        UpstreamScene {
            narrative: Some(mismatched),
            readability: None,
        },
    )]);
    assert!(
        context
            .analyze_with_evidence(&b, narrative_lens::onnx::backend(), &upstream, &[])
            .is_err()
    );
    let reused = context.analyze(&a).unwrap();
    assert_eq!(reused, AnalysisContext::default().analyze(&a).unwrap());
    assert!(
        reused
            .findings
            .iter()
            .any(|f| f.evidence.iter().any(|e| e.quote == "lantern"))
    );
}

fn drained(session: &mut ManuscriptSession) {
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
            return;
        }
    }
    panic!("session did not converge");
}

#[test]
fn continuity_source_spans_index_the_joined_multibyte_text_and_truncate_at_the_byte_limit() {
    let scenes = [
        "Zoë ran home. Éloïse hid.",
        "雪 fell on Zoë. 😀 laughed.",
        "Last scene here.",
    ];
    let mut m = manuscript(&scenes, &["NL-CONTINUITY-NLI"]);
    m.configuration.chronology = true;
    let mut session = ManuscriptSession::new(m).unwrap();
    drained(&mut session);
    let source = session
        .continuity_source(session.revision(), &Cancellation::default())
        .unwrap();
    let joined = scenes.join("\n\n");
    assert!(!source.passages.is_empty());
    for p in &source.passages {
        assert_eq!(&joined[p.span[0]..p.span[1]], p.text);
    }
    assert_eq!(source.omitted_scenes, 0);

    // A byte limit that admits the first scene but not the second.
    let mut limited = manuscript(&scenes, &["NL-CONTINUITY-NLI"]);
    limited.configuration.chronology = true;
    limited.configuration.limits.model_input_bytes = 1;
    let mut session = ManuscriptSession::new(limited).unwrap();
    drained(&mut session);
    let source = session
        .continuity_source(session.revision(), &Cancellation::default())
        .unwrap();
    assert!(source.omitted_scenes >= 1);
    assert!(source.passages.iter().all(|p| p.scene_id != "s2"));
}

#[test]
fn continuity_source_ignores_stale_graphs_of_pending_scenes_after_a_controls_edit() {
    let text = "Mary Jane opened the door. She saw Robert. Mary left the room.";
    let mut m = manuscript(&[text], &["NL-CONTINUITY-NLI"]);
    m.known_characters.clear();
    m.configuration.chronology = true;
    let mut stale = ManuscriptSession::new(m.clone()).unwrap();
    drained(&mut stale);
    let controls = ManuscriptEdit::Controls {
        configuration: m.configuration.clone(),
        known_characters: vec!["Mary".into()],
    };
    stale.update(stale.revision(), controls).unwrap();
    let after_edit = stale
        .continuity_source(stale.revision(), &Cancellation::default())
        .unwrap();

    m.known_characters = vec!["Mary".into()];
    let mut reference = ManuscriptSession::new(m).unwrap();
    let fresh = reference
        .continuity_source(reference.revision(), &Cancellation::default())
        .unwrap();
    assert!(!fresh.hints.is_empty());
    assert_eq!(fresh.graph_runs, 1);
    let again = reference
        .continuity_source(reference.revision(), &Cancellation::default())
        .unwrap();
    assert_eq!(again.graph_runs, 0);
    drained(&mut reference);
    assert_eq!(
        reference
            .continuity_source(reference.revision(), &Cancellation::default())
            .unwrap()
            .graph_runs,
        0
    );
    assert_eq!(
        serde_json::to_value(&after_edit.hints).unwrap(),
        serde_json::to_value(&fresh.hints).unwrap()
    );
}

#[test]
fn sentence_length_is_judged_against_the_rest_of_the_manuscript() {
    let plain = "The grey bird flew home over the hill. ".repeat(20);
    let long = format!(
        "The bird flew home {}. ",
        "and the bird flew home ".repeat(9)
    )
    .repeat(4);
    let findings = |texts: &[&str], limit| {
        let mut m = manuscript(texts, &["NL-PACING-LONG"]);
        m.configuration.thresholds.max_sentence_words = limit;
        analyze_manuscript(&m).unwrap().findings
    };

    let mut texts = vec![plain.as_str(); 8];
    texts[5] = &long;
    let standing_out = findings(&texts, None);
    assert_eq!(standing_out.len(), 1);
    assert!(matches!(&standing_out[0].scope, Scope::Scene { scene_id } if scene_id == "s5"));

    let typical = findings(&[long.as_str(); 8], None);
    assert_eq!(typical.len(), 1);
    assert!(matches!(&typical[0].scope, Scope::Manuscript { scene_ids } if scene_ids.len() == 8));

    assert_eq!(findings(&[long.as_str(); 7], None).len(), 7);
    assert_eq!(findings(&[long.as_str(); 8], Some(25.0)).len(), 8);
}

#[test]
fn findings_judged_against_the_manuscript_wait_for_the_global_pass() {
    let plain = "The grey bird flew home over the hill. ".repeat(20);
    let long = format!(
        "The bird flew home {}. ",
        "and the bird flew home ".repeat(9)
    )
    .repeat(4);
    let mut texts = vec![plain.as_str(); 8];
    texts[5] = &long;
    let mut session = ManuscriptSession::new(manuscript(&texts, &["NL-PACING-LONG"])).unwrap();
    finish(&mut session);
    let before = session.findings().cloned().collect::<Vec<_>>();
    assert_eq!(before.len(), 1);

    let edit = session
        .update(
            session.revision(),
            ManuscriptEdit::Replace {
                scene: Scene::new("s0", "The bird flew. ".repeat(40)),
            },
        )
        .unwrap();
    assert_eq!(edit.removed, [before[0].fingerprint.clone()]);
    finish(&mut session);
    assert_eq!(session.findings().cloned().collect::<Vec<_>>(), before);
}

const TOLD_BY_I: &str = "I crossed the yard and tried the gate. My brother had left it open, and the rain had come in after him. I looked for a lamp and found none. ";
const TOLD_OF_HER: &str = "She crossed the yard and tried the gate. Her brother had left it open, and the rain had come in after him. She looked for a lamp and found none. ";

#[test]
fn a_scene_with_another_narrator_is_reported_against_the_rest() {
    let (first, third) = (TOLD_BY_I.repeat(25), TOLD_OF_HER.repeat(25));
    let odd = |usual: &str, other: &str, total: usize, at: &[usize]| {
        let mut texts = vec![usual; total];
        at.iter().for_each(|&i| texts[i] = other);
        let report = analyze_manuscript(&manuscript(&texts, &["NL-VOICE-NARRATOR"])).unwrap();
        report
            .findings
            .iter()
            .map(|f| match &f.scope {
                Scope::Scene { scene_id } => {
                    assert_eq!(f.evidence[0].scene_id, *scene_id);
                    assert!(f.evidence[0].quote.contains("crossed the yard"));
                    scene_id.clone()
                }
                other => panic!("{other:?}"),
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(odd(&third, &first, 9, &[4]), ["s4"]);
    assert_eq!(odd(&first, &third, 9, &[4]), ["s4"]);
    // Too few scenes, a prologue or an epilogue, and a book that alternates.
    assert!(odd(&third, &first, 7, &[4]).is_empty());
    assert!(odd(&third, &first, 9, &[0]).is_empty());
    assert!(odd(&third, &first, 9, &[8]).is_empty());
    assert_eq!(odd(&third, &first, 24, &[4, 9, 14]).len(), 3);
    assert!(odd(&third, &first, 40, &[4, 9, 14, 19]).is_empty());
    assert!(odd(&third, &first, 16, &[4, 9, 14]).is_empty());
}

#[test]
fn a_change_of_narrator_is_coverage_aware_and_waits_for_the_global_pass() {
    let (first, third) = (TOLD_BY_I.repeat(25), TOLD_OF_HER.repeat(25));
    let voice = |texts: &[&str], rule| {
        let report = analyze_manuscript(&manuscript(texts, &[rule])).unwrap();
        report
            .coverage
            .into_iter()
            .find(|c| c.analyzer == "voice")
            .unwrap()
    };
    let rule = "NL-VOICE-NARRATOR";
    assert_eq!(voice(&[third.as_str(); 8], rule).status, Status::Complete);
    assert!(voice(&[third.as_str(); 8], "NL-PACING-LONG").is_intentionally_disabled());
    let short = voice(&[third.as_str(); 7], rule);
    assert_eq!(short.status, Status::InsufficientInput);
    assert_eq!(short.diagnostics, ["too_few_scenes_with_a_clear_narrator"]);

    let mut texts = vec![third.as_str(); 9];
    texts[5] = &first;
    let mut session = ManuscriptSession::new(manuscript(&texts, &["NL-VOICE-NARRATOR"])).unwrap();
    finish(&mut session);
    let before = session.findings().cloned().collect::<Vec<_>>();
    assert_eq!(before.len(), 1);
    session
        .update(
            session.revision(),
            ManuscriptEdit::Replace {
                scene: Scene::new("s5", third.clone()),
            },
        )
        .unwrap();
    finish(&mut session);
    assert_eq!(session.findings().count(), 0);
}

#[test]
fn a_recorded_viewpoint_character_is_checked_against_the_narration() {
    use narrative_lens::continuity::entity::{CorrectionAction, EntityCorrection};
    let first = TOLD_BY_I.repeat(8);
    let names_mara = format!("{first}Mara crossed the hall. Then Mara laughed. ");
    let mut m = manuscript(&[&first, &names_mara, &names_mara], &["NL-VOICE-NARRATOR"]);
    m.scenes[0].viewpoint = Some("Mara Voss".into());
    m.scenes[1].viewpoint = Some("Mara Voss".into());
    m.scenes[2].viewpoint = Some("Tom".into());
    let found = |m: &Manuscript| {
        let report = analyze_manuscript(m).unwrap();
        report
            .findings
            .iter()
            .map(|f| {
                (
                    f.evidence[0].scene_id.clone(),
                    f.evidence[0].quote.trim().to_owned(),
                )
            })
            .collect::<Vec<_>>()
    };
    let hall = "Mara crossed the hall.".to_owned();
    assert_eq!(found(&m), [("s1".into(), hall.clone())]);
    // Another name for the character counts as the character.
    m.configuration.entity_corrections = vec![EntityCorrection {
        surface: "Mara".into(),
        action: CorrectionAction::Assign {
            canonical: "Tom".into(),
        },
    }];
    assert_eq!(
        found(&m),
        [("s1".into(), hall.clone()), ("s2".into(), hall)]
    );
    m.scenes[0].viewpoint = Some(" ".into());
    assert!(analyze_manuscript(&m).is_err());
}

#[test]
fn a_scene_is_judged_against_its_viewpoint_characters_other_scenes() {
    let first = TOLD_BY_I.repeat(25);
    let third = TOLD_OF_HER
        .replace("She crossed", "Mara crossed")
        .repeat(25);
    let unnamed = TOLD_OF_HER.repeat(25);
    // Mara tells her scenes and Tom's are told about him, turn by turn.
    let found = |odd: &str, recorded: bool| {
        let mut texts = [first.as_str(), unnamed.as_str()].repeat(6);
        texts[4] = odd;
        let mut m = manuscript(&texts, &["NL-VOICE-NARRATOR"]);
        for (i, scene) in m.scenes.iter_mut().enumerate().filter(|_| recorded) {
            scene.viewpoint = Some(["Mara", "Tom"][i % 2].into());
        }
        let report = analyze_manuscript(&m).unwrap();
        report
            .findings
            .into_iter()
            .map(|f| f.evidence[0].scene_id.clone())
            .collect::<Vec<_>>()
    };
    assert!(found(&first, true).is_empty());
    assert_eq!(found(&third, true), ["s4"]);
    assert!(found(&third, false).is_empty());
    // Mara is out of sight, not told of.
    assert!(found(&unnamed, true).is_empty());
}

#[test]
fn recording_a_viewpoint_character_updates_a_session() {
    let first = TOLD_BY_I.repeat(8);
    let scene = format!("{first}Mara crossed the hall. Then Mara laughed. ");
    let mut session =
        ManuscriptSession::new(manuscript(&[&first, &scene], &["NL-VOICE-NARRATOR"])).unwrap();
    finish(&mut session);
    assert_eq!(session.findings().count(), 0);
    for (viewpoint, count) in [(Some("Mara"), 1), (Some("Tom"), 0), (None, 0)] {
        let mut scene = Scene::new("s1", scene.clone());
        scene.viewpoint = viewpoint.map(Into::into);
        session
            .update(session.revision(), ManuscriptEdit::Replace { scene })
            .unwrap();
        finish(&mut session);
        assert_eq!(session.findings().count(), count, "{viewpoint:?}");
    }
}

#[test]
fn a_session_step_over_many_scenes_publishes_what_single_steps_do() {
    let filler = "The rain fell on the old roof and nobody in the house spoke. ".repeat(100);
    let texts = (0..24)
        .map(|i| format!("Scene {i} began. She saw the the gate. {filler}A qwick bird sang."))
        .collect::<Vec<_>>();
    let texts = texts.iter().map(String::as_str).collect::<Vec<_>>();
    let m = manuscript(&texts, &["NL-GRAMMAR-REPETITION", "NL-GRAMMAR-SPELLING"]);
    let run = |units: usize, retained_bytes: usize| {
        let mut session = ManuscriptSession::new(m.clone()).unwrap();
        let request = AnalysisRequest {
            priority: AnalysisPriority::Local,
            visible_scenes: vec!["s7".into(), "s3".into(), "s7".into()],
            max_work_units: units,
            max_millis: 60_000,
            retained_bytes,
            ..Default::default()
        };
        let (mut scenes, mut published) = (Vec::new(), Vec::new());
        loop {
            let delta = session.step(1, &request, &Cancellation::default()).unwrap();
            let full = delta
                .diagnostics
                .iter()
                .any(|d| d.code == "retained_budget_exhausted");
            scenes.extend(delta.metrics.into_iter().map(|m| m.scene_id));
            published.extend(delta.upserted.into_iter().map(|f| f.fingerprint));
            if full || delta.pending_scenes == 0 {
                return (scenes, published, full, delta.retained_bytes);
            }
        }
    };
    let whole = run(24, 64 * 1024 * 1024);
    assert_eq!(whole.0[..3], ["s7", "s3", "s0"]);
    assert_eq!((whole.0.len(), whole.1.len(), whole.2), (24, 48, false));
    assert_eq!(whole, run(1, 64 * 1024 * 1024));
    // Data that outgrows the budget ends the step at the same scene.
    let partial = run(24, whole.3 / 2);
    assert!(partial.2 && (1..24).contains(&partial.0.len()));
    assert_eq!(partial, run(1, whole.3 / 2));
}
#[test]
fn rules_without_support_for_the_language_are_reported_unassessed() {
    let mut m = manuscript(
        &[
            "Zoë had blue eyes. The key was on the desk.",
            "Zoë had brown eyes. The key was on the shelf.",
        ],
        &["NL-CONTINUITY-ATTRIBUTE", "NL-CONTINUITY-OBJECT"],
    );
    m.configuration.language = "en-GB".into();
    assert_eq!(analyze_manuscript(&m).unwrap().findings.len(), 2);
    m.configuration.language = "pt-BR".into();
    let report = analyze_manuscript(&m).unwrap();
    assert!(report.findings.is_empty());
    let language = report
        .coverage
        .iter()
        .find(|c| c.analyzer == "language")
        .unwrap();
    assert_eq!(
        language.diagnostics,
        [
            "language_not_supported",
            "NL-CONTINUITY-ATTRIBUTE",
            "NL-CONTINUITY-OBJECT"
        ]
    );
    m.scenes = vec![Scene::new("s0", "“Sim,” disse Joana. A água estava fria.")];
    let fresh = analyze_manuscript(&m).unwrap();
    assert!(fresh.metrics[0].dialogue_ratio > 0.);
    let mut session = ManuscriptSession::new(m.clone()).unwrap();
    assert_eq!(converge(&mut session), fresh);
    assert!(session.scene("s0").unwrap().upstream.is_none());
    m.configuration.language = "p".into();
    assert!(analyze_manuscript(&m).is_err());

    // Doubled words are French grammar; doubled spaces are not.
    let mut m = manuscript(
        &["Nous nous sommes levés  tôt."],
        &["NL-GRAMMAR-REPETITION", "NL-GRAMMAR-WHITESPACE"],
    );
    let rules = |m: &Manuscript| -> Vec<String> {
        let report = analyze_manuscript(m).unwrap();
        report.findings.iter().map(|f| f.rule_id.clone()).collect()
    };
    assert_eq!(
        rules(&m),
        ["NL-GRAMMAR-REPETITION", "NL-GRAMMAR-WHITESPACE"]
    );
    m.configuration.language = "fr".into();
    assert_eq!(rules(&m), ["NL-GRAMMAR-WHITESPACE"]);
}

/// "Salí de casa y vi a Marta y ella calló." `times` over, parsed with `person` for its first verbs.
fn parsed_scene(id: &str, person: &str, times: usize) -> Scene {
    let fin = format!("Mood=Ind|Number=Sing|Person={person}|Tense=Past|VerbForm=Fin");
    let sentence: [(&str, &str, &str, Option<usize>, &str); 11] = [
        ("Salí", "VERB", &fin, None, "root"),
        ("de", "ADP", "_", Some(2), "case"),
        ("casa", "NOUN", "_", Some(0), "obl"),
        ("y", "CCONJ", "_", Some(4), "cc"),
        ("vi", "VERB", &fin, Some(0), "conj"),
        ("a", "ADP", "_", Some(6), "case"),
        ("Marta", "PROPN", "_", Some(4), "obj"),
        ("y", "CCONJ", "_", Some(9), "cc"),
        (
            "ella",
            "PRON",
            "Number=Sing|Person=3|PronType=Prs",
            Some(9),
            "nsubj",
        ),
        (
            "calló",
            "VERB",
            "Mood=Ind|Person=3|Tense=Past|VerbForm=Fin",
            Some(0),
            "conj",
        ),
        (".", "PUNCT", "_", Some(0), "punct"),
    ];
    let (mut text, mut words) = (String::new(), Vec::new());
    for _ in 0..times {
        let base = words.len();
        for (form, upos, feats, head, deprel) in sentence {
            if !text.is_empty() && !text.ends_with('\n') && upos != "PUNCT" {
                text.push(' ');
            }
            let start = text.len();
            text.push_str(form);
            words.push(ParsedWord {
                span: [start, text.len()],
                lemma: String::new(),
                upos: upos.into(),
                feats: feats.into(),
                head: head.map(|h| base + h),
                deprel: deprel.into(),
            });
        }
        text.push('\n');
    }
    let mut scene = Scene::new(id, text);
    scene.words = words;
    scene
}

#[test]
fn a_parsed_narrator_is_read_again_for_a_new_language_or_parse_and_a_missing_parse_is_reported() {
    let rule = "NL-VOICE-NARRATOR";
    let mut m = Manuscript {
        document_id: "libro".into(),
        scenes: (0..9)
            .map(|i| parsed_scene(&format!("s{i}"), if i == 4 { "1" } else { "3" }, 70))
            .collect(),
        known_characters: Vec::new(),
        configuration: Configuration {
            language: "es".into(),
            rules: Some([rule.into()].into()),
            ..Configuration::default()
        },
    };
    let mut context = AnalysisContext::new(1 << 24).unwrap();
    let reported = |report: &Report| report.findings.iter().filter(|f| f.rule_id == rule).count();
    // The same text read as English first.
    m.configuration.language = "en".into();
    context.analyze(&m).unwrap();
    m.configuration.language = "es".into();
    let first = context.analyze(&m).unwrap();
    assert_eq!(first, analyze_manuscript(&m).unwrap());
    assert_eq!(reported(&first), 1);
    // The same text, parsed again.
    m.scenes[4] = parsed_scene("s4", "3", 70);
    let again = context.analyze(&m).unwrap();
    assert_eq!(again, analyze_manuscript(&m).unwrap());
    assert_eq!(reported(&again), 0);
    m.scenes[2].words.clear();
    let report = analyze_manuscript(&m).unwrap();
    let voice = report
        .coverage
        .iter()
        .find(|c| c.analyzer == "voice")
        .unwrap();
    assert_eq!(voice.diagnostics, ["scenes_without_a_parse"]);
    assert_eq!(voice.analyzed_units, 8);
    m.configuration.rules = Some(["NL-GRAMMAR-REPETITION".into()].into());
    let report = analyze_manuscript(&m).unwrap();
    let grammar = report
        .coverage
        .iter()
        .find(|c| c.analyzer == "grammar")
        .unwrap();
    assert_eq!(grammar.diagnostics, ["scenes_without_a_parse"]);
    // A text edit leaves the scene without the parse of its old text.
    m.configuration.rules = Some([rule.into()].into());
    let mut session = ManuscriptSession::new(m.clone()).unwrap();
    let edit = ManuscriptEdit::Text {
        scene_id: "s4".into(),
        start: 0,
        end: 4,
        replacement: String::new(),
    };
    session.update(session.revision(), edit).unwrap();
    m.scenes[4].text.replace_range(..5, "");
    m.scenes[4].words.clear();
    assert_eq!(finish(&mut session), &analyze_manuscript(&m).unwrap());
}

#[test]
fn local_findings_precede_the_graph_reading_and_deep_matches_fresh() {
    let m = manuscript(
        &[
            "Zo\u{eb} opened the gate. Zo\u{eb} opened the gate. Mara closed the hatch.",
            "Mara walked slowly slowly home. Zo\u{eb} closed the gate.",
        ],
        &["NL-GRAMMAR-REPETITION", "NL-NARRATIVE-DEPENDENCY"],
    );
    let fresh = analyze_manuscript(&m).unwrap();
    let mut session = ManuscriptSession::new(m).unwrap();
    let stop = Cancellation::default();
    let request = |priority, max_work_units| AnalysisRequest {
        priority,
        max_work_units,
        max_millis: 60_000,
        visible_scenes: vec!["s1".into()],
        ..Default::default()
    };
    let read = |session: &ManuscriptSession, id: &str| {
        let projected = !session.scene_observations(1, id).unwrap().is_empty();
        assert_eq!(session.scene(id).unwrap().upstream.is_some(), projected);
        projected
    };

    let local = session
        .step(1, &request(AnalysisPriority::Local, 8), &stop)
        .unwrap();
    assert_eq!(local.work_units, 2);
    assert!(!local.upserted.is_empty());
    assert!(!read(&session, "s0") && !read(&session, "s1"));

    // The scene on screen is read first, within the work limit.
    let first = session
        .step(1, &request(AnalysisPriority::Local, 1), &stop)
        .unwrap();
    assert_eq!(first.work_units, 1);
    assert!(read(&session, "s1") && !read(&session, "s0"));

    while session.report().is_none() {
        let delta = session
            .step(1, &request(AnalysisPriority::Deep, 8), &stop)
            .unwrap();
        assert!(delta.work_units > 0);
    }
    assert!(read(&session, "s0"));
    assert_eq!(session.report(), Some(&fresh));
}

fn graph_of(text: &str) -> std::sync::Arc<NarrativeGraphAnalysis> {
    std::sync::Arc::new(extract_graph(text, &Default::default()).unwrap())
}

fn converge(session: &mut ManuscriptSession) -> Report {
    let request = AnalysisRequest {
        max_millis: 60_000,
        ..Default::default()
    };
    for _ in 0..8 {
        let revision = session.revision();
        let delta = session
            .step(revision, &request, &Cancellation::default())
            .unwrap();
        if delta.priority == AnalysisPriority::Deep {
            return session.report().unwrap().clone();
        }
    }
    panic!("the session did not converge");
}

fn prose_engine(text: &str, language: &str) -> bluepencil::AnalysisEngine {
    bluepencil::AnalysisEngine::new(
        "scene",
        text,
        bluepencil::Format::Plain,
        bluepencil::AnalysisConfig {
            diagnostics: vec![],
            extract_evidence: false,
            language: language.into(),
            ..Default::default()
        },
        bluepencil::Lexicons::shared(),
    )
    .unwrap()
}

#[test]
fn hosted_sessions_report_missing_inputs_and_match_standalone_once_supplied() {
    let texts = [
        "Zo\u{eb} promised to open the gate. Mara closed the hatch because the sea rose.",
        "Zo\u{eb} opened the the gate. Mara knew that the hatch was closed.",
    ];
    let mut m = manuscript(
        &texts,
        &[
            "NL-NARRATIVE-DEPENDENCY",
            "NL-READABILITY-COMPLEX",
            "NL-CONTINUITY-NLI",
            "NL-GRAMMAR-REPETITION",
            "NL-STRUCTURE-MISSING-BEAT",
        ],
    );
    m.configuration.chronology = true;
    m.configuration.thresholds.min_scene_words = Some(1);
    m.configuration.thresholds.max_grade = Some(1.0);
    m.configuration.thresholds.min_structure_scenes = Some(2);
    m.scenes[0].purpose = "A promise".into();
    let codes = |report: &Report, code: &str| {
        report
            .diagnostics
            .iter()
            .filter(|d| d.code == code)
            .flat_map(|d| d.scene_ids.clone())
            .collect::<Vec<_>>()
    };
    let mut session = ManuscriptSession::hosted(m.clone()).unwrap();
    let report = converge(&mut session);
    assert_eq!(codes(&report, "graph_evidence_missing"), ["s0", "s1"]);
    assert_eq!(codes(&report, "measurements_missing"), ["s0", "s1"]);
    assert_eq!(codes(&report, "grammar_evidence_missing"), ["s0", "s1"]);
    assert!(report.findings.is_empty());
    assert!(report.narrative.as_ref().unwrap().omitted_observations >= 2);
    for analyzer in ["narrative", "readability", "grammar", "structure"] {
        let row = report.coverage.iter().find(|c| c.analyzer == analyzer);
        assert_ne!(row.unwrap().status, Status::Complete, "{analyzer}");
    }
    let revision = session.revision();
    let inputs = session.scene_inputs(revision, "s0").unwrap();
    assert_eq!(inputs.narrative.status, InputStatus::Missing);
    assert_eq!(inputs.readability.status, InputStatus::Missing);
    let source = session
        .continuity_source(revision, &Cancellation::default())
        .unwrap();
    assert_eq!((source.graph_runs, source.omitted_scenes), (0, 2));
    let preview = session
        .preview_edit(
            session.revision(),
            ManuscriptEdit::Remove {
                scene_id: "s0".into(),
            },
            &Cancellation::default(),
        )
        .unwrap();
    assert!(preview.reasoning_limited);
    assert!(
        session
            .set_graph_feedback(revision, "s0", 1, &Default::default())
            .is_err()
    );

    // Both orders of arrival end at the same report, which a fresh standalone session given the
    // same inputs also produces.
    let graphs = texts.map(graph_of);
    let engines = texts.map(|text| prose_engine(text, "en"));
    let request = session.input_request(revision, "s0").unwrap();
    let mut invalid = engines[0]
        .selected_measurements(&request.measurements)
        .unwrap();
    invalid.words.as_mut().unwrap()[0].end = 3;
    let bad = UpstreamPatch {
        narrative: UpstreamChange::Set(graphs[0].clone()),
        narrative_source: Some(request.narrative_source),
        measurements: UpstreamChange::Set(
            SceneMeasurements::from_bluepencil(invalid, None)
                .unwrap()
                .into(),
        ),
        readability_source: Some(request.readability_source),
        ..Default::default()
    };
    assert!(session.patch_upstream(revision, "s0", 1, bad).is_err());
    assert_eq!(session.revision(), revision);
    assert!(session.scene("s0").unwrap().upstream.is_none());
    let set = |session: &mut ManuscriptSession, i: usize, graph: bool, measured: bool| {
        let revision = session.revision();
        let r = session.input_request(revision, &format!("s{i}")).unwrap();
        let text_revision = r.text_revision;
        let mut patch = UpstreamPatch::default();
        if graph {
            patch.narrative = UpstreamChange::Set(graphs[i].clone());
            patch.narrative_source = Some(r.narrative_source);
        }
        if measured {
            let measures = engines[i].selected_measurements(&r.measurements).unwrap();
            let grammar = engines[i]
                .selected_grammar(r.grammar.as_ref().unwrap(), &Default::default())
                .unwrap();
            patch.measurements = UpstreamChange::Set(
                SceneMeasurements::from_bluepencil(measures, Some(grammar))
                    .unwrap()
                    .into(),
            );
            patch.readability_source = Some(r.readability_source);
        }
        session
            .patch_upstream(revision, &format!("s{i}"), text_revision, patch)
            .unwrap()
    };
    set(&mut session, 0, true, false);
    let partial = converge(&mut session);
    assert_eq!(codes(&partial, "graph_evidence_missing"), ["s1"]);
    set(&mut session, 1, true, false);
    let no_prose = converge(&mut session);
    assert!(no_prose.findings.iter().all(|f| f.analyzer != "structure"));
    set(&mut session, 0, false, true);
    set(&mut session, 1, false, true);
    let graph_first = converge(&mut session);
    let mut other = ManuscriptSession::hosted(m.clone()).unwrap();
    for (graph, measured) in [(false, true), (true, false)] {
        set(&mut other, 1, graph, measured);
        set(&mut other, 0, graph, measured);
        converge(&mut other);
    }
    let standalone_report = analyze_manuscript(&m).unwrap();
    let mut standalone = ManuscriptSession::new(m).unwrap();
    for i in 0..2 {
        set(&mut standalone, i, true, true);
    }
    let fresh = converge(&mut standalone);
    assert!(
        fresh
            .diagnostics
            .iter()
            .all(|d| !d.code.ends_with("_missing"))
    );
    assert!(fresh.findings.iter().any(|f| f.analyzer == "structure"));
    let comparison = compare_reports(&fresh, &no_prose);
    assert!(comparison.resolved.is_empty() && !comparison.complete);
    assert_eq!(graph_first, fresh);
    assert_eq!(graph_first, standalone_report);
    assert_eq!(
        session
            .scene_inputs(session.revision(), "s1")
            .unwrap()
            .grammar
            .status,
        InputStatus::Supplied
    );
    assert_eq!(converge(&mut other), fresh);

    // An equal reading in another allocation changes nothing.
    let revision = session.revision();
    let copy = UpstreamPatch {
        narrative: UpstreamChange::Set(std::sync::Arc::new((*graphs[0]).clone())),
        narrative_source: Some(
            session
                .input_request(revision, "s0")
                .unwrap()
                .narrative_source,
        ),
        ..Default::default()
    };
    let same = session.patch_upstream(revision, "s0", 1, copy).unwrap();
    assert_eq!(same.revision, revision);
    assert!(std::ptr::eq(
        session.scene("s0").unwrap().upstream.unwrap(),
        &*graphs[0]
    ));
    let inputs = session.scene_inputs(revision, "s0").unwrap();
    assert_eq!(inputs.narrative.status, InputStatus::Supplied);
    assert!(
        inputs
            .narrative
            .source
            .unwrap()
            .method
            .starts_with(EvidenceSource::GRAPH)
    );

    let mut scene = session.scene("s1").unwrap().scene.clone();
    scene.intentions.push(Intention::Repetition);
    session
        .update(revision, ManuscriptEdit::Replace { scene })
        .unwrap();
    let rechecked = converge(&mut session);
    assert!(
        rechecked
            .findings
            .iter()
            .all(|f| f.rule_id != "NL-GRAMMAR-REPETITION")
    );
    let revision = session.revision();
    let inputs = session.scene_inputs(revision, "s1").unwrap();
    assert_eq!(inputs.readability.status, InputStatus::Supplied);
    assert_eq!(inputs.grammar.status, InputStatus::Unused);
    assert_eq!(inputs.narrative.status, InputStatus::Supplied);
    assert_eq!(set(&mut session, 1, true, false).revision, revision);

    // An edit withdraws the scene's inputs and their sources together.
    session
        .update(
            revision,
            ManuscriptEdit::Text {
                scene_id: "s0".into(),
                start: 0,
                end: 0,
                replacement: "Then ".into(),
            },
        )
        .unwrap();
    let edited = converge(&mut session);
    assert_eq!(codes(&edited, "graph_evidence_missing"), ["s0"]);
    assert!(edited.findings.iter().all(|f| f.analyzer != "structure"));
    let inputs = session.scene_inputs(session.revision(), "s0").unwrap();
    assert!(inputs.narrative.source.is_none() && inputs.readability.source.is_none());
}

#[test]
fn upstream_sources_bind_text_and_coverage_without_partial_updates() {
    let text = "Zo\u{eb} opened the gate.";
    let m = manuscript(&[text], &["NL-NARRATIVE-DEPENDENCY"]);
    let mut session = ManuscriptSession::hosted(m).unwrap();
    let graph = graph_of(text);
    let patch = |source| UpstreamPatch {
        narrative: UpstreamChange::Set(graph.clone()),
        narrative_source: source,
        ..Default::default()
    };
    let request = session.input_request(1, "s0").unwrap();
    let source_of = |text: &str, gaps: Vec<[usize; 2]>| {
        Some(EvidenceSource {
            sha256: EvidenceSource::digest(text),
            method: request.narrative_source.method.clone(),
            gaps: gaps
                .into_iter()
                .map(|span| narrative_graph::ReadGap {
                    span,
                    reason: narrative_graph::GapKind::BoundaryContext,
                })
                .collect(),
        })
    };
    let same_length = text.replace("gate", "door");
    let end = text.len();
    for source in [
        None,
        source_of(&same_length, vec![]),
        source_of(text, vec![[0, 3]]),
        source_of(text, vec![[0, end + 1]]),
        source_of(text, vec![[5, 5]]),
        source_of(text, vec![[8, 12], [5, 9]]),
    ] {
        assert!(session.patch_upstream(1, "s0", 1, patch(source)).is_err());
        assert_eq!(session.revision(), 1);
        assert!(session.scene("s0").unwrap().upstream.is_none());
    }
    let orphan = UpstreamPatch {
        narrative_source: source_of(text, vec![]),
        ..Default::default()
    };
    assert!(session.patch_upstream(1, "s0", 1, orphan).is_err());
    let measured = UpstreamPatch {
        readability: UpstreamChange::Set(Default::default()),
        readability_source: Some(EvidenceSource {
            method: request.readability_source.method,
            ..source_of(text, vec![[5, end]]).unwrap()
        }),
        ..Default::default()
    };
    assert!(session.patch_upstream(1, "s0", 1, measured).is_err());

    // A reading with gaps is kept, and replacing it with a complete one lifts the limit.
    let gapped = session
        .patch_upstream(1, "s0", 1, patch(source_of(text, vec![[5, end]])))
        .unwrap();
    assert_eq!(gapped.revision, 2);
    let report = converge(&mut session);
    assert!(
        report
            .diagnostics
            .iter()
            .any(|d| d.code == "graph_evidence_partial")
    );
    assert_eq!(report.narrative.unwrap().omitted_observations, 1);
    let whole = session
        .patch_upstream(2, "s0", 1, patch(source_of(text, vec![])))
        .unwrap();
    assert_eq!(whole.revision, 3);
    let report = converge(&mut session);
    assert!(
        report
            .diagnostics
            .iter()
            .all(|d| d.code != "graph_evidence_partial")
    );
    assert_eq!(report.narrative.unwrap().omitted_observations, 0);
    let clear = UpstreamPatch {
        narrative: UpstreamChange::Clear,
        ..Default::default()
    };
    let cleared = session.patch_upstream(3, "s0", 1, clear).unwrap();
    assert!(cleared.retained_bytes < whole.retained_bytes);
}

#[test]
fn a_hosted_narrator_reads_speech_from_supplied_evidence() {
    let rule = "NL-VOICE-NARRATOR";
    let m = Manuscript {
        document_id: "libro".into(),
        scenes: (0..9)
            .map(|i| parsed_scene(&format!("s{i}"), if i == 4 { "1" } else { "3" }, 70))
            .collect(),
        known_characters: Vec::new(),
        configuration: Configuration {
            language: "es".into(),
            rules: Some([rule.into()].into()),
            ..Configuration::default()
        },
    };
    let options = narrative_graph::Options {
        language: narrative_graph::Language::Spanish,
        ..Default::default()
    };
    let narrators = |report: &Report| report.findings.iter().filter(|f| f.rule_id == rule).count();
    let mut session = ManuscriptSession::hosted(m.clone()).unwrap();
    let unread = converge(&mut session);
    assert_eq!(narrators(&unread), 0);
    let voice = unread.coverage.iter().find(|c| c.analyzer == "voice");
    assert_ne!(voice.unwrap().status, Status::Complete);
    for scene in &m.scenes {
        let graph = extract_graph(&scene.text, &options).unwrap();
        let patch = UpstreamPatch {
            narrative: UpstreamChange::Set(std::sync::Arc::new(graph)),
            narrative_source: Some(
                session
                    .input_request(session.revision(), &scene.id)
                    .unwrap()
                    .narrative_source,
            ),
            ..Default::default()
        };
        session
            .patch_upstream(session.revision(), &scene.id, 1, patch)
            .unwrap();
    }
    let graph_only = converge(&mut session);
    assert_eq!(narrators(&graph_only), 0);
    assert!(graph_only.coverage.iter().any(
        |c| c.analyzer == "voice" && c.diagnostics.iter().any(|d| d == "measurements_missing")
    ));
    for (i, scene) in m.scenes.iter().enumerate() {
        if i == m.scenes.len() - 1 {
            assert_eq!(narrators(&converge(&mut session)), 0);
        }
        let r = session
            .input_request(session.revision(), &scene.id)
            .unwrap();
        let base = prose_engine(&scene.text, "es")
            .selected_measurements(&r.measurements)
            .unwrap();
        session
            .patch_upstream(
                session.revision(),
                &scene.id,
                r.text_revision,
                UpstreamPatch {
                    measurements: UpstreamChange::Set(
                        SceneMeasurements::from_bluepencil(base, None)
                            .unwrap()
                            .into(),
                    ),
                    readability_source: Some(r.readability_source),
                    ..Default::default()
                },
            )
            .unwrap();
    }
    let read = converge(&mut session);
    assert_eq!(narrators(&read), 1);
    assert_eq!(read.findings, analyze_manuscript(&m).unwrap().findings);

    // Evidence read in one language is withdrawn when the manuscript changes to another.
    let mut configuration = m.configuration.clone();
    configuration.language = "it".into();
    session
        .update(
            session.revision(),
            ManuscriptEdit::Controls {
                configuration,
                known_characters: Vec::new(),
            },
        )
        .unwrap();
    assert!(session.scene("s0").unwrap().upstream.is_none());
    assert!(
        session
            .scene_inputs(session.revision(), "s0")
            .unwrap()
            .readability
            .source
            .is_none()
    );
}
