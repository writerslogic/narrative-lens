//! A scene above Narrative Graph's text limit reports `graph_text_limit` only
//! when Graph read it in sections.
use narrative_graph::error::TEXT_LIMIT as LIMIT;
use narrative_lens::{Error, manuscript::*};

fn scene_of(len: usize) -> String {
    let paragraph = "Mara carried the lantern down to the quiet harbour.\n\n";
    let mut text = paragraph.repeat(len / paragraph.len() + 1);
    text.truncate(len);
    text
}

fn limit_diagnostics(text: &str, chronology: bool) -> usize {
    let manuscript = Manuscript {
        document_id: "book".into(),
        scenes: vec![Scene::new("s0", text)],
        known_characters: vec!["Mara".into()],
        configuration: Configuration {
            rules: Some(["NL-GRAMMAR-REPETITION".to_string()].into()),
            chronology,
            ..Configuration::default()
        },
    };
    analyze_manuscript(&manuscript)
        .unwrap()
        .diagnostics
        .iter()
        .filter(|d| d.code == "graph_text_limit")
        .count()
}

#[test]
fn the_diagnostic_needs_both_an_oversized_scene_and_a_graph_analysis() {
    for len in [LIMIT - 1, LIMIT] {
        assert_eq!(limit_diagnostics(&scene_of(len), true), 0, "len {len}");
    }
    let over = scene_of(LIMIT + 1);
    assert_eq!(limit_diagnostics(&over, true), 1);
    assert_eq!(limit_diagnostics(&over, false), 0, "no graph analysis ran");
}

#[test]
fn retained_graph_reaches_the_last_paragraph_with_scene_byte_offsets() {
    let mut text = String::from("Zoë waited.\n\n");
    text.push_str(&" ".repeat(LIMIT - text.len()));
    text.push_str("\n\nIn 1904 Alice opened the gate. Two hours earlier, Nora closed the hatch.");
    let manuscript = Manuscript {
        document_id: "book".into(),
        scenes: vec![Scene::new("long", &text)],
        known_characters: vec!["Alice".into(), "Nora".into()],
        configuration: Configuration {
            chronology: true,
            rules: Some(Default::default()),
            ..Default::default()
        },
    };
    let mut session = ManuscriptSession::new(manuscript).unwrap();
    // The first step publishes local findings, the second reads the scene's Graph.
    for _ in 0..2 {
        session
            .step(
                session.revision(),
                &AnalysisRequest::default(),
                &Cancellation::default(),
            )
            .unwrap();
    }
    let graph = session.scene("long").unwrap().upstream.unwrap();
    let predicates = graph
        .propositions
        .iter()
        .map(|p| &text[p.predicate[0]..p.predicate[1]])
        .collect::<Vec<_>>();
    assert!(
        predicates.contains(&"opened") && predicates.contains(&"closed"),
        "{predicates:?}"
    );
    assert!(
        graph
            .proposition_links
            .iter()
            .any(|link| link.cue[0] >= LIMIT)
    );
    assert!(
        graph
            .mentions
            .iter()
            .any(|m| &text[m.span[0]..m.span[1]] == "Alice")
    );
}

#[test]
fn a_supported_link_survives_the_cut_without_duplicate_predicates() {
    let left = "The alarm rang.";
    let right = "Two hours earlier, Nora closed the hatch.";
    let text = format!(
        "{}{left}{}\n\n{right}",
        " ".repeat(LIMIT - 12000),
        " ".repeat(12000 - left.len() - 4)
    );
    let graph = extract_graph(&text, &Default::default()).unwrap();
    let word = |[a, b]: [usize; 2]| &text[a..b];
    assert_eq!(graph.propositions.len(), 2);
    assert_eq!(graph.proposition_links.len(), 1);
    let link = &graph.proposition_links[0];
    assert_eq!((word(link.from), word(link.to)), ("closed", "rang"));
    assert!(word(link.cue).contains("earlier"));
}

