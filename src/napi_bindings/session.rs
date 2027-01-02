use crate::manuscript::{
    AnalysisRequest, Cancellation, ContinuityContextInput, EvidenceSource, Manuscript,
    ManuscriptEdit, ManuscriptSession, NarrativeDocumentEvidence, UpstreamChange, UpstreamPatch,
    UpstreamScene,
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
    hosted: bool,
}

#[napi]
impl SessionWorker {
    #[napi(constructor)]
    pub fn new(hosted: Option<bool>) -> Self {
        Self {
            hosted: hosted.unwrap_or_default(),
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
            hosted: self.hosted,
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
    hosted: bool,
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

/// An omitted field keeps the scene's input and `null` withdraws it.
#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct EvidencePatch {
    scene_id: String,
    text_revision: u32,
    #[serde(default, deserialize_with = "present")]
    narrative: Option<Option<crate::manuscript::NarrativeGraphAnalysis>>,
    #[serde(default, deserialize_with = "present")]
    narrative_utf16: Option<Option<serde_json::Value>>,
    #[serde(default, deserialize_with = "present")]
    readability: Option<Option<crate::manuscript::BluePencilReadability>>,
    #[serde(default, deserialize_with = "present")]
    measurements: Option<Option<Arc<crate::manuscript::SceneMeasurements>>>,
    /// Gap offsets use the units of the evidence beside them.
    narrative_source: Option<EvidenceSource>,
    readability_source: Option<EvidenceSource>,
}

fn present<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(
    input: D,
) -> Result<Option<Option<T>>, D::Error> {
    Option::deserialize(input).map(Some)
}

fn change<T>(field: Option<Option<T>>) -> UpstreamChange<T> {
    match field {
        None => UpstreamChange::Keep,
        Some(None) => UpstreamChange::Clear,
        Some(Some(value)) => UpstreamChange::Set(value),
    }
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
            let session = if self.hosted {
                ManuscriptSession::hosted(manuscript)
            } else {
                ManuscriptSession::new(manuscript)
            }
            .map_err(super::reason)?;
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
    /// Reads Graph evidence whose offsets count UTF-16 units of the scene's current text, and
    /// converts the gaps of its source.
    fn decode_graph(
        &self,
        session: &ManuscriptSession,
        scene_id: &str,
        text_revision: u32,
        mut graph: serde_json::Value,
        source: Option<&mut EvidenceSource>,
    ) -> napi::Result<crate::manuscript::NarrativeGraphAnalysis> {
        let scene = session
            .scene(scene_id)
            .ok_or_else(|| super::reason("unknown scene ID"))?;
        if scene.version.text_revision != text_revision || session.revision() != self.expected {
            return Err(super::reason("upstream source revision has changed"));
        }
        let index = crate::substrate::offsets::OffsetIndex::new(&scene.scene.text)
            .map_err(super::reason)?;
        adapt_graph(&mut graph, &index)?;
        for offset in source
            .into_iter()
            .flat_map(|s| &mut s.gaps)
            .flat_map(|gap| &mut gap.span)
        {
            *offset = u32::try_from(*offset)
                .ok()
                .and_then(|at| index.byte(at))
                .ok_or_else(|| super::reason("invalid upstream coverage gaps"))?;
        }
        super::decode_input(graph, "invalid Narrative Graph evidence")
    }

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
                    (None, Some(graph)) => Some(self.decode_graph(
                        session,
                        &input.scene_id,
                        input.text_revision,
                        graph,
                        None,
                    )?),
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
            23 => {
                let mut input: EvidencePatch = parse(&self.payload)?;
                let narrative = match (input.narrative, input.narrative_utf16) {
                    (Some(_), Some(_)) => {
                        return Err(super::reason("supply one narrative evidence format"));
                    }
                    (None, Some(Some(graph))) => Some(Some(self.decode_graph(
                        session,
                        &input.scene_id,
                        input.text_revision,
                        graph,
                        input.narrative_source.as_mut(),
                    )?)),
                    (None, Some(None)) => Some(None),
                    (graph, None) => graph,
                };
                let patch = UpstreamPatch {
                    narrative: change(narrative.map(|graph| graph.map(Arc::new))),
                    narrative_source: input.narrative_source,
                    readability: change(input.readability),
                    measurements: change(input.measurements),
                    readability_source: input.readability_source,
                };
                encode(
                    session
                        .patch_upstream(self.expected, &input.scene_id, input.text_revision, patch)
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
            25 => {
                use serde_json::json;
                let r = session
                    .input_request(self.expected, &parse::<String>(&self.payload)?)
                    .map_err(super::reason)?;
                let grammar=r.grammar.map(|g|{
                    let s=g.selection;
                    let mut request=json!({"limit":g.limit,"selection":{
                        "repetition":s.repetition,"spelling":s.spelling,"whitespace":s.whitespace,
                        "common_typos_only":s.common_typos_only,"dictionary":s.dictionary,
                    }});
                    if let Some(words)=g.parse {
                        request["parse"] = serde_json::Value::Array(words.into_iter().map(|w|json!({
                            "span":w.span,"upos":w.upos,"head":w.head,"deprel":w.deprel,"pron_type":w.pron_type
                        })).collect());
                    }
                    request
                });
                encode(
                    json!({"textRevision":r.text_revision,"narrativeSource":r.narrative_source,
                    "readabilitySource":r.readability_source,"measurements":r.measurements,"grammar":grammar}),
                )
            }
            24 => encode(
                session
                    .scene_inputs(self.expected, &parse::<String>(&self.payload)?)
                    .map_err(super::reason)?,
            ),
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
        // The pinned NapiDocumentAnalysis uses numeric pairs only for UTF-16 ranges.
        // A voice can contain several such pairs. Possession endpoints are character IDs.
        Value::Array(values)
            if matches!(values.as_slice(), [Value::Number(_), Value::Number(_)]) =>
        {
            for endpoint in values {
                let byte = endpoint
                    .as_u64()
                    .and_then(|v| u32::try_from(v).ok())
                    .and_then(|at| offsets.byte(at))
                    .ok_or_else(|| super::reason("invalid Narrative Graph UTF-16 offset"))?;
                *endpoint = Value::from(byte);
            }
        }
        Value::Array(values) => {
            for value in values {
                adapt_graph(value, offsets)?;
            }
        }
        Value::Object(fields) => {
            for (from, to) in [
                ("actCue", "act_cue"),
                ("calibratedConfidence", "calibrated_confidence"),
                ("listenerConfidence", "listener_confidence"),
                ("possibleSpeakers", "possible_speakers"),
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
            for value in fields.values_mut() {
                adapt_graph(value, offsets)?;
            }
        }
        _ => {}
    }
    Ok(())
}
