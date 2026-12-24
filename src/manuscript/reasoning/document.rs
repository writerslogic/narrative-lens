use super::*;

pub(super) const MAX_RELATIONS: usize = 32_768;
const MAX_DOCUMENT_EVIDENCE_BYTES: usize = 16 * 1024 * 1024;

/// Assertion authority and attribution, independent of the proposition's participants.
#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum AssertionScope {
    AuthorConfirmed,
    Narrated {
        viewpoint: Option<String>,
    },
    Testimony {
        speaker: Option<String>,
        listener: Option<String>,
    },
    Believed {
        holder: String,
    },
    Known {
        holder: String,
    },
    Possible,
    Embedded,
}

impl AssertionScope {
    pub(super) fn validate(&self) -> Result<()> {
        match self {
            Self::Narrated { viewpoint } => viewpoint.iter().try_for_each(|v| validate_id(v)),
            Self::Testimony { speaker, listener } => speaker
                .iter()
                .chain(listener)
                .try_for_each(|v| validate_id(v)),
            Self::Believed { holder } | Self::Known { holder } => validate_id(holder),
            Self::AuthorConfirmed | Self::Possible | Self::Embedded => Ok(()),
        }
    }

    fn bytes(&self) -> usize {
        match self {
            Self::Narrated { viewpoint } => viewpoint.as_ref().map_or(0, String::capacity),
            Self::Testimony { speaker, listener } => {
                speaker.iter().chain(listener).map(String::capacity).sum()
            }
            Self::Believed { holder } | Self::Known { holder } => holder.capacity(),
            Self::AuthorConfirmed | Self::Possible | Self::Embedded => 0,
        }
    }
}

/// Typed assertion scope and optional state explicitly replaced at this passage.
#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StatementSemantics {
    pub scope: AssertionScope,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replaces: Option<NarrativeFact>,
}

impl StatementSemantics {
    pub(super) fn validate(
        &self,
        fact: &NarrativeFact,
        interval: Option<&StoryInterval>,
    ) -> Result<()> {
        self.scope.validate()?;
        if let AssertionScope::Narrated {
            viewpoint: Some(viewpoint),
        } = &self.scope
            && let Some(perspective) = interval.and_then(|t| t.perspective.as_ref())
            && perspective != viewpoint
        {
            return Err(invalid(
                "assertion viewpoint and story interval perspective disagree",
            ));
        }
        if let Some(before) = &self.replaces {
            before.validate()?;
            let physical = matches!(
                before.role,
                NarrativeRole::Presence | NarrativeRole::Custody
            ) && before.role == fact.role;
            if !state_role(before.role)
                || !state_role(fact.role)
                || before.actor != fact.actor
                || !physical && before.counterpart != fact.counterpart
                || state_key(before) == state_key(fact) && before.value == fact.value
            {
                return Err(invalid("invalid before and after states"));
            }
        }
        Ok(())
    }

    pub(super) fn bytes(&self) -> usize {
        self.scope.bytes() + self.replaces.as_ref().map_or(0, NarrativeFact::heap_bytes)
    }
}

pub(super) fn state_role(role: NarrativeRole) -> bool {
    matches!(
        role,
        NarrativeRole::Truth
            | NarrativeRole::Assertion
            | NarrativeRole::Relationship
            | NarrativeRole::Presence
            | NarrativeRole::Custody
            | NarrativeRole::Access
    )
}

pub(super) type FactKey<'a> = (NarrativeRole, &'a str, Option<&'a str>, Option<&'a str>);

pub(super) fn state_key(fact: &NarrativeFact) -> FactKey<'_> {
    let role = if fact.role == NarrativeRole::Truth {
        NarrativeRole::Assertion
    } else {
        fact.role
    };
    let (a, b) = (fact.actor.as_deref(), fact.counterpart.as_deref());
    let (a, b) = if role == NarrativeRole::Relationship {
        inference::pair(a, b)
    } else {
        (a, b)
    };
    (role, &fact.thread, a, b)
}

/// One scene in the exact text submitted for document extraction.
#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NarrativeSourceScene {
    pub scene_id: String,
    /// Required for retained-session submission. Fresh analysis uses the document digest.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text_revision: Option<u32>,
}

