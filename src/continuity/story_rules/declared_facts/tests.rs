use super::*;

fn fact(attribute: &str, value: &str, kind: FactKind) -> DeclaredFact {
    DeclaredFact {
        id: format!("{attribute}={value}"),
        subject_id: "mara".into(),
        subject_names: vec!["Mara".into(), "Mara Vale".into()],
        attribute: attribute.into(),
        value: value.into(),
        kind,
        valid_from: Vec::new(),
        valid_to: Vec::new(),
    }
}

fn scene(order: usize, day: Option<i64>, sentences: &[&str]) -> StoryScene {
    StoryScene {
        id: format!("s{order}"),
        order,
        day,
        sentences: sentences.iter().map(|s| (*s).to_string()).collect(),
    }
}

/// What the first contradicting sentence states, when there is one.
fn found(fact: &DeclaredFact, sentence: &str) -> Option<String> {
    let report = declared_fact_findings(
        std::slice::from_ref(fact),
        &[scene(0, None, &[sentence])],
        "en-GB",
    );
    assert!(report.unassessed.is_empty(), "{:?}", report.unassessed);
    report.findings.first().map(|finding| {
        assert_eq!(finding.quote, sentence);
        finding.found.clone()
    })
}

fn check(fact: &DeclaredFact, contradicting: &[(&str, &str)], silent: &[&str]) {
    for (sentence, value) in contradicting {
        assert_eq!(found(fact, sentence).as_deref(), Some(*value), "{sentence}");
    }
    for sentence in silent {
        assert_eq!(found(fact, sentence), None, "{sentence}");
    }
}

fn list(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| (*name).to_string()).collect()
}

#[test]
fn a_colour_is_read_for_whatever_the_label_names() {
    check(
        &fact("Eye colour", "brown", FactKind::Colour),
        &[
            ("Mara's blue eyes followed him.", "blue"),
            ("Mara Vale opened her green eyes.", "green"),
        ],
        &[
            "Mara's brown eyes followed him.",
            "Mara's hazel eyes followed him.",
            "“Mara's blue eyes,” he said.",
            "Were Mara's blue eyes open?",
            "Tom Mara's blue eyes followed him.",
            "Mrs. Mara's blue eyes followed him.",
        ],
    );
    check(
        &fact("Cloak colour", "green", FactKind::Colour),
        &[
            ("Mara's red cloak hung by the door.", "red"),
            ("Mara's cloak was a deep red.", "red"),
        ],
        &[
            "Mara's green cloak hung by the door.",
            "Mara's blue cloak hung by the door.",
            "Mara's red cloak pin caught the light.",
            "Mara's red and green cloak hung by the door.",
            "Mara's red cloak-pin caught the light.",
            "Mara's red-lined cloak hung by the door.",
            "Mara's cloak was red with blood.",
            "Mara's brother's red cloak hung by the door.",
        ],
    );
}

#[test]
fn a_choice_is_contradicted_by_another_of_its_alternatives() {
    let kind = FactKind::Choice {
        alternatives: list(&["Human", "Elf", "Half-Elf", "Calm", "Angry"]),
    };
    check(
        &fact("Species", "Elf", kind),
        &[
            ("Mara was human.", "human"),
            ("Mara was a half-elf.", "half-elf"),
            ("Mara, a human, crossed the bridge.", "human"),
            ("Mara's species was human.", "human"),
        ],
        &[
            "Mara was an elf.",
            // A bare adjective may be a passing state.
            "Mara was angry.",
            "Mara was not human.",
            "Mara was human once.",
            "Mara was a human shield.",
            "Mara, the human, and the dog waited.",
            "The man who raised Mara was a human.",
            "Mara's brother was human.",
        ],
    );
}

#[test]
fn a_number_is_read_as_an_age_or_a_count_of_the_label() {
    check(
        &fact("Age", "34", FactKind::Number),
        &[
            ("Mara was thirty-six years old.", "thirty-six"),
            ("Mara was 36.", "36"),
            ("Mara, thirty-six, crossed the bridge.", "thirty-six"),
            (
                "He looked at the thirty-six-year-old Mara.",
                "thirty-six-year-old",
            ),
        ],
        &[
            "Mara was thirty-four years old.",
            "Mara was six years old when the war began.",
            "Mara was almost thirty-six years old.",
            "Mara was one of them.",
            "Mara was 36 hundred miles from home.",
        ],
    );
    check(
        &fact("Brothers", "three", FactKind::Number),
        &[
            ("Mara had two brothers.", "two"),
            ("Mara had one brother.", "one"),
        ],
        &[
            "Mara had three brothers.",
            "Mara had two brothers left.",
            "Mara had at least two brothers.",
            "Mara had two sisters.",
        ],
    );
}

