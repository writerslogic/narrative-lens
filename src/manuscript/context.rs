use super::measurements::Mechanics;
use super::*;
use crate::{
    Error, Result,
    continuity::coreference::{CorefResult, CoreferenceResolver},
    craft::{grammar, lexicon::WordMatcher, syntax_tension},
    onnx::{self, InferenceBackend, checked::FailureKind, model::ModelIdentity},
};
use bluepencil::{Document, Format, analysis::grammar as mechanics};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{
        Arc, OnceLock,
        atomic::{AtomicUsize, Ordering},
    },
};

#[derive(Debug, Clone, PartialEq, Eq)]
struct GrammarDependencies {
    selection: grammar::Selection,
    limit: usize,
}
#[derive(Debug, Clone, PartialEq)]
struct WorldDependencies {
    /// The reader Narrative Graph extracts with; English for a language it has none for.
    language: narrative_graph::Language,
    characters: Vec<String>,
    corrections: Vec<crate::continuity::entity::EntityCorrection>,
    limit: usize,
    selection: continuity::EventSelection,
}
#[derive(Debug, Clone)]
struct GrammarData {
    dependencies: Arc<GrammarDependencies>,
    intentions: u8,
    result: Arc<Mechanics>,
    missing: bool,
    active: bool,
}
#[derive(Debug, Clone)]
pub(super) struct WorldData {
    dependencies: Arc<WorldDependencies>,
    pub(super) events: Vec<continuity::Event>,
    pub(super) presence: Vec<continuity::Presence>,
    pub(super) limited: bool,
}
impl WorldData {
    pub(super) fn presence_limited(&self) -> bool {
        self.presence.len() > self.dependencies.limit
    }
}
#[derive(Debug, Clone)]
pub(super) struct Intermediate {
    pub(super) identity: u64,
    reading: [u8; 32],
    supplied: Option<std::sync::Weak<NarrativeGraphAnalysis>>,
    pub(super) ranges: Option<Arc<SceneMeasurements>>,
    pub(super) supplied_ranges: bool,
    pub(super) speech: Arc<Vec<[usize; 2]>>,
    grammar: Arc<GrammarData>,
    pub(super) world: Arc<WorldData>,
    metrics: SceneMetrics,
    /// The supplied measurements behind `metrics`.
    measured: Option<[u64; 7]>,
    pub(super) narrator: crate::craft::narrator::Narrator,
    pub(super) sentences: Arc<Vec<(usize, usize)>>,
    local: Arc<Local>,
    graph: Option<Arc<narrative_graph::DocumentAnalysis>>,
    graph_bytes: usize,
    /// Narrative Graph analysed only a prefix of the scene (the text exceeds its limit).
    graph_limited: bool,
    /// The scene still needs a Narrative Graph reading, so `projected` is empty.
    pub(super) graph_deferred: bool,
    /// The selected rules need Graph evidence that a hosted session was not given.
    pub(super) graph_missing: bool,
    /// The supplied Graph evidence leaves part of the scene unread.
    graph_partial: bool,
    /// A hosted session was not given measurements, so `metrics` are provisional counts.
    pub(super) unmeasured: bool,
    pub(super) projected: Arc<reasoning::Projected>,
}
impl Intermediate {
    pub(super) fn retained_bytes(&self, supplied: Option<&Arc<SceneMeasurements>>) -> usize {
        std::mem::size_of::<Self>()
            + self.metrics.scene_id.capacity()
            + self.narrator.retained_bytes()
            + upstream::vec_bytes(&self.speech)
            + self
                .ranges
                .as_ref()
                .map_or(0, |m| m.retained_bytes(supplied.map(Arc::as_ref)))
            + size_of::<GrammarData>()
            + if self
                .ranges
                .as_ref()
                .and_then(|m| m.grammar.as_ref())
                .is_some_and(|g| Arc::ptr_eq(g, &self.grammar.result))
            {
                0
            } else {
                self.grammar.result.retained_bytes()
            }
            + std::mem::size_of::<WorldData>()
            + upstream::vec_bytes(&self.world.presence)
            + self
                .world
                .presence
                .iter()
                .map(continuity::Presence::retained_bytes)
                .sum::<usize>()
            + upstream::vec_bytes(&self.world.events)
            + self
                .world
                .events
                .iter()
                .map(|e| {
                    e.character.capacity()
                        + match &e.kind {
                            continuity::EventKind::Location(s)
                            | continuity::EventKind::Attribute(s)
                            | continuity::EventKind::ObjectTransfer(s) => s.capacity(),
                            continuity::EventKind::Object(a, b) => a.capacity() + b.capacity(),
                            _ => 0,
                        }
                })
                .sum::<usize>()
            + self.graph_bytes
            + self.projected.bytes
            + self.projected.observations.capacity() * size_of::<Arc<NarrativeObservation>>()
            + std::mem::size_of::<Local>()
            + self.local.intentions.capacity() * std::mem::size_of::<Intention>()
            + self.local.findings.capacity() * std::mem::size_of::<Finding>()
            + self
                .local
                .findings
                .iter()
                .map(finding::finding_heap_bytes)
                .sum::<usize>()
            + self.local.diagnostics.capacity() * std::mem::size_of::<Diagnostic>()
            + self
                .local
                .diagnostics
                .iter()
                .map(|d| {
                    d.code.capacity()
                        + d.message.capacity()
                        + d.scene_ids.capacity() * std::mem::size_of::<String>()
                        + d.scene_ids.iter().map(String::capacity).sum::<usize>()
                })
                .sum::<usize>()
            + 8 * std::mem::size_of::<usize>()
    }
}
#[derive(Debug)]
struct Entry {
    text: String,
    data: Intermediate,
    charge: usize,
}
#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CacheStats {
    pub reused_scenes: usize,
    pub recomputed_scenes: usize,
    pub entries: usize,
    pub retained_bytes: usize,
    pub budget_bytes: usize,
    pub recomputed_metrics_scenes: usize,
    pub recomputed_grammar_scenes: usize,
    pub recomputed_world_scenes: usize,
    #[serde(default)]
    pub graph_runs: usize,
}
#[derive(Debug)]
pub struct AnalysisContext {
    document: Option<String>,
    configuration: Option<Configuration>,
    checkpoints: continuity::Checkpoints,
    reasoning: reasoning::ReasoningCache,
    entries: BTreeMap<String, Entry>,
    grammar: Option<Arc<GrammarDependencies>>,
    world: Option<Arc<WorldDependencies>>,
    budget: usize,
    stats: CacheStats,
}
impl Default for AnalysisContext {
    fn default() -> Self {
        Self::new(16 * 1024 * 1024).expect("valid default cache budget")
    }
}
impl AnalysisContext {
    pub fn new(max_cache_bytes: usize) -> Result<Self> {
        if max_cache_bytes > 256 * 1024 * 1024 {
            return Err(Error::InvalidInput("cache budget exceeds 256 MiB".into()));
        }
        Ok(Self {
            document: None,
            configuration: None,
            checkpoints: Default::default(),
            reasoning: Default::default(),
            entries: BTreeMap::new(),
            grammar: None,
            world: None,
            budget: max_cache_bytes,
            stats: CacheStats {
                budget_bytes: max_cache_bytes,
                ..Default::default()
            },
        })
    }
    pub fn clear(&mut self) {
        self.document = None;
        self.configuration = None;
        self.checkpoints = Default::default();
        self.reasoning = Default::default();
        self.entries.clear();
        self.grammar = None;
        self.world = None;
        self.stats = CacheStats {
            budget_bytes: self.budget,
            ..Default::default()
        };
    }
    pub fn stats(&self) -> CacheStats {
        self.stats.clone()
    }
    pub fn analyze(&mut self, m: &Manuscript) -> Result<Report> {
        self.analyze_with_backend(m, onnx::backend())
    }
    pub fn analyze_with_backend(
        &mut self,
        m: &Manuscript,
        backend: &dyn InferenceBackend,
    ) -> Result<Report> {
        self.analyze_with_evidence(m, backend, &BTreeMap::new(), &[])
    }

    /// Shared graphs are immutable. Their allocation identity, exact scene text and measurement values bind cache reuse.
    pub fn analyze_with_evidence(
        &mut self,
        m: &Manuscript,
        backend: &dyn InferenceBackend,
        upstream: &BTreeMap<String, UpstreamScene>,
        annotations: &[NarrativeAnnotation],
    ) -> Result<Report> {
        self.analyze_with_document_evidence(m, backend, upstream, annotations, None)
    }

    /// Analyze a manuscript with a document-scoped extraction and explicit source map.
    pub fn analyze_with_document_evidence(
        &mut self,
        m: &Manuscript,
        backend: &dyn InferenceBackend,
        upstream: &BTreeMap<String, UpstreamScene>,
        annotations: &[NarrativeAnnotation],
        document: Option<NarrativeDocumentEvidence>,
    ) -> Result<Report> {
        self.analyze_inputs(m, backend, upstream, annotations, document, None)
    }

