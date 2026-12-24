use super::*;
use crate::{
    Error, Result,
    craft::{grammar, lexicon::WordMatcher, readability, syntax_tension},
    onnx::{self, InferenceBackend, checked::FailureKind, model::ModelIdentity},
};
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
    findings: Vec<grammar::GrammarFinding>,
    limited: bool,
}
#[derive(Debug, Clone)]
pub(super) struct WorldData {
    dependencies: Arc<WorldDependencies>,
    pub(super) events: Vec<continuity::Event>,
    pub(super) limited: bool,
}
#[derive(Debug, Clone)]
pub(super) struct Intermediate {
    pub(super) identity: u64,
    grammar: Arc<GrammarData>,
    pub(super) world: Arc<WorldData>,
    metrics: SceneMetrics,
    pub(super) narrator: crate::craft::narrator::Narrator,
    pub(super) sentences: Arc<Vec<(usize, usize)>>,
    local: Arc<Local>,
    graph: Option<Arc<narrative_graph::DocumentAnalysis>>,
    graph_bytes: usize,
    /// Narrative Graph analysed only a prefix of the scene (the text exceeds its limit).
    graph_limited: bool,
    pub(super) projected: Arc<reasoning::Projected>,
}
impl Intermediate {
    pub(super) fn retained_bytes(&self) -> usize {
        std::mem::size_of::<Self>()
            + self.metrics.scene_id.capacity()
            + self.narrator.retained_bytes()
            + self.sentences.capacity() * std::mem::size_of::<(usize, usize)>()
            + std::mem::size_of::<GrammarData>()
            + self.grammar.findings.capacity() * std::mem::size_of::<grammar::GrammarFinding>()
            + self
                .grammar
                .findings
                .iter()
                .map(|g| {
                    g.message.capacity()
                        + g.replacements.capacity() * std::mem::size_of::<String>()
                        + g.replacements.iter().map(String::capacity).sum::<usize>()
                })
                .sum::<usize>()
            + std::mem::size_of::<WorldData>()
            + self.world.events.capacity() * std::mem::size_of::<continuity::Event>()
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
    supplied: Option<std::sync::Weak<narrative_graph::DocumentAnalysis>>,
    measured: Option<[u64; 7]>,
    /// [`reading_key`] of the scene.
    reading: u64,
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
                    upstream.get(&scene.id).unwrap_or(&empty),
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
            let Computed {
                intermediate,
                supplied,
                measured,
                reading,
                reused,
            } = result?;
            let charge = intermediate.retained_bytes()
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
                            supplied,
                            measured,
                            reading,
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
    supplied: Option<std::sync::Weak<narrative_graph::DocumentAnalysis>>,
    measured: Option<[u64; 7]>,
    reading: u64,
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
fn reads_parse(config: &Configuration, scene: &Scene) -> bool {
    !scene.words.is_empty() && needs_parse(config)
}

/// A digest of what the scene's narrator and repeated words are read from: its language and,
/// outside English, its parse. The same text is read again in another language or a new parse.
fn reading_key(config: &Configuration, scene: &Scene) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::hash::DefaultHasher::new();
    primary_language(&config.language)
        .to_ascii_lowercase()
        .hash(&mut hasher);
    if reads_parse(config, scene) {
        scene.words.hash(&mut hasher);
    }
    hasher.finish()
}

fn compute_scene(
    prepared: &Prepared,
    m: &Manuscript,
    scene: &Scene,
    entry: Option<&Entry>,
    local_valid: bool,
    evidence: &UpstreamScene,
    stats: &mut CacheStats,
) -> Result<Computed> {
    let supplied = evidence.narrative.as_ref().map(Arc::downgrade);
    let measured = upstream::measurement_key(evidence.readability, scene.text.len())?;
    let reading = reading_key(&m.configuration, scene);
    let old = entry
        .filter(|e| {
            e.text == scene.text
                && e.measured == measured
                && e.reading == reading
                && match (&supplied, &e.supplied) {
                    (Some(a), Some(b)) => a.ptr_eq(b),
                    (None, None) => true,
                    _ => false,
                }
        })
        .map(|e| &e.data);
    if old.is_none()
        && let Some(g) = &evidence.narrative
    {
        upstream::validate_graph(g, &scene.text)?;
    }
    let intermediate = prepared.compute_upstream(
        &m.document_id,
        &m.configuration,
        scene,
        old,
        local_valid,
        stats,
        evidence,
    )?;
    Ok(Computed {
        intermediate,
        supplied,
        measured,
        reading,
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

pub(super) struct Prepared {
    grammar: Arc<GrammarDependencies>,
    world: Arc<WorldDependencies>,
    metadata: usize,
    parser: OnceLock<std::result::Result<continuity::Parser, &'static str>>,
    lexicon: WordMatcher,
    graph_options: OnceLock<narrative_graph::Options>,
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
                spelling: c.selected("NL-GRAMMAR-SPELLING")
                    && Severity::Suggestion >= c.minimum_severity,
                whitespace: c.selected("NL-GRAMMAR-WHITESPACE")
                    && Severity::Info >= c.minimum_severity,
                dictionary: Arc::new(c.dictionary.iter().map(|s| s.to_lowercase()).collect()),
            },
            limit: c.limits.scene_candidates,
        };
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
                    || (c.nli != ModelPolicy::Disabled && c.selected("NL-CONTINUITY-NLI")),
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
        }
    }