/// Identifies an extraction and maps its document text to manuscript scenes.
#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NarrativeEvidenceSource {
    pub extraction_id: String,
    /// Lowercase SHA-256 of the scene texts joined with two LF bytes.
    pub sha256: String,
    pub scenes: Vec<NarrativeSourceScene>,
}

impl NarrativeEvidenceSource {
    pub(super) fn validate<'a>(&self, ids: impl Iterator<Item = &'a str>) -> Result<()> {
        validate_id(&self.extraction_id)?;
        if self.sha256.len() != 64
            || !self
                .sha256
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            || !self.scenes.iter().map(|s| s.scene_id.as_str()).eq(ids)
        {
            return Err(invalid(
                "narrative source map does not match manuscript scene order",
            ));
        }
        Ok(())
    }

    pub(in crate::manuscript) fn text_digest(m: &Manuscript) -> String {
        let mut digest = Sha256::new();
        for (i, scene) in m.scenes.iter().enumerate() {
            if i != 0 {
                digest.update(b"\n\n");
            }
            digest.update(scene.text.as_bytes());
        }
        let mut encoded = String::with_capacity(64);
        for byte in digest.finalize() {
            use std::fmt::Write;
            write!(encoded, "{byte:02x}").expect("writing to a String");
        }
        encoded
    }

    pub(in crate::manuscript) fn validate_text(&self, m: &Manuscript) -> Result<()> {
        if Self::text_digest(m) != self.sha256 {
            return Err(invalid(
                "narrative extraction digest does not match document text",
            ));
        }
        Ok(())
    }
}

/// A typed proposition anchored in document-relative half-open UTF-8 byte offsets.
#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NarrativeStatement {
    pub id: String,
    pub span: [usize; 2],
    #[serde(default)]
    pub trigger: Option<[usize; 2]>,
    pub fact: NarrativeFact,
    pub semantics: StatementSemantics,
    #[serde(default)]
    pub interval: Option<StoryInterval>,
    #[serde(default)]
    pub premises: Vec<NarrativePremise>,
}

/// A relation supplied by extraction or annotation, with directed occurrence IDs.
#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NarrativeRelationKind {
    Before,
    Overlap,
    Cause,
    Enables,
    Prevents,
    Prerequisite,
    Condition,
    Content,
    Purpose,
    /// The state at `from` is stated to hold during the occurrence at `to`.
    During,
    /// The source span has mutually exclusive readings. Connected choices form one group.
    Alternative,
    /// An inferred correspondence between a state and the target's single state requirement.
    Correspondence,
    /// Two named placements or custodians are mutually exclusive for the same referent.
    Exclusive,
}

/// A typed relation and the source text that licenses it.
#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NarrativeRelationInput {
    pub id: String,
    pub kind: NarrativeRelationKind,
    pub from: String,
    pub to: String,
    pub cue: [usize; 2],
}

/// One coherent extraction over the manuscript. Scene-local Graph inputs use UpstreamScene.
#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NarrativeDocumentEvidence {
    pub source: NarrativeEvidenceSource,
    pub statements: Vec<NarrativeStatement>,
    pub relations: Vec<NarrativeRelationInput>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct ContinuityContextInput {
    pub(crate) relation_id: String,
    pub(crate) span: [usize; 2],
}

pub(super) type RelationContexts = BTreeMap<String, Vec<Evidence>>;

/// Mapped relation whose endpoints index the report's observation table.
#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NarrativeRelation {
    pub id: String,
    pub kind: NarrativeRelationKind,
    pub from: u32,
    pub to: u32,
    pub cue: Evidence,
}

impl NarrativeRelation {
    pub(super) fn bytes(&self) -> usize {
        size_of::<Self>() + self.id.capacity() + finding::evidence_heap_bytes(&self.cue)
    }
}

/// One sufficient source set. Each member is required. Indices address the report's source tables.
#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct NarrativeProof {
    pub observations: Vec<u32>,
    pub relations: Vec<u32>,
}

