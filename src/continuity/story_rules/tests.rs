use std::collections::HashMap;

use super::{StoryFinding, StoryLink, StoryScene, causal, cues};

fn scene(id: &str, order: usize, day: Option<i64>, sentences: &[&str]) -> StoryScene {
    StoryScene {
        id: id.into(),
        order,
        day,
        sentences: sentences.iter().map(|s| (*s).to_string()).collect(),
    }
}

const CLAIM: &str = "“The copy is hidden under the salt tray,” Inez told him.";
const SPOKEN: &str = "“I hid the copy under the salt tray,” she said.";
const REVEAL: &str = "It was the first time Nadi had revealed the hiding place to anyone.";

fn claim_scenes(claim: &str, claim_day: Option<i64>) -> Vec<StoryScene> {
    vec![
        scene("a", 0, claim_day, &[claim, "“I know it’s there.”"]),
        scene(
            "b",
            1,
            Some(3),
            &["Nadi caught Inez outside.", SPOKEN, REVEAL],
        ),
    ]
}

#[test]
fn a_claim_stated_before_its_first_disclosure_is_reported_with_both_quotes() {
    let found = cues::check(&claim_scenes(CLAIM, Some(3)));
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].detail, cues::DISCLOSURE_AFTER_ASSERTION);
    assert_eq!(found[0].subjects, ["under the salt tray"]);
    assert_eq!(
        found[0].evidence,
        [
            ("a".to_string(), CLAIM.to_string()),
            ("b".to_string(), REVEAL.to_string())
        ]
    );
}

#[test]
fn a_hedged_unshared_or_later_in_story_claim_is_not_reported() {
    let hedged = "“I think the copy is hidden under the salt tray,” Inez told him.";
    assert!(cues::check(&claim_scenes(hedged, Some(3))).is_empty());
    // Only common words in common: no distinctive phrase is shared.
    let other = "“The ledger is kept in the vault,” Inez told him.";
    assert!(cues::check(&claim_scenes(other, Some(3))).is_empty());
    // The claim sits later in story time than the disclosure (a flashback told first).
    let mut flashback = claim_scenes(CLAIM, Some(9));
    flashback[1].day = Some(3);
    assert!(cues::check(&flashback).is_empty());
    // Not spoken: narration is not an assertion by a character.
    let narrated = "The copy was hidden under the salt tray.";
    assert!(cues::check(&claim_scenes(narrated, Some(3))).is_empty());
}

#[test]
fn a_disclosure_cue_needs_both_the_first_time_and_a_disclosure_verb() {
    let mut scenes = claim_scenes(CLAIM, Some(3));
    scenes[1].sentences[2] = "It was the first time Nadi had walked that road.".into();
    assert!(cues::check(&scenes).is_empty());
    scenes[1].sentences[2] = "Nadi had revealed the hiding place to anyone.".into();
    assert!(cues::check(&scenes).is_empty());
}

fn key_scenes(between: &[&str], use_sentence: &str) -> Vec<StoryScene> {
    let mut later = between.to_vec();
    later.push(use_sentence);
    vec![
        scene(
            "a",
            0,
            None,
            &[
                "He asked for the cabinet key.",
                "It had fallen through a seam in the lining of her coat and she could not reach it.",
                "The clerk gave her until noon.",
            ],
        ),
        scene("b", 1, None, &later),
    ]
}

const OPEN: &str = "Inez unlocked the cabinet and lifted out the tray.";

#[test]
fn a_key_out_of_reach_then_used_without_recovery_is_reported() {
    let found = cues::check(&key_scenes(&["Inez ran back upstairs."], OPEN));
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].detail, cues::OBSTACLE_THEN_USE);
    assert_eq!(found[0].subjects, ["key", "unlocked"]);
    assert_eq!(found[0].evidence[0].0, "a");
    assert!(found[0].evidence[0].1.ends_with("could not reach it."));
    assert_eq!(found[0].evidence[1], ("b".to_string(), OPEN.to_string()));
}

