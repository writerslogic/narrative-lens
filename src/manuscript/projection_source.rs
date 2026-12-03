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
    pub(super) fn add_hints(&mut self, graph: &NarrativeGraphAnalysis, offset: usize, text: &str) {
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
        for line in &graph.dialogue.lines {
            for &range in &line.spoken_spans {
                push(
                    "speech",
                    range,
                    line.speaker.as_deref(),
                    None,
                    line.listener.as_deref(),
                );
            }
        }
        for m in &graph.mentions {
            push("mention", m.span, Some(&m.id), None, None);
        }
        use narrative_graph::{EventKind, KnowledgeKind};
        for k in &graph.knowledge {
            let predicate = match k.kind {
                KnowledgeKind::Known => "known",
                KnowledgeKind::Learned => "learned",
                KnowledgeKind::Told => "told",
            };
            push(
                "knowledge",
                k.span,
                Some(&k.actor),
                Some(predicate),
                k.topic.as_deref(),
            );
        }
        for e in &graph.events {
            let predicate = match e.kind {
                EventKind::Duel => "duel",
                EventKind::Proposal => "proposal",
                EventKind::Journey => "journey",
                EventKind::Death => "death",
            };
            push(
                "event",
                e.span,
                Some(&e.actor),
                Some(predicate),
                e.location.as_deref(),
            );
        }
        for t in &graph.timeline {
            let c = &t.candidate;
            push(
                "relation",
                c.span,
                Some(&c.subject),
                Some(&c.relation),
                Some(&c.object),
            );
        }
    }
}