    pub(super) fn refresh(&mut self, m: &Manuscript) {
        let mut next = Self::new(m, Some(&self.grammar), Some(&self.world));
        if Arc::ptr_eq(&next.world, &self.world) {
            next.parser = std::mem::take(&mut self.parser);
            next.graph_options = std::mem::take(&mut self.graph_options);
        }
        *self = next;
    }

    pub(super) fn graph_options(&self) -> &narrative_graph::Options {
        self.graph_options.get_or_init(|| {
            let mut opts = narrative_graph::Options {
                language: self.world.language,
                ..Default::default()
            };
            for name in &self.world.characters {
                opts.aliases
                    .insert(name.clone(), name.to_lowercase().replace(' ', "_"));
            }
            for c in &self.world.corrections {
                match &c.action {
                    crate::continuity::entity::CorrectionAction::Assign { canonical } => {
                        opts.aliases.insert(
                            c.surface.clone(),
                            canonical.to_lowercase().replace(' ', "_"),
                        );
                    }
                    crate::continuity::entity::CorrectionAction::Reject => {
                        opts.aliases.remove(&c.surface);
                    }
                }
            }
            opts
        })
    }

    /// Who narrates `scene`. Prose in another language is read from its parse and goes unread
    /// without one, or when Narrative Graph cannot find its speech.
    fn narrator(&self, config: &Configuration, scene: &Scene) -> crate::craft::narrator::Narrator {
        let language = primary_language(&config.language);
        if language.eq_ignore_ascii_case("en") {
            return crate::craft::narrator::read(&scene.text);
        }
        if !reads_parse(config, scene) {
            return Default::default();
        }
        let Ok(mut speech) = narrative_graph::speech_spans(&scene.text, self.graph_options())
        else {
            return Default::default();
        };
        speech.sort_unstable();
        let pro_drop = PRO_DROP.iter().any(|l| language.eq_ignore_ascii_case(l));
        crate::craft::narrator::read_parsed(&scene.text, &scene.words, &speech, pro_drop)
    }

    pub(super) fn analyze_graph_document(
        &self,
        text: &str,
    ) -> Result<narrative_graph::DocumentAnalysis> {
        narrative_graph::analyze_document(graph_input(text), self.graph_options())
            .map_err(|_| Error::AnalysisFailed("narrative-graph extraction failed".into()))
    }

