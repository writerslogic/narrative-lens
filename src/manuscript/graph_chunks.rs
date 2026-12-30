use super::{Error, Result};
use crate::substrate::text::{ceil_char_boundary, floor_char_boundary};
use narrative_graph::{
    Context, DocumentAnalysis, Language, Options, Proposition, PropositionLink, error::TEXT_LIMIT,
};
use std::collections::{BTreeMap, BTreeSet};

fn graph_prefix(text: &str, limit: usize) -> &str {
    if text.len() <= limit {
        return text;
    }
    let end = floor_char_boundary(text, limit);
    let head = &text[..end];
    let after_prose = |i: &usize| !head[..*i].trim().is_empty();
    let cut = head
        .rfind("\n\n")
        .filter(after_prose)
        .or_else(|| head.rfind('\n').filter(after_prose))
        .or_else(|| {
            head.rmatch_indices(char::is_whitespace)
                .find(|(i, _)| head[..*i].ends_with(['.', '?', '!']))
                .map(|(i, _)| i)
        })
        .or_else(|| head.rfind(char::is_whitespace).filter(after_prose))
        .unwrap_or(end);
    &text[..cut]
}

pub(super) fn chunks(text: &str) -> impl Iterator<Item = (usize, &str)> {
    let mut offset = 0;
    std::iter::from_fn(move || {
        if offset >= text.len() {
            return None;
        }
        let start = offset;
        let chunk = graph_prefix(&text[start..], TEXT_LIMIT);
        offset += chunk.len();
        Some((start, chunk))
    })
}

/// Extract Graph evidence with UTF-8 coordinates in the original manuscript.
/// English sections share Graph’s learned names. A separate pass around each
/// cut keeps links whose two propositions agree with the original extractions.
///
/// # Errors
/// Returns an analysis error if any section fails extraction.
pub fn extract_graph(text: &str, options: &Options) -> Result<DocumentAnalysis> {
    extract_with(text, options, Context::default(), |_, _, _| Ok(None))
}

pub(super) fn extract_with(
    text: &str,
    options: &Options,
    mut context: Context,
    mut feedback: impl FnMut(usize, &str, &Context) -> Result<Option<Context>>,
) -> Result<DocumentAnalysis> {
    // A context with absolute mention or quotation spans cannot be reused at
    // offset zero in later sections. Graph validates all supplied ranges.
    if text.len() > TEXT_LIMIT {
        narrative_graph::analyze_document_in("", options, &context).map_err(|err| match err {
            narrative_graph::NarrativeGraphError::InvalidEvidenceSpan(_) => Error::InvalidInput(
                "use set_graph_feedback_by_section for scene-relative Graph evidence above 1 MiB"
                    .into(),
            ),
            _ => Error::AnalysisFailed(err.to_string()),
        })?;
    }
    let mut read = |start: usize, part: &str, context: &Context| {
        let local = feedback(start, part, context)?;
        narrative_graph::analyze_document_in(part, options, local.as_ref().unwrap_or(context))
            .map_err(|error| Error::AnalysisFailed(error.to_string()))
    };
    let mut sections = chunks(text);
    let mut previous = sections.next().map_or("", |(_, part)| part);
    let mut graph = read(0, previous, &context)?;
    let mut previous_start = 0;
    for (offset, part) in sections {
        if options.language == Language::English {
            context.learn(previous);
        }
        let mut next = read(offset, part, &context)?;
        rebase(&mut next, offset);
        let links = boundary_links(
            text,
            offset,
            offset - previous.len()..offset + part.len(),
            &graph.propositions[previous_start..],
            &next.propositions,
            |start, window| read(start, window, &context),
        )?;
        graph.proposition_links.extend(links);
        previous_start = graph.propositions.len();
        previous = part;
        graph
            .analysis
            .candidates
            .append(&mut next.analysis.candidates);
        graph
            .analysis
            .aggregates
            .append(&mut next.analysis.aggregates);
        graph
            .analysis
            .conflicts
            .append(&mut next.analysis.conflicts);
        graph.characters.append(&mut next.characters);
        graph.mentions.append(&mut next.mentions);
        graph.timeline.append(&mut next.timeline);
        graph.events.append(&mut next.events);
        graph.knowledge.append(&mut next.knowledge);
        graph.dialogue.unattributed += next.dialogue.unattributed;
        graph.dialogue.lines.append(&mut next.dialogue.lines);
        graph
            .dialogue
            .responses
            .append(&mut next.dialogue.responses);
        graph.locks.append(&mut next.locks);
        graph.transfers.append(&mut next.transfers);
        graph.attributes.append(&mut next.attributes);
        graph.propositions.append(&mut next.propositions);
        graph.proposition_links.append(&mut next.proposition_links);
        graph.story.turns.append(&mut next.story.turns);
        graph.story.scenes.append(&mut next.story.scenes);
        graph.story.movements.append(&mut next.story.movements);
        graph.story.thoughts.append(&mut next.story.thoughts);
        graph.story.feelings.append(&mut next.story.feelings);
        graph.story.knowledge.append(&mut next.story.knowledge);
        graph.story.traits.append(&mut next.story.traits);
        graph.story.possessions.append(&mut next.story.possessions);
        graph.story.untruths.append(&mut next.story.untruths);
        graph.story.voices.append(&mut next.story.voices);
    }
    Ok(graph)
}

