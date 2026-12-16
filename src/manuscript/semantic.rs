use super::{
    ChronologyReport, Intention, Manuscript, context::Intermediate, continuity::EventKind,
};
use narrative_graph::{DocumentAnalysis, Polarity};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

pub(super) type Passage = (usize, usize, usize);
pub(super) type Pair = (Passage, Passage);
pub(super) type SceneData<'a> = (&'a Intermediate, Option<&'a DocumentAnalysis>);

#[derive(Default)]
pub(super) struct Candidates {
    pub pairs: BTreeSet<Pair>,
    pub skipped: usize,
}

impl Candidates {
    fn bytes(&self) -> usize {
        128 + self.pairs.len() * 128
    }
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Proposition {
    Attribute(Box<str>),
    Presence(Box<str>, Box<str>),
    Relation(Box<str>, Box<str>, Box<str>),
}

impl Proposition {
    fn text_bytes(&self) -> usize {
        match self {
            Self::Attribute(actor) => actor.len(),
            Self::Presence(actor, place) => actor.len() + place.len(),
            Self::Relation(subject, relation, object) => {
                subject.len() + relation.len() + object.len()
            }
        }
    }
}

#[derive(PartialEq, Eq)]
enum Value {
    Attribute(Box<str>),
    Relation(Polarity),
}

impl Value {
    fn text_bytes(&self) -> usize {
        match self {
            Self::Attribute(value) => value.len(),
            Self::Relation(_) => 0,
        }
    }
}

type Position = (usize, usize);
type Group = BTreeMap<Position, Observation>;

struct Observation {
    value: Value,
    span: [usize; 2],
}

#[derive(Default)]
struct ScenePostings {
    keys: Vec<Arc<Proposition>>,
    charge: usize,
}

struct PostingIndex {
    scene_ranks: Vec<Option<usize>>,
    scenes: Vec<(usize, usize)>,
    ambiguous: BTreeSet<usize>,
    barriers: BTreeSet<usize>,
    postings: BTreeMap<Arc<Proposition>, Group>,
    edges: BTreeMap<Position, Pair>,
    scene_postings: Vec<ScenePostings>,
    dirty: BTreeSet<usize>,
    bytes: usize,
}

#[derive(Default)]
pub(super) struct EvidenceIndex {
    index: Option<PostingIndex>,
    selected: Option<Arc<Candidates>>,
    pub budget: usize,
    pub refreshed: usize,
}

impl EvidenceIndex {
    pub fn bytes(&self) -> usize {
        self.index.as_ref().map_or(0, |index| index.bytes)
            + self
                .selected
                .as_ref()
                .map_or(0, |selected| selected.bytes())
    }

    pub fn mark_dirty(&mut self, scene: usize) {
        if let Some(index) = &mut self.index
            && let Some(rank) = index.scene_ranks[scene]
        {
            index.dirty.insert(rank);
            self.selected = None;
        }
    }

    pub fn select<'a>(
        &mut self,
        m: &Manuscript,
        data: &dyn Fn(usize) -> SceneData<'a>,
        chronology: &ChronologyReport,
        cancelled: &dyn Fn() -> bool,
    ) -> crate::Result<Arc<Candidates>> {
        self.refreshed = 0;
        if let Some(selected) = &self.selected {
            return Ok(Arc::clone(selected));
        }
        let index = self
            .index
            .get_or_insert_with(|| PostingIndex::new(m, chronology));
        let result = index
            .select(m, data, &mut self.refreshed, cancelled)
            .map(Arc::new);
        if index.bytes > self.budget {
            self.index = None;
        } else if let Ok(selected) = &result
            && selected.bytes() <= self.budget - index.bytes
        {
            self.selected = Some(Arc::clone(selected));
        }
        result
    }
}

