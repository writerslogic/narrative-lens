use regex::Regex;
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

// ---------------------------------------------------------------------------
// Static initializers for character extraction
// ---------------------------------------------------------------------------

fn false_positives() -> &'static HashSet<String> {
    static FP: OnceLock<HashSet<String>> = OnceLock::new();
    FP.get_or_init(|| {
        [
            "The",
            "This",
            "That",
            "Then",
            "There",
            "They",
            "When",
            "What",
            "Where",
            "With",
            "From",
            "Into",
            "Upon",
            "Before",
            "After",
            "Chapter",
            "Scene",
            "Act",
            "Part",
            "She",
            "Her",
            "His",
            "Him",
            "Its",
            "How",
            "Why",
            "Who",
            "Which",
            "Each",
            "Every",
            "Another",
            "Other",
            "Some",
            "Any",
            "All",
            "Both",
            "Few",
            "Many",
            "Much",
            "More",
            "Most",
            "Such",
            "Not",
            "But",
            "And",
            // Pronouns: never characters, but capitalize at sentence start and so
            // slip past the sentence-start filter when they appear mid-clause too.
            "He",
            "It",
            "We",
            "You",
            "Me",
            "Us",
            "Them",
            "Their",
            "Our",
            "Your",
            "Himself",
            "Herself",
            "Themselves",
            // Common sentence-initial / function & connective words seen as noise
            // ("As", "So", "Yet", ...) — capitalized openings mistaken for names.
            "As",
            "So",
            "Yet",
            "For",
            "Nor",
            "Or",
            "If",
            "Than",
            "While",
            "Because",
            "Although",
            "Though",
            "Since",
            "Until",
            "Unless",
            "Whether",
            "Whenever",
            "Wherever",
            "However",
            "Meanwhile",
            "Now",
            "Here",
            "Once",
            "Soon",
            "Later",
            "Again",
            "Still",
            "Even",
            "Perhaps",
            "Maybe",
            "Indeed",
            "Instead",
            "Finally",
            "Suddenly",
            "Slowly",
        ]
        .iter()
        .map(|w| w.to_lowercase())
        .collect()
    })
}

/// A surface that survives the keep-rule must still plausibly be a name: at least
/// two characters (a lone capital is never a character — "I", a stray initial) and
/// not an all-caps token (acronyms, signage, emphatic shouts like "CITY"). Applied
/// to each whole name; a two-word name passes if each word is itself plausible.
fn is_plausible_name(name: &str) -> bool {
    name.split_whitespace().all(|word| {
        let len = word.chars().count();
        len >= 2 && !word.chars().all(|c| c.is_uppercase() || !c.is_alphabetic())
    })
}

fn dialogue_attr_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"\b(?:said|asked|replied|whispered|shouted|muttered|exclaimed|answered|declared|insisted|demanded|pleaded|murmured|stammered|snapped|groaned|sighed)\s+(\p{Lu}\p{Ll}+(?:\s+\p{Lu}\p{Ll}+)?)\b"
        ).expect("invalid dialogue attr regex")
    })
}

fn dialogue_attr_reverse_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"\b(\p{Lu}\p{Ll}+(?:\s+\p{Lu}\p{Ll}+)?)\s+(?:said|asked|replied|whispered|shouted|muttered|exclaimed|answered|declared|insisted|demanded|pleaded|murmured|stammered|snapped|groaned|sighed)\b"
        ).expect("invalid dialogue attr reverse regex")
    })
}

