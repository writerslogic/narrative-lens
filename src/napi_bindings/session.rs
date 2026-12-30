use crate::manuscript::{
    AnalysisRequest, Cancellation, ContinuityContextInput, Manuscript, ManuscriptEdit,
    ManuscriptSession, NarrativeDocumentEvidence, UpstreamScene,
};
use napi::{
    Env, ScopedTask,
    bindgen_prelude::{AsyncTask, Utf16String},
};
use napi_derive::napi;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::sync::{Arc, Mutex};

#[napi(js_name = "__ManuscriptSessionWorker")]
pub struct SessionWorker {
    session: Arc<Mutex<Option<ManuscriptSession>>>,
    active: Mutex<Cancellation>,
}

#[napi]
impl SessionWorker {
    #[napi(constructor)]
    pub fn new() -> Self {
        Self {
            session: Arc::default(),
            active: Mutex::default(),
        }
    }

    #[napi(skip_typescript)]
    pub fn cancel(&self) -> napi::Result<()> {
        self.active.lock().map_err(lock_error)?.cancel();
        Ok(())
    }

    #[napi(skip_typescript)]
    pub fn work(
        &self,
        kind: u32,
        expected: u32,
        payload: String,
        texts: Option<Vec<Utf16String>>,
    ) -> napi::Result<AsyncTask<SessionTask>> {
        let size = texts
            .iter()
            .flatten()
            .fold(payload.len(), |n, t| n.saturating_add(t.len()));
        if size > 128 * 1024 * 1024
            || texts
                .as_ref()
                .is_some_and(|v| kind != 0 || v.len() > 10_000)
        {
            return Err(super::reason("session input exceeds transport limit"));
        }
        let cancellation = Cancellation::default();
        *self.active.lock().map_err(lock_error)? = cancellation.clone();
        Ok(AsyncTask::new(SessionTask {
            kind,
            expected,
            payload,
            texts,
            cancellation,
            session: Arc::clone(&self.session),
        }))
    }
}

pub struct SessionTask {
    kind: u32,
    expected: u32,
    payload: String,
    texts: Option<Vec<Utf16String>>,
    cancellation: Cancellation,
    session: Arc<Mutex<Option<ManuscriptSession>>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct EvidenceInput {
    scene_id: String,
    text_revision: u32,
    narrative: Option<crate::manuscript::NarrativeGraphAnalysis>,
    narrative_utf16: Option<serde_json::Value>,
    readability: Option<crate::manuscript::BluePencilReadability>,
}

#[derive(Deserialize)]
#[serde(untagged, deny_unknown_fields)]
enum ContinuityInput {
    WithContext {
        evidence: NarrativeDocumentEvidence,
        contexts: Vec<ContinuityContextInput>,
    },
    Evidence(NarrativeDocumentEvidence),
}

fn parse<T: DeserializeOwned>(value: &str) -> napi::Result<T> {
    serde_json::from_str(value).map_err(|_| super::reason("invalid manuscript session input"))
}
fn encode(value: impl Serialize) -> napi::Result<String> {
    serde_json::to_string(&value).map_err(super::reason)
}
fn lock_error<T>(_: std::sync::PoisonError<T>) -> napi::Error {
    super::reason("manuscript session lock failed")
}

impl<'task> ScopedTask<'task> for SessionTask {
    type Output = String;
    type JsValue = String;

    fn compute(&mut self) -> napi::Result<String> {
        if self.kind == 0 {
            let mut manuscript: Manuscript = parse(&self.payload)?;
            if let Some(texts) = self.texts.take() {
                if texts.len() != manuscript.scenes.len()
                    || manuscript.scenes.iter().any(|s| !s.text.is_empty())
                {
                    return Err(super::reason("invalid manuscript scene transport"));
                }
                for (scene, text) in manuscript.scenes.iter_mut().zip(texts) {
                    scene.text = String::from_utf16(&text)
                        .map_err(|_| super::reason("invalid manuscript scene text"))?;
                }
            }
            let session = ManuscriptSession::new(manuscript).map_err(super::reason)?;
            let revision = session.revision();
            let mut current = self.session.lock().map_err(lock_error)?;
            if current.is_some() {
                return Err(super::reason("manuscript already submitted"));
            }
            *current = Some(session);
            return encode(revision);
        }
        let mut session = self
            .session
            .lock()
            .map_err(lock_error)?
            .take()
            .ok_or_else(|| super::reason("submit the manuscript before requesting analysis"))?;
        let result = self.execute(&mut session);
        *self.session.lock().map_err(lock_error)? = Some(session);
        result
    }

