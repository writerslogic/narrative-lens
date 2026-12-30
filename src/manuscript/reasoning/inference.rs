use super::*;
use crate::manuscript::{Confidence, Finding, Scope, Severity};
use std::collections::VecDeque;

type Index = u32;
type Key<'a> = (NarrativeRole, &'a str, Option<&'a str>, Option<&'a str>);
type Pair<'a> = (Option<&'a str>, Option<&'a str>);
const WITNESSES: usize = 12;

pub(super) fn pair<'a>(a: Option<&'a str>, b: Option<&'a str>) -> Pair<'a> {
    (a.min(b), a.max(b))
}
fn key(f: &NarrativeFact) -> Key<'_> {
    let (a, b) = (f.actor.as_deref(), f.counterpart.as_deref());
    let (a, b) = if f.role == NarrativeRole::Relationship {
        pair(a, b)
    } else {
        (a, b)
    };
    (f.role, &f.thread, a, b)
}
fn actor(o: &NarrativeObservation) -> &str {
    o.fact.actor.as_deref().unwrap_or("the narration")
}

pub(super) fn occurrence(o: &NarrativeObservation) -> bool {
    use NarrativeRole::*;
    matches!(
        o.fact.role,
        Event | Decision | Relationship | Knowledge | Setup
    )
}

pub(super) struct Connective<'a> {
    kind: InferenceKind,
    backward: bool,
    pub(super) text: &'a str,
    start: usize,
    utf16_start: u32,
}

pub(super) fn connective<'a>(
    m: &'a Manuscript,
    scenes: &BTreeMap<&str, usize>,
    prior: &NarrativeObservation,
    current: &NarrativeObservation,
) -> Option<Connective<'a>> {
    let a = scenes[prior.source.scene_id.as_str()];
    let b = scenes[current.source.scene_id.as_str()];
    let end = current.source.range.byte_start;
    let punctuation = |c: char| c.is_whitespace() || matches!(c, ',' | ';' | '.' | ':' | '!' | '?');
    let (start, utf16_start) = if a == b {
        (prior.source.range.byte_end, prior.source.range.utf16_end)
    } else {
        if a + 1 != b || end > 96 {
            return None;
        }
        let tail = &m.scenes[a].text[prior.source.range.byte_end..];
        if tail.len() > 96 || !tail.chars().all(punctuation) {
            return None;
        }
        (0, 0)
    };
    if end < start || end - start > 96 {
        return None;
    }
    let text = &m.scenes[b].text[start..end];
    let word = text.trim_matches(punctuation).to_ascii_lowercase();
    let (kind, backward) = match word.as_str() {
        "because" if a == b => (InferenceKind::TextualCause, true),
        "so" if a == b => (InferenceKind::TextualCause, false),
        "therefore" | "consequently" | "as a result" | "for this reason" => {
            (InferenceKind::TextualCause, false)
        }
        "then" | "and then" | "afterwards" => (InferenceKind::TemporalSequence, false),
        _ => return None,
    };
    Some(Connective {
        kind,
        backward,
        text,
        start,
        utf16_start,
    })
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub(super) enum Lane<'a> {
    Discourse,
    Local(&'a str),
    Story(&'a str, Option<&'a str>),
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub(super) enum Tick<'a> {
    Number(usize),
    Label(&'a str),
}
type Point<'a> = (Tick<'a>, usize);
#[derive(Clone, Copy)]
pub(super) struct Span<'a> {
    lane: Lane<'a>,
    lo: Point<'a>,
    hi: Point<'a>,
}

pub(super) fn clocks<'a>(
    m: &'a Manuscript,
    obs: &'a [Arc<NarrativeObservation>],
    scenes: &BTreeMap<&str, usize>,
) -> Vec<Span<'a>> {
    let mut counts = BTreeMap::new();
    let mut nonlinear = m.configuration.chronology;
    for s in &m.scenes {
        if let Some(c) = &s.chronology {
            *counts.entry((&c.lane, &c.key)).or_insert(0) += 1;
            nonlinear = true;
        }
        nonlinear |= s
            .intentions
            .contains(&crate::manuscript::Intention::Nonlinear);
    }
    obs.iter()
        .map(|o| {
            let scene_index = scenes[o.source.scene_id.as_str()];
            let s = &m.scenes[scene_index];
            if let Some(t) = &o.interval {
                return Span {
                    lane: Lane::Story(&t.lane, t.perspective.as_deref()),
                    lo: (Tick::Label(&t.earliest), 0),
                    hi: (Tick::Label(&t.latest), usize::MAX),
                };
            }
            let (lane, tick, tied) = if let Some(c) = &s.chronology {
                (
                    Lane::Story(c.lane.as_str(), None),
                    Tick::Label(c.key.as_str()),
                    counts[&(&c.lane, &c.key)] > 1,
                )
            } else if nonlinear {
                (Lane::Local(s.id.as_str()), Tick::Number(0), false)
            } else {
                (Lane::Discourse, Tick::Number(scene_index), false)
            };
            Span {
                lane,
                lo: (tick, if tied { 0 } else { o.source.range.byte_start }),
                hi: (
                    tick,
                    if tied {
                        usize::MAX
                    } else {
                        o.source.range.byte_end
                    },
                ),
            }
        })
        .collect()
}

