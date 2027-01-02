use narrative_graph::{
    CastReader, Context, DocumentAnalysis, Gender, IdentityEvidence, LinkBasis, MentionKind,
    Options, PronounObservation, PronounShape, prose::normalize_name,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};

use super::author_knowledge::AuthorSource;
use super::entity::graph_entity_id;
use crate::{
    Error, Result,
    manuscript::{
        Evidence, Manuscript, TextRange,
        author_source::validate_sources,
        config::{validate_id, validate_name},
    },
    substrate::{offsets::OffsetIndex, utils::AnalysisAvailability},
};

pub const MAX_COREFERENCE_MENTIONS: usize = 10_000;
pub const MAX_COREFERENCE_CHAIN_DEPTH: u8 = 16;
pub const MAX_AUTHOR_COREFERENCE_BYTES: usize = 4 * 1024 * 1024;

fn cast_reader<'a>(characters: &[&'a str]) -> narrative_graph::Result<CastReader<'a>> {
    use crate::substrate::given_names::{GivenNameGender, given_name_gender};

    CastReader::with_given_names(characters, |first| match given_name_gender(first) {
        Some(GivenNameGender::Male) => Some(Gender::Masculine),
        Some(GivenNameGender::Female) => Some(Gender::Feminine),
        Some(GivenNameGender::Unisex) | None => None,
    })
}

#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CoreferenceBasis {
    LiteralName,
    /// Antecedent selected by Narrative Graph's document reader.
    Reader,
    UniquePrecedingCandidate,
    AdjacentReflexive,
    BoundedCataphora,
    QuoteLocalNamedCandidate,
    PronounChain,
    /// Antecedent chosen by the narrative multi-task model.
    NarrativeModel,
}

#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Mention {
    pub text: String,
    pub resolved_to: Option<String>,
    pub start: usize,
    pub is_pronoun: bool,
    pub confidence: f64,
    #[serde(default)]
    pub range: Option<TextRange>,
    #[serde(default)]
    pub resolution_basis: Option<CoreferenceBasis>,
    #[serde(default)]
    pub antecedent_start: Option<usize>,
}

fn sorted_counts<S: serde::Serializer>(
    counts: &HashMap<String, usize>,
    serializer: S,
) -> std::result::Result<S::Ok, S::Error> {
    counts
        .iter()
        .collect::<BTreeMap<_, _>>()
        .serialize(serializer)
}
#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CorefResult {
    pub mentions: Vec<Mention>,
    #[serde(serialize_with = "sorted_counts")]
    pub character_mentions: HashMap<String, usize>,
    #[serde(default)]
    pub availability: AnalysisAvailability,
    #[serde(default)]
    pub diagnostics: Vec<String>,
    #[serde(default)]
    pub pronoun_count: usize,
    #[serde(default)]
    pub resolved_pronoun_count: usize,
    #[serde(default)]
    pub resolution_coverage: Option<f64>,
    /// The verified narrative model that produced the mentions, when one did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_identity: Option<crate::onnx::model::ModelIdentity>,
}

fn validate_inputs(scenes: &[&str], characters: &[&str]) -> Result<()> {
    if scenes.len() > 10_000 || characters.len() > 256 {
        return Err(Error::InvalidInput(
            "coreference exceeds scene/cast limits".into(),
        ));
    }
    let mut bytes = 0usize;
    for scene in scenes {
        bytes = bytes
            .checked_add(scene.len())
            .filter(|n| *n <= 64 * 1024 * 1024)
            .ok_or_else(|| Error::InvalidInput("coreference source exceeds 64 MiB".into()))?;
        if scene.len() > 16 * 1024 * 1024 {
            return Err(Error::InvalidInput(
                "coreference scene exceeds 16 MiB".into(),
            ));
        }
    }
    let mut names = BTreeSet::new();
    for character in characters {
        validate_name(character)?;
        if !names.insert(character.to_lowercase()) {
            return Err(Error::InvalidInput(
                "coreference cast names must be unique ignoring case".into(),
            ));
        }
    }
    Ok(())
}

fn cast_hints<'a>(
    characters: &[&str],
    labels: &'a HashMap<String, String>,
) -> Result<BTreeMap<&'a str, PronounShape>> {
    let mut hints = BTreeMap::new();
    for (name, label) in labels {
        let shape = match (characters.contains(&name.as_str()), label.as_str()) {
            (true, "male") => PronounShape::Masculine,
            (true, "female") => PronounShape::Feminine,
            (true, "neutral") => PronounShape::Plural,
            (true, "unknown") => continue,
            _ => {
                return Err(Error::InvalidInput(
                    "coreference gender hints require known names and supported labels".into(),
                ));
            }
        };
        hints.insert(name.as_str(), shape);
    }
    Ok(hints)
}

fn stamp_ranges(text: &str, mentions: &mut [Mention]) -> Result<()> {
    let offsets = OffsetIndex::new(text)?;
    let boundary = |byte: usize| {
        offsets.utf16(byte).ok_or_else(|| {
            Error::InvalidInput("coreference range is not a character boundary".into())
        })
    };
    for mention in mentions {
        let end = mention
            .start
            .checked_add(mention.text.len())
            .ok_or_else(|| Error::InvalidInput("coreference range overflow".into()))?;
        if text.get(mention.start..end) != Some(mention.text.as_str()) {
            return Err(Error::InvalidInput(
                "coreference mention differs from original source".into(),
            ));
        }
        mention.range = Some(TextRange {
            byte_start: mention.start,
            byte_end: end,
            utf16_start: boundary(mention.start)?,
            utf16_end: boundary(end)?,
        });
    }
    Ok(())
}