#[test]
fn scene_and_section_feedback_agree_after_the_cut_and_fail_atomically() {
    use narrative_graph::{Context, ResolvedMention};
    use std::sync::{Arc, atomic::AtomicBool};

    let left = "The alarm rang.\n\n";
    let tail =
        "Two hours earlier, Nora closed the hatch. Nora met Elena. The old sailor loved Victor.";
    let text = format!("{}{left}{tail}", " ".repeat(LIMIT - left.len()));
    let mut session = ManuscriptSession::new(Manuscript {
        document_id: "book".into(),
        scenes: vec![Scene::new("long", &text)],
        known_characters: vec![],
        configuration: Default::default(),
    })
    .unwrap();
    let revision = session.revision();
    let version = session.scene("long").unwrap().version;
    let mention = |offset| ResolvedMention {
        span: [offset, offset + "The old sailor".len()],
        name: "Nora".into(),
        confidence: 0.9,
    };
    let at = text.find("The old sailor").unwrap();
    let whole = Context::default().with_resolved_mentions(vec![mention(at)]);
    session
        .set_graph_feedback(revision, "long", version.text_revision, &whole)
        .unwrap();
    let corrected = session.scene("long").unwrap().upstream.unwrap().clone();
    let fact = corrected
        .timeline
        .iter()
        .find(|f| f.candidate.relation == "loves")
        .unwrap();
    assert_eq!(fact.candidate.subject, "nora");
    assert!(fact.candidate.span[0] > LIMIT);
    let subject = &fact.evidence.as_ref().unwrap().subject;
    assert_eq!(subject.span, mention(at).span);
    assert_eq!(subject.supplied, Some(0.9));

    let stale = session.set_graph_feedback_by_section(
        revision,
        "long",
        version.text_revision,
        |_, _, _| panic!("stale feedback must not run"),
    );
    assert!(matches!(stale, Err(Error::InvalidInput(_))));
    let mut supplied = 0;
    session
        .set_graph_feedback_by_section(
            session.revision(),
            "long",
            version.text_revision,
            |offset, section, learned| {
                assert_eq!(section, &text[offset..offset + section.len()]);
                let Some(local) = section.find("The old sailor") else {
                    return Ok(learned.clone());
                };
                assert_eq!(offset + local, at);
                supplied += 1;
                Ok(learned.clone().with_resolved_mentions(vec![mention(local)]))
            },
        )
        .unwrap();
    assert_eq!(supplied, 2, "the second section and its overlapping window");
    assert_eq!(session.scene("long").unwrap().upstream, Some(&corrected));
    let revision = session.revision();
    let crossing = Context::default().with_resolved_mentions(vec![mention(LIMIT - 3)]);
    assert!(matches!(
        session.set_graph_feedback(revision, "long", version.text_revision, &crossing),
        Err(Error::InvalidInput(_))
    ));
    let cancelled = Context::default().with_cancellation(Arc::new(AtomicBool::new(true)));
    assert!(matches!(
        session.set_graph_feedback(revision, "long", version.text_revision, &cancelled),
        Err(Error::AnalysisFailed(_))
    ));
    let result = session.set_graph_feedback_by_section(
        revision,
        "long",
        version.text_revision,
        |offset, section, c| {
            if offset < LIMIT && LIMIT < offset + section.len() {
                Err(Error::InvalidInput("rejected".into()))
            } else {
                Ok(c.clone())
            }
        },
    );
    assert!(matches!(result, Err(Error::InvalidInput(message)) if message == "rejected"));
    assert_eq!(session.revision(), revision);
    assert_eq!(session.scene("long").unwrap().upstream, Some(&corrected));
    assert_eq!(
        session.scene("long").unwrap().version.evidence_revision,
        revision
    );
}

#[test]
fn shared_narrator_feedback_covers_sections_beyond_the_limit() {
    let text = format!("{}\n\nI met my mother, Nora.", " ".repeat(LIMIT));
    let mut session = ManuscriptSession::new(Manuscript {
        document_id: "book".into(),
        scenes: vec![Scene::new("long", &text)],
        known_characters: vec![],
        configuration: Default::default(),
    })
    .unwrap();
    let revision = session.scene("long").unwrap().version.text_revision;
    session
        .set_graph_feedback(
            session.revision(),
            "long",
            revision,
            &narrative_graph::Context::default().with_narrator("wren"),
        )
        .unwrap();
    let graph = session.scene("long").unwrap().upstream.unwrap();
    assert!(
        graph
            .timeline
            .iter()
            .any(|f| f.candidate.relation == "mother_of"
                && f.candidate.object == "wren"
                && f.candidate.span[0] > LIMIT)
    );
}

#[test]
fn a_stepped_session_reports_the_limit_like_a_fresh_analysis() {
    let text = scene_of(LIMIT + 1);
    let manuscript = Manuscript {
        document_id: "book".into(),
        scenes: vec![Scene::new("long", &text)],
        known_characters: vec![],
        configuration: Configuration {
            rules: Some(["NL-NARRATIVE-DEPENDENCY".into()].into()),
            ..Default::default()
        },
    };
    let fresh = analyze_manuscript(&manuscript).unwrap();
    assert!(
        fresh
            .diagnostics
            .iter()
            .any(|d| d.code == "graph_text_limit")
    );
    let mut session = ManuscriptSession::new(manuscript).unwrap();
    let (mut reported, mut runs) = (0, 0);
    while session.report().is_none() {
        let delta = session
            .step(
                session.revision(),
                &AnalysisRequest {
                    max_millis: 60_000,
                    ..Default::default()
                },
                &Cancellation::default(),
            )
            .unwrap();
        assert!(delta.work_units > 0);
        runs += delta.graph_runs;
        reported += usize::from(
            delta
                .diagnostics
                .iter()
                .any(|d| d.code == "graph_text_limit"),
        );
    }
    assert_eq!(
        (reported, runs),
        (1, 1),
        "one Graph read and one diagnostic"
    );
    assert_eq!(session.report(), Some(&fresh));
}