#[derive(Default)]
struct Match {
    support: Vec<Index>,
    conflict: Vec<Index>,
    uncertain: bool,
    expired: Option<Index>,
    later: Option<Index>,
    elsewhere: bool,
}
impl Match {
    fn status(&self, omitted: bool) -> SupportStatus {
        use SupportStatus::*;
        if self.uncertain {
            Unknown
        } else if !self.support.is_empty() {
            Established
        } else if omitted {
            Unassessed
        } else if !self.conflict.is_empty() {
            Contradicted
        } else if self.expired.is_some() || self.elsewhere {
            Unknown
        } else {
            Unsupported
        }
    }
}

#[derive(Default)]
struct Track<'a> {
    rows: Vec<Index>,
    ends: Vec<[Option<(Point<'a>, Index)>; 3]>,
}

struct History<'a> {
    entries: BTreeMap<Key<'a>, BTreeMap<Lane<'a>, Track<'a>>>,
    spans: Vec<Span<'a>>,
    obs: &'a [Arc<NarrativeObservation>],
}
impl<'a> History<'a> {
    fn new(obs: &'a [Arc<NarrativeObservation>], spans: Vec<Span<'a>>) -> Self {
        use NarrativeRole::*;
        let mut entries = BTreeMap::<_, BTreeMap<_, Track>>::new();
        for (i, o) in obs.iter().enumerate() {
            let (role, p, a, b) = key(&o.fact);
            let mut insert = |k| {
                entries
                    .entry(k)
                    .or_default()
                    .entry(spans[i].lane)
                    .or_default()
                    .rows
                    .push(i as Index)
            };
            if role == Forget {
                insert((Knowledge, p, a, b));
                insert((Belief, p, a, b));
            } else {
                insert((role, p, a, b));
            }
            if role == Event && p == "death" && o.fact.value && a.is_some() {
                insert((Truth, "alive", a, None));
            }
            if role == Tell && b.is_some() {
                insert((Tell, p, None, b));
            }
        }
        let value = |f: &NarrativeFact, k: Key<'_>| {
            if k.0 == Truth && k.1 == "alive" && f.role == Event && f.thread == "death" {
                false
            } else {
                f.value
            }
        };
        for (key, lane) in entries
            .iter_mut()
            .flat_map(|(k, e)| e.values_mut().map(move |lane| (*k, lane)))
        {
            lane.rows
                .sort_unstable_by_key(|&i| (spans[i as usize].lo, spans[i as usize].hi, i));
            let mut ends = [None; 3];
            for &i in &lane.rows {
                let f = &obs[i as usize].fact;
                let k = if f.role == Forget {
                    2
                } else {
                    usize::from(value(f, key))
                };
                ends[k] = ends[k].max(Some((spans[i as usize].hi, i)));
                lane.ends.push(ends);
            }
        }
        Self {
            entries,
            spans,
            obs,
        }
    }

    fn prior(&self, k: Key<'_>, value: bool, anchor: Index) -> Match {
        let mut found = Match::default();
        let now = self.spans[anchor as usize];
        let Some(lanes) = self.entries.get(&k) else {
            return found;
        };
        found.elsewhere = lanes.len() > usize::from(lanes.contains_key(&now.lane));
        let Some(track) = lanes.get(&now.lane) else {
            return found;
        };
        let rows = &track.rows;
        let cut = rows.partition_point(|&r| self.spans[r as usize].lo < now.hi);
        found.later = rows[cut..]
            .first()
            .copied()
            .filter(|&i| self.obs[i as usize].fact.value == value);
        let mut latest = None;
        let mut polarity = None;
        for (position, &i) in rows[..cut]
            .iter()
            .enumerate()
            .rev()
            .filter(|&(_, &i)| i != anchor)
        {
            let previous = self.spans[i as usize];
            let item = &self.obs[i as usize];
            let current = &self.obs[anchor as usize];
            if item.source.scene_id == current.source.scene_id
                && item.source.range == current.source.range
                && item.interval == current.interval
            {
                continue;
            }
            let present = if k.0 == NarrativeRole::Truth
                && k.1 == "alive"
                && item.fact.role == NarrativeRole::Event
                && item.fact.thread == "death"
            {
                false
            } else {
                item.fact.value
            };
            let agrees = item.fact.role != NarrativeRole::Forget && present == value;
            if let Some(end) = item
                .interval
                .as_ref()
                .and_then(|t| t.valid_through.as_deref())
                && Tick::Label(end) < now.hi.0
            {
                if polarity.is_none() {
                    found.expired.get_or_insert(i);
                }
                if !agrees || polarity == Some(false) {
                    break;
                }
                continue;
            }
            if polarity.is_none() && found.expired.is_some() && !agrees {
                break;
            }
            if previous.hi > now.lo {
                found.uncertain = true;
                found.conflict.push(i);
                break;
            }
            if polarity.is_none() && position != 0 {
                let ends = track.ends[position - 1];
                let opposite = if agrees {
                    ends[usize::from(!value)].max(ends[2])
                } else {
                    ends[usize::from(value)]
                };
                if let Some((end, id)) = opposite
                    && end > previous.lo
                {
                    found.uncertain = true;
                    found.conflict.push(id);
                    if agrees {
                        found.support.push(i);
                    } else {
                        found.conflict.push(i);
                    }
                    break;
                }
            }
            if let Some(p) = polarity
                && p != agrees
            {
                if latest.is_some_and(|lo| previous.hi > lo) {
                    found.uncertain = true;
                    found.conflict.push(i);
                }
                break;
            }
            polarity = Some(agrees);
            latest.get_or_insert(previous.lo);
            let set = if agrees {
                &mut found.support
            } else {
                &mut found.conflict
            };
            set.push(i);
            if set.len() == WITNESSES {
                break;
            }
        }
        found
    }
}