    /// Read each scene once for both its report and its coreference links.
    pub fn analyze_with_coreference<'a>(
        &mut self,
        m: &'a Manuscript,
    ) -> Result<(Report, BTreeMap<&'a str, CorefResult>)> {
        let mut links = BTreeMap::new();
        let report = self.analyze_inputs(
            m,
            onnx::backend(),
            &BTreeMap::new(),
            &[],
            None,
            Some(&mut links),
        )?;
        Ok((report, links))
    }

    fn analyze_inputs<'a>(
        &mut self,
        m: &'a Manuscript,
        backend: &dyn InferenceBackend,
        upstream: &BTreeMap<String, UpstreamScene>,
        annotations: &[NarrativeAnnotation],
        document: Option<NarrativeDocumentEvidence>,
        links: Option<&mut BTreeMap<&'a str, CorefResult>>,
    ) -> Result<Report> {
        m.validate()?;
        let document = document
            .map(|d| reasoning::prepare_document(m, d))
            .transpose()?;
        let supplied_annotations = reasoning::prepare_annotations(m, annotations)?;
        if self.document.as_deref() != Some(&m.document_id) {
            self.clear();
            self.document = Some(m.document_id.clone());
        }
        let prepared = Prepared::new(m, self.grammar.as_ref(), self.world.as_ref());
        let mut shared = BTreeMap::new();
        let mut partial = BTreeSet::new();
        let upstream = if let Some(links) = links {
            let resolver = CoreferenceResolver::new();
            let cast = m
                .known_characters
                .iter()
                .map(String::as_str)
                .collect::<Vec<_>>();
            let context = narrative_graph::Context::default();
            let options = prepared.graph_options();
            for scene in &m.scenes {
                let text = &scene.text;
                let (graph, result) = if text.len() <= narrative_graph::error::TEXT_LIMIT {
                    let read =
                        narrative_graph::analyze_with_identities_in(text, options, &context)?;
                    let result = resolver.resolve_identities_checked(text, &cast, &read)?;
                    (read.document, result)
                } else {
                    let read = graph_chunks::extract(text, options, &context)?;
                    if !read.gaps.is_empty() {
                        partial.insert(scene.id.as_str());
                    }
                    let result = resolver.resolve_document_checked(text, &cast, &read.document)?;
                    (read.document, result)
                };
                shared.insert(
                    scene.id.clone(),
                    UpstreamScene {
                        narrative: Some(Arc::new(graph)),
                        readability: None,
                    },
                );
                links.insert(scene.id.as_str(), result);
            }
            &shared
        } else {
            upstream
        };
        let metadata = prepared.metadata;
        let ids: BTreeSet<_> = m.scenes.iter().map(|s| &s.id).collect();
        if upstream.keys().any(|id| !ids.contains(id)) {
            return Err(Error::InvalidInput(
                "upstream evidence names an unknown scene".into(),
            ));
        }
        self.entries.retain(|id, _| ids.contains(id));
        self.stats = CacheStats {
            budget_bytes: self.budget,
            graph_runs: shared.len(),
            ..Default::default()
        };
        let local_valid = self.configuration.as_ref() == Some(&m.configuration);
        // Entries are rewritten for `m.configuration` below; an early error must
        // not leave them marked valid for the previous configuration.
        self.configuration = None;
        let empty = UpstreamScene::default();
        let entries = &self.entries;
        let uncached = m
            .scenes
            .iter()
            .filter(|s| !local_valid || entries.get(&s.id).is_none_or(|e| e.text != s.text))
            .map(|s| s.text.len())
            .sum();
        let computed = compute_scenes(
            m.scenes.len(),
            uncached,
            || true,
            |i| {
                let scene = &m.scenes[i];
                let mut stats = CacheStats::default();
                let result = compute_scene(
                    &prepared,
                    m,
                    scene,
                    entries.get(&scene.id),
                    local_valid,
                    upstream::SceneEvidence {
                        partial: partial.contains(scene.id.as_str()),
                        ..upstream.get(&scene.id).unwrap_or(&empty).into()
                    },
                    &mut stats,
                );
                let go_on = result.is_ok();
                ((result, stats), go_on)
            },
        );
        let mut data = Vec::with_capacity(m.scenes.len());
        for (scene, (result, stats)) in m.scenes.iter().zip(computed) {
            self.stats.reused_scenes += stats.reused_scenes;
            self.stats.recomputed_scenes += stats.recomputed_scenes;
            self.stats.recomputed_grammar_scenes += stats.recomputed_grammar_scenes;
            self.stats.recomputed_metrics_scenes += stats.recomputed_metrics_scenes;
            self.stats.recomputed_world_scenes += stats.recomputed_world_scenes;
            self.stats.graph_runs += stats.graph_runs;
            let Computed {
                intermediate,
                reused,
            } = result?;
            let charge = intermediate.retained_bytes(None)
                + scene.text.len()
                + scene.id.len()
                + size_of::<Entry>()
                + 256;
            if metadata.saturating_add(charge) <= self.budget {
                if reused {
                    let entry = self
                        .entries
                        .get_mut(&scene.id)
                        .expect("unchanged cache entry");
                    entry.data = intermediate.clone();
                    entry.charge = charge;
                } else {
                    self.entries.insert(
                        scene.id.clone(),
                        Entry {
                            text: scene.text.clone(),
                            data: intermediate.clone(),
                            charge,
                        },
                    );
                }
            } else {
                self.entries.remove(&scene.id);
            }
            data.push(intermediate);
        }
        self.stats.retained_bytes =
            metadata + self.entries.values().map(|e| e.charge).sum::<usize>();
        while self.stats.retained_bytes > self.budget && !self.entries.is_empty() {
            let (_, entry) = self.entries.pop_first().expect("nonempty cache");
            self.stats.retained_bytes -= entry.charge;
        }
        if self.entries.is_empty() {
            self.grammar = None;
            self.world = None;
            self.stats.retained_bytes = 0;
        } else {
            self.grammar = Some(prepared.grammar);
            self.world = Some(prepared.world);
        }
        self.stats.entries = self.entries.len();
        self.configuration = (!self.entries.is_empty()).then(|| m.configuration.clone());
        let data = data
            .iter()
            .zip(&m.scenes)
            .map(|(d, s)| (d, upstream.get(&s.id).and_then(|e| e.narrative.as_deref())))
            .collect::<Vec<_>>();
        let spare = self.budget.saturating_sub(self.stats.retained_bytes);
        if self.checkpoints.bytes > spare {
            self.checkpoints = Default::default();
        }
        self.reasoning.budget(spare / 2);
        self.checkpoints.budget = spare - spare / 2;
        let result = build_report(
            m,
            &data,
            &supplied_annotations,
            reasoning::DocumentProjections {
                supplied: document.as_ref(),
                continuity: None,
            },
            &mut self.reasoning,
            backend,
            true,
            &|| false,
            &mut self.checkpoints,
            &mut Default::default(),
            &mut Default::default(),
        );
        self.stats.retained_bytes += self.checkpoints.bytes + self.reasoning.bytes;
        result
    }
}

struct Computed {
    intermediate: Intermediate,
    /// The scene's cache entry still described it, so only its data may have changed.
    reused: bool,
}

/// The primary subtag of a BCP 47 tag, lowercased by the caller's comparison.
pub(super) fn primary_language(tag: &str) -> &str {
    tag.split(['-', '_']).next().unwrap_or(tag)
}

/// Languages that leave out a subject pronoun the verb already shows.
const PRO_DROP: [&str; 3] = ["es", "it", "pt"];

/// Whether rules that read grammar take it from each scene's parse: prose not in English.
fn needs_parse(config: &Configuration) -> bool {
    !primary_language(&config.language).eq_ignore_ascii_case("en")
}

/// Whether the scene is read from its parse.
pub(super) fn reads_parse(config: &Configuration, scene: &Scene) -> bool {
    !scene.words.is_empty() && needs_parse(config)
}

/// A digest of what the scene's narrator and repeated words are read from: its language and,
/// outside English, its parse. The same text is read again in another language or a new parse.
fn reading_key(config: &Configuration, scene: &Scene) -> [u8; 32] {
    use sha2::{Digest, Sha256};
    let mut digest = Sha256::new();
    hash_text(&mut digest, &config.language);
    if reads_parse(config, scene) {
        for word in &scene.words {
            for at in word.span {
                digest.update((at as u64).to_le_bytes());
            }
            digest.update(word.head.map_or(u64::MAX, |i| i as u64).to_le_bytes());
            for field in [&word.lemma, &word.upos, &word.feats, &word.deprel] {
                hash_text(&mut digest, field);
            }
        }
    }
    digest.finalize().into()
}

fn hash_text(hash: &mut sha2::Sha256, value: &str) {
    use sha2::Digest;
    hash.update((value.len() as u64).to_le_bytes());
    hash.update(value);
}

fn compute_scene(
    prepared: &Prepared,
    m: &Manuscript,
    scene: &Scene,
    entry: Option<&Entry>,
    local_valid: bool,
    evidence: upstream::SceneEvidence<'_>,
    stats: &mut CacheStats,
) -> Result<Computed> {
    let old = entry.filter(|e| e.text == scene.text).map(|e| &e.data);
    if old.is_none_or(|d| !d.same_graph(evidence.upstream))
        && let Some(g) = &evidence.upstream.narrative
    {
        upstream::validate_graph(g, &scene.text)?;
    }
    let intermediate = prepared.compute_upstream(
        &m.document_id,
        &m.configuration,
        scene,
        old,
        local_valid,
        GraphRead::Selected,
        stats,
        evidence,
    )?;
    Ok(Computed {
        intermediate,
        reused: old.is_some(),
    })
}

