use std::sync::OnceLock;

use regex::Regex;
use serde::{Deserialize, Serialize};

// ---------------------------------------------------------------------------
// Types
// ---------------------------------------------------------------------------

#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NarrativePromise {
    pub id: usize,
    pub description: String,
    pub scene: usize,
    pub promise_type: PromiseType,
    pub explicitness: f64,
    pub status: PayoffStatus,
    pub payoff_scene: Option<usize>,
    pub payoff_quality: Option<f64>,
    pub investment: f64,
    pub urgency: f64,
    pub parent: Option<usize>,
    pub children: Vec<usize>,
    pub weight: f64,
}

#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum PromiseType {
    OpeningHook,
    GenreContract(String),
    CharacterIntroduction(String),
    ChekhovsGun(String),
    Foreshadowing(String),
    RelationshipSetup(String, String),
    ThematicQuestion(String),
    StructuralBeat(String),
    ExplicitQuestion(String),
    TimedThreat(String),
    RecurringMotif(String),
    CharacterGoal(String, String),
}

#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PayoffStatus {
    Unknown,
    ConfirmedFulfilled,
    Outstanding,
    Fulfilled { quality: f64 },
    PartiallyFulfilled { completeness: f64 },
    Broken,
    Subverted { satisfaction: f64 },
    Overpaid { excess: f64 },
    Deferred { new_deadline: Option<usize> },
}

#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UnearnedPayoff {
    pub description: String,
    pub scene: usize,
    pub magnitude: f64,
    pub reason: String,
}

#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CascadePayoff {
    pub scene: usize,
    pub promises_resolved: Vec<usize>,
    pub elegance: f64,
}

#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GratificationDelay {
    pub promise_id: usize,
    pub delay_scenes: usize,
    pub delay_words: usize,
    pub within_genre_norm: bool,
    pub tension_maintained: f64,
}

#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActLedger {
    pub act: u32,
    pub promises_made: usize,
    pub promises_fulfilled: usize,
    pub net_balance: i32,
    pub outstanding_weight: f64,
}

#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContractNote {
    pub promise_id: usize,
    pub note_type: String,
    pub description: String,
    pub urgency: f64,
    pub suggestion: Option<String>,
}

#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PromisePayoffResult {
    #[serde(default)]
    pub availability: crate::substrate::utils::AnalysisAvailability,
    #[serde(default)]
    pub diagnostics: Vec<String>,

    pub promises: Vec<NarrativePromise>,
    pub unearned_payoffs: Vec<UnearnedPayoff>,
    pub cascade_payoffs: Vec<CascadePayoff>,
    pub fulfillment_ratio: f64,
    pub broken_count: usize,
    pub weighted_health: f64,
    pub act_breakdown: Vec<ActLedger>,
    pub max_nesting_depth: usize,
    pub gratification_delays: Vec<GratificationDelay>,
    pub overpaid_moments: Vec<(usize, f64)>,
    pub contract_notes: Vec<ContractNote>,
    pub reader_trust_assessment: String,
}

// ---------------------------------------------------------------------------
// Genre conventions
// ---------------------------------------------------------------------------