    pub(super) fn compute_upstream(
        &self,
        document: &str,
        config: &Configuration,
        scene: &Scene,
        old: Option<&Intermediate>,
        local_valid: bool,
        stats: &mut CacheStats,
        upstream: &UpstreamScene,
    ) -> Result<Intermediate> {
        let intentions = u8::from(scene.intentions.contains(&Intention::Repetition))
            | (u8::from(scene.intentions.contains(&Intention::Dialect)) * 2);
        let grammar_hit = old.as_ref().is_some_and(|d| {
            Arc::ptr_eq(&d.grammar.dependencies, &self.grammar)
                && d.grammar.intentions == intentions
        });
        let world_hit = old
            .as_ref()
            .is_some_and(|d| Arc::ptr_eq(&d.world.dependencies, &self.world));
        if let Some(old) = old.filter(|d| {
            grammar_hit && world_hit && local_valid && d.local.intentions == scene.intentions
        }) {
            stats.reused_scenes += 1;
            return Ok(old.clone());
        }
        let grammar_data = if grammar_hit {
            Arc::clone(&old.as_ref().expect("cached grammar").grammar)
        } else {
            let mut selection = self.grammar.selection.clone();
            selection.repetition &= intentions & 1 == 0;
            selection.spelling &= intentions & 2 == 0;
            // Repeated words in another language are judged from the parse.
            selection.repetition &= !needs_parse(config) || reads_parse(config, scene);
            let parse = reads_parse(config, scene).then_some(scene.words.as_slice());
            let (findings, limited) =
                grammar::check_selected(&scene.text, self.grammar.limit, &selection, parse);
            stats.recomputed_grammar_scenes += 1;
            Arc::new(GrammarData {
                dependencies: Arc::clone(&self.grammar),
                intentions,
                findings,
                limited,
            })
        };
        let (metrics, narrator, sentences) = if let Some(d) = old {
            (
                d.metrics.clone(),
                d.narrator.clone(),
                Arc::clone(&d.sentences),
            )
        } else {
            stats.recomputed_metrics_scenes += 1;
            let sentences = crate::substrate::utils::sentence_spans(&scene.text);
            let sentence_count = upstream
                .readability
                .map_or(sentences.len(), |r| r.sentences);
            let (word_count, grade) = upstream.readability.map_or_else(
                || readability::scene_grade(&scene.text, sentence_count),
                |r| (r.words, r.flesch_kincaid_grade),
            );
            let ratio = |numerator, denominator| {
                crate::substrate::utils::round2(crate::substrate::utils::safe_div(
                    numerator as f64,
                    denominator as f64,
                ))
            };
            (
                SceneMetrics {
                    scene_id: scene.id.clone(),
                    word_count,
                    sentence_count,
                    grade,
                    sentence_words: ratio(word_count, sentence_count),
                    dialogue_ratio: ratio(
                        crate::substrate::text::estimate_dialogue_tokens(&scene.text),
                        word_count,
                    ),
                    tension: syntax_tension::analyze_scene_text(&scene.text).score,
                },
                self.narrator(config, scene),
                Arc::new(sentences),
            )
        };
        let world_data = if world_hit {
            Arc::clone(&old.as_ref().expect("cached world").world)
        } else {
            let mut events = Vec::new();
            if self.world.selection.enabled() {
                let parser = self
                    .parser
                    .get_or_init(|| {
                        continuity::Parser::new(&self.world.characters, &self.world.corrections)
                    })
                    .as_ref()
                    .map_err(|&message| Error::InvalidInput(message.into()))?;
                events = parser.extract_bounded(
                    &scene.text,
                    &sentences,
                    self.world.limit,
                    self.world.selection,
                );
            }
            let limited = events.len() > self.world.limit;
            events.truncate(self.world.limit);
            stats.recomputed_world_scenes += 1;
            Arc::new(WorldData {
                dependencies: Arc::clone(&self.world),
                events,
                limited,
            })
        };
        if old.is_some() && grammar_hit && world_hit {
            stats.reused_scenes += 1;
        } else {
            stats.recomputed_scenes += 1;
        }
        let retain_graph = config.chronology
            || config.selected(reasoning::RULE)
            || (config.nli != ModelPolicy::Disabled && config.selected("NL-CONTINUITY-NLI"));
        let cached_projection = old.filter(|d| world_hit && d.local.narrative_selected);
        let project_graph = config.selected(reasoning::RULE) && cached_projection.is_none();
        let (graph, graph_bytes, graph_limited) =
            if upstream.narrative.is_some() || scene.text.trim().is_empty() {
                (None, 0, false)
            } else if !retain_graph && !project_graph {
                (None, 0, cached_projection.is_some_and(|d| d.graph_limited))
            } else if let Some(old) = old.filter(|d| world_hit && d.graph.is_some()) {
                (old.graph.clone(), old.graph_bytes, old.graph_limited)
            } else {
                let graph = self.analyze_graph_document(&scene.text)?;
                let charge = if retain_graph {
                    super::upstream::validate_graph(&graph, &scene.text)?
                } else {
                    0
                };
                let limited = scene.text.len() > narrative_graph::error::TEXT_LIMIT;
                (Some(Arc::new(graph)), charge, limited)
            };
        let projected = if !config.selected(reasoning::RULE) {
            Arc::default()
        } else if let Some(prior) = cached_projection {
            Arc::clone(&prior.projected)
        } else {
            Arc::new(reasoning::project(
                document,
                scene,
                upstream.narrative.as_deref().or(graph.as_deref()),
                config.limits.scene_candidates,
            )?)
        };
        static NEXT_EVIDENCE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let mut intermediate = Intermediate {
            identity: NEXT_EVIDENCE.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            grammar: grammar_data,
            world: world_data,
            metrics,
            narrator,
            sentences,
            local: Arc::default(),
            graph: if retain_graph { graph } else { None },
            graph_bytes,
            graph_limited,
            projected,
        };
        intermediate.local = if let Some(old) =
            old.filter(|d| grammar_hit && local_valid && d.local.intentions == scene.intentions)
        {
            Arc::clone(&old.local)
        } else {
            Arc::new(collect_local(
                document,
                config,
                scene,
                &intermediate,
                &self.lexicon,
            )?)
        };
        Ok(intermediate)
    }
}
/// The part of a scene Narrative Graph analyses: the whole text, or when it
/// exceeds `limit` bytes its longest prefix ending at a paragraph boundary
/// (else a line, else a character boundary) after some prose. Offsets in the result are valid in
/// `text`.
fn graph_prefix(text: &str, limit: usize) -> &str {
    if text.len() <= limit {
        return text;
    }
    let mut end = limit;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    let head = &text[..end];
    let after_prose = |i: &usize| !head[..*i].trim().is_empty();
    let cut = head
        .rfind("\n\n")
        .filter(after_prose)
        .or_else(|| head.rfind('\n').filter(after_prose))
        .unwrap_or(end);
    &text[..cut]
}