fn finish_mentions(
    text: &str,
    characters: &[&str],
    mut mentions: Vec<Mention>,
    diagnostics: Vec<String>,
    model_identity: Option<crate::onnx::model::ModelIdentity>,
) -> Result<CorefResult> {
    mentions.sort_by_key(|mention| mention.start);
    stamp_ranges(text, &mut mentions)?;
    let mut character_mentions: HashMap<String, usize> =
        characters.iter().map(|&name| (name.into(), 0)).collect();
    let mut pronoun_count = 0;
    let mut resolved_pronoun_count = 0;
    for mention in &mentions {
        pronoun_count += usize::from(mention.is_pronoun);
        if let Some(character) = &mention.resolved_to {
            *character_mentions.entry(character.clone()).or_insert(0) += 1;
            resolved_pronoun_count += usize::from(mention.is_pronoun);
        }
    }
    Ok(CorefResult {
        mentions,
        character_mentions,
        availability: AnalysisAvailability::Partial,
        diagnostics,
        pronoun_count,
        resolved_pronoun_count,
        resolution_coverage: crate::substrate::utils::count_ratio(
            resolved_pronoun_count,
            pronoun_count,
        ),
        model_identity,
    })
}

fn pronoun_mention(
    text: &str,
    link: &PronounObservation,
    resolved: Option<&str>,
) -> Result<Mention> {
    let valid = |[a, b]: [usize; 2]| a < b && text.get(a..b).is_some();
    if !valid(link.span)
        || link.antecedent.is_some_and(|span| !valid(span))
        || link.confidence.is_some_and(|p| !(0.0..=1.0).contains(&p))
        || link.depth > MAX_COREFERENCE_CHAIN_DEPTH
    {
        return Err(Error::InvalidInput("invalid Graph pronoun evidence".into()));
    }
    let basis = match link.basis {
        LinkBasis::Reader => Some(CoreferenceBasis::Reader),
        LinkBasis::AdjacentReflexive => Some(CoreferenceBasis::AdjacentReflexive),
        LinkBasis::UniqueName => Some(CoreferenceBasis::UniquePrecedingCandidate),
        LinkBasis::QuotedName => Some(CoreferenceBasis::QuoteLocalNamedCandidate),
        LinkBasis::ForwardReference => Some(CoreferenceBasis::BoundedCataphora),
        LinkBasis::PreviousPronoun => Some(CoreferenceBasis::PronounChain),
        LinkBasis::Disputed | LinkBasis::Unresolved => None,
    };
    let resolved = resolved.filter(|_| basis.is_some());
    let [start, end] = link.span;
    Ok(Mention {
        text: text[start..end].into(),
        resolved_to: resolved.map(str::to_owned),
        start,
        is_pronoun: true,
        confidence: resolved.and(link.confidence).map_or(0.0, f64::from),
        range: None,
        resolution_basis: resolved.and(basis),
        antecedent_start: resolved.and(link.antecedent).map(|span| span[0]),
    })
}

fn graph_coreference<'a>(
    text: &str,
    characters: &[&'a str],
    mut literals: Option<CastReader<'a>>,
    document: &DocumentAnalysis,
    identities: Option<&IdentityEvidence>,
    mut diagnostics: Vec<String>,
) -> Result<CorefResult> {
    let key = |name: &str| graph_entity_id(name.trim_end_matches('.')).to_uppercase();
    let mut cast = HashMap::new();
    for &name in characters {
        cast.entry(key(name))
            .and_modify(|owner| *owner = None)
            .or_insert(Some(name));
    }
    let owner = |id: &str| cast.get(&key(id)).copied().flatten();
    let mut aligned = HashMap::new();
    let mut mentions = Vec::new();
    let mut truncated = identities.is_some_and(|read| read.truncated);
    for mention in &document.mentions {
        let is_pronoun = mention.kind == MentionKind::Pronoun;
        if mention.kind != MentionKind::Name && (!is_pronoun || identities.is_some()) {
            continue;
        }
        let [mut start, mut end] = mention.span;
        let mut resolved = owner(&mention.id);
        if !is_pronoun && resolved.is_none() && text[start..end].contains(char::is_whitespace) {
            // Graph can include an initial in the observed name. Only align a unique
            // literal cast spelling inside that already identified range.
            let reader = match &literals {
                Some(existing) => existing,
                None => literals.insert(cast_reader(characters)?),
            };
            let found = reader.read(&text[start..end], &BTreeMap::new(), &Context::default())?;
            if let [name] = found.names.as_slice() {
                end = start + name.span[1];
                start += name.span[0];
                resolved = name.name.and_then(owner);
                aligned.insert(mention.id.as_str(), resolved);
            }
        }
        if !is_pronoun && resolved.is_none() {
            continue;
        }
        if mentions.len() == MAX_COREFERENCE_MENTIONS {
            truncated = true;
            break;
        }
        if let Some(name) = resolved
            && name.ends_with('.')
            && text.get(start..start + name.len()) == Some(name)
        {
            end = start + name.len();
        }
        let surface = &text[start..end];
        let literal = !is_pronoun && owner(surface) == resolved;
        mentions.push(Mention {
            text: surface.into(),
            resolved_to: resolved.map(str::to_owned),
            start,
            is_pronoun,
            confidence: if literal {
                0.95
            } else {
                mention.confidence.map_or(0.0, f64::from)
            },
            range: None,
            resolution_basis: resolved.map(|_| {
                if literal {
                    CoreferenceBasis::LiteralName
                } else {
                    CoreferenceBasis::Reader
                }
            }),
            antecedent_start: None,
        });
    }
    if let Some(evidence) = identities {
        for link in &evidence.pronouns {
            if mentions.len() == MAX_COREFERENCE_MENTIONS {
                truncated = true;
                break;
            }
            let resolved = link
                .character
                .as_deref()
                .and_then(|id| owner(id).or_else(|| aligned.get(id).copied().flatten()))
                .filter(|_| link.shape != PronounShape::Plural);
            mentions.push(pronoun_mention(text, link, resolved)?);
        }
    } else {
        diagnostics.push("The document contains resolved mentions only. Unresolved pronouns and antecedent links are unavailable.".into());
    }
    if truncated {
        diagnostics.push(format!(
            "coreference_truncated: mention candidates capped at {MAX_COREFERENCE_MENTIONS}"
        ));
    }
    let mut result = finish_mentions(text, characters, mentions, diagnostics, None)?;
    if identities.is_none() || truncated {
        result.resolution_coverage = None;
    }
    Ok(result)
}