    fn resolve(&mut self, _: &'task Env, output: String) -> napi::Result<String> {
        Ok(output)
    }
}

impl SessionTask {
    fn execute(&self, session: &mut ManuscriptSession) -> napi::Result<String> {
        match self.kind {
            1 => encode(
                session
                    .update(self.expected, parse::<ManuscriptEdit>(&self.payload)?)
                    .map_err(super::reason)?,
            ),
            2 => encode(
                session
                    .step(
                        self.expected,
                        &parse::<AnalysisRequest>(&self.payload)?,
                        &self.cancellation,
                    )
                    .map_err(super::reason)?,
            ),
            3 => {
                let input: EvidenceInput = parse(&self.payload)?;
                let graph = match (input.narrative, input.narrative_utf16) {
                    (Some(_), Some(_)) => {
                        return Err(super::reason("supply one narrative evidence format"));
                    }
                    (None, Some(mut graph)) => {
                        let scene = session
                            .scene(&input.scene_id)
                            .ok_or_else(|| super::reason("unknown scene ID"))?;
                        if scene.version.text_revision != input.text_revision
                            || session.revision() != self.expected
                        {
                            return Err(super::reason("upstream source revision has changed"));
                        }
                        let index = crate::substrate::offsets::OffsetIndex::new(&scene.scene.text)
                            .map_err(super::reason)?;
                        adapt_graph(&mut graph, &index)?;
                        Some(super::decode_input(
                            graph,
                            "invalid Narrative Graph evidence",
                        )?)
                    }
                    (graph, None) => graph,
                };
                let upstream = UpstreamScene {
                    narrative: graph.map(Arc::new),
                    readability: input.readability,
                };
                encode(
                    session
                        .set_upstream(
                            self.expected,
                            &input.scene_id,
                            input.text_revision,
                            upstream,
                        )
                        .map_err(super::reason)?,
                )
            }
            4 => encode((session.revision(), session.findings().collect::<Vec<_>>())),
            5 => encode((session.revision(), session.report())),
            6 => {
                session.clear_cache();
                encode(())
            }
            7 => {
                let before = parse(&self.payload)?;
                let report = session
                    .report()
                    .ok_or_else(|| super::reason("current report is pending"))?;
                encode((
                    session.revision(),
                    crate::manuscript::try_compare_reports(&before, report)
                        .map_err(super::reason)?,
                ))
            }
            8 => encode(
                session
                    .editorial_review(self.expected, &parse(&self.payload)?)
                    .map_err(super::reason)?,
            ),
            9 => encode(
                session
                    .record_feedback(self.expected, parse(&self.payload)?)
                    .map_err(super::reason)?,
            ),
            10 => encode(session.feedback_snapshot()),
            11 => {
                session
                    .restore_feedback(self.expected, parse(&self.payload)?)
                    .map_err(super::reason)?;
                encode(())
            }
            12 => encode(
                session
                    .forget_feedback(self.expected, parse(&self.payload)?)
                    .map_err(super::reason)?,
            ),
            13 => encode(
                session
                    .scene_observations(self.expected, &parse::<String>(&self.payload)?)
                    .map_err(super::reason)?,
            ),
            14 => {
                if session.revision() != self.expected {
                    return Err(super::reason("manuscript revision has changed"));
                }
                let report = session
                    .report()
                    .ok_or_else(|| super::reason("current report is pending"))?;
                encode(
                    report
                        .reader_through(&parse::<String>(&self.payload)?)
                        .map_err(super::reason)?,
                )
            }
            15 => encode(
                session
                    .set_narrative_evidence(self.expected, parse(&self.payload)?)
                    .map_err(super::reason)?,
            ),
            16 => encode(
                session
                    .narrative_source_scenes(self.expected)
                    .map_err(super::reason)?,
            ),
            17 => encode(
                session
                    .continuity_source(self.expected, &self.cancellation)
                    .map_err(super::reason)?,
            ),
            18 => {
                let (evidence, contexts) = match parse(&self.payload)? {
                    ContinuityInput::WithContext { evidence, contexts } => (evidence, contexts),
                    ContinuityInput::Evidence(evidence) => (evidence, Vec::new()),
                };
                encode(
                    session
                        .set_continuity_evidence_with_contexts(
                            self.expected,
                            evidence,
                            contexts,
                            &self.cancellation,
                        )
                        .map_err(super::reason)?,
                )
            }
            19 => encode(session.continuity_solver_millis(self.expected)),
            21 => encode(session.decisions(self.expected).map_err(super::reason)?),
            22 => {
                #[derive(Deserialize)]
                #[serde(deny_unknown_fields)]
                struct PreviewInput {
                    edit: ManuscriptEdit,
                    evidence: Option<NarrativeDocumentEvidence>,
                }
                let input: PreviewInput = parse(&self.payload)?;
                encode(
                    session
                        .preview_with_evidence(
                            self.expected,
                            input.edit,
                            input.evidence,
                            &self.cancellation,
                        )
                        .map_err(super::reason)?,
                )
            }
            20 => {
                if session.revision() != self.expected {
                    return Err(super::reason("manuscript revision has changed"));
                }
                let scene = session
                    .scene(&parse::<String>(&self.payload)?)
                    .ok_or_else(|| super::reason("unknown scene ID"))?;
                #[derive(Serialize)]
                #[serde(rename_all = "camelCase")]
                struct Evidence<'a> {
                    text_revision: u32,
                    evidence_revision: u32,
                    propositions: &'a [narrative_graph::Proposition],
                    proposition_links: &'a [narrative_graph::PropositionLink],
                }
                encode(scene.upstream.map(|graph| Evidence {
                    text_revision: scene.version.text_revision,
                    evidence_revision: scene.version.evidence_revision,
                    propositions: &graph.propositions,
                    proposition_links: &graph.proposition_links,
                }))
            }
            _ => Err(super::reason("unknown manuscript session operation")),
        }
    }
}