/// Runs `compute` for scenes `0..count` on the calling thread and as many others as
/// `uncached` bytes of text keep busy, and starts no scene once `proceed` is false.
/// `compute` says whether to go on after its scene. Returns the outcomes in scene order
/// without gaps, up to and including the first that said to stop.
pub(super) fn compute_scenes<T: Send>(
    count: usize,
    uncached: usize,
    proceed: impl Fn() -> bool + Sync,
    compute: impl Fn(usize) -> (T, bool) + Sync,
) -> Vec<T> {
    // A few milliseconds of analysis, well above the cost of starting a thread.
    const BYTES_PER_THREAD: usize = 8 * 1024;
    let next = AtomicUsize::new(0);
    // Scenes are claimed in order, so every scene before the last one claimed is computed.
    let work = || {
        let mut done = Vec::new();
        while proceed() {
            let i = next.fetch_add(1, Ordering::Relaxed);
            if i >= count {
                break;
            }
            let outcome = compute(i);
            if !outcome.1 {
                next.store(count, Ordering::Relaxed);
            }
            done.push((i, outcome));
        }
        done
    };
    let threads = (uncached / BYTES_PER_THREAD).min(count);
    let threads = if threads > 1 {
        threads.min(std::thread::available_parallelism().map_or(1, usize::from))
    } else {
        1
    };
    if threads == 1 {
        return work().into_iter().map(|(_, outcome)| outcome.0).collect();
    }
    let mut done = std::thread::scope(|scope| {
        // Where no thread can be started, the calling thread does all the work.
        let helpers = (1..threads)
            .map_while(|_| std::thread::Builder::new().spawn_scoped(scope, work).ok())
            .collect::<Vec<_>>();
        let mut done = work();
        for helper in helpers {
            match helper.join() {
                Ok(part) => done.extend(part),
                Err(panic) => std::panic::resume_unwind(panic),
            }
        }
        done
    });
    done.sort_unstable_by_key(|&(i, _)| i);
    let end = done
        .iter()
        .position(|(_, outcome)| !outcome.1)
        .map_or(done.len(), |i| i + 1);
    done.truncate(end);
    done.into_iter().map(|(_, outcome)| outcome.0).collect()
}

pub(super) fn interrupted() -> Error {
    Error::AnalysisFailed("analysis interrupted".into())
}

pub(super) enum GraphRead<'a> {
    Later,
    Selected,
    Continuity(&'a mut ContinuitySource),
}

pub(super) struct Prepared {
    grammar: Arc<GrammarDependencies>,
    world: Arc<WorldDependencies>,
    metadata: usize,
    parser: OnceLock<continuity::Parser>,
    lexicon: WordMatcher,
    graph_options: OnceLock<narrative_graph::Options>,
    methods: OnceLock<(String, String)>,
}
impl Prepared {
    pub(super) fn for_manuscript(m: &Manuscript) -> Self {
        Self::new(m, None, None)
    }
    fn new(
        m: &Manuscript,
        last_grammar: Option<&Arc<GrammarDependencies>>,
        last_world: Option<&Arc<WorldDependencies>>,
    ) -> Self {
        let c = &m.configuration;
        let gram = GrammarDependencies {
            selection: grammar::Selection {
                repetition: c.selected("NL-GRAMMAR-REPETITION")
                    && Severity::Warning >= c.minimum_severity,
                common_typos_only: c.rules.is_none() && c.selected("NL-GRAMMAR-SPELLING"),
                spelling: c.selected("NL-GRAMMAR-SPELLING")
                    && Severity::Suggestion >= c.minimum_severity,
                whitespace: c.selected("NL-GRAMMAR-WHITESPACE")
                    && Severity::Info >= c.minimum_severity,
                dictionary: Arc::new(c.dictionary.iter().map(|s| s.to_lowercase()).collect()),
            },
            limit: c.limits.scene_candidates,
        };
        let nli = c.nli != ModelPolicy::Disabled && c.selected("NL-CONTINUITY-NLI");
        let world = WorldDependencies {
            language: narrative_graph::Language::from_tag(&c.language).unwrap_or_default(),
            characters: m.known_characters.clone(),
            corrections: c.entity_corrections.clone(),
            limit: c.limits.scene_candidates.saturating_mul(2),
            selection: continuity::EventSelection {
                location: c.selected("NL-CONTINUITY-LOCKED")
                    && Severity::Warning >= c.minimum_severity,
                attribute: c.selected("NL-CONTINUITY-ATTRIBUTE")
                    && Severity::Warning >= c.minimum_severity
                    || nli,
                presence: nli,
                object: c.selected("NL-CONTINUITY-OBJECT")
                    && Severity::Warning >= c.minimum_severity,
            },
        };
        let grammar = last_grammar
            .filter(|g| ***g == gram)
            .cloned()
            .unwrap_or_else(|| Arc::new(gram));
        let world = last_world
            .filter(|w| ***w == world)
            .cloned()
            .unwrap_or_else(|| Arc::new(world));
        let metadata = grammar
            .selection
            .dictionary
            .iter()
            .map(|s| s.capacity() + std::mem::size_of::<String>() + 64)
            .sum::<usize>()
            + world.characters.iter().map(String::capacity).sum::<usize>()
            + world.characters.capacity() * std::mem::size_of::<String>()
            + world
                .corrections
                .iter()
                .map(|correction| {
                    correction.surface.capacity()
                        + match &correction.action {
                            crate::continuity::entity::CorrectionAction::Assign { canonical } => {
                                canonical.capacity()
                            }
                            _ => 0,
                        }
                })
                .sum::<usize>()
            + world.corrections.capacity()
                * std::mem::size_of::<crate::continuity::entity::EntityCorrection>()
            + std::mem::size_of::<GrammarDependencies>()
            + std::mem::size_of::<WorldDependencies>()
            + 64;
        Self {
            grammar,
            world,
            metadata,
            parser: OnceLock::new(),
            lexicon: lexicon(c),
            graph_options: OnceLock::new(),
            methods: OnceLock::new(),
        }
    }

    pub(super) fn refresh(&mut self, m: &Manuscript) -> bool {
        let mut next = Self::new(m, Some(&self.grammar), Some(&self.world));
        let grammar_changed = !Arc::ptr_eq(&next.grammar, &self.grammar);
        if Arc::ptr_eq(&next.world, &self.world) {
            next.parser = std::mem::take(&mut self.parser);
            next.graph_options = std::mem::take(&mut self.graph_options);
        }
        *self = next;
        grammar_changed
    }

    /// Whether `data` was extracted under the same cast, corrections and language.
    pub(super) fn reads_like(&self, data: &Intermediate) -> bool {
        let prior = &data.world.dependencies;
        Arc::ptr_eq(prior, &self.world)
            || (prior.language == self.world.language
                && prior.characters == self.world.characters
                && prior.corrections == self.world.corrections)
    }

    pub(super) fn graph_options(&self) -> &narrative_graph::Options {
        self.graph_options.get_or_init(|| {
            let mut opts = narrative_graph::Options {
                language: self.world.language,
                ..Default::default()
            };
            for name in &self.world.characters {
                opts.aliases.insert(name.clone(), graph_entity_id(name));
            }
            for (surface, decision) in
                crate::continuity::entity::identity_decisions(&self.world.corrections)
            {
                if let Some(canonical) = decision {
                    opts.aliases
                        .insert(surface.into(), graph_entity_id(canonical));
                } else {
                    opts.aliases.remove(surface);
                }
            }
            opts
        })
    }

    pub(super) fn methods(&self, config: &Configuration, scene: &Scene) -> (&str, String) {
        use sha2::{Digest, Sha256};
        let (graph, prose) = self.methods.get_or_init(|| {
            let mut hash = Sha256::new();
            let mut field = |value: &str| hash_text(&mut hash, value);
            field(&config.language);
            for name in &self.world.characters {
                field(name);
            }
            field("");
            for c in &self.world.corrections {
                field(&c.surface);
                field(match &c.action {
                    crate::continuity::entity::CorrectionAction::Assign { canonical } => canonical,
                    crate::continuity::entity::CorrectionAction::Reject => "",
                });
            }
            let graph = format!(
                "{}:{}",
                EvidenceSource::GRAPH,
                upstream::hex(&hash.finalize())
            );
            let mut hash = Sha256::new();
            hash_text(&mut hash, &config.language);
            hash.update((self.grammar.limit as u64).to_le_bytes());
            if self.grammar.selection.spelling {
                for term in &*self.grammar.selection.dictionary {
                    hash_text(&mut hash, term);
                }
            }
            (
                graph,
                format!(
                    "{}:{}",
                    EvidenceSource::MEASUREMENTS,
                    upstream::hex(&hash.finalize())
                ),
            )
        });
        let s = self.selection(config, scene);
        let flags = u8::from(s.spelling)
            | (u8::from(s.common_typos_only) << 1)
            | (u8::from(s.repetition) << 2)
            | (u8::from(s.whitespace) << 3);
        let mut method = format!("{prose}:{flags}");
        if s.repetition && reads_parse(config, scene) {
            method.push(':');
            method.push_str(&upstream::hex(&reading_key(config, scene)));
        }
        (graph, method)
    }