/// Returns (convention_description, weight) pairs for the given genre.
fn genre_conventions(genre: &str) -> Vec<(String, f64)> {
    let g = genre.to_lowercase();
    match g.as_str() {
        "romance" => vec![
            ("Happily-ever-after or happy-for-now ending".into(), 1.0),
            ("Meet-cute or initial encounter between leads".into(), 0.9),
            ("Romantic tension and obstacles".into(), 0.8),
            ("Declaration of love".into(), 0.85),
            ("Black moment / breakup before resolution".into(), 0.7),
        ],
        "mystery" => vec![
            ("Solution to the central mystery".into(), 1.0),
            ("Introduction of clues".into(), 0.9),
            ("Red herring misdirection".into(), 0.7),
            ("Reveal of the culprit".into(), 0.95),
            ("Detective reasoning / deduction scene".into(), 0.8),
        ],
        "thriller" => vec![
            ("Resolution of the central threat".into(), 1.0),
            ("Ticking clock or deadline pressure".into(), 0.9),
            ("Escalating stakes".into(), 0.85),
            ("Protagonist faces antagonist directly".into(), 0.9),
            ("Twist or revelation".into(), 0.75),
        ],
        "fantasy" => vec![
            ("Resolution of the main quest or conflict".into(), 1.0),
            ("Magic system demonstration".into(), 0.8),
            ("World-building payoff".into(), 0.7),
            ("Mentor figure guidance".into(), 0.6),
            ("Final confrontation with dark force".into(), 0.9),
        ],
        "scifi" | "sci-fi" | "science fiction" => vec![
            ("Resolution of speculative premise".into(), 1.0),
            ("Consequences of technology explored".into(), 0.85),
            ("World-building payoff".into(), 0.7),
            ("Thematic question answered".into(), 0.8),
        ],
        "horror" => vec![
            ("Confrontation with the source of horror".into(), 1.0),
            ("Escalating dread and tension".into(), 0.9),
            ("Explanation or revelation of the threat".into(), 0.8),
            ("Survival or doom resolution".into(), 0.85),
        ],
        "literary" | "literary fiction" => vec![
            ("Thematic resolution or illumination".into(), 0.9),
            ("Character transformation arc".into(), 1.0),
            ("Emotional catharsis".into(), 0.85),
        ],
        "historical" | "historical fiction" => vec![
            ("Resolution of the personal story".into(), 1.0),
            ("Historical event payoff".into(), 0.8),
            ("Period-specific conflict resolved".into(), 0.75),
        ],
        _ => vec![
            ("Resolution of central conflict".into(), 1.0),
            ("Character arc completion".into(), 0.85),
            ("Thematic coherence".into(), 0.7),
        ],
    }
}

// ---------------------------------------------------------------------------
// Detection helpers
// ---------------------------------------------------------------------------

// Pattern: a noun phrase followed by an extended description clause.
// We look for "the [adj]* [noun]" followed by a relative clause or long appositive.
fn chekhov_description_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?i)\b(the\s+(?:\w+\s+){0,3}\w+)\s*(?:,\s*(?:which|that|whose)[^.]{20,}[.]|—[^—]{20,}—)",
        )
        .expect("chekhov description regex")
    })
}

// Objects with conspicuous emphasis verbs nearby.
fn chekhov_emphasis_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?i)(?:noticed|studied|examined|fixated on|couldn't (?:stop|help) (?:looking at|staring at))\s+(the\s+\w+(?:\s+\w+){0,2})",
        )
        .expect("chekhov emphasis regex")
    })
}

/// Detect objects described at unusual length (potential Chekhov's guns).
/// Returns the description snippet of each candidate object.
fn detect_chekhov_guns(text: &str) -> Vec<String> {
    let mut results = Vec::new();

    for caps in chekhov_description_re().captures_iter(text) {
        let Some(full) = caps.get(0) else {
            continue;
        };
        let noun_phrase = caps.get(1).map(|m| m.as_str()).unwrap_or("");
        // Only count if the full match is lengthy (indicating unusual detail)
        if full.as_str().split_whitespace().count() >= 15 {
            results.push(noun_phrase.to_string());
        }
    }

    for caps in chekhov_emphasis_re().captures_iter(text) {
        let obj = caps.get(1).map(|m| m.as_str()).unwrap_or("");
        results.push(obj.to_string());
    }

    results
}

fn quoted_span_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r#""[^"]*"|\u{201C}[^\u{201D}]*\u{201D}"#).expect("quoted span regex")
    })
}

/// Questions asked by the narrator: one sentence each, with quoted speech removed.
fn detect_narrator_questions(text: &str) -> Vec<String> {
    let mut results = Vec::new();
    for line in text.lines() {
        let narration = quoted_span_re().replace_all(line, " . ");
        let mut sentence = String::new();
        for c in narration.chars() {
            sentence.push(c);
            if matches!(c, '.' | '!' | '?') {
                let q = sentence.trim();
                if q.ends_with('?') && q.split_whitespace().count() >= 5 {
                    results.push(q.to_string());
                }
                sentence.clear();
            }
        }
    }
    results
}