#[test]
fn a_date_is_contradicted_only_in_the_parts_both_give() {
    check(
        &fact("Birthday", "1987-03-12", FactKind::Date),
        &[
            ("Mara was born on April 12, 1987.", "on April 12, 1987"),
            ("Mara was born in 1985.", "in 1985"),
            (
                "Mara's birthday was the 14th of March.",
                "the 14th of March",
            ),
        ],
        &[
            "Mara was born in March.",
            "Mara was born in 1987.",
            "Mara was born on March 12.",
            "Mara was born in Rennick.",
            "Mara was born in 1985, or so she said.",
        ],
    );
}

#[test]
fn an_entity_is_contradicted_only_by_another_known_entity() {
    let kind = FactKind::Entity {
        alternatives: list(&["Beth", "Inez Crane", "the Guild"]),
    };
    check(
        &fact("Mother", "Anna", kind.clone()),
        &[
            ("Mara's mother was Beth.", "Beth"),
            ("Mara's mother, Inez Crane, waited.", "Inez Crane"),
        ],
        &[
            "Mara's mother was Anna.",
            "Mara's mother was late.",
            "Mara's mother, Beth's friend, waited.",
            "Mara's mother Beth waited.",
            "The woman who hated Mara's mother was Beth.",
        ],
    );
    check(
        &fact("Allegiance", "the Crown", kind),
        &[("Mara was loyal to the Guild.", "Guild")],
        &["Mara was loyal to the Guild once."],
    );
}

#[test]
fn names_may_hold_full_stops_and_either_apostrophe() {
    let mut place = fact(
        "Location",
        "Home Harbor",
        FactKind::Entity {
            alternatives: list(&["North Dock", "St. Anne’s Pier"]),
        },
    );
    place.valid_from = vec![StoryBound {
        day: Some(2),
        order: Some(1),
    }];
    place.valid_to = vec![StoryBound {
        day: Some(4),
        order: None,
    }];
    let scenes = [
        scene(0, Some(2), &[]),
        scene(1, Some(2), &["The orders kept Mara at West Dock."]),
        scene(2, Some(3), &["Mara was in St. Anne’s Pier."]),
        scene(
            3,
            Some(1),
            &["One day before the order, Mara was in St. Anne’s Pier."],
        ),
        scene(4, Some(1), &["Mara was in St. Anne's Pier."]),
        scene(5, Some(4), &["Mara was in St. Anne's Pier."]),
    ];
    let report = declared_fact_findings(&[place], &scenes, "en");
    let found: Vec<_> = report
        .findings
        .iter()
        .map(|f| (f.scene_id.as_str(), f.found.as_str()))
        .collect();
    assert_eq!(
        found,
        [("s2", "St. Anne’s Pier"), ("s5", "St. Anne's Pier")]
    );

    let mut captain = fact("Eyes", "brown", FactKind::Colour);
    captain.subject_names = list(&["Inez O'Brien"]);
    check(
        &captain,
        &[("Inez O’Brien's blue eyes opened.", "blue")],
        &["Inez, O'Brien's blue eyes opened."],
    );
}

#[test]
fn a_state_rules_out_its_own_acts_and_the_ones_the_writer_names() {
    check(
        &fact(
            "Injury",
            "Lost her left hand",
            FactKind::State {
                forbids: Vec::new(),
            },
        ),
        &[(
            "Mara gripped the rail with her left hand.",
            "with her left hand",
        )],
        &[
            "Mara gripped the rail with her right hand.",
            "Mara could not grip the rail with her left hand.",
            "Mara waved with her left arm.",
            "Mara watched him wave with his left hand.",
        ],
    );
    check(
        &fact(
            "Injury",
            "broken leg",
            FactKind::State {
                forbids: Vec::new(),
            },
        ),
        &[
            ("Mara ran to the gate.", "ran"),
            ("Mara was running.", "was running"),
        ],
        &[
            "Mara ran the shop.",
            "Mara ran to his aid.",
            "Mara ran out of bread.",
        ],
    );
    let kind = FactKind::State {
        forbids: list(&["speak", "ride a horse"]),
    };
    check(
        &fact("Vow", "silence", kind),
        &[
            ("Mara spoke to the clerk.", "spoke"),
            ("Mara rode her horse home.", "rode her horse"),
        ],
        &[
            "Mara spoke once.",
            "Mara rode the train.",
            "Mara never spoke.",
        ],
    );
}