#[test]
fn a_shown_recovery_or_a_named_key_ends_the_obstacle() {
    let recovered = key_scenes(
        &["Nadi found the key in the lining and passed it over."],
        OPEN,
    );
    assert!(cues::check(&recovered).is_empty());
    let named = key_scenes(&[], "Inez unlocked the cabinet with the spare key.");
    assert!(cues::check(&named).is_empty());
    let passive = key_scenes(&[], "The cabinet was unlocked already.");
    assert!(cues::check(&passive).is_empty());
}

#[test]
fn the_use_must_come_within_two_scenes_of_the_obstacle() {
    let mut scenes = key_scenes(&[], "Inez waited.");
    scenes.push(scene("c", 2, None, &[OPEN]));
    assert_eq!(
        cues::check(&scenes).len(),
        1,
        "two scenes later still counts"
    );
    scenes.insert(2, scene("x", 2, None, &["Rain fell."]));
    scenes[3].order = 3;
    assert!(
        cues::check(&scenes).is_empty(),
        "three scenes later is out of range"
    );
}

fn link(cause: u128, effect: u128, cause_scene: &str, effect_scene: &str) -> StoryLink {
    StoryLink {
        cause: cause.to_string(),
        effect: effect.to_string(),
        cause_scene: cause_scene.into(),
        effect_scene: effect_scene.into(),
        cause_text: format!("cause {cause}"),
        effect_text: format!("effect {effect}"),
        cause_quote: format!("cause line {cause}"),
        effect_quote: format!("effect line {effect}"),
    }
}

fn world(texts: &[(&str, &str)]) -> (Vec<StoryScene>, HashMap<String, usize>) {
    let scenes: Vec<StoryScene> = texts
        .iter()
        .enumerate()
        .map(|(n, (id, text))| scene(id, n, None, &[*text]))
        .collect();
    let order = scenes.iter().map(|s| (s.id.clone(), s.order)).collect();
    (scenes, order)
}

fn days(entries: &[(&str, i64)]) -> HashMap<String, i64> {
    entries
        .iter()
        .map(|(id, day)| ((*id).to_string(), *day))
        .collect()
}

fn details(found: &[StoryFinding]) -> Vec<&str> {
    found.iter().map(|f| f.detail).collect()
}

#[test]
fn an_effect_dated_before_an_ancestor_behind_an_undated_link_is_a_chain_violation() {
    // a (day 5) causes b (undated) causes c (day 3): no single link has dates at both ends.
    let (scenes, order) = world(&[
        ("a", "cause line 1"),
        ("b", "cause line 2 effect line 2"),
        ("c", "effect line 3"),
    ]);
    let links = [link(1, 2, "a", "b"), link(2, 3, "b", "c")];
    let found = causal::check(&links, &scenes, &order, &days(&[("a", 5), ("c", 3)]));
    assert_eq!(details(&found), [causal::CHAIN_ORDER]);
    assert_eq!(found[0].evidence[0].0, "a");
    assert_eq!(found[0].evidence[1].0, "c");
    // Day 5 for the effect is later than its cause: nothing to report.
    assert!(causal::check(&links, &scenes, &order, &days(&[("a", 5), ("c", 5)])).is_empty());
}

#[test]
fn a_directly_dated_pair_is_left_to_the_timeline_rule() {
    let (scenes, order) = world(&[("a", "cause line 1"), ("b", "effect line 2")]);
    let links = [link(1, 2, "a", "b")];
    assert!(causal::check(&links, &scenes, &order, &days(&[("a", 5), ("b", 3)])).is_empty());
}

