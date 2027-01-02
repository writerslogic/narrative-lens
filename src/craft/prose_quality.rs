use bluepencil::analysis::readability::lens_sentences;
use bluepencil::{Document, Format};
use log::debug;
use narrative_graph::prose::{narration_mask, quotation_scopes};
use serde::Serialize;

use crate::substrate::text::{prose_issues, truncate_snippet, unicode_words};

/// A prose quality issue found in a scene.
#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProseExample {
    pub scene_id: usize,
    pub issue_type: String,
    pub snippet: String,
    pub suggestion: String,
}

const MAX_PROSE_EXAMPLES: usize = 25;

const NON_ADVERBS: &[&str] = &[
    "only",
    "early",
    "likely",
    "family",
    "holy",
    "ugly",
    "lonely",
    "fly",
    "reply",
    "supply",
    "apply",
    "imply",
    "comply",
    "multiply",
    "rely",
    "ally",
    "belly",
    "bully",
    "jelly",
    "rally",
    "folly",
    "july",
    "italy",
    "butterfly",
    "assembly",
    "anomaly",
    "monopoly",
    "silly",
    "lily",
];

/// Longest speech tag (words outside the quotes) that still counts as bare dialogue.
const MAX_TAG_WORDS: usize = 3;

/// True when the line is quoted speech with no more than a short speech tag
/// and no action beat. Handles straight, curly and guillemet quotes and
/// dialogue introduced by an em dash.
fn is_bare_dialogue(line: &str) -> bool {
    let t = line.trim();
    let Some(first) = t.chars().next() else {
        return false;
    };
    let outside = match first {
        '"' | '\u{201c}' | '\u{ab}' => {
            let Ok(spans) = narration_mask(t) else {
                return false;
            };
            let mut outside = String::new();
            let mut from = 0;
            for (start, end) in spans {
                outside.push_str(&t[from..start]);
                from = end;
            }
            outside.push_str(&t[from..]);
            outside
        }
        '\'' | '\u{2018}' => {
            let Ok(scopes) = quotation_scopes(t) else {
                return false;
            };
            let Some(last) = scopes.quotes.last() else {
                return false;
            };
            t[last.end..].to_string()
        }
        '\u{2014}' => t
            .char_indices()
            .skip(1)
            .find(|(_, c)| *c == '\u{2014}')
            .map(|(i, c)| t[i + c.len_utf8()..].to_string())
            .unwrap_or_default(),
        _ => return false,
    };
    outside
        .split_whitespace()
        .filter(|w| w.chars().any(char::is_alphanumeric))
        .count()
        <= MAX_TAG_WORDS
}

// ---------------------------------------------------------------------------
// Purple prose: 3+ consecutive adjectives
// ---------------------------------------------------------------------------

const COMMON_ADJECTIVES: &[&str] = &[
    "big",
    "small",
    "old",
    "young",
    "new",
    "long",
    "short",
    "tall",
    "dark",
    "bright",
    "cold",
    "warm",
    "hot",
    "cool",
    "soft",
    "hard",
    "sharp",
    "smooth",
    "rough",
    "thick",
    "thin",
    "deep",
    "shallow",
    "wide",
    "narrow",
    "heavy",
    "light",
    "fast",
    "slow",
    "loud",
    "quiet",
    "dry",
    "wet",
    "clean",
    "dirty",
    "rich",
    "poor",
    "sweet",
    "bitter",
    "sour",
    "ancient",
    "vast",
    "tiny",
    "massive",
    "pale",
    "faint",
    "gentle",
    "fierce",
    "wild",
    "calm",
    "broken",
    "silent",
    "golden",
    "silver",
    "crimson",
    "scarlet",
    "azure",
    "emerald",
    "ivory",
    "obsidian",
    "velvet",
    "gossamer",
    "luminous",
    "shadowy",
    "ethereal",
    "delicate",
    "ornate",
    "twisted",
    "gnarled",
    "withered",
    "blooming",
    "radiant",
    "somber",
    "dreary",
    "lush",
    "barren",
    "pristine",
    "tattered",
    "weathered",
    "gleaming",
];