fn output(
    kind: InferenceKind,
    anchor: Index,
    status: SupportStatus,
    support: Vec<Index>,
    conflict: Vec<Index>,
    explanation: String,
) -> NarrativeInference {
    NarrativeInference {
        kind,
        anchor,
        status,
        premise: None,
        support,
        support_groups: vec![],
        conflict,
        explanation: fit_explanation(explanation),
        connective: None,
        relation: None,
        proofs: vec![],
        counterproofs: vec![],
    }
}

#[derive(Default)]
struct Promise {
    setups: Vec<Index>,
    triggers: Vec<Index>,
    signals: Vec<Index>,
}

fn retain_recent(set: &mut Vec<Index>, value: Index) {
    if set.len() == WITNESSES {
        set.remove(0);
    }
    set.push(value);
}

pub(super) fn derive(
    m: &Manuscript,
    reading: &mut NarrativeReading,
    scenes: &BTreeMap<&str, usize>,
    spans: Vec<Span<'_>>,
    cancel: &dyn Fn() -> bool,
    emit: &mut dyn FnMut(Finding),
) -> Result<()> {
    use NarrativeRole::*;
    use SupportStatus::*;
    let obs = &reading.observations;
    let history = History::new(obs, spans);
    let mut promises = BTreeMap::<(&str, Pair<'_>), Promise>::new();
    let mut beliefs = BTreeMap::<Key<'_>, Index>::new();
    let mut testimony = BTreeMap::<(&str, bool), BTreeSet<(usize, usize, Index)>>::new();
    let mut themes = BTreeMap::<&str, (Vec<Index>, Vec<Index>)>::new();
    let mut previous_relationship = BTreeMap::<Pair<'_>, Index>::new();
    let mut previous_occurrence: Option<Index> = None;
    let inf = &mut reading.inferences;
    let omitted = reading.omitted_observations != 0;

    for (n, o) in obs.iter().enumerate() {
        if n % 64 == 0 && cancel() {
            return Err(crate::manuscript::context::interrupted());
        }
        let i = n as Index;
        let (role, p, a, b) = key(&o.fact);
        let v = o.fact.value;
        let scene = &m.scenes[scenes[o.source.scene_id.as_str()]];
        if occurrence(o) {
            if let Some(prev) = previous_occurrence
                && let Some(link) = connective(m, scenes, &obs[prev as usize], o)
            {
                let (effect, cause) = if link.backward { (prev, i) } else { (i, prev) };
                let kind = link.kind;
                let result = &obs[effect as usize];
                let basis = &obs[cause as usize];
                let mut row = output(
                    kind,
                    effect,
                    Established,
                    vec![cause],
                    vec![],
                    format!(
                        "“{}” connects “{}” to “{}” {}.",
                        link.text.trim(),
                        basis.fact.thread,
                        result.fact.thread,
                        if kind == InferenceKind::TextualCause {
                            "as the text’s explanation"
                        } else {
                            "in sequence"
                        }
                    ),
                );
                row.connective = Some(Evidence {
                    document_id: m.document_id.clone(),
                    scene_id: scene.id.clone(),
                    quote: link.text.into(),
                    role: EvidenceRole::Context,
                    context: None,
                    range: TextRange {
                        byte_start: link.start,
                        byte_end: o.source.range.byte_start,
                        utf16_start: link.utf16_start,
                        utf16_end: o.source.range.utf16_start,
                    },
                });
                inf.push(row);
                if kind == InferenceKind::TextualCause
                    && basis.fact.role == Event
                    && basis.fact.thread == "duel"
                {
                    let (x, y) = pair(
                        basis.fact.actor.as_deref(),
                        basis.fact.counterpart.as_deref(),
                    );
                    let friendship = history.prior((Relationship, "friendship", x, y), true, cause);
                    if friendship.status(omitted) == Established {
                        let mut grounds = friendship.support;
                        let bond = grounds.len() as u8;
                        grounds.push(cause);
                        let mut theme = output(
                            InferenceKind::ThematicDevelopment,
                            effect,
                            Plausible,
                            grounds,
                            vec![],
                            format!(
                                "The friendship of {} and {} is tested by their duel and its stated consequence, “{}”. The episode complicates a reading of friendship as protection against violence. It may also portray the breakdown of this particular bond.",
                                x.unwrap_or(""),
                                y.unwrap_or(""),
                                result.fact.thread
                            ),
                        );
                        theme.support_groups = vec![bond, bond + 1];
                        inf.push(theme);
                    }
                }
            }
            previous_occurrence = Some(i);
        }
        for (number, need) in o.premises.iter().enumerate() {
            let found = history.prior(key(&need.fact), need.fact.value, i);
            let mut status = found.status(omitted);
            if o.origin == ObservationOrigin::NarrativeGraph
                && need.fact.role == Truth
                && need.fact.thread == "alive"
            {
                if status != Contradicted {
                    continue;
                }
                if scene
                    .intentions
                    .contains(&crate::manuscript::Intention::Supernatural)
                    || found.conflict.iter().any(|&j| {
                        m.scenes[scenes[obs[j as usize].source.scene_id.as_str()]]
                            .intentions
                            .contains(&crate::manuscript::Intention::Supernatural)
                    })
                {
                    status = Unknown;
                }
            }
            if status == Established
                && matches!(
                    need.relation,
                    DependencyKind::Interpretation | DependencyKind::Motivation
                )
            {
                status = Plausible;
            }
            let relation = match need.relation {
                DependencyKind::ExplicitCause => "stated cause",
                DependencyKind::Prerequisite => "prerequisite",
                DependencyKind::Enables => "enabling condition",
                DependencyKind::Motivation => "motive",
                DependencyKind::Interpretation => "interpretive basis",
            };
            let subject = need.fact.actor.as_deref().unwrap_or("the story");
            let detail = match status {
                Established => "has earlier matching evidence",
                Plausible => "has an earlier compatible account",
                Contradicted => "has an opposing or withdrawn state at the point of use",
                Unknown if found.expired.is_some() => {
                    "is not established throughout the time of use"
                }
                Unknown => "cannot be ordered against the available evidence",
                Unassessed => "falls outside complete evidence coverage",
                _ => "has no established earlier passage",
            };
            let mut row = output(
                InferenceKind::Dependency,
                i,
                status,
                found.support,
                found.conflict,
                format!(
                    "The {relation} for “{p}”, “{}” for {subject}, {detail}.",
                    need.fact.thread
                ),
            );
            row.premise = Some(number as u8);
            if let Some(expired) = found.expired.filter(|_| status == Unknown) {
                let source = &obs[expired as usize];
                let end = source
                    .interval
                    .as_ref()
                    .and_then(|t| t.valid_through.as_deref())
                    .expect("bounded premise");
                let mut time = output(
                    InferenceKind::TemporalConstraint,
                    i,
                    Unknown,
                    vec![],
                    vec![expired],
                    format!(
                        "The evidence for “{}” applies through “{end}”. The time of “{p}” extends beyond that boundary.",
                        need.fact.thread
                    ),
                );
                time.premise = Some(number as u8);
                inf.push(time);
            }
            if let Some(later) = found.later
                && status == Unsupported
            {
                let mut time = output(
                    InferenceKind::TemporalConstraint,
                    i,
                    Unsupported,
                    Vec::new(),
                    vec![later],
                    format!(
                        "The recorded “{}” falls after its use in “{p}”. An earlier occurrence is unestablished.",
                        need.fact.thread
                    ),
                );
                time.premise = row.premise;
                inf.push(time);
                row.conflict.push(later);
            }
            inf.push(row);
        }

        if role == Knowledge {
            let prior = history.prior((Tell, p, None, a), v, i);
            if prior.status(omitted) == Established {
                inf.push(output(InferenceKind::KnowledgeSource,i,Plausible,prior.support,vec![],
                    format!("{} was told “{p}” before the account of knowing it. Independent discovery remains possible.",actor(o))));
            }
        }
        if matches!(role, Belief | Knowledge) {
            let truth = history.prior((Truth, p, None, None), v, i);
            if truth.status(omitted) == Contradicted {
                inf.push(output(InferenceKind::Misconception,i,Contradicted,vec![],truth.conflict,
                    format!("{}’s stated view of “{p}” conflicts with the applicable author-confirmed truth.",actor(o))));
            }
        }
        if matches!(role, Tell | Conceal) {
            for source in [Knowledge, Belief, Intention] {
                let prior = history.prior((source, p, a, None), v, i);
                if prior.status(omitted) == Contradicted
                    && prior
                        .conflict
                        .iter()
                        .any(|&j| obs[j as usize].fact.role != Forget)
                {
                    inf.push(output(InferenceKind::Subtext,i,Plausible,vec![],prior.conflict,
                        format!("{}’s account of “{p}” diverges from their earlier position. Strategic speech and a changed position both fit.",actor(o))));
                    break;
                }
            }
        }

        if role == Theme {
            let grounded: Vec<_> = inf
                .iter()
                .rev()
                .take_while(|r| r.anchor == i)
                .filter(|r| {
                    r.kind == InferenceKind::Dependency
                        && matches!(r.status, Established | Plausible)
                })
                .flat_map(|r| r.support.iter().copied())
                .filter(|&j| {
                    matches!(
                        obs[j as usize].fact.role,
                        Decision | Event | Relationship | Reversal | Payoff
                    )
                })
                .take(WITNESSES)
                .collect();
            let track = themes.entry(p).or_default();
            if !grounded.is_empty() {
                let (agree, oppose) = if v {
                    (&mut track.0, &track.1)
                } else {
                    (&mut track.1, &track.0)
                };
                let required = grounded.len() as u8;
                let mut sources = grounded;
                sources.extend(agree.last().copied());
                let mut theme = output(
                    InferenceKind::ThematicDevelopment,
                    i,
                    Plausible,
                    sources,
                    oppose.clone(),
                    format!(
                        "“{p}” is {} through a documented choice or outcome. {}",
                        if v { "supported" } else { "challenged" },
                        if oppose.is_empty() {
                            "The attribution is interpretive."
                        } else {
                            "Earlier choices also sustain the opposing reading."
                        }
                    ),
                );
                theme.support_groups.push(required);
                inf.push(theme);
                retain_recent(agree, i);
            } else {
                inf.push(output(InferenceKind::ThematicDevelopment,i,Unassessed,vec![],vec![],
                    format!("“{p}” has an interpretation here but no established choice or outcome to ground it.")));
            }
        }

        // Discourse inference reads strictly earlier disclosures. Author truth can be private.
        if !o.reader_visible {
            continue;
        }
        let earlier = |j: Index| {
            let src = &obs[j as usize].source;
            src.scene_id != o.source.scene_id || src.range.byte_end <= o.source.range.byte_start
        };
        let mut change = false;
        if matches!(
            role,
            Assertion | Truth | Belief | Knowledge | Intention | Relationship | Forget
        ) {
            let old = beliefs.get(&key(&o.fact)).copied().filter(|&j| earlier(j));
            change = old.is_none_or(|j| obs[j as usize].fact.value != v);
            if role == Forget {
                let removed = [Belief, Knowledge]
                    .into_iter()
                    .filter_map(|r| beliefs.remove(&(r, p, a, b)))
                    .collect::<Vec<_>>();
                change = !removed.is_empty();
                if change {
                    inf.push(output(
                        InferenceKind::StateChange,
                        i,
                        Established,
                        removed,
                        vec![],
                        format!(
                            "The account withdraws {}’s earlier access to “{p}”.",
                            actor(o)
                        ),
                    ));
                }
            } else {
                if matches!(role, Belief | Knowledge) {
                    for account in [Truth, Assertion] {
                        if let Some(&j) = beliefs.get(&(account, p, None, None))
                            && earlier(j)
                            && obs[j as usize].fact.value != v
                        {
                            inf.push(output(InferenceKind::InformationAsymmetry,i,Plausible,vec![j],vec![],
                                format!("The reader has encountered an account of “{p}” at odds with {}’s position. Which account is reliable remains a separate question.",actor(o))));
                            break;
                        }
                    }
                }
                if role == Relationship {
                    let parties = pair(a, b);
                    if let Some(&j) = previous_relationship.get(&parties)
                        && earlier(j)
                    {
                        let prior = &obs[j as usize].fact;
                        if p != prior.thread || v != prior.value {
                            inf.push(output(
                                InferenceKind::Trajectory,
                                i,
                                Established,
                                vec![j],
                                vec![],
                                format!(
                                    "The account of {} and {} shifts from “{}” to {}“{p}”.",
                                    a.unwrap_or(""),
                                    b.unwrap_or(""),
                                    prior.thread,
                                    if v { "" } else { "a denial of " }
                                ),
                            ));
                        }
                    }
                    previous_relationship.insert(parties, i);
                }
                if role == Intention
                    && let Some(j) = old
                    && change
                {
                    inf.push(output(
                        InferenceKind::Trajectory,
                        i,
                        Established,
                        vec![j],
                        vec![],
                        format!(
                            "{}’s stated commitment to “{p}” changes at this passage.",
                            actor(o)
                        ),
                    ));
                }
                beliefs.insert(key(&o.fact), i);
            }
        }
        if change
            && matches!(
                role,
                Knowledge | Assertion | Truth | Belief | Forget | Intention
            )
        {
            let verb = match role {
                Knowledge => "is described as knowing",
                Belief => "is described as believing",
                Intention => "is described as intending",
                Forget => "is described as forgetting",
                Assertion => "asserts",
                Truth => "establishes",
                _ => unreachable!(),
            };
            inf.push(output(
                InferenceKind::Disclosure,
                i,
                Established,
                vec![],
                vec![],
                format!(
                    "At this point {} {verb} {}“{p}”.",
                    actor(o),
                    if v { "" } else { "the contrary of " }
                ),
            ));
        }
        if role == Tell {
            let position = |q: &NarrativeObservation, j| {
                (
                    scenes[q.source.scene_id.as_str()],
                    q.source.range.byte_end,
                    j,
                )
            };
            if let Some(j) = beliefs.insert((Tell, p, a, None), i) {
                let q = &obs[j as usize];
                if let Some(older) = testimony.get_mut(&(p, q.fact.value)) {
                    older.remove(&position(q, j));
                }
            }
            let boundary = (
                scenes[scene.id.as_str()],
                o.source.range.byte_start,
                Index::MAX,
            );
            if let Some((_, _, j)) = testimony.get(&(p, !v)).and_then(|opposing| {
                opposing
                    .range(..=boundary)
                    .rev()
                    .take(WITNESSES)
                    .find(
                        |&&(_, _, j)| match (&obs[j as usize].interval, &o.interval) {
                            (None, None) => true,
                            (Some(a), Some(b)) => {
                                a.lane == b.lane
                                    && a.perspective == b.perspective
                                    && a.earliest <= *b.valid_through.as_ref().unwrap_or(&b.latest)
                                    && b.earliest <= *a.valid_through.as_ref().unwrap_or(&a.latest)
                            }
                            _ => false,
                        },
                    )
                    .copied()
            }) {
                inf.push(output(InferenceKind::Testimony,i,Contradicted,vec![],vec![j],
                    format!("{} and {} give incompatible accounts of “{p}”. Their testimony leaves the underlying fact open.",actor(&obs[j as usize]),actor(o))));
            }
            testimony.entry((p, v)).or_default().insert(position(o, i));
        }
        if role == Decision {
            let goal = history.prior((Intention, p, a, None), v, i);
            if goal.status(omitted) == Established {
                let objective = &obs[goal.support[0] as usize].source.quote;
                inf.push(output(
                    InferenceKind::Trajectory,
                    i,
                    Plausible,
                    goal.support,
                    vec![],
                    format!("{} makes a choice consistent with the earlier objective in “{objective}”. The objective is a possible motive.", actor(o)),
                ));
            }
        }
        let expectation_key = (p, pair(a, b));
        match role {
            Setup | Question => {
                let track = promises.entry(expectation_key).or_default();
                let prior = track
                    .setups
                    .iter()
                    .copied()
                    .filter(|&j| earlier(j))
                    .collect();
                retain_recent(&mut track.setups, i);
                inf.push(output(
                    if role == Question {
                        InferenceKind::Curiosity
                    } else {
                        InferenceKind::Anticipation
                    },
                    i,
                    Unresolved,
                    prior,
                    vec![],
                    format!(
                        "This passage opens {} about “{p}”.",
                        if role == Question {
                            "a question"
                        } else {
                            "an expectation"
                        }
                    ),
                ));
                change = true;
            }
            Signal | Misdirection | Trigger => {
                if let Some(track) = promises.get_mut(&expectation_key) {
                    let available = track
                        .setups
                        .iter()
                        .copied()
                        .filter(|&j| earlier(j))
                        .collect::<Vec<_>>();
                    if !available.is_empty() {
                        let kind = if role == Trigger {
                            InferenceKind::Suspense
                        } else {
                            InferenceKind::Anticipation
                        };
                        inf.push(output(
                            kind,
                            i,
                            Plausible,
                            available,
                            vec![],
                            format!(
                                "“{p}” remains open while this {} brings its resolution into play.",
                                if role == Trigger { "trigger" } else { "signal" }
                            ),
                        ));
                        retain_recent(
                            if role == Trigger {
                                &mut track.triggers
                            } else {
                                &mut track.signals
                            },
                            i,
                        );
                        change = true;
                    }
                }
            }
            Payoff | Reversal | Abandonment | Relationship
                if role != Relationship || p == "marriage" && v =>
            {
                if let Some(track) = promises.get(&expectation_key)
                    && track.setups.iter().any(|&j| earlier(j))
                {
                    let track = promises
                        .remove(&expectation_key)
                        .expect("located expectation");
                    let setups = track.setups.iter().filter(|&&j| earlier(j)).count() as u8;
                    let sources = track
                        .setups
                        .into_iter()
                        .chain(track.triggers)
                        .chain(track.signals)
                        .filter(|&j| earlier(j))
                        .collect::<Vec<_>>();
                    let status = if role == Abandonment {
                        Abandoned
                    } else if role == Relationship
                        || sources
                            .iter()
                            .any(|&j| obs[j as usize].origin == ObservationOrigin::NarrativeGraph)
                    {
                        Plausible
                    } else {
                        Established
                    };
                    if role == Reversal {
                        inf.push(output(InferenceKind::Surprise,i,Plausible,sources.clone(),vec![],
                            format!("The reversal of “{p}” revises an expectation available before this passage.")));
                    }
                    let mut resolution = output(
                        InferenceKind::Expectation,
                        i,
                        status,
                        sources,
                        vec![],
                        format!(
                            "{} “{p}” links this passage to the earlier setup and its recorded signals.",
                            if role == Abandonment {
                                "Leaving"
                            } else {
                                "Resolving"
                            }
                        ),
                    );
                    resolution.support_groups.push(setups);
                    inf.push(resolution);
                    change = true;
                } else if matches!(role, Payoff | Reversal) {
                    inf.push(output(InferenceKind::Expectation,i,if omitted {Unassessed} else {Unsupported},vec![],vec![],
                        format!("The designated payoff for “{p}” has no matching setup in the preceding discourse.")));
                }
            }
            _ => {}
        }
        if change || matches!(role, Decision | Event) {
            reading
                .progression
                .entry(scene.id.clone())
                .or_default()
                .push(i);
        }
    }
    for (_, track) in promises {
        if let Some(&i) = track.setups.first() {
            let o = &obs[i as usize];
            let open = m.scenes[scenes[o.source.scene_id.as_str()]]
                .intentions
                .contains(&crate::manuscript::Intention::OpenEnding)
                || m.scenes.last().is_some_and(|s| {
                    s.intentions
                        .contains(&crate::manuscript::Intention::OpenEnding)
                });
            inf.push(output(
                InferenceKind::Expectation,
                i,
                if open { DeliberatelyOpen } else { Unresolved },
                track
                    .setups
                    .into_iter()
                    .skip(1)
                    .chain(track.triggers)
                    .chain(track.signals)
                    .collect(),
                vec![],
                format!(
                    "“{}” remains open in the supplied manuscript.{}",
                    o.fact.thread,
                    if open {
                        " The author marked an open ending."
                    } else {
                        ""
                    }
                ),
            ));
        }
    }
    emit_roots(m, &history, inf, cancel, emit)
}

fn emit_roots(
    m: &Manuscript,
    history: &History<'_>,
    rows: &[NarrativeInference],
    cancel: &dyn Fn() -> bool,
    emit: &mut dyn FnMut(Finding),
) -> Result<()> {
    let obs = history.obs;
    let mut dependents = BTreeMap::<Index, Vec<(Index, usize, usize)>>::new();
    let mut gaps = BTreeMap::new();
    let mut group = 0;
    for r in rows {
        let o = &obs[r.anchor as usize];
        if !r.carries_consequences(o) {
            continue;
        }
        if matches!(
            r.status,
            SupportStatus::Established | SupportStatus::Plausible
        ) {
            for alternatives in r.required_support() {
                for &s in alternatives {
                    dependents
                        .entry(s)
                        .or_default()
                        .push((r.anchor, group, alternatives.len()));
                }
                group += 1;
            }
        } else if matches!(
            r.status,
            SupportStatus::Unsupported | SupportStatus::Contradicted
        ) && let Some(premise) = r.premise.map(|p| &o.premises[usize::from(p)])
            && matches!(
                premise.relation,
                DependencyKind::Prerequisite | DependencyKind::ExplicitCause
            )
        {
            // A transition can introduce its own prior state on first mention.
            if r.status == SupportStatus::Unsupported
                && o.origin == ObservationOrigin::NarrativeGraph
                && premise.relation == DependencyKind::Prerequisite
                && premise.fact.role == NarrativeRole::Assertion
            {
                continue;
            }
            gaps.entry((
                &premise.fact,
                r.conflict.first().copied(),
                history.spans[r.anchor as usize].lane,
            ))
            .or_insert_with(Vec::new)
            .push(r);
        }
    }
    for ((premise, _, _), group) in gaps {
        if cancel() {
            return Err(crate::manuscript::context::interrupted());
        }
        let root = group[0];
        let at = &obs[root.anchor as usize];
        let mut reachable: BTreeSet<_> = group.iter().map(|r| r.anchor).collect();
        let mut queue: VecDeque<_> = reachable.iter().copied().collect();
        let mut missing = BTreeMap::new();
        while let Some(i) = queue.pop_front() {
            if reachable.len() >= 64 {
                break;
            }
            for &(j, group, witnesses) in dependents.get(&i).into_iter().flatten() {
                let removed = missing.entry(group).or_insert(0);
                *removed += 1;
                if *removed == witnesses && reachable.insert(j) {
                    queue.push_back(j);
                    if reachable.len() >= 64 {
                        break;
                    }
                }
            }
        }
        let mut evidence = vec![at.source.clone()];
        for (&s, role) in root
            .conflict
            .iter()
            .map(|i| (i, EvidenceRole::Conflict))
            .chain(
                reachable
                    .iter()
                    .filter(|&&j| j != root.anchor)
                    .take(8)
                    .map(|i| (i, EvidenceRole::Context)),
            )
        {
            let mut source = obs[s as usize].source.clone();
            source.role = role;
            evidence.push(source);
        }
        let p = &premise.thread;
        let subject = premise.actor.as_deref().unwrap_or("the story");
        let action = &at.fact.thread;
        emit(Finding {
            document_id: m.document_id.clone(),
            rule_id: RULE.into(),
            analyzer: "narrative".into(),
            severity: Severity::Warning,
            message: format!(
                "{} {}{} linked decision or outcome passage(s) depend on this account.",
                root.explanation,
                if reachable.len() >= 64 {
                    "At least "
                } else {
                    ""
                },
                reachable.len()
            ),
            suggestion: format!(
                "If “{action}” depends on “{p}”, establish {}“{p}” for {subject} before this passage, or revise the dependency. An off-page explanation is possible.",
                if premise.value { "" } else { "the denial of " }
            ),
            confidence: Confidence::heuristic(
                1.0,
                "Exact failure of a declared evidence requirement in the assessed record. Score measures rule satisfaction only.",
            ),
            scope: Scope::Passage {
                scene_id: at.source.scene_id.clone(),
            },
            evidence,
            fingerprint: String::new(),
        });
    }
    Ok(())
}

pub(super) fn retrospectives(
    obs: &[Arc<NarrativeObservation>],
    inferences: &mut Vec<NarrativeInference>,
    spans: &[Span<'_>],
) {
    let mut previous: Option<(Index, Span<'_>)> = None;
    for (i, (o, &span)) in obs.iter().zip(spans).enumerate() {
        if !o.reader_visible || o.semantics.is_some() {
            continue;
        }
        if let Some((j, prev)) = previous
            && span.lane == prev.lane
            && span.hi < prev.lo
        {
            inferences.push(output(InferenceKind::Retrospective,i as Index,SupportStatus::Established,
                vec![j],vec![],format!("“{}” is disclosed here but belongs before the preceding disclosure in story time.",o.fact.thread)));
        }
        previous = Some((i as Index, span));
    }
}

impl Span<'_> {
    pub(super) fn identify(self, h: &mut Sha256) {
        fn field(h: &mut Sha256, s: &str) {
            h.update((s.len() as u32).to_le_bytes());
            h.update(s.as_bytes());
        }
        match self.lane {
            Lane::Discourse => h.update([0]),
            Lane::Local(s) => {
                h.update([1]);
                field(h, s);
            }
            Lane::Story(s, p) => {
                h.update([2]);
                field(h, s);
                field(h, p.unwrap_or(""));
            }
        }
        for (tick, offset) in [self.lo, self.hi] {
            match tick {
                // A discourse clock is fully identified by the ordered scene evidence in this component.
                Tick::Number(_) => h.update([0]),
                Tick::Label(s) => {
                    h.update([1]);
                    field(h, s);
                }
            }
            h.update(offset.to_le_bytes());
        }
    }
}