fn model_or(
    text: &str,
    characters: &[&str],
    fallback: impl FnOnce(Vec<String>) -> Result<CorefResult>,
) -> Result<CorefResult> {
    match super::narrative::analyze(text, &[]) {
        Ok(analysis) => model_coreference(text, characters, analysis),
        Err(failure) if failure.kind == crate::onnx::checked::FailureKind::Unavailable => {
            fallback(Vec::new())
        }
        Err(failure) => fallback(vec![format!("model_fallback:{}", failure.code)]),
    }
}

pub struct CoreferenceResolver;
impl Default for CoreferenceResolver {
    fn default() -> Self {
        Self::new()
    }
}
impl CoreferenceResolver {
    pub fn new() -> Self {
        Self
    }
    pub fn build_character_gender_map_checked(
        &self,
        scenes: &[&str],
        characters: &[&str],
    ) -> Result<HashMap<String, String>> {
        validate_inputs(scenes, characters)?;
        let agreement = cast_reader(characters)?
            .agreement(scenes, &Context::default())
            .map_err(|error| match error {
                narrative_graph::NarrativeGraphError::InvalidReadLimits => {
                    Error::InvalidInput(format!(
                        "coreference_truncated: agreement requires at most {MAX_COREFERENCE_MENTIONS} mention candidates per scene"
                    ))
                }
                other => other.into(),
            })?;
        Ok(agreement
            .into_iter()
            .map(|(name, shape)| {
                let label = match shape {
                    Some(PronounShape::Masculine) => "male",
                    Some(PronounShape::Feminine) => "female",
                    Some(PronounShape::Plural) | None => "unknown",
                };
                (name.to_owned(), label.to_owned())
            })
            .collect())
    }
    /// Co-occurrence hints are heuristic pronoun categories, not verified gender.
    #[deprecated(
        since = "0.4.0",
        note = "returns an empty map on invalid input; use build_character_gender_map_checked"
    )]
    pub fn build_character_gender_map(
        &self,
        scenes: &[&str],
        characters: &[&str],
    ) -> HashMap<String, String> {
        self.build_character_gender_map_checked(scenes, characters)
            .unwrap_or_default()
    }
    pub fn resolve(
        &self,
        text: &str,
        characters: &[&str],
        gender_map: Option<&HashMap<String, String>>,
    ) -> CorefResult {
        self.resolve_checked(text, characters, gender_map)
            .unwrap_or_else(|error| CorefResult {
                mentions: Vec::new(),
                character_mentions: HashMap::new(),
                availability: AnalysisAvailability::Unavailable,
                diagnostics: vec![error.to_string()],
                pronoun_count: 0,
                resolved_pronoun_count: 0,
                resolution_coverage: None,
                model_identity: None,
            })
    }
    /// Use an existing Graph identity read as the fallback for the verified narrative model.
    ///
    /// # Errors
    /// Rejects invalid source ranges, cast names or confidence values.
    pub fn resolve_identities_checked(
        &self,
        text: &str,
        characters: &[&str],
        evidence: &IdentityEvidence,
    ) -> Result<CorefResult> {
        validate_inputs(&[text], characters)?;
        evidence.document.validate_ranges(text)?;
        model_or(text, characters, |diagnostics| {
            graph_coreference(
                text,
                characters,
                None,
                &evidence.document,
                Some(evidence),
                diagnostics,
            )
        })
    }

    /// Reuse a Graph document when discovery links are unavailable, including long reads.
    ///
    /// # Errors
    /// Rejects invalid source ranges, cast names or confidence values.
    pub fn resolve_document_checked(
        &self,
        text: &str,
        characters: &[&str],
        document: &DocumentAnalysis,
    ) -> Result<CorefResult> {
        validate_inputs(&[text], characters)?;
        document.validate_ranges(text)?;
        model_or(text, characters, |diagnostics| {
            graph_coreference(text, characters, None, document, None, diagnostics)
        })
    }

    /// Resolve a standalone scene, preferring a verified narrative model.
    ///
    /// # Errors
    /// Rejects invalid cast hints, excessive input and failed Graph reads.
    pub fn resolve_checked(
        &self,
        text: &str,
        characters: &[&str],
        gender_map: Option<&HashMap<String, String>>,
    ) -> Result<CorefResult> {
        validate_inputs(&[text], characters)?;
        let hints = gender_map
            .map(|labels| cast_hints(characters, labels))
            .transpose()?;
        model_or(text, characters, |diagnostics| {
            if let Some(hints) = hints {
                return Self::resolve_hinted(text, characters, &hints, diagnostics);
            }
            let reader = cast_reader(characters)?;
            let options = Options {
                aliases: reader
                    .identities()
                    .map(|(name, head)| (name.to_owned(), graph_entity_id(head)))
                    .collect(),
                language: if !characters.is_empty()
                    && characters
                        .iter()
                        .all(|name| name.chars().all(|ch| matches!(ch, '\u{3400}'..='\u{9fff}')))
                {
                    narrative_graph::Language::Chinese
                } else {
                    narrative_graph::Language::English
                },
                ..Options::default()
            };
            if text.len() > narrative_graph::error::TEXT_LIMIT {
                let document = crate::manuscript::extract_graph(text, &options)?;
                return graph_coreference(
                    text,
                    characters,
                    Some(reader),
                    &document,
                    None,
                    diagnostics,
                );
            }
            let evidence =
                narrative_graph::analyze_with_identities_in(text, &options, &Context::default())?;
            graph_coreference(
                text,
                characters,
                Some(reader),
                &evidence.document,
                Some(&evidence),
                diagnostics,
            )
        })
    }

    fn resolve_hinted(
        text: &str,
        characters: &[&str],
        hints: &BTreeMap<&str, PronounShape>,
        mut model_diagnostics: Vec<String>,
    ) -> Result<CorefResult> {
        let read = cast_reader(characters)?.read(text, hints, &Context::default())?;
        let mut diagnostics = read.diagnostics;
        if read.truncated {
            diagnostics.push(if read.names.len() == MAX_COREFERENCE_MENTIONS {
                format!(
                    "coreference_truncated: name mention candidates capped at {MAX_COREFERENCE_MENTIONS}; later names and all pronouns are not resolved"
                )
            } else {
                format!(
                    "coreference_truncated: mention candidates capped at {MAX_COREFERENCE_MENTIONS}; later pronouns are not resolved"
                )
            });
        }
        diagnostics.append(&mut model_diagnostics);
        let mut mentions = Vec::with_capacity(read.names.len() + read.pronouns.len());
        for name in read.names {
            let [start, end] = name.span;
            mentions.push(Mention {
                text: text[start..end].into(),
                resolved_to: name.name.map(str::to_owned),
                start,
                is_pronoun: false,
                confidence: if name.name.is_some() { 0.95 } else { 0.0 },
                range: None,
                resolution_basis: name.name.map(|_| CoreferenceBasis::LiteralName),
                antecedent_start: None,
            });
        }
        for link in &read.pronouns {
            let mut mention = pronoun_mention(text, link, link.character.as_deref())?;
            // Cast confidence tiers are decimal hundredths transported as f32.
            mention.confidence = (mention.confidence * 100.0).round() / 100.0;
            mentions.push(mention);
        }
        diagnostics.push("Literal-name, quote-local named antecedents and bounded scope-local pronoun-chain hypotheses only; confidence tiers and resolution coverage are not semantic accuracy probabilities. Dialogue speakers and ambiguous antecedents remain unassessed; cataphora is limited to a subordinate clause with one visible main-clause name.".into());
        finish_mentions(text, characters, mentions, diagnostics, None)
    }
}