fn adapt_graph(
    value: &mut serde_json::Value,
    offsets: &crate::substrate::offsets::OffsetIndex<'_>,
) -> napi::Result<()> {
    use serde_json::Value;
    match value {
        Value::Array(values) => {
            for value in values {
                adapt_graph(value, offsets)?;
            }
        }
        Value::Object(fields) => {
            for (from, to) in [
                ("calibratedConfidence", "calibrated_confidence"),
                ("endsState", "ends_state"),
                ("spokenSpans", "spoken_spans"),
                ("tagSpan", "tag_span"),
                ("objectSpan", "object_span"),
                ("valueSpan", "value_span"),
                ("propositionLinks", "proposition_links"),
            ] {
                if let Some(value) = fields.remove(from)
                    && fields.insert(to.into(), value).is_some()
                {
                    return Err(super::reason("ambiguous Narrative Graph field"));
                }
            }
            for (name, value) in fields {
                match name.as_str() {
                    "span" | "content" | "trigger" | "predicate" | "from" | "to" | "cue"
                    | "object_span" | "value_span" => adapt_graph_span(value, offsets)?,
                    "utterance" | "tag_span" if !value.is_null() => {
                        adapt_graph_span(value, offsets)?
                    }
                    "spans" | "spoken_spans" => {
                        let spans = value
                            .as_array_mut()
                            .ok_or_else(|| super::reason("invalid Narrative Graph span list"))?;
                        for span in spans {
                            adapt_graph_span(span, offsets)?;
                        }
                    }
                    _ => adapt_graph(value, offsets)?,
                }
            }
        }
        _ => {}
    }
    Ok(())
}

fn adapt_graph_span(
    value: &mut serde_json::Value,
    offsets: &crate::substrate::offsets::OffsetIndex<'_>,
) -> napi::Result<()> {
    let span = value
        .as_array_mut()
        .filter(|v| v.len() == 2)
        .ok_or_else(|| super::reason("expected two Narrative Graph offsets"))?;
    for endpoint in span {
        let byte = endpoint
            .as_u64()
            .and_then(|v| u32::try_from(v).ok())
            .and_then(|v| offsets.byte(v))
            .ok_or_else(|| super::reason("invalid Narrative Graph UTF-16 offset"))?;
        *endpoint = serde_json::Value::from(byte);
    }
    Ok(())
}
