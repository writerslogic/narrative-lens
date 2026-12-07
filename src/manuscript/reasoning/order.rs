use super::*;
use petgraph::{Direction, algo::kosaraju_scc, graph::DiGraph, visit::EdgeRef};
use std::collections::VecDeque;

const WORK_LIMIT: usize = 1_000_000;
pub(super) const PROOF_LIMIT: usize = 32;

type Tick<'a> = (&'a str, Option<&'a str>, &'a str);
type Node = petgraph::graph::NodeIndex;

#[derive(Clone, Copy)]
enum Basis {
    Observation(u32),
    Relation(u32),
    Calendar,
}

#[derive(Clone, Copy)]
struct Edge {
    strict: bool,
    basis: Basis,
}

pub(super) fn domain(o: &NarrativeObservation) -> (&str, Option<&str>) {
    let viewpoint = match o.semantics.as_ref().map(|s| &s.scope) {
        Some(AssertionScope::Narrated { viewpoint }) => viewpoint.as_deref(),
        _ => None,
    };
    o.interval.as_ref().map_or(("story", viewpoint), |t| {
        (&t.lane, t.perspective.as_deref().or(viewpoint))
    })
}

pub(super) struct Order<'a> {
    graph: DiGraph<(), Edge>,
    ticks: BTreeMap<Tick<'a>, Node>,
    bad: Vec<bool>,
    edges: Vec<Option<petgraph::graph::EdgeIndex>>,
    search: Search,
    work: usize,
    work_limit: usize,
    pub(super) limited: bool,
    stop: &'a dyn Fn() -> bool,
    observations: usize,
}

struct Search {
    seen: Vec<u32>,
    generation: u32,
    parent: Vec<(usize, Basis)>,
    queue: VecDeque<usize>,
}

impl<'a> Order<'a> {
    pub(super) fn new(
        obs: &'a [Arc<NarrativeObservation>],
        relations: &[NarrativeRelation],
        actual: &[bool],
        stop: &'a dyn Fn() -> bool,
    ) -> Self {
        Self::with_limit(obs, relations, actual, None, WORK_LIMIT, stop)
    }

    pub(super) fn with_limit(
        obs: &'a [Arc<NarrativeObservation>],
        relations: &[NarrativeRelation],
        actual: &[bool],
        selected: Option<&[bool]>,
        work_limit: usize,
        stop: &'a dyn Fn() -> bool,
    ) -> Self {
        let mut graph = DiGraph::new();
        for _ in obs {
            graph.add_node(());
        }
        let mut ticks = BTreeMap::new();
        for (i, o) in obs.iter().enumerate() {
            if selected.is_some_and(|enabled| !enabled[i]) {
                continue;
            }
            let Some(t) = o.interval.as_ref() else {
                continue;
            };
            let (lane, view) = domain(o);
            let mut tick = |label| {
                *ticks
                    .entry((lane, view, label))
                    .or_insert_with(|| graph.add_node(()))
            };
            let earliest = tick(t.earliest.as_str());
            let latest = tick(t.latest.as_str());
            if let Some(end) = &t.valid_through {
                tick(end);
            }
            let mark = Edge {
                strict: false,
                basis: Basis::Observation(i as u32),
            };
            graph.add_edge(earliest, Node::new(i), mark);
            graph.add_edge(Node::new(i), latest, mark);
        }
        let mut previous = None;
        for (&(lane, view, _), &node) in &ticks {
            if let Some((prior_lane, prior_view, prior)) = previous
                && (lane, view) == (prior_lane, prior_view)
            {
                graph.add_edge(
                    prior,
                    node,
                    Edge {
                        strict: true,
                        basis: Basis::Calendar,
                    },
                );
            }
            previous = Some((lane, view, node));
        }
        let edges: Vec<_> = relations
            .iter()
            .enumerate()
            .map(|(j, r)| {
                let (a, b) = (r.from as usize, r.to as usize);
                (r.kind == NarrativeRelationKind::Before
                    && actual[a]
                    && actual[b]
                    && domain(&obs[a]) == domain(&obs[b]))
                .then(|| {
                    graph.add_edge(
                        Node::new(a),
                        Node::new(b),
                        Edge {
                            strict: true,
                            basis: Basis::Relation(j as u32),
                        },
                    )
                })
            })
            .collect();
        let groups = kosaraju_scc(&graph);
        let mut component = vec![0; graph.node_count()];
        for (i, nodes) in groups.iter().enumerate() {
            for node in nodes {
                component[node.index()] = i;
            }
        }
        let mut inconsistent = vec![false; groups.len()];
        for e in graph.edge_references() {
            let a = component[e.source().index()];
            if a == component[e.target().index()] && e.weight().strict {
                inconsistent[a] = true;
            }
        }
        let flags = component.into_iter().map(|c| inconsistent[c]).collect();
        let states = 2 * graph.node_count();
        Self {
            graph,
            ticks,
            bad: flags,
            edges,
            search: Search {
                seen: vec![0; states],
                generation: 0,
                parent: vec![(0, Basis::Calendar); states],
                queue: VecDeque::new(),
            },
            work: 0,
            work_limit,
            limited: false,
            stop,
            observations: obs.len(),
        }
    }