/// Mentions and clusters from the narrative model, in the resolver's output
/// shape. A cluster resolves to the cast name equal to one of its proper
/// surfaces when there is one, otherwise to its most frequent proper surface;
/// nominal mentions ("her mother") only join clusters and are not reported.
fn model_coreference(
    text: &str,
    characters: &[&str],
    analysis: super::narrative::NarrativeAnalysis,
) -> Result<CorefResult> {
    use super::narrative::MentionKind;
    let cast: HashMap<String, &str> = characters
        .iter()
        .map(|&name| (normalize_name(name), name))
        .collect();
    let mut cluster_cast: Vec<Option<&str>> = vec![None; analysis.cluster_names.len()];
    for mention in &analysis.mentions {
        if mention.kind == MentionKind::Proper
            && let Some(&name) = cast.get(&normalize_name(&text[mention.start..mention.end]))
        {
            cluster_cast[mention.cluster].get_or_insert(name);
        }
    }
    let mut mentions = Vec::new();
    for mention in &analysis.mentions {
        if mention.kind == MentionKind::Nominal {
            continue;
        }
        let is_pronoun = mention.kind == MentionKind::Pronoun;
        let resolved_to = cluster_cast[mention.cluster]
            .map(str::to_string)
            .or_else(|| analysis.cluster_names[mention.cluster].clone());
        let resolution_basis = resolved_to.as_ref().map(|_| {
            if !is_pronoun && cluster_cast[mention.cluster].is_some() {
                CoreferenceBasis::LiteralName
            } else {
                CoreferenceBasis::NarrativeModel
            }
        });
        mentions.push(Mention {
            text: text[mention.start..mention.end].into(),
            resolved_to,
            start: mention.start,
            is_pronoun,
            confidence: if is_pronoun { mention.confidence } else { 1.0 },
            range: None,
            resolution_basis,
            antecedent_start: mention
                .antecedent
                .map(|antecedent| analysis.mentions[antecedent].start),
        });
    }
    finish_mentions(
        text,
        characters,
        mentions,
        vec![
            "Narrative-model antecedents are decoded greedily inside 400-token windows and clusters sharing an identical proper-name surface are merged across windows; confidences are softmax probabilities of the chosen link, not calibrated accuracies. Nominal mentions join clusters but are not reported.".into(),
        ],
        Some(analysis.identity),
    )
}

