use super::*;

pub(super) const MAX_PASSAGES: usize = 8192;
const MAX_HINTS: usize = 8192;

/// Source passages and registry Graph predictions for a semantic provider.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ContinuitySource {
    pub source: NarrativeEvidenceSource,
    pub passages: Vec<ContinuityPassage>,
    pub hints: Vec<ContinuityHint>,
    pub model_input_bytes: usize,
    pub pair_limit: usize,
    pub omitted_scenes: usize,
    pub omitted_hints: usize,
    pub graph_runs: usize,
    pub graph_ms: f64,
    pub source_ms: f64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ContinuityPassage {
    pub scene_id: String,
    pub lane: Option<String>,
    pub chronology: Option<String>,
    pub span: [usize; 2],
    pub text: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ContinuityHint {
    pub kind: &'static str,
    pub span: [usize; 2],
    pub quote: String,
    pub actor: Option<String>,
    pub predicate: Option<String>,
    pub argument: Option<String>,
}

impl ContinuitySource {
    pub(super) fn add_hints(
        &mut self,
        graph: &NarrativeGraphAnalysis,
        offset: usize,
        text: &str,
        corrections: &[crate::continuity::entity::EntityCorrection],
    ) -> Result<()> {
        graph_document::with_claims(graph, text, corrections, |claims| {
            let span = |[a, b]: [usize; 2]| [a + offset, b + offset];
            let mut push = |kind,
                            range: [usize; 2],
                            actor: Option<&str>,
                            predicate: Option<&str>,
                            argument: Option<&str>| {
                if range[0] == range[1] {
                    return;
                }
                if self.hints.len() >= MAX_HINTS || range[1] - range[0] > 1024 {
                    self.omitted_hints += 1;
                    return;
                }
                self.hints.push(ContinuityHint {
                    kind,
                    span: span(range),
                    quote: text[range[0]..range[1]].into(),
                    actor: actor.map(str::to_owned),
                    predicate: predicate.map(str::to_owned),
                    argument: argument.map(str::to_owned),
                });
            };
            for turn in graph.supported_turns() {
                let listener = match turn.addressees {
                    [one] => Some(one.as_str()),
                    _ => None,
                };
                for &range in &turn.line.spoken_spans {
                    push("speech", range, turn.speaker, None, listener);
                }
            }
            for m in &graph.mentions {
                if !super::upstream::supported_identity(m.confidence) {
                    continue;
                }
                push("mention", m.span, Some(&m.id), None, None);
            }
            for k in &graph.knowledge {
                push(
                    "knowledge",
                    k.span,
                    Some(&k.actor),
                    Some(k.kind.as_str()),
                    k.topic.as_deref(),
                );
            }
            for e in &graph.events {
                if !super::upstream::world_event(graph, e) {
                    continue;
                }
                push(
                    "event",
                    e.span,
                    Some(&e.actor),
                    Some(e.kind.as_str()),
                    e.location.as_deref(),
                );
            }
            let scopes = reasoning::SourceScopes::new(graph, claims);
            for p in &graph.propositions {
                use narrative_graph::{Polarity, PropositionKind as Kind, SemanticRole as Role};
                if scopes.blocks_narration(p.predicate) {
                    continue;
                }
                let (role, subject, argument) = match p.kind {
                    Kind::State => ("presence", Role::Subject, Role::Location),
                    Kind::Knowledge => ("access", Role::Experiencer, Role::Content),
                    Kind::Action => ("custody", Role::Agent, Role::Theme),
                    _ => continue,
                };
                let mut subjects = p.arguments.iter().filter(|a| a.role == subject);
                let Some(owner) = subjects.next().filter(|_| subjects.next().is_none()) else {
                    continue;
                };
                let Some(actor) = super::graph_document::participant(p, &[subject]) else {
                    continue;
                };
                let mut objects = p
                    .arguments
                    .iter()
                    .filter(|a| a.role == argument && a.span[0] >= p.predicate[1]);
                let Some(object) = objects.next().filter(|_| objects.next().is_none()) else {
                    continue;
                };
                let Some(quote) = text
                    .get(object.span[0]..object.span[1])
                    .filter(|s| s.len() <= 256)
                else {
                    continue;
                };
                let predicate = match p.polarity {
                    Polarity::Asserted => "holds",
                    Polarity::Denied => "denies",
                };
                push(role, owner.span, Some(&actor), Some(predicate), Some(quote));
            }
            for t in &graph.timeline {
                if !super::upstream::world_fact(t) {
                    continue;
                }
                let c = &t.candidate;
                push(
                    "relation",
                    c.span,
                    Some(&c.subject),
                    Some(&c.relation),
                    Some(&c.object),
                );
            }
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn measured_pronoun_hints_require_supported_attribution() {
        let text = "He left.";
        let mut graph = narrative_graph::analyze_document(text, &Default::default()).unwrap();
        graph.mentions.clear();
        graph.mentions.push(narrative_graph::CharacterMention {
            id: "robert".into(),
            kind: narrative_graph::MentionKind::Pronoun,
            span: [0, 2],
            confidence: Some(0.84),
        });
        let mut source = ContinuitySource {
            source: NarrativeEvidenceSource {
                extraction_id: "test".into(),
                sha256: String::new(),
                scenes: vec![],
            },
            passages: vec![],
            hints: vec![],
            model_input_bytes: 0,
            pair_limit: 0,
            omitted_scenes: 0,
            omitted_hints: 0,
            graph_runs: 0,
            graph_ms: 0.0,
            source_ms: 0.0,
        };
        for (confidence, expected) in [(0.84, 0), (0.85, 1), (0.86, 1)] {
            source.hints.clear();
            graph.mentions[0].confidence = Some(confidence);
            source.add_hints(&graph, 0, text, &[]).unwrap();
            assert_eq!(
                source
                    .hints
                    .iter()
                    .filter(|hint| hint.kind == "mention")
                    .count(),
                expected
            );
        }
    }
}