/// Compute the act breakdown for promises across three acts.
fn compute_act_breakdown(promises: &[NarrativePromise], total_scenes: usize) -> Vec<ActLedger> {
    if total_scenes == 0 {
        return vec![];
    }

    // Three-act structure: 25% / 50% / 25%
    let act1_end = (total_scenes as f64 * 0.25).ceil() as usize;
    let act2_end = (total_scenes as f64 * 0.75).ceil() as usize;

    let mut ledgers = vec![
        ActLedger {
            act: 1,
            promises_made: 0,
            promises_fulfilled: 0,
            net_balance: 0,
            outstanding_weight: 0.0,
        },
        ActLedger {
            act: 2,
            promises_made: 0,
            promises_fulfilled: 0,
            net_balance: 0,
            outstanding_weight: 0.0,
        },
        ActLedger {
            act: 3,
            promises_made: 0,
            promises_fulfilled: 0,
            net_balance: 0,
            outstanding_weight: 0.0,
        },
    ];

    for p in promises {
        let act_idx = if p.scene < act1_end {
            0
        } else if p.scene < act2_end {
            1
        } else {
            2
        };

        ledgers[act_idx].promises_made += 1;

        let fulfilled_flag = matches!(
            p.status,
            PayoffStatus::Fulfilled { .. }
                | PayoffStatus::ConfirmedFulfilled
                | PayoffStatus::PartiallyFulfilled { .. }
                | PayoffStatus::Subverted { .. }
        );
        if p.payoff_scene.is_none() && fulfilled_flag {
            // A supplied flag carries no payoff position; count it in the act of its setup.
            ledgers[act_idx].promises_fulfilled += 1;
        } else if let Some(payoff_scene) = p.payoff_scene {
            let payoff_act = if payoff_scene < act1_end {
                0
            } else if payoff_scene < act2_end {
                1
            } else {
                2
            };
            ledgers[payoff_act].promises_fulfilled += 1;
        }

        // Track outstanding weight
        match &p.status {
            PayoffStatus::Unknown | PayoffStatus::Outstanding | PayoffStatus::Deferred { .. } => {
                ledgers[act_idx].outstanding_weight += p.weight;
            }
            _ => {}
        }
    }

    for ledger in &mut ledgers {
        ledger.net_balance = ledger.promises_made as i32 - ledger.promises_fulfilled as i32;
    }

    ledgers
}