/// Collect prose quality issues from scenes: overlong sentences, adverb clusters,
/// repetitive openers, floating-head dialogue, monotonous rhythm, and purple prose.
/// Cliches, filter words and passive voice are BluePencil's to report.
/// Also includes show-don't-tell and word echo results from crate::substrate::text.
pub fn collect_prose_examples(scenes: &[String]) -> Vec<ProseExample> {
    debug!(
        "[prose_quality] collect_prose_examples — {} scenes",
        scenes.len()
    );
    let mut per_scene: Vec<Vec<ProseExample>> = Vec::with_capacity(scenes.len());

    for (i, scene_text) in scenes.iter().enumerate() {
        let mut examples: Vec<ProseExample> = Vec::new();

        let doc = Document::mechanical("prose", scene_text.as_str(), Format::Plain);
        let sents = lens_sentences(&doc);

        let mut prev_opener = String::new();
        let mut repeat_count = 0u32;
        let mut sent_word_counts: Vec<usize> = Vec::new();

        for &span in sents {
            let sent = doc.text(span);
            let words: Vec<&str> = sent.split_whitespace().collect();
            let wc = words.len();
            sent_word_counts.push(wc);

            // Overlong sentences
            if wc > 50 {
                examples.push(ProseExample {
                    scene_id: i,
                    issue_type: "overlong_sentence".into(),
                    snippet: truncate_snippet(sent, 120),
                    suggestion: format!(
                        "This {}-word sentence may lose readers. Consider splitting it.",
                        wc
                    ),
                });
            }

            // Adverb clusters: whole words ending in "ly" (case-sensitive).
            // Capitalised words after the first are names, not adverbs.
            let adverbs: Vec<&str> = unicode_words(sent)
                .enumerate()
                .filter(|(n, (_, word))| {
                    *n == 0 || !word.chars().next().is_some_and(char::is_uppercase)
                })
                .map(|(_, (_, word))| word)
                .filter(|word| word.ends_with("ly"))
                .filter(|a| !NON_ADVERBS.contains(&a.to_lowercase().as_str()))
                .collect();
            if adverbs.len() >= 3 {
                let shown: Vec<&str> = adverbs.iter().take(3).copied().collect();
                examples.push(ProseExample {
                    scene_id: i,
                    issue_type: "adverb_cluster".into(),
                    snippet: truncate_snippet(sent, 120),
                    suggestion: format!(
                        "Found {} adverbs ({}). Consider removing some.",
                        adverbs.len(),
                        shown.join(", ")
                    ),
                });
            }

            // Repetitive openers
            let opener = words.first().map(|w| w.to_lowercase()).unwrap_or_default();
            if !opener.is_empty() && opener == prev_opener {
                repeat_count += 1;
                if repeat_count >= 2 {
                    examples.push(ProseExample {
                        scene_id: i,
                        issue_type: "repetitive_opener".into(),
                        snippet: truncate_snippet(sent, 120),
                        suggestion: format!(
                            "Multiple consecutive sentences starting with '{}'. Vary your sentence openings.",
                            words[0]
                        ),
                    });
                    repeat_count = 0;
                }
            } else {
                repeat_count = 0;
            }
            prev_opener = opener;

            // Purple prose: 3+ adjectives modifying the same noun
            if wc >= 4 {
                let lower_words: Vec<String> = words.iter().map(|w| w.to_lowercase()).collect();
                let adj_set: std::collections::HashSet<&str> =
                    COMMON_ADJECTIVES.iter().copied().collect();
                let mut consecutive_adj = 0usize;
                for lw in &lower_words {
                    let cleaned = lw.trim_matches(|c: char| c.is_ascii_punctuation());
                    if adj_set.contains(cleaned) {
                        consecutive_adj += 1;
                    } else {
                        if consecutive_adj >= 3 {
                            examples.push(ProseExample {
                                scene_id: i,
                                issue_type: "purple_prose".into(),
                                snippet: truncate_snippet(sent, 120),
                                suggestion: format!(
                                    "Found {} consecutive adjectives. Trim to 1-2 for stronger prose.",
                                    consecutive_adj
                                ),
                            });
                            break;
                        }
                        consecutive_adj = 0;
                    }
                }
                // Check at end of sentence too
                if consecutive_adj >= 3
                    && !examples.iter().any(|e| {
                        e.scene_id == i
                            && e.issue_type == "purple_prose"
                            && e.snippet == truncate_snippet(sent, 120)
                    })
                {
                    examples.push(ProseExample {
                        scene_id: i,
                        issue_type: "purple_prose".into(),
                        snippet: truncate_snippet(sent, 120),
                        suggestion: format!(
                            "Found {} consecutive adjectives. Trim to 1-2 for stronger prose.",
                            consecutive_adj
                        ),
                    });
                }
            }
        }

        // Dialogue without action beats: 5+ consecutive quoted lines
        detect_floating_head(scene_text, i, &mut examples);

        // Sentence variety: 4+ consecutive sentences with similar length (within 20%)
        if sent_word_counts.len() >= 4 {
            let mut run_start = 0;
            for j in 1..sent_word_counts.len() {
                let prev = sent_word_counts[j - 1] as f64;
                let curr = sent_word_counts[j] as f64;
                let similar = if prev > 0.0 && curr > 0.0 {
                    let ratio = curr / prev;
                    (0.8..=1.2).contains(&ratio)
                } else {
                    prev == curr
                };
                if !similar {
                    let run_len = j - run_start;
                    if run_len >= 4 {
                        let avg_len =
                            sent_word_counts[run_start..j].iter().sum::<usize>() / run_len;
                        examples.push(ProseExample {
                            scene_id: i,
                            issue_type: "monotonous_rhythm".into(),
                            snippet: truncate_snippet(doc.text(sents[run_start]), 120),
                            suggestion: format!(
                                "{} consecutive sentences average ~{} words each. Vary sentence length for better rhythm.",
                                run_len, avg_len
                            ),
                        });
                    }
                    run_start = j;
                }
            }
            // Check final run
            let run_len = sent_word_counts.len() - run_start;
            if run_len >= 4 {
                let avg_len = sent_word_counts[run_start..].iter().sum::<usize>() / run_len;
                examples.push(ProseExample {
                    scene_id: i,
                    issue_type: "monotonous_rhythm".into(),
                    snippet: truncate_snippet(doc.text(sents[run_start]), 120),
                    suggestion: format!(
                        "{} consecutive sentences average ~{} words each. Vary sentence length for better rhythm.",
                        run_len, avg_len
                    ),
                });
            }
        }

        for issue in prose_issues(&doc, i) {
            examples.push(ProseExample {
                scene_id: issue.scene_id,
                issue_type: issue.issue_type,
                snippet: issue.snippet,
                suggestion: issue.suggestion,
            });
        }
        per_scene.push(examples);
    }

    select_examples(per_scene)
}