#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AuthorCoreferenceLink {
    pub id: String,
    pub mention: AuthorSource,
    pub antecedent: AuthorSource,
    pub character_id: String,
}
#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedAuthorCoreference {
    pub id: String,
    pub character_id: String,
    pub mention: Evidence,
    pub antecedent: Evidence,
}
#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthorCoreferenceResult {
    pub document_id: String,
    pub availability: AnalysisAvailability,
    pub diagnostics: Vec<String>,
    pub links: Vec<ResolvedAuthorCoreference>,
}

pub fn resolve_author_coreference(
    manuscript: &Manuscript,
    links: &[AuthorCoreferenceLink],
) -> Result<AuthorCoreferenceResult> {
    manuscript.validate()?;
    if links.len() > MAX_COREFERENCE_MENTIONS {
        return Err(Error::InvalidInput(
            "author coreference exceeds 10000 links".into(),
        ));
    }
    let characters: BTreeSet<_> = manuscript
        .known_characters
        .iter()
        .map(String::as_str)
        .collect();
    let mut ids = BTreeSet::new();
    let mut spans = BTreeSet::new();
    let mut assignments = BTreeMap::new();
    let mut bytes = 0usize;
    let mut sources = Vec::with_capacity(links.len() * 2);
    for link in links {
        validate_id(&link.id)?;
        validate_id(&link.character_id)?;
        if link.mention.scene_id == link.antecedent.scene_id
            && link.mention.utf16_start == link.antecedent.utf16_start
            && link.mention.utf16_end == link.antecedent.utf16_end
        {
            return Err(Error::InvalidInput(
                "author coreference requires a distinct antecedent span".into(),
            ));
        }
        for endpoint in [&link.mention, &link.antecedent] {
            let key = (
                endpoint.scene_id.as_str(),
                endpoint.utf16_start,
                endpoint.utf16_end,
            );
            if assignments
                .insert(key, link.character_id.as_str())
                .is_some_and(|previous| previous != link.character_id)
            {
                return Err(Error::InvalidInput(
                    "author coreference assigns conflicting identities to one source span".into(),
                ));
            }
        }
        if !characters.contains(link.character_id.as_str())
            || !ids.insert(&link.id)
            || !spans.insert((
                &link.mention.scene_id,
                link.mention.utf16_start,
                link.mention.utf16_end,
            ))
        {
            return Err(Error::InvalidInput(
                "author coreference requires known identities and unique IDs/mention spans".into(),
            ));
        }
        bytes = bytes
            .checked_add(
                link.id.len()
                    + link.character_id.len()
                    + link.mention.scene_id.len()
                    + link.mention.quote.len()
                    + link.antecedent.scene_id.len()
                    + link.antecedent.quote.len(),
            )
            .filter(|n| *n <= MAX_AUTHOR_COREFERENCE_BYTES)
            .ok_or_else(|| {
                Error::InvalidInput("author coreference metadata exceeds 4 MiB".into())
            })?;
        sources.extend([&link.mention, &link.antecedent]);
    }
    let mut evidence = validate_sources(manuscript, &sources)?.into_iter();
    let mut resolved: Vec<_> = links
        .iter()
        .map(|link| ResolvedAuthorCoreference {
            id: link.id.clone(),
            character_id: link.character_id.clone(),
            mention: evidence.next().expect("mention source validated"),
            antecedent: evidence.next().expect("antecedent source validated"),
        })
        .collect();
    let scene_order: BTreeMap<&str, usize> = manuscript
        .scenes
        .iter()
        .enumerate()
        .map(|(index, scene)| (scene.id.as_str(), index))
        .collect();
    resolved.sort_by(|a, b| {
        scene_order[a.mention.scene_id.as_str()]
            .cmp(&scene_order[b.mention.scene_id.as_str()])
            .then_with(|| a.mention.range.byte_start.cmp(&b.mention.range.byte_start))
            .then_with(|| a.mention.range.byte_end.cmp(&b.mention.range.byte_end))
            .then_with(|| a.id.cmp(&b.id))
    });
    Ok(AuthorCoreferenceResult { document_id: manuscript.document_id.clone(), availability: AnalysisAvailability::Complete, diagnostics: vec!["Author-supplied identity links only; exact sources locate annotations without proving their semantic interpretation. Nested mentions and explicit cataphora are supported; no chronology is inferred.".into()], links: resolved })
}