impl PostingIndex {
    fn new(m: &Manuscript, chronology: &ChronologyReport) -> Self {
        let positions = m
            .scenes
            .iter()
            .enumerate()
            .map(|(i, s)| (s.id.as_str(), i))
            .collect::<BTreeMap<_, _>>();
        let mut scene_ranks = vec![None; m.scenes.len()];
        let mut scenes = Vec::new();
        for (lane, ids) in chronology.lanes.values().enumerate() {
            for id in ids {
                let scene = positions[id.as_str()];
                scene_ranks[scene] = Some(scenes.len());
                scenes.push((scene, lane));
            }
        }
        let ambiguous = chronology
            .ambiguous_scene_ids
            .iter()
            .filter_map(|id| scene_ranks[positions[id.as_str()]])
            .collect();
        let dirty = (0..scenes.len()).collect();
        let scene_postings = std::iter::repeat_with(ScenePostings::default)
            .take(scenes.len())
            .collect();
        let bytes = 512 + m.scenes.len() * 192;
        Self {
            scene_ranks,
            scenes,
            ambiguous,
            barriers: BTreeSet::new(),
            postings: BTreeMap::new(),
            edges: BTreeMap::new(),
            scene_postings,
            dirty,
            bytes,
        }
    }

    fn select<'a>(
        &mut self,
        m: &Manuscript,
        data: &dyn Fn(usize) -> SceneData<'a>,
        refreshed: &mut usize,
        cancelled: &dyn Fn() -> bool,
    ) -> crate::Result<Candidates> {
        while let Some(&rank) = self.dirty.first() {
            if cancelled() {
                return Err(super::context::interrupted());
            }
            let scene = self.scenes[rank].0;
            let (local, supplied) = data(scene);
            let barrier = self.ambiguous.contains(&rank)
                || local.world.limited
                || m.scenes[scene]
                    .intentions
                    .iter()
                    .any(|i| matches!(i, Intention::Supernatural | Intention::Nonlinear));
            self.replace(rank, local, supplied, &m.scenes[scene].text, barrier);
            self.dirty.remove(&rank);
            *refreshed += 1;
        }

        let mut out = Candidates::default();
        let mut dedup = BTreeSet::new();
        let mut previous_rank = usize::MAX;
        let mut scene_pairs = 0;
        let limits = &m.configuration.limits;
        for (&(rank, _), &(prior, current)) in &self.edges {
            if cancelled() {
                return Err(super::context::interrupted());
            }
            if rank != previous_rank {
                previous_rank = rank;
                scene_pairs = 0;
                dedup.clear();
            }
            let prior_rank = self.scene_ranks[prior.0].expect("posting has a rank");
            if self
                .barriers
                .range((
                    std::ops::Bound::Excluded(prior_rank),
                    std::ops::Bound::Included(rank),
                ))
                .next()
                .is_some()
                || !dedup.insert((prior, current))
            {
                continue;
            }
            if scene_pairs == limits.nli_sentences_per_scene
                || out.pairs.len() == limits.nli_pairs
                || current.2 - current.1 > limits.model_input_bytes
                || prior.2 - prior.1 > limits.model_input_bytes
            {
                out.skipped += 1;
            } else {
                out.pairs.insert((prior, current));
                scene_pairs += 1;
            }
        }
        Ok(out)
    }

    // Each observation owns the edge from its immediate predecessor in the same proposition.
    fn replace(
        &mut self,
        rank: usize,
        local: &Intermediate,
        supplied: Option<&DocumentAnalysis>,
        text: &str,
        barrier: bool,
    ) {
        let previous = &mut self.scene_postings[rank];
        self.bytes -= previous.charge;
        previous.charge = 0;
        for (offset, key) in std::mem::take(&mut previous.keys).into_iter().enumerate() {
            let group = self
                .postings
                .get_mut(&key)
                .expect("scene posting is indexed");
            let position = (rank, offset);
            group.remove(&position);
            self.edges.remove(&position);
            if let Some((&next, _)) = group.range(position..).next() {
                refresh_edge(&self.scenes, &mut self.edges, group, next);
            }
            if group.is_empty() {
                self.postings.remove(&key);
            }
        }
        if barrier {
            self.barriers.insert(rank);
            return;
        }
        self.barriers.remove(&rank);
        observations(local, supplied, text, &mut |key, observation| {
            let charge = 2048 + key.text_bytes() + observation.value.text_bytes();
            let key = self
                .postings
                .get_key_value(&key)
                .map(|(canonical, _)| Arc::clone(canonical))
                .unwrap_or_else(|| Arc::new(key));
            let position = (rank, previous.keys.len());
            let group = self.postings.entry(Arc::clone(&key)).or_default();
            group.insert(position, observation);
            refresh_edge(&self.scenes, &mut self.edges, group, position);
            if let Some((&next, _)) = group
                .range((
                    std::ops::Bound::Excluded(position),
                    std::ops::Bound::Unbounded,
                ))
                .next()
            {
                refresh_edge(&self.scenes, &mut self.edges, group, next);
            }
            previous.keys.push(key);
            previous.charge += charge;
            self.bytes += charge;
        });
    }
}