    pub(super) fn selection(&self, config: &Configuration, scene: &Scene) -> grammar::Selection {
        let mut selection = self.grammar.selection.clone();
        selection.repetition &= !scene.intentions.contains(&Intention::Repetition)
            && (!needs_parse(config) || reads_parse(config, scene));
        selection.spelling &= !scene.intentions.contains(&Intention::Dialect);
        selection
    }

    fn narrator(
        config: &Configuration,
        scene: &Scene,
        ranges: Option<&SceneMeasurements>,
        graph: &NarrativeGraphAnalysis,
        speech: &[[usize; 2]],
    ) -> crate::craft::narrator::Narrator {
        let language = primary_language(&config.language);
        let excluded = voice_spans(graph, speech);
        if language.eq_ignore_ascii_case("en") {
            return ranges.map_or_else(Default::default, |m| {
                crate::craft::narrator::read_ranges(&scene.text, &m.words, &excluded)
            });
        }
        if !reads_parse(config, scene) {
            return Default::default();
        }
        let pro_drop = PRO_DROP.iter().any(|l| language.eq_ignore_ascii_case(l));
        crate::craft::narrator::read_parsed(&scene.text, &scene.words, &excluded, pro_drop)
    }

    pub(super) fn compute_upstream(
        &self,
        document: &str,
        config: &Configuration,
        scene: &Scene,
        old: Option<&Intermediate>,
        local_valid: bool,
        graph_read: GraphRead<'_>,
        stats: &mut CacheStats,
        evidence: upstream::SceneEvidence<'_>,
    ) -> Result<Intermediate> {
        let upstream = evidence.upstream;
        let reading = reading_key(config, scene);
        let intentions = u8::from(scene.intentions.contains(&Intention::Repetition))
            | (u8::from(scene.intentions.contains(&Intention::Dialect)) * 2);
        let measured = upstream::measurement_key(upstream.readability, scene.text.len())?;
        let nonempty = !scene.text.trim().is_empty();
        let narrative = config.selected(reasoning::RULE);
        let voice = config.selected(super::narrator::RULE)
            && (!needs_parse(config) || reads_parse(config, scene));
        let read_graph = !matches!(graph_read, GraphRead::Later);
        let needs_graph = nonempty
            && (matches!(graph_read, GraphRead::Continuity(_))
                || config.chronology
                || narrative
                || voice
                || self.world.selection.enabled()
                || self.grammar.selection.spelling);
        let previous = old.filter(|d| self.reads_like(d) && d.same_graph(upstream));
        let absent = nonempty && upstream.narrative.is_none();
        let graph_missing = evidence.hosted && absent;
        // Dialogue metrics also cover unquoted script turns. A compact read
        // suffices when no other rule needs the document.
        let missing_read = !evidence.hosted
            && absent
            && match previous {
                Some(d) => d.graph.is_none() && (needs_graph || d.graph_deferred),
                None => {
                    needs_graph
                        || narrative_graph::has_dialogue_cues(&scene.text)
                        || self.world.language == narrative_graph::Language::English
                            && scene.text.contains(':')
                }
            };
        let graph_deferred = missing_read && !read_graph;
        let read_now = missing_read && read_graph;
        let world_hit = previous.is_some_and(|d| {
            Arc::ptr_eq(&d.world.dependencies, &self.world)
                && d.graph_deferred == graph_deferred
                && d.graph_missing == graph_missing
                && !read_now
                && d.graph_partial == evidence.partial
        });
        let same_product = old.is_some_and(|d| match evidence.measurements {
            Some(m) => d.ranges.as_ref().is_some_and(|prior| Arc::ptr_eq(prior, m)),
            None => !d.supplied_ranges && d.reading == reading,
        });
        let ranges_hit = same_product
            || old
                .and_then(|d| d.ranges.as_ref())
                .zip(evidence.measurements)
                .is_some_and(|(a, b)| a.same_ranges(b));
        let grammar_hit = old.is_some_and(|d| {
            d.reading == reading
                && Arc::ptr_eq(&d.grammar.dependencies, &self.grammar)
                && d.grammar.intentions == intentions
                && (same_product
                    || d.ranges.as_ref().and_then(|m| m.grammar.as_ref())
                        == evidence.measurements.and_then(|m| m.grammar.as_ref()))
        });
        let metrics_hit = ranges_hit && old.is_some_and(|d| d.measured == measured);
        let local_hit = local_valid
            && same_product
            && world_hit
            && grammar_hit
            && metrics_hit
            && old.is_some_and(|d| {
                d.local.intentions == scene.intentions && d.local.narrative_selected == narrative
            });
        if let Some(d) = old.filter(|_| local_hit) {
            stats.reused_scenes += 1;
            return Ok(d.clone());
        }
        let doc = OnceLock::new();
        let prose =
            || doc.get_or_init(|| Document::mechanical(&scene.id, &scene.text, Format::Plain));
        let ranges = if same_product {
            old.and_then(|d| d.ranges.clone())
        } else if let Some(m) = evidence.measurements {
            Some(Arc::clone(m))
        } else if evidence.hosted {
            None
        } else {
            Some(Arc::new(SceneMeasurements::standalone(
                prose(),
                &config.language,
            )))
        };
        let sentences = ranges
            .as_ref()
            .map(|m| m.sentences.clone())
            .unwrap_or_default();
        let grammar = if let Some(d) = old.filter(|_| grammar_hit) {
            d.grammar.clone()
        } else {
            let selection = self.selection(config, scene);
            let active =
                nonempty && (selection.repetition || selection.whitespace || selection.spelling);
            let supplied = ranges.as_ref().and_then(|m| m.grammar.as_ref());
            let missing = active && supplied.is_none() && evidence.hosted;
            let result = if let Some(g) = supplied {
                Arc::clone(g)
            } else if !active || missing {
                Arc::default()
            } else {
                let parse = reads_parse(config, scene).then(|| grammar::parsed(&scene.words));
                let token = evidence
                    .cancellation
                    .map(Cancellation::grammar_token)
                    .unwrap_or_default();
                let (findings, limited) = mechanics::check_selected(
                    prose(),
                    self.grammar.limit,
                    &selection,
                    parse.as_deref(),
                    &token,
                )
                .map_err(|message| {
                    if token.is_cancelled() {
                        interrupted()
                    } else {
                        Error::InvalidInput(message.into())
                    }
                })?;
                stats.recomputed_grammar_scenes += 1;
                Arc::new(Mechanics { findings, limited })
            };
            Arc::new(GrammarData {
                dependencies: self.grammar.clone(),
                intentions,
                result,
                missing,
                active,
            })
        };
        if evidence
            .cancellation
            .is_some_and(Cancellation::is_cancelled)
        {
            return Err(interrupted());
        }
        let compact =
            read_now && !needs_graph && scene.text.len() <= narrative_graph::error::TEXT_LIMIT;
        let graph_context = || {
            evidence
                .cancellation
                .map(Cancellation::graph_context)
                .unwrap_or_default()
        };
        let (graph, graph_bytes, graph_limited) = if read_now && !compact {
            let started =
                matches!(graph_read, GraphRead::Continuity(_)).then(std::time::Instant::now);
            stats.graph_runs += 1;
            let read = graph_chunks::extract(&scene.text, self.graph_options(), &graph_context())?;
            if let (GraphRead::Continuity(cost), Some(started)) = (graph_read, started) {
                cost.graph_runs += 1;
                cost.graph_ms += started.elapsed().as_secs_f64() * 1000.;
            }
            let charge = upstream::validate_graph(&read.document, &scene.text)?;
            (Some(Arc::new(read.document)), charge, !read.gaps.is_empty())
        } else if let Some(d) = previous {
            (d.graph.clone(), d.graph_bytes, d.graph_limited)
        } else {
            (None, 0, false)
        };
        let available = upstream.narrative.as_deref().or(graph.as_deref());
        let speech = if let Some(d) = previous.filter(|_| !read_now) {
            d.speech.clone()
        } else {
            let mut spans = if compact {
                stats.graph_runs += 1;
                narrative_graph::analyze_names_and_speech_in(
                    &scene.text,
                    self.graph_options(),
                    &graph_context(),
                )?
                .spoken
            } else {
                available
                    .into_iter()
                    .flat_map(|g| g.dialogue.spoken_passages().map(|(s, _)| s))
                    .collect()
            };
            merge_spans(&mut spans);
            Arc::new(spans)
        };
        let narrator = if !voice || ranges.is_none() || graph_limited || evidence.partial {
            Default::default()
        } else if let Some(d) = old.filter(|_| world_hit && ranges_hit && local_valid) {
            d.narrator.clone()
        } else {
            available.map_or_else(Default::default, |g| {
                Self::narrator(config, scene, ranges.as_deref(), g, &speech)
            })
        };
        let same_speech = world_hit || old.is_some_and(|d| d.speech == speech);
        let metrics = if let Some(d) = old.filter(|_| metrics_hit && same_speech) {
            d.metrics.clone()
        } else {
            let r = ranges.as_deref();
            if r.is_some() || upstream.readability.is_some() {
                stats.recomputed_metrics_scenes += 1;
            }
            let scores = upstream.readability.or_else(|| r.and_then(|m| m.scores));
            let word_count = scores.map_or_else(|| r.map_or(0, |m| m.words.len()), |m| m.words);
            let sentence_count = scores.map_or(sentences.len(), |m| m.sentences);
            let grade = scores.map_or(0.0, |s| s.flesch_kincaid_grade);
            let ratio = |n: usize, d: usize| {
                crate::substrate::utils::round2(crate::substrate::utils::safe_div(
                    n as f64, d as f64,
                ))
            };
            let (dialogue_ratio, tension) = if let Some(d) =
                old.filter(|d| ranges_hit && same_speech && d.metrics.word_count == word_count)
            {
                (d.metrics.dialogue_ratio, d.metrics.tension)
            } else if let Some(m) = r {
                let spoken: usize = speech
                    .iter()
                    .map(|&[a, b]| {
                        let start = m.words.partition_point(|w| w.start < a);
                        m.words[start..].partition_point(|w| w.end <= b)
                    })
                    .sum();
                (
                    ratio(spoken.min(word_count), word_count),
                    syntax_tension::analyze_ranges(
                        &scene.text,
                        &sentences,
                        &m.words,
                        &m.paragraphs,
                        &speech,
                    )
                    .score,
                )
            } else {
                (0., 0.)
            };
            SceneMetrics {
                scene_id: scene.id.clone(),
                word_count,
                sentence_count,
                grade,
                sentence_words: ratio(word_count, sentence_count),
                dialogue_ratio,
                tension,
            }
        };
        let reused = old.filter(|_| world_hit);
        let projected = reused.filter(|d| d.local.narrative_selected && narrative);
        let mut project = |claims: &[narrative_graph::ClaimContext<'_>]| -> Result<_> {
            let world = if let Some(d) = reused {
                d.world.clone()
            } else {
                let (mut events, presence) =
                    if let Some(g) = available.filter(|_| self.world.selection.enabled()) {
                        let parser = self.parser.get_or_init(|| {
                            continuity::Parser::new(&self.world.characters, &self.world.corrections)
                        });
                        stats.recomputed_world_scenes += 1;
                        parser.extract_bounded(
                            &scene.text,
                            g,
                            claims,
                            self.world.limit,
                            self.world.selection,
                        )
                    } else {
                        Default::default()
                    };
                let limited = events.len() > self.world.limit;
                events.truncate(self.world.limit);
                Arc::new(WorldData {
                    dependencies: self.world.clone(),
                    events,
                    presence,
                    limited,
                })
            };
            let projected = if !narrative || available.is_none() {
                Arc::default()
            } else if let Some(d) = projected {
                d.projected.clone()
            } else {
                let projected = reasoning::project(
                    document,
                    scene,
                    available,
                    config.limits.scene_candidates,
                    claims,
                )?;
                for observation in &projected.observations {
                    observation.validate(document)?;
                }
                Arc::new(projected)
            };
            Ok((world, projected))
        };
        let (world, projected) = if let Some(g) = available.filter(|_| {
            (reused.is_none() && self.world.selection.enabled())
                || (narrative && projected.is_none())
        }) {
            graph_document::with_claims(g, &scene.text, &config.entity_corrections, project)?
        } else {
            project(&[])?
        };
        if grammar_hit && world_hit && metrics_hit {
            stats.reused_scenes += 1;
        } else {
            stats.recomputed_scenes += 1;
        }
        static NEXT_EVIDENCE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let unmeasured =
            evidence.hosted && nonempty && evidence.measurements.is_none() && measured.is_none();
        let identity = reused
            .filter(|d| {
                d.unmeasured == unmeasured
                    && (Arc::ptr_eq(&d.sentences, &sentences) || d.sentences == sentences)
            })
            .map_or_else(
                || NEXT_EVIDENCE.fetch_add(1, Ordering::Relaxed),
                |d| d.identity,
            );
        let mut intermediate = Intermediate {
            identity,
            reading,
            supplied: upstream.narrative.as_ref().map(Arc::downgrade),
            supplied_ranges: evidence.measurements.is_some(),
            ranges,
            grammar,
            world,
            speech,
            metrics,
            measured,
            narrator,
            sentences,
            local: Arc::default(),
            graph,
            graph_bytes,
            graph_limited,
            graph_deferred,
            graph_missing,
            graph_partial: evidence.partial,
            unmeasured,
            projected,
        };
        intermediate.local = Arc::new(collect_local(
            document,
            config,
            scene,
            &intermediate,
            &self.lexicon,
        )?);
        Ok(intermediate)
    }
}