fn graph_input(text: &str) -> &str {
    graph_prefix(text, narrative_graph::error::TEXT_LIMIT)
}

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
    pub(super) fn local_findings(&self) -> &[Finding] {
        &self.local.findings
    }
    pub(super) fn local_diagnostics(&self) -> &[Diagnostic] {
        &self.local.diagnostics
    }
    pub(super) fn graph(&self) -> Option<&narrative_graph::DocumentAnalysis> {
        self.graph.as_deref()
    }
    pub(super) fn metrics(&self) -> &SceneMetrics {
        &self.metrics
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
                "Scene text exceeds {} bytes; Narrative Graph analysed the leading paragraphs only.",
                narrative_graph::error::TEXT_LIMIT
            ),
            scene_ids: vec![scene.id.clone()],
        });
    }
    if grammar_selected(config) {
        if d.grammar.limited {
            local.diagnostics.push(Diagnostic {
                code: "grammar_candidate_limit".into(),
                message: format!(
                    "Scene grammar candidates exceed {}.",
                    config.limits.scene_candidates
                ),
                scene_ids: vec![scene.id.clone()],
            });
        }
        if !d.grammar.findings.is_empty() {
            let offsets = crate::substrate::offsets::OffsetIndex::new(&scene.text)?;
            for g in &d.grammar.findings {
                local.findings.push(finding::adapt_grammar_indexed(
                    document, &scene.id, &offsets, g,
                )?);
            }
        }
    }
    if d.metrics.word_count >= config.min_scene_words() {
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
        let offsets = crate::substrate::offsets::OffsetIndex::new(&scene.text)?;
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
    let mut nonempty = 0;
    let mut sufficient = 0;
    for &(d, _) in data {
        if cancelled() {
            return Err(interrupted());
        }
        nonempty += usize::from(d.local.nonempty);
        sufficient += usize::from(d.metrics.word_count >= config.min_scene_words());
        diagnostics.extend(d.local.diagnostics.iter().cloned());
    }
    let metrics = data.iter().map(|(d, _)| &d.metrics).collect::<Vec<_>>();
    let (words, spoken) = metrics.iter().fold((0.0, 0.0), |(words, spoken), m| {
        let count = m.word_count as f64;
        (words + count, spoken + count * m.dialogue_ratio)
    });
    let found = data.iter().flat_map(|(d, _)| &d.local.findings);
    let speech = crate::substrate::utils::safe_div(spoken, words).min(1.0);
    let voiced = super::collector::voiced(&m.scenes, speech, found.clone())?;
    let mut local = super::collector::merge_spelling(
        config,
        found.filter(|f| {
            f.rule_id != super::collector::SPELLING
                || f.evidence
                    .first()
                    .is_none_or(|e| !voiced.contains(&e.quote.to_lowercase()))
        }),
    );
    super::style::judge(&m.document_id, config, &metrics, &mut local);
    let narrators = super::narrator::judge(&m.document_id, config, &m.scenes, data)?;
    let narrators_judged = narrators.is_some();
    local.extend(narrators.into_iter().flatten());
    for f in local {
        collector.emit(f);
    }
    let unparsed = if needs_parse(config) {
        m.scenes
            .iter()
            .filter(|s| !s.text.trim().is_empty() && s.words.is_empty())
            .count()
    } else {
        0
    };
    for (analyzer, selected, analyzed) in [
        ("grammar", grammar_selected, nonempty),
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
            } else if analyzed < nonempty {
                vec!["below_minimum_scene_words".into()]
            } else {
                Vec::new()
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
    let narrator_selected = config.selected(super::narrator::RULE);
    coverage.push(Coverage {
        diagnostics: if !narrator_selected {
            vec!["rule_not_selected".into()]
        } else {
            (!narrators_judged)
                .then_some(super::narrator::TOO_FEW)
                .into_iter()
                .chain((unparsed > 0).then_some(super::narrator::UNPARSED))
                .map(Into::into)
                .collect()
        },
        ..Coverage::scenes(
            "voice",
            narrator_selected,
            if narrators_judged {
                nonempty.saturating_sub(unparsed)
            } else {
                0
            },
            nonempty,
            m.scenes.len(),
        )
    });
    let structure_selected = config.selected("NL-STRUCTURE-MISSING-BEAT");
    let enough_scenes = nonempty >= config.thresholds.min_structure_scenes.unwrap_or(3);
    let nonlinear = nonempty > 0
        && m.scenes
            .iter()
            .filter(|s| !s.text.trim().is_empty())
            .all(|s| s.intentions.contains(&Intention::Nonlinear));
    // Syntax tension alone cannot show that a beat is missing, so without any
    // author-supplied purpose the rule is unassessed.
    let purposes_supplied = m.scenes.iter().any(|s| !s.purpose.trim().is_empty());
    let structure_available = enough_scenes && purposes_supplied;
    let open_ending = m
        .scenes
        .iter()
        .rfind(|s| !s.text.trim().is_empty())
        .is_some_and(|s| s.intentions.contains(&Intention::OpenEnding));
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
    let events = data.iter().map(|(d, _)| &d.world).collect::<Vec<_>>();
    let limits = data
        .iter()
        .map(|(d, _)| d.world.limited)
        .collect::<Vec<_>>();
    for (scene, limited) in m.scenes.iter().zip(&limits) {
        if *limited {
            diagnostics.push(Diagnostic {
                code: "world_candidate_limit".into(),
                message: format!(
                    "Scene world events exceed {}.",
                    config.limits.scene_candidates * 2
                ),
                scene_ids: vec![scene.id.clone()],
            });
        }
    }
    let (chronology, mut world_coverage) = continuity::analyze(
        m,
        &events,
        &limits,
        &data
            .iter()
            .map(|(d, _)| d.local.nonempty)
            .collect::<Vec<_>>(),
        data,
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
    for coverage in &mut report.coverage {
        let partial = report.diagnostics.iter().any(|d| match d.code.as_str() {
            "finding_limit" => true,
            "grammar_candidate_limit" => coverage.analyzer == "grammar",
            "lexicon_candidate_limit" => coverage.analyzer == "prose",
            "world_candidate_limit" | "chronology_ambiguous" | "ambiguous_constraint" => {
                coverage.analyzer == "continuity"
            }
            _ => false,
        });
        if partial && coverage.status == Status::Complete {
            coverage.status = Status::HeuristicFallback;
        }
    }
    report.validate()?;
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
mod graph_prefix_tests {
    use super::graph_prefix;

    #[test]
    fn graph_prefix_around_the_limit() {
        let limit = 64;
        let para = |n: usize| format!("{}\n\n{}", "a".repeat(n), "b".repeat(200));
        for len in [limit - 1, limit] {
            let t = "x".repeat(len);
            assert_eq!(graph_prefix(&t, limit), t);
        }
        let over = "x".repeat(limit + 1);
        assert_eq!(graph_prefix(&over, limit).len(), limit);
        let t = para(40);
        assert_eq!(graph_prefix(&t, limit), "a".repeat(40));
        // A paragraph break at index 0 is not a cut; the last line break is.
        let leading = format!("\n\n{}\n{}", "a".repeat(30), "b".repeat(200));
        assert_eq!(
            graph_prefix(&leading, limit),
            format!("\n\n{}", "a".repeat(30))
        );
        // Leading blank lines with no later break are no cut either.
        let unbroken = format!("\n\n{}", "b".repeat(200));
        assert_eq!(graph_prefix(&unbroken, limit).len(), limit);
        let multibyte = "é".repeat(limit);
        let cut = graph_prefix(&multibyte, limit);
        assert!(cut.len() <= limit && cut.chars().all(|c| c == 'é'));
    }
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