#[test]
fn an_undated_effect_told_before_its_cause_is_reported_unless_dates_excuse_it() {
    let (scenes, order) = world(&[("e", "effect line 2"), ("c", "cause line 1")]);
    let links = [link(1, 2, "c", "e")];
    let found = causal::check(&links, &scenes, &order, &HashMap::new());
    assert_eq!(details(&found), [causal::READING_ORDER]);
    // Both dated: a dated flashback, which the timeline rule judges, not reading order.
    let dated = days(&[("c", 1), ("e", 9)]);
    assert!(causal::check(&links, &scenes, &order, &dated).is_empty());
    // Same scene, or cause first: fine.
    let (scenes, order) = world(&[("c", "cause line 1"), ("e", "effect line 2")]);
    assert!(causal::check(&links, &scenes, &order, &HashMap::new()).is_empty());
}

#[test]
fn a_cause_whose_passage_is_gone_or_elsewhere_is_reported_as_cut_or_moved() {
    let links = [link(1, 2, "a", "b")];
    let (scenes, order) = world(&[("a", "Nothing relevant."), ("b", "effect line 2")]);
    let found = causal::check(&links, &scenes, &order, &HashMap::new());
    assert_eq!(details(&found), [causal::CAUSE_CUT]);
    assert_eq!(found[0].evidence[0].0, "a");

    let (scenes, order) = world(&[
        ("a", "Nothing relevant."),
        ("b", "effect line 2"),
        ("m", "now cause line 1 sits here"),
    ]);
    let found = causal::check(&links, &scenes, &order, &HashMap::new());
    assert_eq!(details(&found), [causal::CAUSE_MOVED]);
    assert_eq!(
        found[0].evidence[0].0, "m",
        "evidence points at the scene it moved to"
    );

    // The cause scene left the manuscript entirely.
    let (scenes, order) = world(&[("b", "effect line 2")]);
    assert_eq!(
        details(&causal::check(&links, &scenes, &order, &HashMap::new())),
        [causal::CAUSE_CUT]
    );
    // The effect left too: nothing remains to contradict.
    let (scenes, order) = world(&[("z", "other")]);
    assert!(causal::check(&links, &scenes, &order, &HashMap::new()).is_empty());
}

#[test]
fn a_full_manuscript_causal_chain_reports_only_the_planted_inversion_within_budget() {
    // 300 scenes in one causal chain (node k + 1 lives in scene k), every tenth scene dated.
    // Scene 150 is dated before the scene that causes it, ten links up an undated stretch.
    const SCENES: u128 = 300;
    let scenes: Vec<StoryScene> = (0..SCENES)
        .map(|k| {
            let text = format!("cause line {} effect line {}", k + 1, k + 1);
            scene(&format!("s{k}"), k as usize, None, &[text.as_str()])
        })
        .collect();
    let order: HashMap<String, usize> = scenes.iter().map(|s| (s.id.clone(), s.order)).collect();
    let links: Vec<StoryLink> = (0..SCENES - 1)
        .map(|k| link(k + 1, k + 2, &format!("s{k}"), &format!("s{}", k + 1)))
        .collect();
    let dated: HashMap<String, i64> = (0..SCENES)
        .step_by(10)
        .map(|k| (format!("s{k}"), if k == 150 { 5 } else { k as i64 + 1 }))
        .collect();
    let started = std::time::Instant::now();
    let found = causal::check(&links, &scenes, &order, &dated);
    assert!(
        started.elapsed().as_millis() < 1_500,
        "a chain pass must stay fast"
    );
    assert_eq!(details(&found), [causal::CHAIN_ORDER]);
    assert_eq!(found[0].evidence[0].0, "s140");
    assert_eq!(found[0].evidence[1].0, "s150");
}

#[test]
fn a_link_dated_at_both_ends_with_the_effect_first_is_reported_by_its_own_rule() {
    let links = [link(1, 2, "a", "b")];
    let found = causal::effect_before_cause_findings(&links, &days(&[("a", 5), ("b", 3)]));
    assert_eq!(details(&found), [causal::EFFECT_BEFORE_CAUSE]);
    assert_eq!(found[0].key, "2:1");
    assert_eq!(found[0].evidence[0].0, "b");
    for starts in [days(&[("a", 5), ("b", 5)]), days(&[("a", 5)])] {
        assert!(causal::effect_before_cause_findings(&links, &starts).is_empty());
    }
}
