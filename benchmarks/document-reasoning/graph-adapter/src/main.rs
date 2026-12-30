use narrative_graph::{
    Factuality, Modality, Options, Polarity, Proposition, PropositionKind, PropositionLinkKind,
    SemanticRole,
};
use narrative_lens::manuscript::{
    AssertionScope, NarrativeFact, NarrativeRelationInput, NarrativeRelationKind, NarrativeRole,
    NarrativeStatement, Scene, StatementSemantics, StoryInterval,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    io::{self, BufRead, Write},
};

#[derive(Deserialize)]
struct Input {
    scenes: Vec<Scene>,
}

#[derive(Serialize)]
struct Projection {
    statements: Vec<NarrativeStatement>,
    relations: Vec<NarrativeRelationInput>,
    extracted_statements: usize,
    extracted_relations: BTreeMap<&'static str, usize>,
    cross_scene_relations: BTreeMap<&'static str, usize>,
}

fn label(kind: NarrativeRelationKind) -> &'static str {
    use NarrativeRelationKind::*;
    match kind {
        Before => "before",
        Overlap => "overlap",
        Cause => "cause",
        Enables => "enables",
        Prevents => "prevents",
        Prerequisite => "prerequisite",
        Condition => "condition",
        Content => "content",
        Purpose => "purpose",
        During => "during",
        Alternative => "alternative",
        Correspondence => "correspondence",
        Exclusive => "exclusive",
    }
}

fn relation(kind: PropositionLinkKind) -> Option<NarrativeRelationKind> {
    use PropositionLinkKind::*;
    Some(match kind {
        Before => NarrativeRelationKind::Before,
        Overlap => NarrativeRelationKind::Overlap,
        Cause => NarrativeRelationKind::Cause,
        Enables => NarrativeRelationKind::Enables,
        Prevents => NarrativeRelationKind::Prevents,
        Prerequisite => NarrativeRelationKind::Prerequisite,
        Condition => NarrativeRelationKind::Condition,
        Content => NarrativeRelationKind::Content,
        Purpose => NarrativeRelationKind::Purpose,
        _ => return None,
    })
}

fn date(p: &Proposition, text: &str) -> Option<StoryInterval> {
    let mut times = p.arguments.iter().filter(|a| a.role == SemanticRole::Time);
    let arg = times.next()?;
    if times.next().is_some() {
        return None;
    }
    let raw = text.get(arg.span[0]..arg.span[1])?.trim();
    let raw = raw
        .strip_prefix("in ")
        .or_else(|| raw.strip_prefix("on "))
        .unwrap_or(raw);
    let number = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    let year = raw.get(..4).filter(|s| number(s))?;
    let (earliest, latest) = match raw.len() {
        4 => (format!("{year}-01-01/0"), format!("{year}-12-31/1")),
        10 if raw.as_bytes()[4] == b'-'
            && raw.as_bytes()[7] == b'-'
            && raw.get(5..7).is_some_and(number)
            && raw.get(8..10).is_some_and(number) =>
        {
            (format!("{raw}/0"), format!("{raw}/1"))
        }
        _ => return None,
    };
    Some(StoryInterval {
        lane: "story".into(),
        earliest,
        latest,
        valid_through: None,
        perspective: None,
    })
}

fn identifier(s: &str) -> bool {
    !s.trim().is_empty() && s.len() <= 256 && !s.chars().any(char::is_control)
}

fn participant(p: &Proposition, roles: &[SemanticRole]) -> Option<String> {
    let mut arguments = p.arguments.iter().filter(|a| roles.contains(&a.role));
    let first = arguments
        .next()?
        .entity
        .as_deref()
        .filter(|s| identifier(s))?;
    arguments
        .all(|a| a.entity.as_deref() == Some(first))
        .then(|| first.to_owned())
}