#[test]
fn validity_bounds_limit_a_fact_and_an_unplaced_bound_silences_it() {
    let scenes = [
        scene(0, Some(1), &["Mara's blue eyes opened."]),
        scene(1, Some(5), &["Mara's blue eyes opened."]),
        scene(2, None, &["Mara's blue eyes opened."]),
        scene(3, Some(5), &["Mara's blue eyes opened."]),
    ];
    let at = |from: &[StoryBound], to: &[StoryBound]| {
        let mut fact = fact("Eyes", "brown", FactKind::Colour);
        fact.valid_from = from.to_vec();
        fact.valid_to = to.to_vec();
        let report = declared_fact_findings(&[fact], &scenes, "en");
        let ids: Vec<String> = report.findings.into_iter().map(|f| f.scene_id).collect();
        ids.join(" ")
    };
    let day = |day| StoryBound {
        day: Some(day),
        order: None,
    };
    let scene = |order: usize| StoryBound {
        day: scenes[order].day,
        order: Some(order),
    };
    assert_eq!(at(&[], &[]), "s0 s1 s2 s3");
    assert_eq!(at(&[day(5)], &[]), "s1 s3");
    // s3 is on the same day as the bound, so which comes first is not known.
    assert_eq!(at(&[scene(1)], &[]), "s1 s2");
    assert_eq!(at(&[], &[scene(1)]), "s0 s1");
    assert_eq!(at(&[day(2)], &[scene(0)]), "");
}

#[test]
fn every_recorded_value_in_force_must_be_contradicted() {
    let scenes = [scene(0, None, &["Mara's blue eyes opened."])];
    let count = |values: &[&str]| {
        let facts: Vec<_> = values
            .iter()
            .map(|value| fact("Eyes", value, FactKind::Colour))
            .collect();
        declared_fact_findings(&facts, &scenes, "en").findings.len()
    };
    assert_eq!(count(&["brown"]), 1);
    assert_eq!(count(&["brown", "brown"]), 1);
    assert_eq!(count(&["brown", "blue"]), 0);
    assert_eq!(count(&["brown", "stormy"]), 0);
}

#[test]
fn a_fact_that_cannot_be_checked_says_why() {
    let scenes = [scene(
        0,
        None,
        &["Mara dyed her hair.", "Mara's black hair shone."],
    )];
    let reason = |fact: DeclaredFact, language: &str| {
        let report = declared_fact_findings(&[fact], &scenes, language);
        assert!(report.findings.is_empty());
        report.unassessed.first().map(|u| u.reason)
    };
    let eyes = || fact("Eyes", "brown", FactKind::Colour);
    assert_eq!(reason(eyes(), "en"), None);
    assert_eq!(reason(eyes(), "es"), Some(UnassessedReason::Language));
    assert_eq!(
        reason(fact("Eyes", "kind", FactKind::Colour), "en"),
        Some(UnassessedReason::Unreadable)
    );
    assert_eq!(
        reason(fact("Motto", "Never again", FactKind::Text), "en"),
        Some(UnassessedReason::Unreadable)
    );
    assert_eq!(
        reason(fact("Hair", "red", FactKind::Colour), "en"),
        Some(UnassessedReason::HairChanges)
    );
    let place = FactKind::Entity {
        alternatives: list(&["Paris"]),
    };
    assert_eq!(
        reason(fact("Location", "Rennick", place), "en"),
        Some(UnassessedReason::NeedsBounds)
    );
    let mut other = eyes();
    other.subject_id = "another".into();
    let report = declared_fact_findings(&[eyes(), other], &scenes, "en");
    assert_eq!(report.unassessed.len(), 2);
    assert_eq!(report.unassessed[0].reason, UnassessedReason::Name);
}