/// End of the capitalised-word run (an uppercase letter and one or more lowercase
/// letters, combining marks allowed) starting at byte `at`, if there is one. A run
/// followed by another letter is a truncated surface ("Mc" of "McDonald") and is
/// rejected. Unanchored on purpose: a run may start inside a longer token.
fn capitalized_run_end(text: &str, at: usize) -> Option<usize> {
    let first = text[at..].chars().next()?;
    if !first.is_uppercase() {
        return None;
    }
    let mut end = at + first.len_utf8();
    let mut lowercase = 0;
    for ch in text[end..].chars() {
        if ch.is_lowercase() {
            lowercase += 1;
        } else if !matches!(u32::from(ch), 0x0300..=0x036F) {
            break;
        }
        end += ch.len_utf8();
    }
    if lowercase == 0 || text[end..].chars().next().is_some_and(char::is_alphabetic) {
        return None;
    }
    Some(end)
}

fn next_boundary(text: &str, at: usize) -> usize {
    at + text[at..].chars().next().map_or(1, char::len_utf8)
}

/// Non-overlapping capitalised-word runs with byte offsets.
fn capitalized_words(text: &str) -> impl Iterator<Item = (usize, &str)> {
    let mut at = 0;
    std::iter::from_fn(move || {
        while at < text.len() {
            if let Some(end) = capitalized_run_end(text, at) {
                let start = at;
                at = end;
                return Some((start, &text[start..end]));
            }
            at = next_boundary(text, at);
        }
        None
    })
}

/// Non-overlapping pairs of capitalised-word runs separated by whitespace, with byte offsets.
fn capitalized_pairs(text: &str) -> impl Iterator<Item = (usize, &str)> {
    let mut at = 0;
    std::iter::from_fn(move || {
        while at < text.len() {
            let start = at;
            at = next_boundary(text, at);
            let Some(first_end) = capitalized_run_end(text, start) else {
                continue;
            };
            let gap: usize = text[first_end..]
                .chars()
                .take_while(|c| c.is_whitespace())
                .map(char::len_utf8)
                .sum();
            if gap == 0 || first_end + gap >= text.len() {
                continue;
            }
            if let Some(end) = capitalized_run_end(text, first_end + gap) {
                at = end;
                return Some((start, &text[start..end]));
            }
        }
        None
    })
}

// ---------------------------------------------------------------------------
// Regex name evidence
// ---------------------------------------------------------------------------

/// Tally each capture-group-1 name from `re` over `scene`, skipping known
/// false positives; every match also marks the name as a strong (high-precision)
/// signal. Shared by the forward and reverse dialogue-attribution passes.
fn count_attributions(
    re: &regex::Regex,
    scene: &str,
    fp: &HashSet<String>,
    counts: &mut HashMap<String, usize>,
    strong: &mut HashSet<String>,
    attributed_offsets: &mut HashSet<usize>,
) {
    for cap in re.captures_iter(scene) {
        if let Some(m) = cap.get(1) {
            // One occurrence counts once, whichever frame found it first.
            if !attributed_offsets.insert(m.start()) {
                continue;
            }
            let mut word_start = m.start();
            for word in m.as_str().split_whitespace() {
                let offset = word_start + m.as_str()[word_start - m.start()..].find(word).unwrap_or(0);
                attributed_offsets.insert(offset);
                word_start = offset + word.len();
            }
            let name = m.as_str().to_string();
            if !fp.contains(&name.to_lowercase()) {
                *counts.entry(name.clone()).or_insert(0) += 1;
                strong.insert(name);
            }
        }
    }
}

/// Byte offsets at which the shared abbreviation-aware segmenter starts a
/// sentence in `scene`; capitalized tokens at these offsets are not name evidence.
///
/// A span that opens with a quote or bracket also contributes the offset of its first
/// word, since the capitalised word inside the quote is what begins the sentence.
pub(crate) fn sentence_starts(scene: &str) -> HashSet<usize> {
    let mut starts = HashSet::new();
    for (start, _) in crate::substrate::utils::sentence_spans(scene) {
        starts.insert(start);
        let opener_len: usize = scene[start..]
            .chars()
            .take_while(|c| {
                matches!(
                    c,
                    '"' | '\'' | '(' | '[' | '\u{201C}' | '\u{2018}' | '\u{00AB}' | '\u{2039}' | '\u{201E}'
                        | '\u{300C}' | '\u{300E}' | '-' | '\u{2014}'
                )
            })
            .map(char::len_utf8)
            .sum();
        starts.insert(start + opener_len);
    }
    starts
}