fn refresh_edge(
    scenes: &[(usize, usize)],
    edges: &mut BTreeMap<Position, Pair>,
    group: &Group,
    current: Position,
) {
    let Some((&prior, before)) = group.range(..current).next_back() else {
        edges.remove(&current);
        return;
    };
    let after = &group[&current];
    let (prior_scene, prior_lane) = scenes[prior.0];
    let (current_scene, current_lane) = scenes[current.0];
    if prior_lane == current_lane && prior.0 != current.0 && before.value != after.value {
        let [a, b] = before.span;
        let [c, d] = after.span;
        edges.insert(current, ((prior_scene, a, b), (current_scene, c, d)));
    } else {
        edges.remove(&current);
    }
}

fn observations(
    local: &Intermediate,
    supplied: Option<&DocumentAnalysis>,
    text: &str,
    observe: &mut dyn FnMut(Proposition, Observation),
) {
    for event in &local.world.events {
        if let EventKind::Attribute(value) = &event.kind {
            observe(
                Proposition::Attribute(event.character.as_str().into()),
                Observation {
                    value: Value::Attribute(value.as_str().into()),
                    span: [event.start, event.end],
                },
            );
        }
    }
    if let Some(graph) = supplied.or_else(|| local.graph()) {
        // Compare explicit presence and departure of the same resolved actor and place.
        // NLI assesses the passages; a later departure can be a perfectly consistent transition.
        static PRESENCE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
            regex::Regex::new(
            r"(?i)^\s+(?:(stayed|remained|waited|is present|was present)(?: (?:in|at|inside|near))?|(left|departed|withdrew)(?: from)?)(?: (?:the )?([\p{L}-]+(?: [\p{L}-]+){0,3}))?[.!]?\s*$"
        ).expect("presence predicate")
        });
        let quotations = super::upstream::Quotations::new(&graph.dialogue.lines);
        for mention in &graph.mentions {
            if !super::upstream::supported_identity(mention.confidence) {
                continue;
            }
            let pos = local
                .sentences
                .partition_point(|&(_, end)| end <= mention.span[0]);
            let Some(&(start, end)) = local.sentences.get(pos) else {
                continue;
            };
            if mention.span[0] < start
                || mention.span[1] > end
                || end - start > 512
                || !text[start..mention.span[0]].trim().is_empty()
            {
                continue;
            }
            if quotations.find([start, end]).is_some() {
                continue;
            }
            if let Some(c) = PRESENCE.captures(&text[mention.span[1]..end]) {
                let place = c.get(3).map_or("", |p| p.as_str()).to_lowercase();
                observe(
                    Proposition::Presence(mention.id.as_str().into(), place.into()),
                    Observation {
                        value: Value::Relation(if c.get(1).is_some() {
                            Polarity::Asserted
                        } else {
                            Polarity::Denied
                        }),
                        span: [start, end],
                    },
                );
            }
        }
        for fact in &graph.timeline {
            if fact.state.is_some() || fact.ends_state || !super::upstream::world_fact(fact) {
                continue;
            }
            let c = &fact.candidate;
            if quotations.find(c.span).is_some() {
                continue;
            }
            observe(
                Proposition::Relation(
                    c.subject.as_str().into(),
                    c.relation.as_str().into(),
                    c.object.as_str().into(),
                ),
                Observation {
                    value: Value::Relation(fact.polarity),
                    span: c.span,
                },
            );
        }
    }
}
type ModelPassage = (u64, usize, usize);
type ModelPair = (ModelPassage, ModelPassage);
type Scores = Vec<Option<[f64; 3]>>;

#[derive(Default)]
pub(super) struct ModelCache {
    generation: u64,
    model: Option<crate::onnx::model::ModelIdentity>,
    entries: BTreeMap<ModelPair, ([f64; 3], u64)>,
    order: BTreeMap<u64, ModelPair>,
    inputs: BTreeMap<u64, BTreeSet<ModelPair>>,
    serial: u64,
    pub budget: usize,
}