#[cfg(test)]
#[allow(deprecated)]
mod tests {
    use super::*;

    #[test]
    fn names_with_punctuation_or_caseless_script_edges_are_located() {
        let resolver = CoreferenceResolver::new();
        for (text, name) in [
            ("Smith Jr. left. Smith Jr. returned.", "Smith Jr."),
            ("李雷说话。李雷走了。", "李雷"),
        ] {
            let result = resolver.resolve(text, &[name], None);
            let hits = result.mentions.iter().filter(|m| !m.is_pronoun).count();
            assert_eq!(hits, 2, "{name}: {result:?}");
        }
    }

    #[test]
    fn test_empty_input() {
        let resolver = CoreferenceResolver::new();
        let result = resolver.resolve("", &[], None);
        assert!(result.mentions.is_empty());
        assert_eq!(result.resolution_coverage, None);
    }

    #[test]
    fn hinted_cast_retains_ambiguous_mentions_and_abstains_on_disputed_links() {
        let hints = HashMap::from([("Alex".into(), "male".into())]);
        let result = CoreferenceResolver::new()
            .resolve_checked("Σ saw Alex. He left.", &["Σ", "ς", "Alex"], Some(&hints))
            .unwrap();
        assert_eq!(result.mentions.len(), 3);
        assert_eq!(result.character_mentions["Alex"], 1);
        assert_eq!(result.resolution_coverage, Some(0.0));
        for index in [0, 2] {
            let mention = &result.mentions[index];
            assert!(mention.resolved_to.is_none());
            assert!(mention.resolution_basis.is_none());
            assert!(mention.antecedent_start.is_none());
            assert_eq!(mention.confidence, 0.0);
        }
    }

    #[test]
    fn test_basic_he_resolution() {
        let resolver = CoreferenceResolver::new();
        let text = "John walked to the store. He bought some milk.";
        let mut gender_map = HashMap::new();
        gender_map.insert("John".to_string(), "male".to_string());
        let result = resolver.resolve(text, &["John"], Some(&gender_map));

        let he_mention = result
            .mentions
            .iter()
            .find(|m| m.is_pronoun && m.text.to_lowercase() == "he")
            .expect("should find 'He' pronoun");
        assert_eq!(he_mention.resolved_to.as_deref(), Some("John"));
        assert!(he_mention.confidence > 0.0);
        assert!(result.resolution_coverage.unwrap() > 0.0);
    }

    #[test]
    fn test_gender_inference() {
        let resolver = CoreferenceResolver::new();
        let scenes = vec![
            "John picked up his bag. He walked to the door. His coat was heavy.",
            "John said he would return. He promised his friend.",
        ];
        let map = resolver.build_character_gender_map(&scenes, &["John"]);
        assert_eq!(map.get("John").map(|s| s.as_str()), Some("male"));
    }

    #[test]
    fn test_paragraph_boundary() {
        let resolver = CoreferenceResolver::new();
        let text = "John entered the room.\n\nMary smiled. She waved.";
        let mut gender_map = HashMap::new();
        gender_map.insert("John".to_string(), "male".to_string());
        gender_map.insert("Mary".to_string(), "female".to_string());
        let result = resolver.resolve(text, &["John", "Mary"], Some(&gender_map));

        let she_mention = result
            .mentions
            .iter()
            .find(|m| m.is_pronoun && m.text.to_lowercase() == "she")
            .expect("should find 'She' pronoun");
        assert_eq!(she_mention.resolved_to.as_deref(), Some("Mary"));
    }

    #[test]
    fn test_they_them_neutral_resolution() {
        let resolver = CoreferenceResolver::new();
        let text = "Alex walked in. They sat down.";
        let mut gender_map = HashMap::new();
        gender_map.insert("Alex".to_string(), "neutral".to_string());
        let result = resolver.resolve(text, &["Alex"], Some(&gender_map));

        let they_mention = result
            .mentions
            .iter()
            .find(|m| m.is_pronoun && m.text.to_lowercase() == "they")
            .expect("should find 'They' pronoun");
        assert_eq!(they_mention.resolved_to.as_deref(), Some("Alex"));
        assert!((they_mention.confidence - 0.4).abs() < f64::EPSILON);

        for hint in ["unknown", "male"] {
            gender_map.insert("Alex".to_string(), hint.to_string());
            let result = resolver.resolve(text, &["Alex"], Some(&gender_map));
            assert!(
                result
                    .mentions
                    .iter()
                    .filter(|m| m.is_pronoun)
                    .all(|m| m.resolved_to.is_none()),
                "`they` must not bind to a {hint} character"
            );
        }
        let result = resolver.resolve(text, &["Alex"], None);
        assert_eq!(result.resolved_pronoun_count, 0);
    }