/// Everything one pass of the attribution and capitalization regexes yields
/// for a call: the aggregated survivors of the keep-rule and the raw
/// dialogue-attributed surfaces, scanned in one pass.
pub(crate) struct RegexNameEvidence {
    /// (name, count) pairs sorted by count descending.
    pub(crate) names: Vec<(String, usize)>,
    /// Surfaces in an attribution frame, before the plausibility filter.
    pub(crate) attributed: HashSet<String>,
}

/// Regex name extraction for when the NER model is unavailable. `sentence_starts[i]` must
/// be [`sentence_starts`] of `scenes[i]`; it is taken rather than recomputed so
/// a caller that also needs the offsets segments each scene once.
pub(crate) fn regex_name_evidence<S: AsRef<str>>(
    scenes: &[S],
    sentence_starts: &[HashSet<usize>],
) -> RegexNameEvidence {
    debug_assert_eq!(scenes.len(), sentence_starts.len());
    let fp = false_positives();
    let attr_re = dialogue_attr_regex();
    let attr_rev_re = dialogue_attr_reverse_regex();

    let mut counts: HashMap<String, usize> = HashMap::new();
    // Names with at least one dialogue attribution ("X said" / "said X"): a
    // high-precision signal, so these are kept even with few total mentions.
    let mut strong: HashSet<String> = HashSet::new();

    for (scene, sentence_starts) in scenes.iter().zip(sentence_starts) {
        let scene = scene.as_ref();
        // Dialogue attribution ("X said" and "said X"): a strong person signal.
        let mut attributed_offsets = HashSet::new();
        count_attributions(
            attr_re,
            scene,
            fp,
            &mut counts,
            &mut strong,
            &mut attributed_offsets,
        );
        count_attributions(
            attr_rev_re,
            scene,
            fp,
            &mut counts,
            &mut strong,
            &mut attributed_offsets,
        );

        // Single capitalized words not at sentence starts.
        for (start, name) in capitalized_words(scene) {
            if sentence_starts.contains(&start) || attributed_offsets.contains(&start) {
                continue;
            }
            let name = name.to_string();
            if !fp.contains(&name.to_lowercase()) {
                *counts.entry(name).or_insert(0) += 1;
            }
        }

        // Two-word capitalized names (e.g. "Mary Smith").
        for (start, name) in capitalized_pairs(scene) {
            if sentence_starts.contains(&start) || attributed_offsets.contains(&start) {
                continue;
            }
            let name = name.to_string();
            let all_fp = name
                .split_whitespace()
                .all(|w| fp.contains(&w.to_lowercase()));
            if !all_fp {
                *counts.entry(name).or_insert(0) += 1;
            }
        }
    }

    // Keep a name with a strong (dialogue-attribution) signal regardless of
    // count, or any name reaching the weak-signal threshold of 3; sort by count.
    // A surface must also look like a name (`is_plausible_name`) — single-letter
    // and all-caps tokens are never characters and are dropped even if frequent.
    let mut names: Vec<(String, usize)> = counts
        .into_iter()
        .filter(|(name, c)| is_plausible_name(name) && (strong.contains(name) || *c >= 3))
        .collect();
    names.sort_by_key(|x| std::cmp::Reverse(x.1));

    RegexNameEvidence {
        names,
        attributed: strong,
    }
}

// ---------------------------------------------------------------------------
// Theme keyword detection
// ---------------------------------------------------------------------------

pub(crate) type ThemeMap = Vec<(&'static str, Vec<&'static str>)>;