pub(super) fn voice_spans<'a>(
    graph: &NarrativeGraphAnalysis,
    speech: &'a [[usize; 2]],
) -> std::borrow::Cow<'a, [[usize; 2]]> {
    if graph.story.voices.is_empty() {
        return speech.into();
    }
    let mut voices = speech.to_vec();
    voices.extend(graph.story.voices.iter().flat_map(|v| &v.content));
    merge_spans(&mut voices);
    voices.into()
}

fn merge_spans(spans: &mut Vec<[usize; 2]>) {
    spans.sort_unstable();
    spans.dedup_by(|next, previous| {
        if next[0] <= previous[1] {
            previous[1] = previous[1].max(next[1]);
            true
        } else {
            false
        }
    });
}

pub(super) use crate::continuity::entity::graph_entity_id;

fn lexicon(config: &Configuration) -> WordMatcher {
    let terms = config
        .lexicon
        .iter()
        .flat_map(|s| crate::craft::lexicon::unicode_case_variants(s))
        .map(|variant| (variant.to_ascii_lowercase(), variant))
        .collect::<BTreeMap<_, _>>();
    WordMatcher::new(&terms.values().map(String::as_str).collect::<Vec<_>>())
}

fn grammar_selected(config: &Configuration) -> bool {
    [
        "NL-GRAMMAR-REPETITION",
        "NL-GRAMMAR-SPELLING",
        "NL-GRAMMAR-WHITESPACE",
    ]
    .iter()
    .any(|r| {
        config.selected(r)
            && match *r {
                "NL-GRAMMAR-REPETITION" => Severity::Warning,
                "NL-GRAMMAR-SPELLING" => Severity::Suggestion,
                _ => Severity::Info,
            } >= config.minimum_severity
    })
}

#[derive(Debug, Default)]
struct Local {
    narrative_selected: bool,
    intentions: Vec<Intention>,
    nonempty: bool,
    diagnostics: Vec<Diagnostic>,
    findings: Vec<Finding>,
}

impl Intermediate {
    fn same_graph(&self, upstream: &UpstreamScene) -> bool {
        match (&self.supplied, &upstream.narrative) {
            (None, None) => true,
            (Some(old), Some(new)) => old.ptr_eq(&Arc::downgrade(new)),
            _ => false,
        }
    }
    pub(super) fn grammar_status(&self) -> InputStatus {
        if self.grammar.missing {
            InputStatus::Missing
        } else if !self.grammar.active {
            InputStatus::Unused
        } else {
            InputStatus::Computed
        }
    }
    pub(super) fn local_findings(&self) -> &[Finding] {
        &self.local.findings
    }
    pub(super) fn local_diagnostics(&self) -> &[Diagnostic] {
        &self.local.diagnostics
    }
    pub(super) fn graph(&self) -> Option<&narrative_graph::DocumentAnalysis> {
        self.graph.as_deref()
    }
    pub(super) fn partial_graph(&self) -> bool {
        self.graph_partial || self.graph_limited
    }

    pub(super) fn nonempty(&self) -> bool {
        self.local.nonempty
    }
    /// Whether conclusions that rest on absent evidence are unsafe for this scene.
    pub(super) fn graph_incomplete(&self) -> bool {
        self.graph_missing || self.partial_graph() || self.graph_deferred
    }
    pub(super) fn metrics(&self) -> &SceneMetrics {
        &self.metrics
    }
}

pub(super) const GRAPH_MISSING: &str = "graph_evidence_missing";
const GRAPH_PARTIAL: &str = "graph_evidence_partial";
const GRAMMAR_MISSING: &str = "grammar_evidence_missing";
const UNMEASURED: &str = "measurements_missing";

impl Coverage {
    pub(super) fn has_input_gap(&self) -> bool {
        self.diagnostics.iter().any(|reason| {
            matches!(
                reason.as_str(),
                GRAPH_MISSING
                    | GRAPH_PARTIAL
                    | GRAMMAR_MISSING
                    | UNMEASURED
                    | "graph_evidence_incomplete"
            )
        })
    }
}