    pub(super) fn with_selection(
        obs: &'a [Arc<NarrativeObservation>],
        relations: &[NarrativeRelation],
        actual: &[bool],
        selected: &[bool],
        stop: &'a dyn Fn() -> bool,
    ) -> Self {
        Self::with_limit(obs, relations, actual, Some(selected), WORK_LIMIT, stop)
    }

    pub(super) fn tick(&self, o: &NarrativeObservation, label: &'a str) -> Node {
        let (lane, view) = domain(o);
        self.ticks[&(lane, view, label)]
    }

    pub(super) fn visit(&mut self) -> bool {
        self.work += 1;
        if self.work >= self.work_limit || self.work.is_multiple_of(1024) && (self.stop)() {
            self.limited = true;
        }
        !self.limited
    }

    pub(super) fn contested(&self, observation: u32) -> bool {
        self.bad[observation as usize]
    }

    pub(super) fn work(&self) -> usize {
        self.work
    }

    pub(super) fn before(&mut self, a: u32, b: u32) -> Option<NarrativeProof> {
        self.path(Node::new(a as usize), Node::new(b as usize), true, false)
    }

    pub(super) fn no_later(&mut self, a: Node, b: Node) -> Option<NarrativeProof> {
        self.path(a, b, false, false)
    }

    pub(super) fn ends_before(
        &mut self,
        o: &'a NarrativeObservation,
        ended: bool,
        a: u32,
        b: u32,
    ) -> Option<NarrativeProof> {
        if !ended && let Some(end) = o.interval.as_ref().and_then(|t| t.valid_through.as_deref()) {
            let end = self.tick(o, end);
            let mut proof = self.path(end, Node::new(b as usize), true, false)?;
            proof.observations.push(a);
            Some(proof)
        } else {
            self.before(a, b)
        }
    }

    pub(super) fn direct(
        &mut self,
        j: u32,
        r: &NarrativeRelation,
    ) -> Option<(bool, NarrativeProof)> {
        self.edges[j as usize]?;
        let (a, b) = (r.from as usize, r.to as usize);
        let counter = if self.bad[a] && self.bad[b] {
            self.path(Node::new(b), Node::new(a), false, true)
        } else {
            None
        };
        let contradicted = counter.is_some();
        if self.limited || !contradicted && (self.bad[a] || self.bad[b]) {
            return None;
        }
        let mut proof = counter.unwrap_or_default();
        proof.observations.extend([r.from, r.to]);
        proof.relations.push(j);
        Some((contradicted, proof))
    }

    fn path(
        &mut self,
        from: Node,
        to: Node,
        strict: bool,
        contested: bool,
    ) -> Option<NarrativeProof> {
        if !self.visit() || !contested && (self.bad[from.index()] || self.bad[to.index()]) {
            return None;
        }
        let search = &mut self.search;
        search.generation += 1;
        let generation = search.generation;
        let initial = from.index() * 2;
        search.queue.clear();
        search.queue.push_back(initial);
        search.seen[initial] = generation;
        while let Some(state) = self.search.queue.pop_front() {
            let node = Node::new(state / 2);
            if node == to && (!strict || state % 2 == 1) {
                let mut proof = NarrativeProof::default();
                let mut cursor = state;
                let mut steps = 0;
                loop {
                    let vertex = cursor / 2;
                    if vertex < self.observations {
                        proof.observations.push(vertex as u32);
                    }
                    if cursor == initial {
                        return Some(proof);
                    }
                    let (parent, basis) = self.search.parent[cursor];
                    match basis {
                        Basis::Observation(i) => {
                            proof.observations.push(i);
                            steps += 1;
                        }
                        Basis::Relation(j) => {
                            proof.relations.push(j);
                            steps += 1;
                        }
                        Basis::Calendar => {}
                    }
                    cursor = parent;
                    if steps >= PROOF_LIMIT {
                        self.limited = true;
                        return None;
                    }
                }
            }
            for edge in self.graph.edges_directed(node, Direction::Outgoing) {
                self.work += 1;
                if self.work >= self.work_limit || self.work.is_multiple_of(1024) && (self.stop)() {
                    self.limited = true;
                    return None;
                }
                let next = edge.target().index();
                if !contested && self.bad[next] {
                    continue;
                }
                let destination = next * 2 + usize::from(state % 2 == 1 || edge.weight().strict);
                if self.search.seen[destination] != generation {
                    self.search.seen[destination] = generation;
                    self.search.parent[destination] = (state, edge.weight().basis);
                    self.search.queue.push_back(destination);
                }
            }
        }
        None
    }
}