impl NarrativeProof {
    pub(super) fn bytes(&self) -> usize {
        size_of::<Self>()
            + (self.observations.capacity() + self.relations.capacity()) * size_of::<u32>()
    }
}

#[derive(Debug)]
pub(crate) struct ProjectedDocument {
    pub(crate) source: NarrativeEvidenceSource,
    pub(super) observations: Annotations,
    pub(super) relations: Vec<(String, String, NarrativeRelation)>,
    pub(super) contexts: RelationContexts,
    pub(crate) bytes: usize,
}

#[derive(Clone, Copy, Default)]
pub(in crate::manuscript) struct DocumentProjections<'a> {
    pub(in crate::manuscript) supplied: Option<&'a ProjectedDocument>,
    pub(in crate::manuscript) continuity: Option<&'a ProjectedDocument>,
}

impl ProjectedDocument {
    pub(crate) fn scene_observations(&self, scene_id: &str) -> &[Arc<NarrativeObservation>] {
        self.observations
            .get(scene_id)
            .map_or(&[][..], Vec::as_slice)
    }
}

struct Segment<'a> {
    scene: &'a Scene,
    start: usize,
    offsets: Option<OffsetIndex<'a>>,
}

impl<'a> Segment<'a> {
    fn range(&mut self, [start, end]: [usize; 2]) -> Result<[usize; 2]> {
        let end = end.saturating_sub(self.start);
        let start = start.saturating_sub(self.start);
        if start >= end
            || end - start > MAX_QUOTE
            || self
                .scene
                .text
                .get(start..end)
                .is_none_or(|s| s.trim().is_empty())
        {
            return Err(invalid(
                "narrative span must resolve to one scene on UTF-8 boundaries",
            ));
        }
        Ok([start, end])
    }

    fn lower(&mut self, document: &str, span: [usize; 2]) -> Result<Evidence> {
        let span = self.range(span)?;
        if self.offsets.is_none() {
            self.offsets = Some(OffsetIndex::new(&self.scene.text)?);
        }
        Ok(evidence(
            document,
            self.scene,
            self.offsets.as_ref().expect("initialized offsets"),
            span,
        ))
    }
}

fn invalid(message: &str) -> Error {
    Error::InvalidInput(message.into())
}

pub(crate) fn prepare_document(
    m: &Manuscript,
    input: NarrativeDocumentEvidence,
) -> Result<ProjectedDocument> {
    prepare_projection(m, input, "document", Vec::new())
}