// Re-read only the seam. The same predicate can acquire a different speaker,
// modality or actor with more context, so compare both complete endpoints.
fn boundary_links(
    text: &str,
    cut: usize,
    sections: std::ops::Range<usize>,
    before: &[Proposition],
    after: &[Proposition],
    read: impl FnOnce(usize, &str) -> Result<DocumentAnalysis>,
) -> Result<Vec<PropositionLink>> {
    let Some(left) = before.iter().max_by_key(|p| p.predicate) else {
        return Ok(Vec::new());
    };
    let Some(right) = after.iter().min_by_key(|p| p.predicate) else {
        return Ok(Vec::new());
    };
    // Include the complete intervening prose even when a chapter break,
    // description or long paragraph separates the two nearest actions.
    let width = right.span[1] - left.span[0];
    let Some(free) = TEXT_LIMIT.checked_sub(width) else {
        return Ok(Vec::new());
    };
    let padding = (free / 2).min(4096);
    let start = ceil_char_boundary(
        text,
        left.span[0].saturating_sub(padding).max(sections.start),
    );
    let end = floor_char_boundary(text, (right.span[1] + padding).min(sections.end));
    let local = before
        .iter()
        .chain(after)
        .filter(|p| start <= p.span[0] && p.span[1] <= end)
        .map(|p| (p.predicate, p))
        .collect::<BTreeMap<_, _>>();
    let mut joint = read(start, &text[start..end])?;
    rebase(&mut joint, start);
    let matches = joint
        .propositions
        .iter()
        .filter(|p| local.get(&p.predicate) == Some(p))
        .map(|p| p.predicate)
        .collect::<BTreeSet<_>>();
    Ok(joint
        .proposition_links
        .into_iter()
        .filter(|l| {
            (l.from[0] < cut) != (l.to[0] < cut)
                && matches.contains(&l.from)
                && matches.contains(&l.to)
        })
        .collect())
}