/// Build the promise-payoff ledger from analysis data.
///
/// Parameters:
/// - scenes: the text of each scene
/// - scene_word_counts: word count per scene (for investment computation)
/// - genre: detected genre name
/// - foreshadowing_items: items from foreshadow module (description, setup_scene, resolved bool)
/// - character_first_appearances: (character_name, first_scene_index)
/// - structure_template: which structure template ("three_act", "heros_journey", etc.)
/// - total_scenes: total number of scenes
pub fn build_promise_payoff_ledger(
    scenes: &[&str],
    scene_word_counts: &[usize],
    genre: &str,
    foreshadowing_items: &[(String, usize, bool)],
    character_first_appearances: &[(String, usize)],
    structure_template: &str,
    total_scenes: usize,
) -> Result<PromisePayoffResult, crate::error::Error> {
    let invalid = |m: &str| Err(crate::error::Error::InvalidInput(m.into()));
    if total_scenes != scenes.len() || scene_word_counts.len() != scenes.len() {
        return invalid("total_scenes and scene_word_counts must match the supplied scenes");
    }
    if foreshadowing_items.iter().any(|(_, s, _)| *s >= total_scenes)
        || character_first_appearances.iter().any(|(_, s)| *s >= total_scenes)
    {
        return invalid("a setup scene index is outside the supplied scenes");
    }
    let mut promises: Vec<NarrativePromise> = Vec::new();

    // --- 1. Seed genre contracts ---
    let conventions = genre_conventions(genre);
    for (desc, weight) in &conventions {
        promises.push(NarrativePromise {
            id: promises.len(),
            description: desc.clone(),
            scene: 0,
            promise_type: PromiseType::GenreContract(genre.to_string()),
            explicitness: 0.3, // implicit genre contract
            status: PayoffStatus::Unknown,
            payoff_scene: None,
            payoff_quality: None,
            investment: 0.0,
            urgency: 0.5,
            parent: None,
            children: Vec::new(),
            weight: *weight,
        });
    }

    // --- 2. Seed from foreshadowing items ---
    for (desc, setup_scene, resolved) in foreshadowing_items {
        let status = if *resolved {
            PayoffStatus::ConfirmedFulfilled
        } else {
            PayoffStatus::Unknown
        };
        promises.push(NarrativePromise {
            id: promises.len(),
            description: desc.clone(),
            scene: *setup_scene,
            promise_type: PromiseType::Foreshadowing(desc.clone()),
            explicitness: 0.7,
            status,
            payoff_scene: None,
            payoff_quality: None,
            investment: 0.0,
            urgency: 0.6,
            parent: None,
            children: Vec::new(),
            weight: 0.8,
        });
    }

    // --- 3. Seed from character introductions ---
    for (name, first_scene) in character_first_appearances {
        promises.push(NarrativePromise {
            id: promises.len(),
            description: format!(
                "Character '{}' introduced; promises narrative relevance",
                name
            ),
            scene: *first_scene,
            promise_type: PromiseType::CharacterIntroduction(name.clone()),
            explicitness: 0.5,
            status: PayoffStatus::Unknown,
            payoff_scene: None,
            payoff_quality: None,
            investment: 0.0,
            urgency: 0.4,
            parent: None,
            children: Vec::new(),
            weight: 0.6,
        });
    }

    // --- 4. Scan for Chekhov's guns ---
    for (scene_idx, scene_text) in scenes.iter().enumerate() {
        let guns = detect_chekhov_guns(scene_text);
        for obj_desc in guns {
            promises.push(NarrativePromise {
                id: promises.len(),
                description: format!(
                    "Object '{}' described in detail; promises later significance",
                    obj_desc
                ),
                scene: scene_idx,
                promise_type: PromiseType::ChekhovsGun(obj_desc),
                explicitness: 0.6,
                status: PayoffStatus::Unknown,
                payoff_scene: None,
                payoff_quality: None,
                investment: 0.0,
                urgency: 0.5,
                parent: None,
                children: Vec::new(),
                weight: 0.75,
            });
        }
    }

    // --- 5. Scan for explicit questions ---
    for (scene_idx, scene_text) in scenes.iter().enumerate() {
        let questions = detect_narrator_questions(scene_text);
        for q in questions {
            promises.push(NarrativePromise {
                id: promises.len(),
                description: format!("Narrative question: {}", q),
                scene: scene_idx,
                promise_type: PromiseType::ExplicitQuestion(q),
                explicitness: 0.9,
                status: PayoffStatus::Unknown,
                payoff_scene: None,
                payoff_quality: None,
                investment: 0.0,
                urgency: 0.7,
                parent: None,
                children: Vec::new(),
                weight: 0.85,
            });
        }
    }

    // --- 6. Seed opening hook ---
    if !scenes.is_empty() {
        promises.push(NarrativePromise {
            id: promises.len(),
            description: "Opening hook promises an engaging story worth reading".into(),
            scene: 0,
            promise_type: PromiseType::OpeningHook,
            explicitness: 0.4,
            status: PayoffStatus::Unknown,
            payoff_scene: None,
            payoff_quality: None,
            investment: 0.0,
            urgency: 0.8,
            parent: None,
            children: Vec::new(),
            weight: 0.9,
        });
    }

    // --- 7. Seed structural beats ---
    let beat_names: Vec<&str> = match structure_template {
        "heros_journey" => vec![
            "Call to Adventure",
            "Crossing the Threshold",
            "Ordeal",
            "Return with Elixir",
        ],
        "save_the_cat" => vec![
            "Opening Image",
            "Catalyst",
            "Midpoint",
            "All Is Lost",
            "Final Image",
        ],
        _ => vec![
            "Inciting Incident",
            "Midpoint Reversal",
            "Climax",
            "Resolution",
        ],
    };
    for beat_name in &beat_names {
        promises.push(NarrativePromise {
            id: promises.len(),
            description: format!("Structural beat '{}' expected", beat_name),
            scene: 0,
            promise_type: PromiseType::StructuralBeat(beat_name.to_string()),
            explicitness: 0.2,
            status: PayoffStatus::Unknown,
            payoff_scene: None,
            payoff_quality: None,
            investment: 0.0,
            urgency: 0.5,
            parent: None,
            children: Vec::new(),
            weight: 0.65,
        });
    }
    // This compatibility API receives setup positions and fulfillment flags, never payoff positions.
    let mut suffix_words = vec![0usize; total_scenes + 1];
    for i in (0..total_scenes).rev() {
        suffix_words[i] = suffix_words[i + 1].saturating_add(scene_word_counts[i]);
    }
    for p in &mut promises {
        let delay = total_scenes.saturating_sub(1).saturating_sub(p.scene);
        let words = suffix_words.get(p.scene).copied().unwrap_or(0);
        p.investment = p.weight * delay as f64 * (1.0 + words as f64 / 10000.0);
    }
    let total_promises = promises.len();
    let fulfilled = promises
        .iter()
        .filter(|p| {
            matches!(
                p.status,
                PayoffStatus::Fulfilled { .. }
                    | PayoffStatus::ConfirmedFulfilled
                    | PayoffStatus::PartiallyFulfilled { .. }
                    | PayoffStatus::Subverted { .. }
            )
        })
        .count();
    let broken_count = promises
        .iter()
        .filter(|p| matches!(p.status, PayoffStatus::Broken))
        .count();
    let fulfillment_ratio = if total_promises > 0 {
        fulfilled as f64 / total_promises as f64
    } else {
        1.0
    };

    // Weighted health: accounts for promise weight in fulfillment
    let total_weight: f64 = promises.iter().map(|p| p.weight).sum();
    let fulfilled_weight: f64 = promises
        .iter()
        .filter(|p| {
            matches!(
                p.status,
                PayoffStatus::Fulfilled { .. }
                    | PayoffStatus::ConfirmedFulfilled
                    | PayoffStatus::PartiallyFulfilled { .. }
                    | PayoffStatus::Subverted { .. }
            )
        })
        .map(|p| p.weight)
        .sum();
    let weighted_health = if total_weight > 0.0 {
        fulfilled_weight / total_weight
    } else {
        1.0
    };

    let act_breakdown = compute_act_breakdown(&promises, total_scenes);
    let reader_trust_assessment = format!(
        "{fulfilled} setups have a supplied fulfillment flag. Payoff positions and reader response require additional evidence."
    );
    Ok(PromisePayoffResult {
        availability: crate::substrate::utils::AnalysisAvailability::Partial,
        diagnostics: vec![
            "candidate_setups_only; automatic_fulfillment_and_payoff_locations_unavailable".into(),
        ],
        promises,
        unearned_payoffs: Vec::new(),
        cascade_payoffs: Vec::new(),
        fulfillment_ratio,
        broken_count,
        weighted_health,
        act_breakdown,
        max_nesting_depth: 0,
        gratification_delays: Vec::new(),
        overpaid_moments: Vec::new(),
        contract_notes: Vec::new(),
        reader_trust_assessment,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_genre_conventions_returns_entries() {
        let convs = genre_conventions("romance");
        assert!(!convs.is_empty());
        assert!(convs[0].1 > 0.0);
    }

    #[test]
    fn test_genre_conventions_unknown_genre() {
        let convs = genre_conventions("cyberpunk");
        assert!(!convs.is_empty()); // falls back to general
    }

    #[test]
    fn test_detect_chekhov_guns_empty_input() {
        // Empty and keyword-free input must yield no matches without panicking
        // on the capture-group access in the iteration.
        assert!(detect_chekhov_guns("").is_empty());
        assert!(detect_chekhov_guns("A short plain sentence.").is_empty());
    }

    #[test]
    fn test_detect_narrator_questions() {
        let text = "He walked into the room. What could possibly have driven her to leave so suddenly? The door was open.";
        let qs = detect_narrator_questions(text);
        assert_eq!(qs.len(), 1);
        assert!(qs[0].contains("driven her to leave"));
    }

    #[test]
    fn test_detect_narrator_questions_skips_dialogue() {
        let text = "\"What do you think you're doing here?\" she asked.";
        let qs = detect_narrator_questions(text);
        assert!(qs.is_empty());
    }

    #[test]
    fn test_build_ledger_basic() {
        let scenes = vec![
            "The old silver key sat on the mantle, conspicuous and strange.",
            "She went about her day, thinking of nothing in particular.",
            "Finally she grabbed the silver key and unlocked the hidden door, revealed at last.",
        ];
        let word_counts: Vec<usize> = scenes
            .iter()
            .map(|s| s.split_whitespace().count())
            .collect();
        let foreshadowing = vec![("silver key on mantle".into(), 0usize, false)];
        let characters = vec![("Sarah".into(), 0usize)];

        let result = build_promise_payoff_ledger(
            &scenes,
            &word_counts,
            "mystery",
            &foreshadowing,
            &characters,
            "three_act",
            3,
        )
        .unwrap();

        assert!(!result.promises.is_empty());
        assert!((0.0..=1.0).contains(&result.fulfillment_ratio));
        assert_eq!(result.act_breakdown.len(), 3);
    }

    #[test]
    fn test_build_ledger_empty() {
        let result = build_promise_payoff_ledger(&[], &[], "", &[], &[], "three_act", 0).unwrap();
        assert_eq!(result.broken_count, 0);
        assert!(result.unearned_payoffs.is_empty());
    }

    #[test]
    fn test_act_breakdown_distribution() {
        let promises = vec![NarrativePromise {
            id: 0,
            description: "test".into(),
            scene: 0,
            promise_type: PromiseType::OpeningHook,
            explicitness: 0.5,
            status: PayoffStatus::Fulfilled { quality: 0.8 },
            payoff_scene: Some(9),
            payoff_quality: Some(0.8),
            investment: 1.0,
            urgency: 0.5,
            parent: None,
            children: Vec::new(),
            weight: 0.9,
        }];
        let breakdown = compute_act_breakdown(&promises, 10);
        assert_eq!(breakdown.len(), 3);
        assert_eq!(breakdown[0].promises_made, 1); // scene 0 is in act 1
        assert_eq!(breakdown[2].promises_fulfilled, 1); // scene 9 is in act 3
    }

    #[test]
    fn test_ledger_rejects_inconsistent_scene_counts() {
        let scenes = ["one", "two"];
        let run = |total: usize, counts: &[usize], fs: &[(String, usize, bool)]| {
            build_promise_payoff_ledger(&scenes, counts, "general", fs, &[], "three_act", total)
        };
        assert!(run(2, &[1, 1], &[]).is_ok());
        assert!(run(usize::MAX, &[1, 1], &[]).is_err());
        assert!(run(3, &[1, 1], &[]).is_err());
        assert!(run(2, &[1], &[]).is_err());
        assert!(run(2, &[1, 1], &[("x".into(), 2, false)]).is_err());
    }

    #[test]
    fn test_supplied_fulfilled_flags_count_in_the_act_breakdown() {
        let scenes = ["a", "b", "c", "d"];
        let items = vec![("lamp".to_string(), 0usize, true), ("door".to_string(), 3, false)];
        let r = build_promise_payoff_ledger(
            &scenes, &[1, 1, 1, 1], "general", &items, &[], "three_act", 4,
        )
        .unwrap();
        assert_eq!(r.act_breakdown[0].promises_fulfilled, 1);
        assert_eq!(r.act_breakdown[2].promises_fulfilled, 0);
    }

    #[test]
    fn test_heros_journey_beats_are_seeded() {
        let r = build_promise_payoff_ledger(&["x"], &[1], "general", &[], &[], "heros_journey", 1)
            .unwrap();
        assert!(r
            .promises
            .iter()
            .any(|p| matches!(&p.promise_type, PromiseType::StructuralBeat(b) if b == "Ordeal")));
    }

    #[test]
    fn test_narrator_questions_exclude_speech_and_earlier_sentences() {
        let text = "The rain stopped at dawn. Why had nobody come back for the lantern? \"Where is the old man going tonight?\" she asked.";
        let qs = detect_narrator_questions(text);
        assert_eq!(qs, vec!["Why had nobody come back for the lantern?".to_string()]);
    }

    #[test]
    fn test_detect_chekhov_guns_emphasis() {
        let text = "She noticed the old revolver sitting in the drawer, its barrel gleaming.";
        let guns = detect_chekhov_guns(text);
        assert!(!guns.is_empty());
    }
}