pub(in crate::manuscript) fn prepare_projection(
    m: &Manuscript,
    mut input: NarrativeDocumentEvidence,
    namespace: &str,
    contexts: Vec<ContinuityContextInput>,
) -> Result<ProjectedDocument> {
    input
        .source
        .validate(m.scenes.iter().map(|s| s.id.as_str()))?;
    if input.statements.len() > MAX_OBSERVATIONS
        || input.relations.len() > MAX_RELATIONS
        || contexts.len() > 256
    {
        return Err(invalid(
            "too many document narrative statements or relations",
        ));
    }
    input.source.validate_text(m)?;
    let mut cursor = 0;
    let mut segments: Vec<_> = m
        .scenes
        .iter()
        .enumerate()
        .map(|(i, scene)| {
            if i != 0 {
                cursor += 2;
            }
            let start = cursor;
            cursor += scene.text.len();
            Segment {
                scene,
                start,
                offsets: None,
            }
        })
        .collect();
    // The report identifies the extraction; the session validates and owns text revisions.
    for s in &mut input.source.scenes {
        s.text_revision = None;
    }
    let mut out = ProjectedDocument {
        bytes: size_of::<ProjectedDocument>()
            + input
                .source
                .scenes
                .iter()
                .map(|s| size_of::<NarrativeSourceScene>() + s.scene_id.len())
                .sum::<usize>()
            + input.source.extraction_id.capacity()
            + input.source.sha256.capacity(),
        source: input.source,
        observations: BTreeMap::new(),
        relations: Vec::new(),
        contexts: BTreeMap::new(),
    };
    let mut lower = |span: [usize; 2]| {
        let i = segments.partition_point(|s| s.start <= span[0]);
        let segment = i
            .checked_sub(1)
            .and_then(|i| segments.get_mut(i))
            .ok_or_else(|| invalid("narrative span lies outside the source map"))?;
        segment.lower(&m.document_id, span)
    };
    let mut ids = BTreeMap::new();
    for row in input.statements {
        validate_id(&row.id)?;
        if ids.insert(row.id.clone(), row.span).is_some()
            || row.premises.len() > MAX_PREMISES
            || row.premises.iter().collect::<BTreeSet<_>>().len() != row.premises.len()
        {
            return Err(invalid(
                "duplicate document statement ID or invalid premises",
            ));
        }
        row.fact.validate()?;
        row.semantics.validate(&row.fact, row.interval.as_ref())?;
        for p in &row.premises {
            p.fact.validate()?;
        }
        if let Some(t) = &row.interval {
            t.validate()?;
        }
        let source = lower(row.span)?;
        let trigger = row
            .trigger
            .map(|t| {
                if t[0] < row.span[0] || t[1] > row.span[1] {
                    return Err(invalid("narrative trigger must lie within its statement"));
                }
                Ok(lower(t)?.range)
            })
            .transpose()?;
        let observation = NarrativeObservation {
            id: format!("{namespace}/{}", row.id),
            origin: ObservationOrigin::Document,
            reader_visible: !matches!(row.semantics.scope, AssertionScope::AuthorConfirmed),
            semantics: Some(Box::new(row.semantics)),
            trigger,
            source,
            fact: row.fact,
            interval: row.interval,
            premises: row.premises,
        };
        out.bytes += observation.heap_bytes() + 128;
        if out.bytes > MAX_DOCUMENT_EVIDENCE_BYTES {
            return Err(invalid(
                "document narrative evidence exceeds its retained-byte limit",
            ));
        }
        out.observations
            .entry(observation.source.scene_id.clone())
            .or_default()
            .push(Arc::new(observation));
    }
    let mut relations = BTreeSet::new();
    for row in input.relations {
        validate_id(&row.id)?;
        if !relations.insert(row.id.clone())
            || row.from == row.to
            || !ids.contains_key(&row.from)
            || !ids.contains_key(&row.to)
        {
            return Err(invalid(
                "duplicate relation ID or invalid relation endpoints",
            ));
        }
        if row.kind == NarrativeRelationKind::Alternative {
            let span = ids[&row.from];
            if span != ids[&row.to] || row.cue[0] < span[0] || row.cue[1] > span[1] {
                return Err(invalid(
                    "alternative readings must share their exact source span",
                ));
            }
        }
        let mut cue = lower(row.cue)?;
        cue.role = EvidenceRole::Context;
        let relation = NarrativeRelation {
            id: row.id,
            kind: row.kind,
            from: 0,
            to: 0,
            cue,
        };
        let (from, to) = (
            format!("{namespace}/{}", row.from),
            format!("{namespace}/{}", row.to),
        );
        out.bytes += relation.bytes() + from.capacity() + to.capacity() + 128;
        if out.bytes > MAX_DOCUMENT_EVIDENCE_BYTES {
            return Err(invalid(
                "document narrative evidence exceeds its retained-byte limit",
            ));
        }
        out.relations.push((from, to, relation));
    }
    out.relations.sort_unstable_by(|a, b| a.2.id.cmp(&b.2.id));
    for row in contexts {
        if !relations.contains(&row.relation_id) {
            return Err(invalid(
                "narrative context must refer to a supplied relation",
            ));
        }
        let mut cue = lower(row.span)?;
        cue.role = EvidenceRole::Context;
        let related = out.contexts.entry(row.relation_id).or_default();
        if related.len() == 2 || related.contains(&cue) {
            return Err(invalid(
                "narrative relation context limit exceeded or duplicated",
            ));
        }
        out.bytes += finding::evidence_heap_bytes(&cue) + size_of::<Evidence>() + 128;
        if out.bytes > MAX_DOCUMENT_EVIDENCE_BYTES {
            return Err(invalid(
                "document narrative evidence exceeds its retained-byte limit",
            ));
        }
        related.push(cue);
    }
    Ok(out)
}