fn rebase(graph: &mut DocumentAnalysis, offset: usize) {
    let shift = |span: &mut [usize; 2]| {
        span[0] += offset;
        span[1] += offset;
    };
    for triple in &mut graph.analysis.candidates {
        shift(&mut triple.span);
    }
    for aggregate in graph.analysis.aggregates.iter_mut().chain(
        graph
            .analysis
            .conflicts
            .iter_mut()
            .flat_map(|c| [&mut c.left, &mut c.right]),
    ) {
        aggregate.spans.iter_mut().for_each(shift);
    }
    for mention in &mut graph.mentions {
        shift(&mut mention.span);
    }
    for fact in &mut graph.timeline {
        shift(&mut fact.candidate.span);
        if let Some(e) = &mut fact.evidence {
            shift(&mut e.sentence);
            shift(&mut e.cue);
            shift(&mut e.subject.span);
            shift(&mut e.object.span);
        }
    }
    for event in &mut graph.events {
        shift(&mut event.span);
        shift(&mut event.trigger);
    }
    for fact in &mut graph.knowledge {
        shift(&mut fact.span);
        shift(&mut fact.content);
    }
    for line in &mut graph.dialogue.lines {
        shift(&mut line.span);
        line.spoken_spans
            .iter_mut()
            .chain(&mut line.tag_span)
            .for_each(shift);
    }
    for response in &mut graph.dialogue.responses {
        shift(&mut response.utterance);
        shift(&mut response.antecedent);
        shift(&mut response.cue);
        if let Some(arg) = &mut response.argument {
            shift(&mut arg.span);
        }
        if let Some(predicate) = &mut response.replacement {
            shift(predicate);
        }
    }
    for lock in &mut graph.locks {
        shift(&mut lock.span);
        shift(&mut lock.object_span);
        shift(&mut lock.trigger);
    }
    for transfer in &mut graph.transfers {
        shift(&mut transfer.span);
        shift(&mut transfer.object_span);
        shift(&mut transfer.trigger);
    }
    for attribute in &mut graph.attributes {
        shift(&mut attribute.span);
        shift(&mut attribute.value_span);
    }
    for p in &mut graph.propositions {
        shift(&mut p.span);
        shift(&mut p.predicate);
        for arg in &mut p.arguments {
            shift(&mut arg.span);
        }
        for q in &mut p.qualifiers {
            shift(&mut q.cue);
        }
        if let Some(span) = &mut p.utterance {
            shift(span);
        }
    }
    for link in &mut graph.proposition_links {
        shift(&mut link.from);
        shift(&mut link.to);
        shift(&mut link.cue);
    }
    let story = &mut graph.story;
    for turn in &mut story.turns {
        shift(&mut turn.utterance);
        turn.manner
            .iter_mut()
            .chain(&mut turn.act_cue)
            .for_each(shift);
        for address in &mut turn.addressed {
            shift(&mut address.span);
        }
    }
    for scene in &mut story.scenes {
        shift(&mut scene.span);
        scene
            .time
            .iter_mut()
            .chain(&mut scene.place)
            .for_each(shift);
        for presence in &mut scene.present {
            shift(&mut presence.evidence);
        }
    }
    for movement in &mut story.movements {
        shift(&mut movement.trigger);
        shift(&mut movement.span);
    }
    for thought in &mut story.thoughts {
        shift(&mut thought.span);
        if let Some(cue) = &mut thought.cue {
            shift(cue);
        }
    }
    for feeling in &mut story.feelings {
        shift(&mut feeling.trigger);
    }
    for change in &mut story.knowledge {
        shift(&mut change.cue);
        shift(&mut change.content);
    }
    for detail in &mut story.traits {
        shift(&mut detail.value);
    }
    for possession in &mut story.possessions {
        shift(&mut possession.thing);
        shift(&mut possession.trigger);
    }
    for untruth in &mut story.untruths {
        shift(&mut untruth.cue);
        shift(&mut untruth.content);
    }
    for voice in &mut story.voices {
        shift(&mut voice.span);
        voice
            .content
            .iter_mut()
            .chain(&mut voice.reporting)
            .chain(&mut voice.artifact)
            .chain(voice.roles.iter_mut().flat_map(|role| &mut role.evidence))
            .for_each(shift);
    }
}

#[cfg(test)]
mod graph_prefix_tests {
    use super::graph_prefix;

    #[test]
    fn chunks_keep_every_byte_and_make_progress_across_unbroken_utf8() {
        let text = format!(
            "{}🦉{}é",
            "é".repeat(super::TEXT_LIMIT / 2 - 1),
            "z".repeat(super::TEXT_LIMIT)
        );
        let mut cursor = 0;
        let mut count = 0;
        for (offset, part) in super::chunks(&text) {
            assert_eq!(offset, cursor);
            assert!((1..=super::TEXT_LIMIT).contains(&part.len()));
            assert_eq!(part, &text[cursor..cursor + part.len()]);
            cursor += part.len();
            count += 1;
        }
        assert_eq!(count, 3);
        assert_eq!(cursor, text.len());
    }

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