impl ModelCache {
    pub fn bytes(&self) -> usize {
        self.entries.len() * 2048
    }

    pub fn invalidate(&mut self, identity: u64) {
        for key in self.inputs.remove(&identity).into_iter().flatten() {
            self.remove(key);
        }
    }

    fn remove(&mut self, key: ModelPair) {
        let (_, serial) = self.entries.remove(&key).expect("indexed model output");
        self.order.remove(&serial);
        for id in [key.0.0, key.1.0] {
            if let Some(keys) = self.inputs.get_mut(&id) {
                keys.remove(&key);
                if keys.is_empty() {
                    self.inputs.remove(&id);
                }
            }
        }
    }

    fn remember(&mut self, key: ModelPair, output: [f64; 3]) {
        while self.bytes() > self.budget.saturating_sub(2048) {
            let key = *self
                .order
                .first_key_value()
                .expect("charged model output")
                .1;
            self.remove(key);
        }
        self.serial += 1;
        self.entries.insert(key, (output, self.serial));
        self.order.insert(self.serial, key);
        for id in [key.0.0, key.1.0] {
            self.inputs.entry(id).or_default().insert(key);
        }
    }

    /// Scores of `pairs`, in their order. When `expired` turns true on the way, those still
    /// missing are `None`. Pairs whose second passage is in a `first` scene are scored before
    /// the others. Every call scores new pairs, and the next one goes on from there. When the
    /// cache cannot hold them all, there is nothing to go on from, and the call scores every pair.
    pub fn infer<'a>(
        &mut self,
        backend: &dyn crate::onnx::InferenceBackend,
        m: &Manuscript,
        data: &dyn Fn(usize) -> SceneData<'a>,
        pairs: &[Pair],
        cancelled: &dyn Fn() -> bool,
        expired: &dyn Fn() -> bool,
        first: &dyn Fn(usize) -> bool,
    ) -> std::result::Result<
        (Scores, crate::onnx::model::ModelIdentity),
        crate::onnx::checked::ModelFailure,
    > {
        use crate::onnx::{
            self,
            checked::{self, ModelFailure, ModelKind},
        };
        let generation = onnx::model_generation();
        if self.generation != generation {
            *self = Self {
                generation,
                budget: self.budget,
                ..Self::default()
            };
        }
        let identity = backend.model_identity(ModelKind::Nli)?;
        identity.validate(ModelKind::Nli)?;
        if self.model.as_ref() != Some(&identity) {
            *self = Self {
                generation,
                model: Some(identity.clone()),
                budget: self.budget,
                ..Self::default()
            };
        }
        let cacheable = self.budget >= 2048;
        let resumable = pairs.len() <= self.budget / 2048;
        let key = |(i, start, end): Passage| (data(i).0.identity, start, end);
        let slice = |(i, start, end): Passage| &m.scenes[i].text[start..end];
        let mut output = vec![None; pairs.len()];
        let mut missing = Vec::new();
        for (i, &(a, b)) in pairs.iter().enumerate() {
            let k = (key(a), key(b));
            if cacheable {
                output[i] = self.entries.get(&k).map(|entry| entry.0);
            }
            if output[i].is_none() {
                missing.push((i, k, (slice(a), slice(b))));
            }
        }
        missing.sort_by_cached_key(|&(i, ..)| !first(pairs[i].1.0));
        for (n, chunk) in missing.chunks(16).enumerate() {
            if cancelled() {
                return Err(ModelFailure::execution("analysis_interrupted"));
            }
            if n > 0 && resumable && expired() {
                break;
            }
            let input = chunk.iter().map(|entry| entry.2).collect::<Vec<_>>();
            let result = checked::nli(backend, &input)?;
            if onnx::model_generation() != generation {
                return Err(ModelFailure::execution("model_changed_during_inference"));
            }
            for (&(i, k, _), probabilities) in chunk.iter().zip(result) {
                let probabilities = [probabilities[0], probabilities[1], probabilities[2]];
                output[i] = Some(probabilities);
                if cacheable && !self.entries.contains_key(&k) {
                    self.remember(k, probabilities);
                }
            }
        }
        if onnx::model_generation() != generation {
            return Err(ModelFailure::execution("model_changed_during_inference"));
        }
        Ok((output, identity))
    }
}