fn collect_local(
    document: &str,
    config: &Configuration,
    scene: &Scene,
    d: &Intermediate,
    lexicon: &WordMatcher,
) -> Result<Local> {
    let mut local = Local {
        narrative_selected: config.selected(reasoning::RULE),
        intentions: scene.intentions.clone(),
        nonempty: !scene.text.trim().is_empty(),
        ..Local::default()
    };
    if d.graph_limited {
        local.diagnostics.push(Diagnostic {
            code: "graph_text_limit".into(),
            message: format!(
                "Scene text exceeds {} bytes; Narrative Graph analysed the scene in separate sections. References across section boundaries may be missed.",
                narrative_graph::error::TEXT_LIMIT
            ),
            scene_ids: vec![scene.id.clone()],
        });
    }
    for (reported, code, message) in [
        (
            d.world.presence_limited(),
            "presence_candidate_limit",
            "Scene presence evidence exceeds the selected candidate limit.",
        ),
        (
            d.graph_missing,
            GRAPH_MISSING,
            "The host has not supplied the scene's Narrative Graph evidence.",
        ),
        (
            d.graph_partial,
            GRAPH_PARTIAL,
            "The supplied Narrative Graph evidence leaves part of the scene unread.",
        ),
        (
            d.unmeasured,
            UNMEASURED,
            "The host has not supplied the scene's measurements.",
        ),
        (
            d.grammar.missing,
            GRAMMAR_MISSING,
            "The host has not supplied the selected grammar checks.",
        ),
    ] {
        if reported {
            local.diagnostics.push(Diagnostic {
                code: code.into(),
                message: message.into(),
                scene_ids: vec![scene.id.clone()],
            });
        }
    }
    let offsets = std::cell::LazyCell::new(|| {
        crate::substrate::offsets::OffsetIndex::new(&scene.text)
            .expect("validated scene length fits a u32")
    });
    if grammar_selected(config) {
        if d.grammar.result.limited {
            local.diagnostics.push(Diagnostic {
                code: "grammar_candidate_limit".into(),
                message: format!(
                    "Scene grammar candidates exceed {}.",
                    config.limits.scene_candidates
                ),
                scene_ids: vec![scene.id.clone()],
            });
        }
        for g in &d.grammar.result.findings {
            local.findings.push(finding::adapt_grammar_indexed(
                document, &scene.id, &offsets, g,
            )?);
        }
    }
    if !d.unmeasured && d.metrics.word_count >= config.min_scene_words() {
        if config.selected("NL-READABILITY-COMPLEX")
            && d.metrics.grade > config.max_grade()
            && !scene.intentions.contains(&Intention::ComplexProse)
        {
            local.findings.push(finding(
                document,
                "NL-READABILITY-COMPLEX",
                "readability",
                Severity::Suggestion,
                format!(
                    "Scene grade {:.1} exceeds the configured maximum {:.1}.",
                    d.metrics.grade,
                    config.max_grade()
                ),
                "Review sentence length and vocabulary against the intended audience.",
                0.8,
                Scope::Scene {
                    scene_id: scene.id.clone(),
                },
                sample_evidence(document, scene, d),
            ));
        }
        if config.selected("NL-PACING-LONG")
            && d.metrics.sentence_words > config.max_sentence_words()
            && !scene.intentions.contains(&Intention::LongSentences)
        {
            local.findings.push(finding(
                document,
                "NL-PACING-LONG",
                "pacing",
                Severity::Suggestion,
                format!(
                    "Scene averages {:.1} words per sentence, above {:.1}.",
                    d.metrics.sentence_words,
                    config.max_sentence_words()
                ),
                "Review sentence boundaries and the intended pace.",
                0.8,
                Scope::Scene {
                    scene_id: scene.id.clone(),
                },
                sample_evidence(document, scene, d),
            ));
        }
    }
    if config.selected("NL-PROSE-LEXICON") && !config.lexicon.is_empty() {
        for (index, word) in lexicon.find_iter(&scene.text).enumerate() {
            if index == config.limits.scene_candidates {
                local.diagnostics.push(Diagnostic {
                    code: "lexicon_candidate_limit".into(),
                    message: format!(
                        "Scene editorial-term candidates exceed {}.",
                        config.limits.scene_candidates
                    ),
                    scene_ids: vec![scene.id.clone()],
                });
                break;
            }
            local.findings.push(finding(
                document,
                "NL-PROSE-LEXICON",
                "prose",
                Severity::Suggestion,
                "Author-configured editorial term.".into(),
                "Review this term against your lexicon.",
                0.8,
                Scope::Passage {
                    scene_id: scene.id.clone(),
                },
                vec![Evidence::indexed(
                    document,
                    &scene.id,
                    &offsets,
                    word.start,
                    word.end,
                    EvidenceRole::Primary,
                )?],
            ));
        }
    }
    Ok(local)
}

pub(super) fn finding(
    document_id: &str,
    rule: &str,
    analyzer: &str,
    severity: Severity,
    message: String,
    suggestion: &str,
    confidence: f64,
    scope: Scope,
    evidence: Vec<Evidence>,
) -> Finding {
    Finding {
        document_id: document_id.into(),
        rule_id: rule.into(),
        analyzer: analyzer.into(),
        severity,
        message,
        suggestion: suggestion.into(),
        confidence: Confidence::heuristic(
            confidence,
            "manuscript-v1; uncalibrated engineering score",
        ),
        scope,
        evidence,
        fingerprint: String::new(),
    }
}
fn sample_evidence(document: &str, scene: &Scene, d: &Intermediate) -> Vec<Evidence> {
    d.sentences
        .iter()
        .max_by_key(|(start, end)| end - start)
        .map(|&(start, end)| {
            let end = scene.text[start..end]
                .char_indices()
                .nth(512)
                .map_or(end, |(offset, _)| start + offset);
            Evidence::new(
                document,
                &scene.id,
                &scene.text,
                start,
                end,
                EvidenceRole::Context,
            )
            .expect("original sentence sample")
        })
        .into_iter()
        .collect()
}
/// The coverage diagnostic of the chosen rules the manuscript's language leaves unassessed.
pub(super) const LANGUAGE_NOT_SUPPORTED: &str = "language_not_supported";