#[test]
fn a_loosely_worded_act_is_reported_as_unread_and_the_rest_is_checked() {
    let state = |forbids: &[&str]| {
        let kind = FactKind::State {
            forbids: list(forbids),
        };
        let scenes = [scene(0, None, &["Mara saw to it.", "Mara spoke."])];
        let report = declared_fact_findings(&[fact("Curse", "sealed", kind)], &scenes, "en");
        let reasons: Vec<_> = report.unassessed.iter().map(|u| u.reason).collect();
        (report.findings.len(), reasons)
    };
    assert_eq!(state(&["speak"]), (1, vec![]));
    assert_eq!(
        state(&["see", "speak"]),
        (1, vec![UnassessedReason::PartlyRead])
    );
    assert_eq!(state(&["see"]), (0, vec![UnassessedReason::Unreadable]));
}

#[test]
fn a_finding_points_at_the_words_in_the_sentence_as_given() {
    let sentence = "  Mara was born in 1985. ";
    let report = declared_fact_findings(
        &[fact("Born", "1987", FactKind::Date)],
        &[scene(0, None, &["Rain fell.", sentence])],
        "en",
    );
    let finding = &report.findings[0];
    assert_eq!((finding.sentence, finding.scene_id.as_str()), (1, "s0"));
    assert_eq!(&sentence[finding.span.clone()], finding.found);
}

/// Reads whole novels from the directories in `NARRATIVE_LENS_NOVELS` (plain text, `:` between
/// them) and prints everything each reader takes as stated of a frequent capitalized word. A
/// novel mostly agrees with itself, so two values for one name and label mark a false reading.
#[test]
#[ignore = "needs a folder of novels"]
fn novels() {
    use std::collections::BTreeSet;
    let mut sentences = 0;
    let mut checking = std::time::Duration::ZERO;
    for dir in std::env::var("NARRATIVE_LENS_NOVELS").unwrap().split(':') {
        let mut paths: Vec<_> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.extension().is_some_and(|e| e == "txt"))
            .collect();
        paths.sort();
        for path in paths {
            let text =
                String::from_utf8_lossy(&std::fs::read(&path).unwrap()).replace("\r\n", "\n");
            let parts: Vec<String> = text
                .split("\n\n")
                .map(|p| p.split_whitespace().collect::<Vec<_>>().join(" "))
                .flat_map(|p| {
                    crate::substrate::text::split_sentences(&p)
                        .into_iter()
                        .map(str::to_owned)
                        .collect::<Vec<_>>()
                })
                .collect();
            let mut counts: HashMap<&str, usize> = HashMap::new();
            let mut lower: HashSet<&str> = HashSet::new();
            for word in text.split(|c: char| !c.is_alphabetic()) {
                if word.len() > 2 && word.starts_with(char::is_uppercase) {
                    *counts.entry(word).or_default() += 1;
                } else {
                    lower.insert(word);
                }
            }
            let people: BTreeSet<&str> = counts
                .iter()
                .filter(|(word, n)| **n >= 5 && !lower.contains(word.to_lowercase().as_str()))
                .map(|(word, _)| *word)
                .collect();
            let mut names = Names {
                by_first: HashMap::new(),
            };
            let people: Vec<String> = people.iter().map(|p| p.to_lowercase()).collect();
            for (n, name) in people.iter().enumerate() {
                names
                    .by_first
                    .insert(name.clone(), vec![(vec![name.clone()], n)]);
            }
            let book = path.file_stem().unwrap().to_string_lossy().into_owned();
            let began = std::time::Instant::now();
            for (_, _, quote) in narration(&parts) {
                sentences += 1;
                let found = names.find(quote);
                for (subject, range) in &found {
                    let mention = Mention {
                        quote,
                        name: range.clone(),
                        alone: range.start == 0 && found.iter().all(|(o, _)| o == subject),
                    };
                    for (kind, label, value) in readers::claims(&mention, &people) {
                        println!(
                            "CLAIM\t{kind}\t{book}\t{}\t{label}\t{value}\t{quote}",
                            people[*subject]
                        );
                    }
                }
            }
            checking += began.elapsed();
        }
    }
    println!("SENTENCES\t{sentences}\tms\t{}", checking.as_millis());
}