    #[test]
    fn gender_is_inferred_from_sentence_local_evidence_in_multi_name_paragraphs() {
        // Two names share the paragraph, so only the current/previous-sentence
        // window can attribute each `He` to Carlo. Neither name is in the
        // given-name lexicon, so the text alone decides.
        let text = "Carlo sat down. He frowned. Zelda stood. Carlo left. He ran. \
                    Zelda waited. Carlo paused. He sighed.";
        let resolver = CoreferenceResolver::new();
        let map = resolver
            .build_character_gender_map_checked(&[text], &["Carlo", "Zelda"])
            .unwrap();
        assert_eq!(map["Carlo"], "male");
        assert_eq!(map["Zelda"], "unknown");
        // A window naming two characters attributes nothing.
        let mixed = "Carlo met Zelda. He smiled. Carlo met Zelda. He sat. \
                     Carlo met Zelda. He left.";
        let map = resolver
            .build_character_gender_map_checked(&[mixed], &["Carlo", "Zelda"])
            .unwrap();
        assert_eq!(map["Carlo"], "unknown");
    }

    #[test]
    fn honorifics_in_cast_names_fix_gender_and_disambiguate_pronouns() {
        let resolver = CoreferenceResolver::new();
        let text = "Mrs. Kronborg watched Peter. He left.";
        let result = resolver
            .resolve_checked(text, &["Mrs. Kronborg", "Peter"], None)
            .unwrap();
        let pronoun = result.mentions.iter().find(|m| m.is_pronoun).unwrap();
        assert_eq!(pronoun.resolved_to.as_deref(), Some("Peter"));
        let map = resolver
            .build_character_gender_map_checked(&[text], &["Mrs. Kronborg", "Peter", "Sir Henry"])
            .unwrap();
        assert_eq!(map["Mrs. Kronborg"], "female");
        assert_eq!(map["Sir Henry"], "male");
        // No pronoun evidence, but a listed given name.
        assert_eq!(map["Peter"], "male");
    }

    #[test]
    fn alias_groups_join_given_names_and_titles_but_dissolve_conflicts() {
        let groups: BTreeMap<_, _> = cast_reader(&[
            "Carl",
            "Carl Linstrum",
            "Bibot",
            "Sergeant Bibot",
            "Peter",
            "Peter Morrison",
            "Peter Kronborg",
            "Bennet",
            "Mr. Bennet",
            "Mrs. Bennet",
            "Rachel",
            "Mrs. Rachel",
            "Rachel Lynde",
            "Lebrun",
            "Madame Lebrun",
            "Captain Eldridge",
            "Mrs. Eldridge",
            "Oak",
        ])
        .unwrap()
        .identities()
        .collect();
        assert_eq!(groups["Carl"], groups["Carl Linstrum"]);
        assert_eq!(groups["Bibot"], groups["Sergeant Bibot"]);
        assert_ne!(groups["Carl"], groups["Bibot"]);
        // Two incomparable surnames share "Peter": nobody is merged.
        assert_ne!(groups["Peter"], groups["Peter Morrison"]);
        assert_ne!(groups["Peter Morrison"], groups["Peter Kronborg"]);
        // A bare surname reads as the man: it joins Mr. but not Mrs. Bennet.
        assert_ne!(groups["Mr. Bennet"], groups["Mrs. Bennet"]);
        assert_eq!(groups["Bennet"], groups["Mr. Bennet"]);
        // A female given name agrees with a female title.
        assert_eq!(groups["Rachel"], groups["Mrs. Rachel"]);
        assert_eq!(groups["Rachel"], groups["Rachel Lynde"]);
        // Neither a bare surname nor an ungendered title joins a Madame/Mrs.
        assert_ne!(groups["Lebrun"], groups["Madame Lebrun"]);
        assert_ne!(groups["Captain Eldridge"], groups["Mrs. Eldridge"]);
        assert_ne!(groups["Oak"], groups["Carl"]);
    }

    #[test]
    fn aliases_of_one_character_do_not_block_each_other_and_pool_gender() {
        let resolver = CoreferenceResolver::new();
        let text = "Carl Linstrum came in and Carl sat. He smiled. She waited.";
        let result = resolver
            .resolve_checked(text, &["Carl", "Carl Linstrum"], None)
            .unwrap();
        let pronoun = |word: &str| {
            result
                .mentions
                .iter()
                .find(|m| m.is_pronoun && m.text == word)
                .unwrap()
                .resolved_to
                .clone()
        };
        // Two visible mentions, one character: the nearest alias wins.
        assert_eq!(pronoun("He").as_deref(), Some("Carl"));
        // The given name makes the whole group male.
        assert_eq!(pronoun("She"), None);
        let mut hints = HashMap::new();
        hints.insert("Carl Linstrum".to_string(), "female".to_string());
        let result = resolver
            .resolve_checked(text, &["Carl", "Carl Linstrum"], Some(&hints))
            .unwrap();
        let she = result
            .mentions
            .iter()
            .find(|m| m.is_pronoun && m.text == "She")
            .unwrap();
        // A caller hint on one alias applies to the group.
        assert_eq!(she.resolved_to.as_deref(), Some("Carl"));
    }