pub(super) fn build_report(
    m: &Manuscript,
    data: &[semantic::SceneData<'_>],
    annotations: &reasoning::Annotations,
    documents: reasoning::DocumentProjections<'_>,
    reading_cache: &mut reasoning::ReasoningCache,
    backend: &dyn InferenceBackend,
    deep: bool,
    cancelled: &dyn Fn() -> bool,
    continuity_cache: &mut continuity::Checkpoints,
    model_cache: &mut semantic::ModelCache,
    evidence_index: &mut semantic::EvidenceIndex,
) -> Result<Report> {
    let config = &m.configuration;
    let mut collector = super::collector::Collector::new(m);
    let mut diagnostics = Vec::new();
    let mut coverage = Vec::new();
    let unassessed: Vec<String> = RuleId::ALL
        .iter()
        .filter(|rule| rule.definition().facade_available && config.chosen(rule.as_str()))
        .filter(|rule| !rule.supports(&config.language))
        .map(|rule| rule.as_str().into())
        .collect();
    if !unassessed.is_empty() {
        coverage.push(Coverage {
            analyzer: "language".into(),
            status: Status::Unavailable,
            total_units: unassessed.len(),
            analyzed_units: 0,
            unit: "rules".into(),
            diagnostics: std::iter::once(LANGUAGE_NOT_SUPPORTED.into())
                .chain(unassessed)
                .collect(),
        });
    }
    let grammar_selected = grammar_selected(config);
    let narrator_selected = config.selected(super::narrator::RULE);
    let mut unparsed = 0;
    let mut voice_ready = 0;
    let mut ranges_missing = false;
    let mut graph_missing = false;
    let mut graph_partial = false;
    let mut all_nonlinear = true;
    let mut open_ending = false;
    let mut purposes_supplied = false;
    let mut metrics = Vec::with_capacity(data.len());
    let (mut words, mut spoken) = (0., 0.);
    let mut nonempty = 0;
    let mut sufficient = 0;
    let mut unmeasured = 0;
    let mut missing_grammar = 0;
    for (scene, &(d, _)) in m.scenes.iter().zip(data) {
        if cancelled() {
            return Err(interrupted());
        }
        let count = d.metrics.word_count as f64;
        words += count;
        spoken += count * d.metrics.dialogue_ratio;
        metrics.push(&d.metrics);
        purposes_supplied |= !scene.purpose.trim().is_empty();
        if d.local.nonempty {
            nonempty += 1;
            let missing_parse = needs_parse(config) && scene.words.is_empty();
            unparsed += usize::from(missing_parse);
            unmeasured += usize::from(d.unmeasured);
            missing_grammar += usize::from(d.grammar.missing);
            sufficient +=
                usize::from(!d.unmeasured && d.metrics.word_count >= config.min_scene_words());
            all_nonlinear &= scene.intentions.contains(&Intention::Nonlinear);
            open_ending = scene.intentions.contains(&Intention::OpenEnding);
            voice_ready +=
                usize::from(!missing_parse && d.ranges.is_some() && !d.graph_incomplete());
            ranges_missing |= d.ranges.is_none();
            graph_missing |= d.graph_missing;
            graph_partial |= d.partial_graph();
        }
        diagnostics.extend(d.local.diagnostics.iter().cloned());
    }
    let found = data.iter().flat_map(|(d, _)| &d.local.findings);
    let input_gaps = || {
        ranges_missing
            .then_some(UNMEASURED)
            .into_iter()
            .chain(graph_missing.then_some(GRAPH_MISSING))
            .chain(graph_partial.then_some(GRAPH_PARTIAL))
    };
    let speech_ready = input_gaps().next().is_none();
    let voiced = if speech_ready && missing_grammar == 0 {
        let speech = crate::substrate::utils::safe_div(spoken, words).min(1.0);
        super::collector::voiced(&m.scenes, data, speech, found.clone())
    } else {
        BTreeSet::new()
    };
    let mut local = super::collector::merge_spelling(
        config,
        found.filter(|f| {
            f.rule_id != super::collector::SPELLING
                || f.evidence
                    .first()
                    .is_none_or(|e| !voiced.contains(&e.quote.to_lowercase()))
        }),
    );
    if unmeasured == 0 {
        super::style::judge(&m.document_id, config, &metrics, &mut local);
    }
    let narrators = super::narrator::judge(&m.document_id, config, &m.scenes, data)?;
    let narrators_judged = narrators.is_some();
    local.extend(narrators.into_iter().flatten());
    for f in local {
        collector.emit(f);
    }
    for (analyzer, selected, analyzed) in [
        ("grammar", grammar_selected, nonempty - missing_grammar),
        (
            "readability",
            config.selected("NL-READABILITY-COMPLEX"),
            sufficient,
        ),
        ("pacing", config.selected("NL-PACING-LONG"), sufficient),
        (
            "prose",
            config.selected("NL-PROSE-LEXICON") && !config.lexicon.is_empty(),
            nonempty,
        ),
    ] {
        coverage.push(Coverage {
            diagnostics: if !selected {
                vec!["rule_not_selected_or_lexicon_empty".into()]
            } else if analyzer == "grammar" && missing_grammar > 0 {
                vec![GRAMMAR_MISSING.into()]
            } else {
                let short =
                    (analyzed + unmeasured < nonempty).then_some("below_minimum_scene_words");
                let unmeasured = (analyzed < nonempty && unmeasured > 0).then_some(UNMEASURED);
                short
                    .into_iter()
                    .chain(unmeasured)
                    .map(Into::into)
                    .collect()
            }
            .into_iter()
            // Repeated words go unjudged in scenes without a parse; the other checks still run.
            .chain(
                (analyzer == "grammar" && unparsed > 0 && config.selected("NL-GRAMMAR-REPETITION"))
                    .then(|| super::narrator::UNPARSED.into()),
            )
            .collect(),
            ..Coverage::scenes(analyzer, selected, analyzed, nonempty, m.scenes.len())
        });
    }
    coverage.push(Coverage {
        diagnostics: if !narrator_selected {
            vec!["rule_not_selected".into()]
        } else {
            (!narrators_judged && voice_ready == nonempty)
                .then_some(super::narrator::TOO_FEW)
                .into_iter()
                .chain((unparsed > 0).then_some(super::narrator::UNPARSED))
                .chain(input_gaps())
                .map(Into::into)
                .collect()
        },
        ..Coverage::scenes(
            "voice",
            narrator_selected,
            if narrators_judged { voice_ready } else { 0 },
            nonempty,
            m.scenes.len(),
        )
    });
    let structure_selected = config.selected("NL-STRUCTURE-MISSING-BEAT");
    let enough_scenes = nonempty >= config.thresholds.min_structure_scenes.unwrap_or(3);
    let nonlinear = nonempty > 0 && all_nonlinear;
    let structure_available = enough_scenes && purposes_supplied && speech_ready;
    if structure_selected && structure_available && !nonlinear {
        let report = crate::structure::structure::validate_structure(
            &config.structure_template,
            data.iter()
                .map(|(d, _)| d.metrics.tension / syntax_tension::MAX_SCORE)
                .collect(),
            m.scenes.iter().map(|s| s.purpose.clone()).collect(),
        )?;
        for beat in report.missing_beats {
            if open_ending
                && ["resolution", "return", "final image", "denouement"]
                    .iter()
                    .any(|word| beat.to_lowercase().contains(word))
            {
                continue;
            }
            collector.emit(finding(
                &m.document_id,
                "NL-STRUCTURE-MISSING-BEAT",
                "structure",
                Severity::Suggestion,
                format!(
                    "Template {} has no supported match for {beat}.",
                    config.structure_template
                ),
                "Name the beat in a scene's purpose, or review whether this template suits the manuscript.",
                0.8,
                Scope::Manuscript {
                    scene_ids: m.scenes.iter().map(|s| s.id.clone()).collect(),
                },
                Vec::new(),
            ));
        }
    }
    coverage.push(Coverage {
        diagnostics: if !structure_selected {
            vec!["rule_not_selected".into()]
        } else if nonlinear {
            vec!["author_intends_nonlinear_structure".into()]
        } else if !enough_scenes {
            vec!["below_minimum_structure_scenes".into()]
        } else if !purposes_supplied {
            vec![super::comparison::NO_PURPOSES.into()]
        } else if !speech_ready {
            input_gaps().map(Into::into).collect()
        } else if open_ending {
            vec!["author_intends_open_ending".into()]
        } else {
            Vec::new()
        },
        ..Coverage::scenes(
            "structure",
            structure_selected && !nonlinear,
            if structure_available { nonempty } else { 0 },
            nonempty,
            m.scenes.len(),
        )
    });
    let physical = [
        "NL-CONTINUITY-LOCKED",
        "NL-CONTINUITY-ATTRIBUTE",
        "NL-CONTINUITY-OBJECT",
    ]
    .iter()
    .any(|r| config.selected(r));
    let (chronology, mut world_coverage) = continuity::analyze(
        m,
        data,
        nonempty,
        &mut |f| collector.emit(f),
        &mut diagnostics,
        cancelled,
        continuity_cache,
    )?;
    if !physical {
        world_coverage.status = Status::Unavailable;
        world_coverage.analyzed_units = 0;
        world_coverage.diagnostics.push("rules_not_selected".into());
    }
    coverage.push(world_coverage);
    let (reading, narrative_coverage) = reasoning::analyze(
        m,
        data,
        annotations,
        documents,
        reading_cache,
        cancelled,
        &mut |f| collector.emit(f),
    )?;
    coverage.push(narrative_coverage);
    let (model_identities, _) = analyze_nli(
        m,
        &|index| data[index],
        &chronology,
        backend,
        model_cache,
        evidence_index,
        deep,
        cancelled,
        &|| false,
        &|_| false,
        &mut |f| collector.emit(f),
        &mut coverage,
    )?;
    finish_report(
        Report {
            schema_version: "2".into(),
            configuration: Some(config.clone()),
            model_identities,
            document_id: m.document_id.clone(),
            scene_ids: m.scenes.iter().map(|s| s.id.clone()).collect(),
            summary: ReportSummary::default(),
            findings: Vec::new(),
            suppressed: Vec::new(),
            metrics: data.iter().map(|(d, _)| d.metrics.clone()).collect(),
            coverage,
            diagnostics,
            chronology,
            narrative: config.selected(reasoning::RULE).then_some(reading),
        },
        collector,
    )
}

fn finish_report(mut report: Report, collector: super::collector::Collector<'_>) -> Result<Report> {
    (report.findings, report.suppressed, report.summary) = collector.finish();
    let summary = &report.summary;
    if summary.omitted_findings > 0 || summary.omitted_suppressed > 0 {
        report.diagnostics.push(Diagnostic {
            code: "finding_limit".into(),
            message: format!("{} active and {} suppressed findings omitted; total severity counts remain available.",
                summary.omitted_findings, summary.omitted_suppressed),
            scene_ids: Vec::new(),
        });
    }
    const MAX_DIAGNOSTICS: usize = 100_000;
    if report.diagnostics.len() > MAX_DIAGNOSTICS {
        let omitted = report.diagnostics.len() - (MAX_DIAGNOSTICS - 1);
        report.diagnostics.truncate(MAX_DIAGNOSTICS - 1);
        report.diagnostics.push(Diagnostic {
            code: "finding_limit".into(),
            message: format!("{omitted} diagnostics omitted at the report limit."),
            scene_ids: Vec::new(),
        });
    }
    let graph_gap = report
        .diagnostics
        .iter()
        .find_map(|d| match d.code.as_str() {
            GRAPH_MISSING => Some(GRAPH_MISSING),
            GRAPH_PARTIAL | "graph_text_limit" => Some(GRAPH_PARTIAL),
            _ => None,
        });
    let spelling = report.configuration.as_ref().is_some_and(|c| {
        c.selected(super::collector::SPELLING) && Severity::Suggestion >= c.minimum_severity
    });
    for coverage in &mut report.coverage {
        if let Some(reason) = graph_gap
            && coverage.status != Status::Unavailable
            && !coverage.has_input_gap()
            && (matches!(
                coverage.analyzer.as_str(),
                "narrative" | "continuity" | "nli"
            ) || (spelling && coverage.analyzer == "grammar"))
        {
            coverage.diagnostics.push(reason.into());
        }
        if coverage.status != Status::Complete {
            continue;
        }
        let partial = report.diagnostics.iter().any(|d| match d.code.as_str() {
            "finding_limit" => true,
            "grammar_candidate_limit" => coverage.analyzer == "grammar",
            "presence_candidate_limit" => coverage.analyzer == "nli",
            "lexicon_candidate_limit" => coverage.analyzer == "prose",
            "world_candidate_limit" | "chronology_ambiguous" | "ambiguous_constraint" => {
                coverage.analyzer == "continuity"
            }
            _ => false,
        });
        if partial || coverage.has_input_gap() {
            coverage.status = Status::HeuristicFallback;
        }
    }
    // Every observation was checked when its scene, annotation or document evidence was read.
    report.validate_assembled()?;
    debug_assert!(report.validate().is_ok());
    Ok(report)
}

/// `baseline` with the model's findings, and whether pairs are left to score because `expired`
/// turned true on the way. Pairs in `first` scenes are scored before the others.
pub(super) fn deepen_report<'a>(
    manuscript: &Manuscript,
    data: &dyn Fn(usize) -> semantic::SceneData<'a>,
    baseline: &Report,
    backend: &dyn InferenceBackend,
    cancelled: &dyn Fn() -> bool,
    expired: &dyn Fn() -> bool,
    first: &dyn Fn(usize) -> bool,
    model: &mut semantic::ModelCache,
    evidence: &mut semantic::EvidenceIndex,
) -> Result<(Report, bool)> {
    let seed = || {
        let mut report = baseline.clone();
        let mut collector = super::collector::Collector::new(manuscript);
        collector.seed(&mut report);
        report.diagnostics.retain(|d| d.code != "finding_limit");
        (report, collector)
    };
    let mut coverage = baseline
        .coverage
        .iter()
        .filter(|c| c.analyzer != "nli")
        .cloned()
        .collect();
    let mut combined = None;
    let (model_identities, pending) = analyze_nli(
        manuscript,
        data,
        &baseline.chronology,
        backend,
        model,
        evidence,
        true,
        cancelled,
        expired,
        first,
        &mut |finding| combined.get_or_insert_with(seed).1.emit(finding),
        &mut coverage,
    )?;
    let (mut report, collector) = combined.unwrap_or_else(seed);
    report.coverage = coverage;
    report.model_identities = model_identities;
    Ok((finish_report(report, collector)?, pending))
}

