//! A scene above Narrative Graph's text limit reports `graph_text_limit` only
//! when Graph read it in sections.
use narrative_lens::manuscript::*;

const LIMIT: usize = 1024 * 1024;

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
    session
        .step(
            session.revision(),
            &AnalysisRequest::default(),
            &Cancellation::default(),
        )
        .unwrap();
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
fn section_feedback_rebases_mentions_and_rejects_partial_updates() {
    use narrative_graph::{Context, ResolvedMention};

    let tail = "Nora met Elena. The old sailor loved Victor.";
    let text = format!("{}\n\n{tail}", " ".repeat(LIMIT));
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
    assert!(
        session
            .set_graph_feedback(revision, "long", version.text_revision, &whole)
            .is_err()
    );
    assert_eq!(session.revision(), revision);
    let mut supplied = false;
    session
        .set_graph_feedback_by_section(
            revision,
            "long",
            version.text_revision,
            |offset, section, learned| {
                assert_eq!(section, &text[offset..offset + section.len()]);
                let Some(local) = section.find("The old sailor") else {
                    return Ok(learned.clone());
                };
                assert_eq!(offset + local, at);
                supplied = true;
                Ok(learned.clone().with_resolved_mentions(vec![mention(local)]))
            },
        )
        .unwrap();
    assert!(supplied);
    let graph = session.scene("long").unwrap().upstream.unwrap();
    assert!(graph.timeline.iter().any(|f| f.candidate.subject == "nora"
        && f.candidate.relation == "loves"
        && f.candidate.span[0] > LIMIT));
    let revision = session.revision();
    let result = session.set_graph_feedback_by_section(
        revision,
        "long",
        version.text_revision,
        |offset, _, c| {
            if offset == 0 {
                Ok(c.clone())
            } else {
                Err(narrative_lens::Error::InvalidInput("rejected".into()))
            }
        },
    );
    assert!(result.is_err());
    assert_eq!(session.revision(), revision);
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