fn fact(p: &Proposition, text: &str, scene: &str, id: &str, previous: bool) -> NarrativeFact {
    use SemanticRole::*;
    let state = matches!(
        p.kind,
        PropositionKind::State | PropositionKind::StateChange
    );
    let holders = if state && p.arguments.iter().any(|a| a.role == Patient) {
        &[Patient][..]
    } else {
        &[Subject, Agent][..]
    };
    let actor = participant(p, holders);
    let key = if state {
        p.state_key(text, if previous { Source } else { State })
    } else {
        p.canonical_key(text)
    };
    let local_key = |key| format!("scene/{scene}/{key}");
    let thread = key
        .map(|k| {
            if state && actor.is_none() {
                local_key(k)
            } else {
                k
            }
        })
        .filter(|s| identifier(s))
        .unwrap_or_else(|| format!("proposition/{id}"));
    NarrativeFact {
        role: if state {
            NarrativeRole::Assertion
        } else {
            NarrativeRole::Event
        },
        thread,
        actor,
        counterpart: None,
        value: previous || p.polarity == Polarity::Asserted,
    }
}

fn scope(p: &Proposition) -> AssertionScope {
    if !matches!(p.factuality, Factuality::Asserted | Factuality::Reported) {
        AssertionScope::Embedded
    } else if p.modality != Modality::Actual {
        AssertionScope::Possible
    } else if p.factuality == Factuality::Reported
        || p.utterance.is_some()
        || p.speaker.is_some()
        || p.listener.is_some()
    {
        AssertionScope::Testimony {
            speaker: p.speaker.clone().filter(|s| identifier(s)),
            listener: p.listener.clone().filter(|s| identifier(s)),
        }
    } else {
        AssertionScope::Narrated { viewpoint: None }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use narrative_graph::PropositionRule;

    #[test]
    fn nonfactual_conditions_do_not_become_possible_assertions() {
        let mut proposition = Proposition {
            kind: PropositionKind::Action,
            rule: PropositionRule::Finite,
            span: [0, 4],
            predicate: [0, 4],
            arguments: Vec::new(),
            qualifiers: Vec::new(),
            polarity: Polarity::Asserted,
            factuality: Factuality::Hypothetical,
            modality: Modality::Conditional,
            speaker: None,
            listener: None,
            utterance: None,
        };
        assert_eq!(scope(&proposition), AssertionScope::Embedded);
        proposition.factuality = Factuality::Asserted;
        assert_eq!(scope(&proposition), AssertionScope::Possible);
        proposition.modality = Modality::Actual;
        assert_eq!(
            scope(&proposition),
            AssertionScope::Narrated { viewpoint: None }
        );
    }
}

fn project(scenes: &[Scene]) -> Result<Projection, Box<dyn std::error::Error>> {
    let mut text = String::new();
    let mut map = Vec::new();
    for scene in scenes {
        if !map.is_empty() {
            text.push_str("\n\n");
        }
        let start = text.len();
        text.push_str(&scene.text);
        map.push((start, text.len(), scene.id.as_str()));
    }
    let owner = |[a, b]: [usize; 2]| {
        let i = map.partition_point(|&(start, _, _)| start <= a);
        let &(_, end, id) = map.get(i.checked_sub(1)?)?;
        (a < b && b <= end && text.get(a..b).is_some()).then_some(id)
    };
    let graph = narrative_lens::manuscript::extract_graph(&text, &Options::default())?;
    let mut targets: BTreeMap<_, Option<[usize; 2]>> = BTreeMap::new();
    for link in graph
        .proposition_links
        .iter()
        .filter(|r| r.kind == PropositionLinkKind::Content)
    {
        targets
            .entry(link.from)
            .and_modify(|v| {
                if *v != Some(link.to) {
                    *v = None;
                }
            })
            .or_insert(Some(link.to));
    }
    let propositions: BTreeMap<_, _> = graph
        .propositions
        .iter()
        .map(|p| (p.predicate, p))
        .collect();
    let mut anchors = BTreeMap::new();
    let mut statements = Vec::new();
    for (i, p) in graph.propositions.iter().enumerate() {
        let Some(scene) = owner(p.predicate) else {
            continue;
        };
        let id = format!("p{i}");
        let statement_span = if owner(p.span) == Some(scene) && p.span[1] - p.span[0] <= 8192 {
            p.span
        } else {
            p.predicate
        };
        let mut scope = scope(p);
        let mut meaning = fact(p, &text, scene, &id, false);
        if matches!(scope, AssertionScope::Narrated { .. })
            && meaning.value
            && let Some(child) = targets
                .get(&p.predicate)
                .and_then(|a| a.and_then(|a| propositions.get(&a)))
            && child.modality == Modality::Actual
            && matches!(
                child.factuality,
                Factuality::Embedded | Factuality::Reported
            )
            && let Some(content_scene) = owner(child.predicate)
        {
            let holder = participant(p, &[SemanticRole::Experiencer]);
            let attribution = match (p.kind, holder) {
                (PropositionKind::Belief, Some(holder)) => {
                    Some(AssertionScope::Believed { holder })
                }
                (PropositionKind::Knowledge, Some(holder)) => {
                    Some(AssertionScope::Known { holder })
                }
                (PropositionKind::Communication, _) => {
                    let speaker = participant(p, &[SemanticRole::Speaker]);
                    let recipient = participant(p, &[SemanticRole::Recipient]);
                    let listener = child.listener.clone().filter(|s| identifier(s));
                    let matched_report = speaker.is_some()
                        && child.speaker == speaker
                        && child.utterance.is_some_and(|[a, b]| {
                            a <= child.predicate[0] && child.predicate[1] <= b
                        })
                        && recipient
                            .as_ref()
                            .zip(listener.as_ref())
                            .is_none_or(|(a, b)| a == b);
                    (child.factuality == Factuality::Embedded || matched_report).then_some(
                        AssertionScope::Testimony {
                            speaker,
                            listener: recipient.or(listener),
                        },
                    )
                }
                _ => None,
            };
            if let Some(attribution) = attribution {
                scope = attribution;
                meaning = fact(child, &text, content_scene, &id, false);
            }
        }
        let replaces = (p.kind == PropositionKind::StateChange
            && p.polarity == Polarity::Asserted
            && p.state_key(&text, SemanticRole::Source).is_some())
        .then(|| fact(p, &text, scene, &id, true))
        .filter(|old| old.thread != meaning.thread);
        anchors.insert(p.predicate, (id.clone(), scene));
        statements.push(NarrativeStatement {
            id,
            span: statement_span,
            trigger: Some(p.predicate),
            fact: meaning,
            semantics: StatementSemantics { scope, replaces },
            interval: date(p, &text),
            premises: Vec::new(),
        });
    }
    let mut relations = Vec::new();
    let mut extracted_relations = BTreeMap::new();
    let mut cross_scene_relations = BTreeMap::new();
    for (i, link) in graph.proposition_links.iter().enumerate() {
        let Some(kind) = relation(link.kind) else {
            continue;
        };
        *extracted_relations.entry(label(kind)).or_insert(0) += 1;
        let (Some((from, a)), Some((to, b))) = (anchors.get(&link.from), anchors.get(&link.to))
        else {
            continue;
        };
        if owner(link.cue).is_none() || link.cue[1] - link.cue[0] > 8192 || from == to {
            continue;
        }
        if a != b {
            *cross_scene_relations.entry(label(kind)).or_insert(0) += 1;
        }
        relations.push(NarrativeRelationInput {
            id: format!("r{i}"),
            kind,
            from: from.clone(),
            to: to.clone(),
            cue: link.cue,
        });
    }
    Ok(Projection {
        statements,
        relations,
        extracted_statements: graph.propositions.len(),
        extracted_relations,
        cross_scene_relations,
    })
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut stdout = io::stdout().lock();
    for line in io::stdin().lock().lines() {
        let result = (|| {
            let input: Input = serde_json::from_str(&line?)?;
            project(&input.scenes)
        })();
        match result {
            Ok(projection) => serde_json::to_writer(&mut stdout, &projection)?,
            Err(error) => serde_json::to_writer(
                &mut stdout,
                &serde_json::json!({ "error": error.to_string() }),
            )?,
        }
        writeln!(stdout)?;
        stdout.flush()?;
    }
    Ok(())
}