fn analyze_nli<'a>(
    m: &Manuscript,
    data: &dyn Fn(usize) -> semantic::SceneData<'a>,
    chronology: &ChronologyReport,
    backend: &dyn InferenceBackend,
    cache: &mut semantic::ModelCache,
    evidence_index: &mut semantic::EvidenceIndex,
    deep: bool,
    cancelled: &dyn Fn() -> bool,
    expired: &dyn Fn() -> bool,
    first: &dyn Fn(usize) -> bool,
    emit: &mut dyn FnMut(Finding),
    coverage: &mut Vec<Coverage>,
) -> Result<(Vec<ModelIdentity>, bool)> {
    let config = &m.configuration;
    let disabled = config.nli == ModelPolicy::Disabled || !config.selected("NL-CONTINUITY-NLI");
    if disabled || !deep {
        coverage.push(Coverage {
            analyzer: "nli".into(),
            status: Status::Unavailable,
            total_units: 0,
            analyzed_units: 0,
            unit: "candidate_pairs".into(),
            diagnostics: vec![
                if disabled {
                    "model_analysis_disabled_or_rule_not_selected"
                } else {
                    "deep_analysis_pending"
                }
                .into(),
            ],
        });
        return Ok((Vec::new(), false));
    }
    let mut model_identities = Vec::new();
    let mut pending = false;
    let limits = &config.limits;
    let selected = evidence_index.select(m, data, chronology, &|| cancelled() || expired())?;
    let total_pairs = selected.pairs.len() + selected.skipped;
    let mut pairs = selected.pairs.iter().copied().collect::<Vec<_>>();
    pairs.sort_unstable_by_key(|&(prior, current)| (current, prior));
    let mut cov = Coverage {
        analyzer: "nli".into(),
        status: Status::Unavailable,
        total_units: total_pairs,
        analyzed_units: 0,
        unit: "candidate_pairs".into(),
        diagnostics: Vec::new(),
    };
    if pairs.is_empty() {
        cov.status = Status::InsufficientInput;
        cov.diagnostics
            .push("no_compatible_contradiction_candidates".into());
    } else {
        let result = cache.infer(backend, m, data, &pairs, cancelled, expired, first);
        if cancelled() {
            return Err(interrupted());
        }
        match result {
            Ok((output, identity)) => {
                let scored = output.iter().flatten().count();
                pending = scored < pairs.len();
                model_identities.push(identity);
                cov.status = Status::Complete;
                cov.analyzed_units = scored;
                for (((i, a, b), (j, c, d)), probs) in pairs.iter().zip(output) {
                    let Some(probs) = probs else {
                        continue;
                    };
                    if probs[0] >= config.thresholds.nli_contradiction.unwrap_or(0.8)
                        && probs[0] > probs[1]
                        && probs[0] > probs[2]
                    {
                        let mut f = finding(
                            &m.document_id,
                            "NL-CONTINUITY-NLI",
                            "continuity",
                            Severity::Warning,
                            "Local NLI model identifies a possible contradiction.".into(),
                            "Review both passages, chronology, and speaker reliability.",
                            probs[0],
                            Scope::Passage {
                                scene_id: m.scenes[*j].id.clone(),
                            },
                            vec![
                                Evidence::new(
                                    &m.document_id,
                                    &m.scenes[*j].id,
                                    &m.scenes[*j].text,
                                    *c,
                                    *d,
                                    EvidenceRole::Primary,
                                )?,
                                Evidence::new(
                                    &m.document_id,
                                    &m.scenes[*i].id,
                                    &m.scenes[*i].text,
                                    *a,
                                    *b,
                                    EvidenceRole::Conflict,
                                )?,
                            ],
                        );
                        f.confidence = Confidence {
                            score: probs[0],
                            source: ConfidenceSource::Model,
                            method: format!(
                                "nli-3class-contradiction-neutral-entailment; {}",
                                config.model_revision
                            ),
                            calibration_id: None,
                        };
                        emit(f);
                    }
                }
                if pairs.len() < total_pairs {
                    cov.status = Status::HeuristicFallback;
                    cov.diagnostics.push(format!(
                        "candidate_limit; max_pairs={}, candidates_per_scene={}, model_input_bytes={}",
                        limits.nli_pairs, limits.nli_sentences_per_scene, limits.model_input_bytes
                    ));
                }
                if pending {
                    cov.status = Status::HeuristicFallback;
                    cov.diagnostics.push("deep_analysis_pending".into());
                }
            }
            Err(error) => {
                cov.status = match error.kind {
                    FailureKind::Unavailable => Status::Unavailable,
                    _ => Status::ExecutionFailure,
                };
                cov.diagnostics.push(error.code);
            }
        }
    }
    // A model with nothing to score has not failed to deliver.
    let nothing_to_score = total_pairs == 0 && cov.status == Status::InsufficientInput;
    if config.nli == ModelPolicy::Required
        && cov.status != Status::Complete
        && !nothing_to_score
        && !pending
    {
        return Err(Error::AnalysisFailed(format!(
            "required NLI capability incomplete: {}",
            cov.diagnostics.join(", ")
        )));
    }
    if !disabled
        && config.nli == ModelPolicy::Fallback
        && matches!(cov.status, Status::Unavailable | Status::ExecutionFailure)
        && let Some(c) = coverage
            .iter_mut()
            .find(|c| c.analyzer == "continuity" && c.analyzed_units > 0)
    {
        c.status = Status::HeuristicFallback;
        c.diagnostics
            .push("optional_nli_unavailable_or_failed; explicit_state_heuristics_used".into());
    }
    coverage.push(cov);
    Ok((model_identities, pending))
}

#[cfg(test)]
mod compute_scenes_tests {
    use super::*;

    #[test]
    fn narrative_graph_reads_in_the_manuscript_language() {
        let mut m = Manuscript {
            document_id: "book".into(),
            scenes: vec![Scene::new("s0", "Elena llegó.")],
            known_characters: Vec::new(),
            configuration: Configuration::default(),
        };
        for (tag, language) in [
            ("en", narrative_graph::Language::English),
            ("es-MX", narrative_graph::Language::Spanish),
            ("zh-Hant", narrative_graph::Language::Chinese),
            ("fr-CA", narrative_graph::Language::French),
            ("nl", narrative_graph::Language::English),
        ] {
            m.configuration.language = tag.into();
            let prepared = Prepared::for_manuscript(&m);
            assert_eq!(prepared.graph_options().language, language, "{tag}");
        }
    }

    #[test]
    fn scenes_finished_before_a_stop_have_no_gaps() {
        for uncached in [0, usize::MAX] {
            let started = AtomicUsize::new(0);
            let outcomes = compute_scenes(
                64,
                uncached,
                || started.load(Ordering::Relaxed) < 20,
                |i| {
                    started.fetch_add(1, Ordering::Relaxed);
                    std::thread::sleep(std::time::Duration::from_micros(64 - i as u64));
                    (i, true)
                },
            );
            assert!((20..64).contains(&outcomes.len()) || uncached != 0 && outcomes.len() == 64);
            assert!(outcomes.iter().copied().eq(0..outcomes.len()));
            assert!(compute_scenes(64, uncached, || false, |i| (i, true)).is_empty());
        }
    }

    #[test]
    fn outcomes_keep_scene_order_and_stop_at_the_first_failure() {
        for uncached in [0, usize::MAX] {
            for failures in [vec![], vec![0], vec![63], vec![40, 17, 23]] {
                let outcomes = compute_scenes(
                    64,
                    uncached,
                    || true,
                    |i| {
                        let stats = CacheStats {
                            entries: i,
                            ..Default::default()
                        };
                        std::thread::sleep(std::time::Duration::from_micros(64 - i as u64));
                        let result = if failures.contains(&i) {
                            Err(interrupted())
                        } else {
                            Ok(())
                        };
                        let go_on = result.is_ok();
                        ((result, stats), go_on)
                    },
                );
                let first = failures.iter().min();
                assert_eq!(outcomes.len(), first.map_or(64, |f| f + 1));
                assert!(outcomes.iter().enumerate().all(|(i, o)| o.1.entries == i));
                let failed = outcomes.iter().position(|o| o.0.is_err());
                assert_eq!(failed.as_ref(), first);
            }
        }
    }
}