pub(crate) fn theme_keywords() -> &'static ThemeMap {
    static DATA: OnceLock<ThemeMap> = OnceLock::new();
    DATA.get_or_init(|| {
        vec![
            (
                "love",
                vec![
                    "love",
                    "loved",
                    "loving",
                    "heart",
                    "passion",
                    "desire",
                    "kiss",
                    "beloved",
                    "affection",
                    "romance",
                    "adore",
                ],
            ),
            (
                "death",
                vec![
                    "death", "die", "died", "dying", "kill", "killed", "dead", "grave", "funeral",
                    "corpse", "murder", "mortal",
                ],
            ),
            (
                "power",
                vec![
                    "power",
                    "control",
                    "authority",
                    "rule",
                    "king",
                    "queen",
                    "throne",
                    "command",
                    "dominion",
                    "tyrant",
                ],
            ),
            (
                "betrayal",
                vec![
                    "betray",
                    "betrayed",
                    "betrayal",
                    "traitor",
                    "deceive",
                    "deceived",
                    "treachery",
                    "deceit",
                ],
            ),
            (
                "redemption",
                vec![
                    "redeem",
                    "redeemed",
                    "redemption",
                    "forgive",
                    "forgiveness",
                    "atone",
                    "atonement",
                    "mercy",
                    "salvation",
                ],
            ),
            (
                "freedom",
                vec![
                    "freedom",
                    "escape",
                    "escaped",
                    "liberty",
                    "release",
                    "chain",
                    "chains",
                    "prison",
                    "captive",
                    "liberation",
                ],
            ),
            (
                "identity",
                vec![
                    "identity",
                    "mirror",
                    "mask",
                    "disguise",
                    "pretend",
                    "imposter",
                    "persona",
                    "transformation",
                ],
            ),
            (
                "justice",
                vec![
                    "justice",
                    "law",
                    "trial",
                    "judge",
                    "innocent",
                    "guilty",
                    "verdict",
                    "punishment",
                    "court",
                ],
            ),
            (
                "sacrifice",
                vec![
                    "sacrifice",
                    "sacrificed",
                    "surrender",
                    "surrendered",
                    "martyr",
                ],
            ),
            (
                "isolation",
                vec![
                    "alone",
                    "lonely",
                    "loneliness",
                    "solitude",
                    "exile",
                    "exiled",
                    "outcast",
                    "abandoned",
                    "forsaken",
                ],
            ),
            (
                "grief",
                vec![
                    "grief", "mourn", "mourning", "sorrow", "loss", "weep", "weeping", "lament",
                ],
            ),
            (
                "revenge",
                vec![
                    "revenge",
                    "vengeance",
                    "avenge",
                    "avenged",
                    "retribution",
                    "retaliate",
                    "grudge",
                ],
            ),
            (
                "hope",
                vec![
                    "hope", "hoped", "hopeful", "optimism", "dream", "dreamed", "aspire", "faith",
                    "believe",
                ],
            ),
            (
                "fear",
                vec![
                    "fear",
                    "feared",
                    "afraid",
                    "terror",
                    "dread",
                    "horror",
                    "panic",
                    "anxiety",
                    "nightmare",
                ],
            ),
            (
                "guilt",
                vec![
                    "guilt",
                    "guilty",
                    "shame",
                    "ashamed",
                    "remorse",
                    "regret",
                    "conscience",
                    "blame",
                ],
            ),
            (
                "coming_of_age",
                vec![
                    "grow",
                    "mature",
                    "childhood",
                    "innocence",
                    "adult",
                    "learn",
                    "mentor",
                    "first",
                    "realize",
                    "understand",
                    "independent",
                    "responsibility",
                ],
            ),
            (
                "war",
                vec![
                    "battle",
                    "soldier",
                    "army",
                    "weapon",
                    "enemy",
                    "fight",
                    "siege",
                    "victory",
                    "defeat",
                    "retreat",
                    "strategy",
                    "commander",
                ],
            ),
            (
                "corruption",
                vec![
                    "corrupt",
                    "bribe",
                    "scandal",
                    "dishonest",
                    "abuse",
                    "exploit",
                    "greed",
                    "scheme",
                    "conspiracy",
                ],
            ),
            (
                "survival",
                vec![
                    "survive",
                    "hunger",
                    "shelter",
                    "danger",
                    "wilderness",
                    "hunt",
                    "escape",
                    "endure",
                    "starve",
                    "struggle",
                ],
            ),
            (
                "family",
                vec![
                    "mother",
                    "father",
                    "sister",
                    "brother",
                    "daughter",
                    "son",
                    "family",
                    "home",
                    "inheritance",
                    "bloodline",
                    "legacy",
                ],
            ),
            (
                "class",
                vec![
                    "rich",
                    "poor",
                    "wealth",
                    "poverty",
                    "noble",
                    "servant",
                    "privilege",
                    "inequality",
                    "status",
                    "aristocrat",
                ],
            ),
            (
                "nature",
                vec![
                    "forest",
                    "river",
                    "mountain",
                    "ocean",
                    "wilderness",
                    "season",
                    "storm",
                    "garden",
                    "earth",
                    "sky",
                    "animal",
                ],
            ),
            (
                "technology",
                vec![
                    "machine",
                    "invention",
                    "progress",
                    "digital",
                    "artificial",
                    "robot",
                    "network",
                    "code",
                    "system",
                    "automation",
                ],
            ),
            (
                "faith",
                vec![
                    "god", "prayer", "church", "temple", "miracle", "divine", "sacred", "sin",
                    "heaven", "soul", "spirit", "blessing",
                ],
            ),
            (
                "madness",
                vec![
                    "mad",
                    "insane",
                    "hallucinate",
                    "delusion",
                    "paranoid",
                    "obsess",
                    "nightmare",
                    "voices",
                    "breakdown",
                    "asylum",
                ],
            ),
        ]
    })
}