/// Keep at most `MAX_PROSE_EXAMPLES` examples, taking them round-robin across
/// scenes so a first scene full of issues cannot starve later ones, and return
/// them grouped by scene in detection order.
fn select_examples(per_scene: Vec<Vec<ProseExample>>) -> Vec<ProseExample> {
    let mut taken = vec![0usize; per_scene.len()];
    let mut budget = MAX_PROSE_EXAMPLES;
    while budget > 0 {
        let mut progressed = false;
        for (scene, list) in per_scene.iter().enumerate() {
            if budget > 0 && taken[scene] < list.len() {
                taken[scene] += 1;
                budget -= 1;
                progressed = true;
            }
        }
        if !progressed {
            break;
        }
    }
    per_scene
        .into_iter()
        .zip(taken)
        .flat_map(|(list, n)| list.into_iter().take(n))
        .collect()
}

/// Detect "floating head" dialogue: 5+ consecutive lines that are quoted speech
/// without intervening narration or action beats.
fn detect_floating_head(scene_text: &str, scene_id: usize, examples: &mut Vec<ProseExample>) {
    let lines: Vec<&str> = scene_text
        .lines()
        .map(|l| l.trim())
        .filter(|l| !l.is_empty())
        .collect();
    let mut consecutive_dialogue = 0usize;
    let mut run_start = 0usize;
    for (idx, line) in lines.iter().enumerate() {
        if is_bare_dialogue(line) {
            if consecutive_dialogue == 0 {
                run_start = idx;
            }
            consecutive_dialogue += 1;
        } else {
            if consecutive_dialogue >= 5 {
                examples.push(ProseExample {
                    scene_id,
                    issue_type: "floating_head_dialogue".into(),
                    snippet: truncate_snippet(lines[run_start], 120),
                    suggestion: format!(
                        "{} consecutive dialogue lines without action beats. Add gestures, movement, or sensory detail between lines.",
                        consecutive_dialogue
                    ),
                });
            }
            consecutive_dialogue = 0;
        }
    }
    // Check trailing run
    if consecutive_dialogue >= 5 {
        examples.push(ProseExample {
            scene_id,
            issue_type: "floating_head_dialogue".into(),
            snippet: truncate_snippet(lines[run_start], 120),
            suggestion: format!(
                "{} consecutive dialogue lines without action beats. Add gestures, movement, or sensory detail between lines.",
                consecutive_dialogue
            ),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_empty() {
        assert!(collect_prose_examples(&[]).is_empty());
    }

    #[test]
    fn test_overlong_sentence() {
        let long = (0..55).map(|_| "word").collect::<Vec<_>>().join(" ") + ".";
        let results = collect_prose_examples(&[long]);
        assert!(results.iter().any(|p| p.issue_type == "overlong_sentence"));
    }

    #[test]
    fn test_adverb_cluster() {
        let text = "She quickly gracefully silently moved through the door.".to_string();
        let results = collect_prose_examples(&[text]);
        assert!(results.iter().any(|p| p.issue_type == "adverb_cluster"));
    }

    #[test]
    fn test_repetitive_opener() {
        let text = "She ran. She jumped. She fell. She cried.".to_string();
        let results = collect_prose_examples(&[text]);
        assert!(results.iter().any(|p| p.issue_type == "repetitive_opener"));
    }

    #[test]
    fn test_max_examples_cap() {
        let scenes: Vec<String> = (0..50)
            .map(|_| {
                (0..55).map(|_| "word").collect::<Vec<_>>().join(" ")
                    + ". "
                    + &(0..55).map(|_| "word").collect::<Vec<_>>().join(" ")
                    + "."
            })
            .collect();
        let results = collect_prose_examples(&scenes);
        assert_eq!(results.len(), MAX_PROSE_EXAMPLES);
    }

    #[test]
    fn later_scenes_are_not_starved_by_the_cap() {
        let clustered = "He slowly, quietly, and sadly left. ";
        let scenes = vec![
            clustered.repeat(30),
            (0..55).map(|_| "word").collect::<Vec<_>>().join(" ") + ".",
        ];
        let results = collect_prose_examples(&scenes);
        assert_eq!(results.len(), MAX_PROSE_EXAMPLES);
        assert!(results.iter().any(|p| p.scene_id == 1));
    }

    #[test]
    fn test_non_adverbs_filtered() {
        let text = "The only family likely arrived early.".to_string();
        let results = collect_prose_examples(&[text]);
        assert!(!results.iter().any(|p| p.issue_type == "adverb_cluster"));
    }

    #[test]
    fn adverb_cluster_skips_names_and_non_adverbs() {
        let names = collect_prose_examples(&["Emily and Molly and Sally smiled.".into()]);
        assert!(!names.iter().any(|p| p.issue_type == "adverb_cluster"));
        let nouns = collect_prose_examples(&["They reply, supply and apply it.".into()]);
        assert!(!nouns.iter().any(|p| p.issue_type == "adverb_cluster"));
        let real = collect_prose_examples(&["He slowly, quietly, and sadly left.".into()]);
        assert!(real.iter().any(|p| p.issue_type == "adverb_cluster"));
    }

    #[test]
    fn floating_head_ignores_lines_with_action_beats() {
        let beats = ["\"Stop,\" he said, slamming the desk."; 5].join("\n");
        let r = collect_prose_examples(&[beats]);
        assert!(!r.iter().any(|p| p.issue_type == "floating_head_dialogue"));
        let bare = ["\"Stop,\" he said."; 5].join("\n");
        let r = collect_prose_examples(&[bare]);
        assert!(r.iter().any(|p| p.issue_type == "floating_head_dialogue"));
        let dash = ["\u{2014} Stop now."; 5].join("\n");
        let r = collect_prose_examples(&[dash]);
        assert!(r.iter().any(|p| p.issue_type == "floating_head_dialogue"));
        let guillemets = ["\u{ab} Stop. \u{bb}"; 5].join("\n");
        let r = collect_prose_examples(&[guillemets]);
        assert!(r.iter().any(|p| p.issue_type == "floating_head_dialogue"));
        assert!(is_bare_dialogue("‘Don’t turn back,’ he whispered."));
        assert!(!is_bare_dialogue(
            "‘Don’t turn back,’ he said, raising his lantern."
        ));
        assert!(!is_bare_dialogue("'I can't turn back."));
    }

    #[test]
    fn test_floating_head_dialogue() {
        let text = "\"Hello,\" she said.\n\"Hi there.\"\n\"How are you?\"\n\"Fine.\"\n\"Good.\"\n\"Great.\"".to_string();
        let results = collect_prose_examples(&[text]);
        assert!(
            results
                .iter()
                .any(|p| p.issue_type == "floating_head_dialogue")
        );
    }

    #[test]
    fn test_no_floating_head_with_beats() {
        let text = "\"Hello,\" she said.\nHe shifted his weight.\n\"Hi there.\"\nShe smiled.\n\"How are you?\"".to_string();
        let results = collect_prose_examples(&[text]);
        assert!(
            !results
                .iter()
                .any(|p| p.issue_type == "floating_head_dialogue")
        );
    }

    #[test]
    fn test_monotonous_rhythm() {
        // 6 sentences all around 8-9 words (within 20%)
        let text = "The cat sat on the warm mat. The dog lay on the soft rug. The bird sang on the old branch. The fish swam in the cold stream. The mouse hid in the dark hole. The frog sat on the wet rock.".to_string();
        let results = collect_prose_examples(&[text]);
        assert!(results.iter().any(|p| p.issue_type == "monotonous_rhythm"));
    }

    #[test]
    fn test_no_monotony_with_varied_lengths() {
        let text = "Stop. The cat sat on the warm mat by the window overlooking the garden. Run. She laughed.".to_string();
        let results = collect_prose_examples(&[text]);
        assert!(!results.iter().any(|p| p.issue_type == "monotonous_rhythm"));
    }

    #[test]
    fn test_purple_prose_detection() {
        let text = "The dark ancient twisted gnarled tree stood alone.".to_string();
        let results = collect_prose_examples(&[text]);
        assert!(results.iter().any(|p| p.issue_type == "purple_prose"));
    }

    #[test]
    fn test_no_purple_with_few_adjectives() {
        let text = "The old tree stood alone.".to_string();
        let results = collect_prose_examples(&[text]);
        assert!(!results.iter().any(|p| p.issue_type == "purple_prose"));
    }
}