    #[test]
    fn reader_links_survive_intervening_dialogue() {
        let resolver = CoreferenceResolver::new();
        // The reader can link directly to Alexandra beyond the fallback's 300-byte window.
        let filler = "The wind blew across the empty street and the lamps swung. ".repeat(4);
        let text = format!(
            "Alexandra stood by the pole. {filler}She waited. \"Come down, Emil! She is cold,\" she called. She shivered."
        );
        let result = resolver
            .resolve_checked(&text, &["Alexandra", "Emil"], None)
            .unwrap();
        let pronouns: Vec<_> = result
            .mentions
            .iter()
            .filter(|m| m.is_pronoun)
            .map(|m| {
                (
                    m.text.as_str(),
                    m.resolved_to.as_deref(),
                    m.resolution_basis,
                    m.antecedent_start,
                )
            })
            .collect();
        assert_eq!(pronouns[0].1, Some("Alexandra"));
        // The quoted "She" is somebody else's and stays unresolved.
        assert_eq!(pronouns[1], ("She", None, None, None));
        assert_eq!(
            pronouns[2],
            (
                "she",
                Some("Alexandra"),
                Some(CoreferenceBasis::Reader),
                Some(0)
            )
        );
        assert_eq!(
            pronouns[3],
            (
                "She",
                Some("Alexandra"),
                Some(CoreferenceBasis::Reader),
                Some(0)
            )
        );
    }

    #[test]
    fn test_possessive_resolution() {
        let resolver = CoreferenceResolver::new();
        let text = "Mary put down her book. John picked up his sword.";
        let mut gender_map = HashMap::new();
        gender_map.insert("Mary".to_string(), "female".to_string());
        gender_map.insert("John".to_string(), "male".to_string());
        let result = resolver.resolve(text, &["Mary", "John"], Some(&gender_map));

        let her_mention = result
            .mentions
            .iter()
            .find(|m| m.is_pronoun && m.text.to_lowercase() == "her")
            .expect("should find 'her' pronoun");
        assert_eq!(her_mention.resolved_to.as_deref(), Some("Mary"));
        assert!((her_mention.confidence - 0.40).abs() < f64::EPSILON);

        let his_mention = result
            .mentions
            .iter()
            .find(|m| m.is_pronoun && m.text.to_lowercase() == "his")
            .expect("should find 'his' pronoun");
        assert_eq!(his_mention.resolved_to.as_deref(), Some("John"));
        assert!((his_mention.confidence - 0.40).abs() < f64::EPSILON);
    }

    #[test]
    fn test_reflexive_resolution() {
        let resolver = CoreferenceResolver::new();
        let text = "John looked at himself in the mirror.";
        let mut gender_map = HashMap::new();
        gender_map.insert("John".to_string(), "male".to_string());
        let result = resolver.resolve(text, &["John"], Some(&gender_map));

        let himself_mention = result
            .mentions
            .iter()
            .find(|m| m.is_pronoun && m.text.to_lowercase() == "himself")
            .expect("should find 'himself' pronoun");
        assert_eq!(himself_mention.resolved_to.as_deref(), Some("John"));
        assert!((himself_mention.confidence - 0.40).abs() < f64::EPSILON);
    }

    #[test]
    fn test_cataphoric_resolution() {
        let resolver = CoreferenceResolver::new();
        let text = "When he arrived, John was tired.";
        let mut gender_map = HashMap::new();
        gender_map.insert("John".to_string(), "male".to_string());
        let result = resolver.resolve(text, &["John"], Some(&gender_map));

        let he_mention = result
            .mentions
            .iter()
            .find(|m| m.is_pronoun && m.text.to_lowercase() == "he")
            .expect("should find 'he' pronoun");
        assert_eq!(he_mention.resolved_to.as_deref(), Some("John"));
        assert!((he_mention.confidence - 0.30).abs() < f64::EPSILON);
    }

    #[test]
    fn test_confidence_tiers() {
        let resolver = CoreferenceResolver::new();
        // Same paragraph, close distance, exact gender match -> 0.85
        let text = "John smiled. He laughed.";
        let mut gender_map = HashMap::new();
        gender_map.insert("John".to_string(), "male".to_string());
        let result = resolver.resolve(text, &["John"], Some(&gender_map));

        let he_mention = result
            .mentions
            .iter()
            .find(|m| m.is_pronoun && m.text.to_lowercase() == "he")
            .expect("should find 'He' pronoun");
        assert_eq!(he_mention.resolved_to.as_deref(), Some("John"));
        assert!((he_mention.confidence - 0.85).abs() < f64::EPSILON);
    }

    #[test]
    fn test_name_mention_confidence() {
        let resolver = CoreferenceResolver::new();
        let text = "John walked to the store.";
        let mut gender_map = HashMap::new();
        gender_map.insert("John".to_string(), "male".to_string());
        let result = resolver.resolve(text, &["John"], Some(&gender_map));

        let name_mention = result
            .mentions
            .iter()
            .find(|m| !m.is_pronoun && m.text == "John")
            .expect("should find 'John' name mention");
        assert!((name_mention.confidence - 0.95).abs() < f64::EPSILON);
    }

    #[test]
    fn test_cross_paragraph_confidence() {
        let resolver = CoreferenceResolver::new();
        let text = "John entered the room.\n\nHe sat down.";
        let mut gender_map = HashMap::new();
        gender_map.insert("John".to_string(), "male".to_string());
        let result = resolver.resolve(text, &["John"], Some(&gender_map));

        let he_mention = result
            .mentions
            .iter()
            .find(|m| m.is_pronoun && m.text.to_lowercase() == "he")
            .expect("should find 'He' pronoun");
        assert_eq!(he_mention.resolved_to.as_deref(), Some("John"));
        // Cross paragraph, exact gender, distance ~24 chars -> 0.70
        assert!((he_mention.confidence - 0.70).abs() < f64::EPSILON);
    }
}