/// Detect theme scores per scene based on keyword presence.
pub fn detect_themes_keywords(
    scenes_tokens: &[Vec<String>],
) -> Result<Vec<HashMap<String, f64>>, crate::error::Error> {
    let themes = theme_keywords();
    let mut results = Vec::with_capacity(scenes_tokens.len());

    for tokens in scenes_tokens {
        let word_count = tokens.len();
        let token_set: HashSet<&str> = tokens.iter().map(|t| t.as_str()).collect();
        let mut scene_themes = HashMap::new();

        for (theme_name, keywords) in themes {
            let hits = keywords.iter().filter(|kw| token_set.contains(*kw)).count();
            if hits > 0 {
                let coverage = hits as f64 / keywords.len() as f64;
                let density = if word_count > 0 {
                    (hits as f64 / (word_count as f64 / 100.0)).min(1.0)
                } else {
                    0.0
                };
                let score = (coverage + density) / 2.0;
                scene_themes.insert(theme_name.to_string(), score);
            }
        }

        results.push(scene_themes);
    }

    Ok(results)
}

// ---------------------------------------------------------------------------
// Character co-occurrence edges
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quote_opening_sentences_do_not_count_their_first_word_as_a_name() {
        let scene = "\"Rowan went home,\" she said. He nodded.";
        let starts = sentence_starts(scene);
        let rowan = scene.find("Rowan").unwrap();
        assert!(starts.contains(&rowan));
        assert!(
            capitalized_words(scene).any(|(at, w)| w == "Rowan" && starts.contains(&at))
        );
    }

    #[test]
    fn accented_names_are_whole_and_truncated_runs_are_dropped() {
        let text = "met \u{00C9}mile and Jos\u{00E9} at McDonald";
        let words: Vec<&str> = capitalized_words(text).map(|(_, w)| w).collect();
        assert_eq!(words, vec!["\u{00C9}mile", "Jos\u{00E9}", "Donald"]);
    }

    #[test]
    fn an_attributed_name_is_counted_once_per_occurrence() {
        let scene = "He walked on. Thackeray said hello to the room. Later, in the dark, Thackeray said nothing at all.";
        let starts = vec![sentence_starts(scene)];
        let evidence = regex_name_evidence(&[scene], &starts);
        let count = evidence.names.iter().find(|(n, _)| n == "Thackeray").map(|(_, c)| *c);
        assert_eq!(count, Some(2));
    }

    #[test]
    fn called_and_cried_are_not_attribution_verbs() {
        let scene = "They called Paris home. Later they cried Tuesday away.";
        let starts = vec![sentence_starts(scene)];
        let evidence = regex_name_evidence(&[scene], &starts);
        assert!(evidence.attributed.is_empty());
    }

    #[test]
    fn test_cosine_similarity_identical() {
        let v = vec![1.0, 2.0, 3.0];
        let sim = crate::substrate::utils::cosine_similarity(&v, &v);
        assert!((sim - 1.0).abs() < 1e-10);
    }

    #[test]
    fn test_cosine_similarity_orthogonal() {
        let v1 = vec![1.0, 0.0, 0.0];
        let v2 = vec![0.0, 1.0, 0.0];
        let sim = crate::substrate::utils::cosine_similarity(&v1, &v2);
        assert!(sim.abs() < 1e-10);
    }

    #[test]
    fn test_cosine_similarity_zero_vector() {
        let v1 = vec![0.0, 0.0, 0.0];
        let v2 = vec![1.0, 2.0, 3.0];
        let sim = crate::substrate::utils::cosine_similarity(&v1, &v2);
        assert!(sim.abs() < 1e-10);
    }

    fn extract_character_names_regex<S: AsRef<str>>(
        scenes: &[S],
    ) -> Result<Vec<(String, usize)>, crate::error::Error> {
        let starts: Vec<HashSet<usize>> = scenes
            .iter()
            .map(|scene| sentence_starts(scene.as_ref()))
            .collect();
        Ok(regex_name_evidence(scenes, &starts).names)
    }

    // -- extract_character_names_regex --

    #[test]
    fn test_extract_names_dialogue_attribution() {
        let scenes = ["Alice said hello. Bob replied quickly. Alice asked why. \
             Alice whispered something. Bob said nothing. Bob muttered goodbye."];
        let result = extract_character_names_regex(&scenes).unwrap();
        let names: Vec<&str> = result.iter().map(|(n, _)| n.as_str()).collect();
        assert!(names.contains(&"Alice"), "Should find Alice: {:?}", result);
        assert!(names.contains(&"Bob"), "Should find Bob: {:?}", result);
    }

    #[test]
    fn test_extract_names_filters_false_positives() {
        let scenes = ["The rain fell. Then it stopped. Then it started. Then more rain."];
        let result = extract_character_names_regex(&scenes).unwrap();
        let names: Vec<&str> = result.iter().map(|(n, _)| n.as_str()).collect();
        assert!(!names.contains(&"Then"), "Should filter 'Then'");
        assert!(!names.contains(&"The"), "Should filter 'The'");
    }

    #[test]
    fn test_extract_names_minimum_count() {
        let scenes = [
            "Then Marcus walked and Marcus ran and Marcus sat down.",
            "Only Zara appeared once.",
        ];
        let result = extract_character_names_regex(&scenes).unwrap();
        let names: Vec<&str> = result.iter().map(|(n, _)| n.as_str()).collect();
        assert!(
            names.contains(&"Marcus"),
            "Marcus appears 3 times: {:?}",
            result
        );
        assert!(!names.contains(&"Zara"), "Zara appears only once");
    }

    #[test]
    fn single_dialogue_attribution_keeps_name() {
        // A character with one dialogue attribution but few mentions used to be
        // dropped by the >=3 threshold; the strong-signal path now keeps it.
        let scenes = ["\"Hello there,\" said Eleanor as the door swung open."];
        let result = extract_character_names_regex(&scenes).unwrap();
        let names: Vec<&str> = result.iter().map(|(n, _)| n.as_str()).collect();
        assert!(names.contains(&"Eleanor"), "got: {result:?}");
    }

    #[test]
    fn test_extract_names_empty() {
        let result = extract_character_names_regex(&[] as &[&str]).unwrap();
        assert!(result.is_empty());
    }

    #[test]
    fn test_extract_names_filters_pronouns_and_connectives() {
        // Pronouns and connective openers used to surface as "characters" when
        // they recurred mid-clause. They must now be filtered while a real,
        // dialogue-attributed name in the same text survives.
        let scenes = [
            "He walked on. It was cold. He paused. It grew colder. He shivered. \
             As the wind rose, He turned. It howled. As before, He pressed on. \
             \"Onward,\" said Rowan, and He followed As It darkened.",
        ];
        let result = extract_character_names_regex(&scenes).unwrap();
        let names: Vec<&str> = result.iter().map(|(n, _)| n.as_str()).collect();
        for noise in ["He", "It", "As"] {
            assert!(
                !names.contains(&noise),
                "should filter '{noise}': {result:?}"
            );
        }
        assert!(names.contains(&"Rowan"), "real name kept: {result:?}");
    }

    #[test]
    fn test_is_plausible_name_rejects_caps_and_single_letter() {
        assert!(!is_plausible_name("CITY"));
        assert!(!is_plausible_name("A"));
        assert!(is_plausible_name("Mara"));
        assert!(is_plausible_name("Mary Smith"));
    }

    // -- detect_themes_keywords --

    #[test]
    fn test_themes_basic() {
        let scenes = vec![vec![
            "love".into(),
            "heart".into(),
            "the".into(),
            "story".into(),
        ]];
        let result = detect_themes_keywords(&scenes).unwrap();
        assert_eq!(result.len(), 1);
        assert!(result[0].contains_key("love"));
        assert!(result[0]["love"] > 0.0);
    }

    #[test]
    fn test_themes_no_match() {
        let scenes = vec![vec!["the".into(), "cat".into(), "sat".into()]];
        let result = detect_themes_keywords(&scenes).unwrap();
        assert_eq!(result.len(), 1);
        assert!(result[0].is_empty());
    }

    #[test]
    fn test_themes_multiple_themes() {
        let scenes = vec![vec![
            "love".into(),
            "death".into(),
            "kill".into(),
            "heart".into(),
        ]];
        let result = detect_themes_keywords(&scenes).unwrap();
        assert!(result[0].contains_key("love"));
        assert!(result[0].contains_key("death"));
    }

    #[test]
    fn test_themes_empty() {
        let result = detect_themes_keywords(&[]).unwrap();
        assert!(result.is_empty());
    }

    #[test]
    fn test_themes_empty_scene() {
        let result = detect_themes_keywords(&[vec![]]).unwrap();
        assert_eq!(result.len(), 1);
        assert!(result[0].is_empty());
    }

    // -- false_positives: allow potential character names --

    #[test]
    fn test_false_positives_allows_one() {
        // "One" should not be filtered (could be a character name)
        let fp = false_positives();
        assert!(!fp.contains("one"), "'one' should not be a false positive");
    }

    #[test]
    fn test_false_positives_allows_just() {
        let fp = false_positives();
        assert!(
            !fp.contains("just"),
            "'just' should not be a false positive"
        );
    }

    #[test]
    fn test_false_positives_keeps_articles() {
        let fp = false_positives();
        assert!(fp.contains("the"), "'the' should remain a false positive");
        assert!(fp.contains("and"), "'and' should remain a false positive");
        assert!(fp.contains("but"), "'but' should remain a false positive");
        assert!(fp.contains("not"), "'not' should remain a false positive");
        assert!(
            fp.contains("chapter"),
            "'chapter' should remain a false positive"
        );
    }
}
