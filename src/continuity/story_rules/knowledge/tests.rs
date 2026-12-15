//! StoryLogic's synthetic four-scene manuscript. Reading order is s0, s1, s2, s3; story order
//! puts s2, a flashback to day 3, first. Mara and Len are in the scenes they appear in.

use super::*;

struct Book {
    scenes: Vec<KnowledgeScene>,
    propositions: Vec<AuthorProposition>,
    events: Vec<AuthorKnowledgeEvent>,
}

fn source(scene: usize, quote: &str) -> AuthorSource {
    AuthorSource {
        scene_id: format!("s{scene}"),
        utf16_start: 0,
        utf16_end: quote.encode_utf16().count() as u32,
        quote: quote.into(),
    }
}

fn who(name: &str) -> AuthorAudience {
    AuthorAudience::Character {
        character_id: name.into(),
    }
}

fn know(name: &str, value: bool) -> AuthorKnowledgeAction {
    AuthorKnowledgeAction::Know {
        actor: who(name),
        value,
    }
}

fn believe(name: &str, value: bool) -> AuthorKnowledgeAction {
    AuthorKnowledgeAction::Believe {
        actor: who(name),
        value,
    }
}

fn tell(from: &str, to: &str, value: bool, uptake: AuthorUptake) -> AuthorKnowledgeAction {
    AuthorKnowledgeAction::Communicate {
        sender: who(from),
        recipient: who(to),
        value,
        uptake,
    }
}

impl Book {
    fn new() -> Self {
        Self::dated([Some(10), Some(11), Some(3), Some(12)])
    }

    fn dated(times: [Option<i64>; 4]) -> Self {
        let present: [&[&str]; 4] = [&["Mara", "Len"], &["Mara", "Len"], &["Len"], &["Mara"]];
        let scenes = times
            .into_iter()
            .zip(present)
            .enumerate()
            .map(|(n, (story_time, present))| KnowledgeScene {
                id: format!("s{n}"),
                story_time,
                present: present.iter().map(|name| (*name).into()).collect(),
            })
            .collect();
        Self {
            scenes,
            propositions: Vec::new(),
            events: Vec::new(),
        }
    }

    fn fact(&mut self, text: &str, truth: TruthValue, scene: usize) -> String {
        let id = format!("p{}", self.propositions.len());
        self.propositions.push(AuthorProposition {
            id: id.clone(),
            description: text.into(),
            truth,
            evidence: source(scene, text),
        });
        id
    }

    fn event(&mut self, fact: &str, scene: usize, quote: &str, action: AuthorKnowledgeAction) {
        let sequence = self.events.len() as u32 + 1;
        self.events.push(AuthorKnowledgeEvent {
            id: format!("e{sequence}"),
            sequence,
            proposition_id: fact.into(),
            action,
            evidence: source(scene, quote),
        });
    }

    fn findings(&self) -> Vec<KnowledgeFinding> {
        knowledge_findings(&self.propositions, &self.events, &self.scenes)
    }
}

fn quotes(finding: &KnowledgeFinding) -> Vec<&str> {
    finding.evidence.iter().map(|e| e.quote.as_str()).collect()
}

#[test]
fn a_flashback_before_the_telling_and_a_corrected_false_belief_are_not_findings() {
    let mut book = Book::new();
    let well = book.fact("the well is poisoned", TruthValue::True, 0);
    book.event(&well, 2, "Len watches.", know("Len", true));
    book.event(&well, 0, "Mara drinks.", believe("Mara", false));
    let reader = AuthorKnowledgeAction::Know {
        actor: AuthorAudience::Reader,
        value: true,
    };
    book.event(&well, 0, "The well is poisoned.", reader);
    let warning = tell("Len", "Mara", true, AuthorUptake::Knowledge);
    book.event(&well, 3, "Len warns Mara.", warning);
    assert_eq!(book.findings(), []);
}

#[test]
fn knowledge_used_before_it_is_learned_is_flagged_in_story_order_only() {
    let mut book = Book::new();
    let ledger = book.fact("the ledger is forged", TruthValue::True, 3);
    let telling = tell("Mara", "Len", true, AuthorUptake::Belief);
    book.event(&ledger, 1, "Mara tells Len.", telling);
    book.event(&ledger, 3, "Mara finds the ledger.", know("Mara", true));
    // Len speaks of the gate in s0 and learns of it in the flashback s2, earlier in the story.
    let gate = book.fact("the gate is barred", TruthValue::True, 0);
    let saying = tell("Len", "Mara", true, AuthorUptake::Unchanged);
    book.event(&gate, 0, "Len says so.", saying);
    book.event(&gate, 2, "Len watches the gate.", know("Len", true));

    let found = book.findings();
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].kind, KnowledgeFindingKind::KnowledgeBeforeLearned);
    assert_eq!(found[0].character_id, "Mara");
    assert_eq!(found[0].proposition, "the ledger is forged");
    assert_eq!(found[0].scenes, ["s1", "s3"]);
    assert_eq!(found[0].order, StoryOrder::Story);
    assert_eq!(
        found[0].fingerprint,
        "knowledge_before_learned:p0:Mara:s1,s3"
    );
    assert_eq!(
        quotes(&found[0]),
        ["Mara tells Len.", "Mara finds the ledger."]
    );
}

#[test]
fn acting_on_a_belief_after_learning_it_was_wrong_is_flagged() {
    let mut book = Book::new();
    let bridge = book.fact("the bridge is open", TruthValue::False, 0);
    book.event(&bridge, 0, "Mara trusts it.", believe("Mara", true));
    let telling = tell("Len", "Mara", false, AuthorUptake::Knowledge);
    book.event(&bridge, 1, "Len tells Mara.", telling);
    let claim = tell("Mara", "Len", true, AuthorUptake::Unchanged);
    book.event(&bridge, 3, "Mara says it is open.", claim);

    let found = book.findings();
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].kind, KnowledgeFindingKind::ActedOnDisproved);
    assert_eq!(found[0].character_id, "Mara");
    assert_eq!(found[0].scenes, ["s3", "s1", "s0"]);
    assert_eq!(found[0].evidence.len(), 3);
    assert_eq!(found[0].event_ids, ["e3", "e2", "e1"]);
}

#[test]
fn a_wrong_belief_does_not_disprove_what_was_held_before() {
    let mut book = Book::new();
    let bridge = book.fact("the bridge is open", TruthValue::True, 0);
    book.event(&bridge, 0, "Mara sees it.", believe("Mara", true));
    book.event(&bridge, 1, "Mara doubts it.", believe("Mara", false));
    let claim = tell("Mara", "Len", true, AuthorUptake::Unchanged);
    book.event(&bridge, 3, "Mara says it is open.", claim);
    assert_eq!(book.findings(), []);
}

#[test]
fn present_characters_who_know_opposite_values_conflict_once() {
    let mut book = Book::new();
    let road = book.fact("the road is closed", TruthValue::True, 0);
    book.event(&road, 0, "Len sees the road.", know("Len", true));
    let reopened = AuthorKnowledgeAction::Truth {
        value: TruthValue::False,
    };
    book.event(&road, 1, "The road reopens.", reopened);
    book.event(&road, 1, "Mara walks it.", know("Mara", false));

    let found = book.findings();
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].kind, KnowledgeFindingKind::SceneConflict);
    assert_eq!(found[0].character_id, "Len");
    assert_eq!(found[0].others, ["Mara"]);
    assert_eq!(found[0].scenes, ["s1", "s0"]);
    assert_eq!(
        found[0].fingerprint,
        "knowledge_scene_conflict:p0:Len:Mara:s1"
    );

    for event in &mut book.events {
        if let AuthorKnowledgeAction::Know { actor, value } = event.action.clone() {
            event.action = AuthorKnowledgeAction::Believe { actor, value };
        }
    }
    assert_eq!(book.findings(), [], "beliefs may differ");
}

#[test]
fn story_rank_keeps_undated_scenes_in_the_present() {
    let book = Book::dated([Some(10), None, Some(3), None]);
    assert_eq!(story_ranks(&book.scenes), [1, 2, 0, 3]);
}

#[test]
fn a_finding_that_rests_on_an_undated_scene_says_so() {
    let mut book = Book::dated([Some(10), None, Some(3), Some(12)]);
    let ledger = book.fact("the ledger is forged", TruthValue::True, 3);
    let telling = tell("Mara", "Len", true, AuthorUptake::Belief);
    book.event(&ledger, 1, "Mara tells Len.", telling);
    book.event(&ledger, 3, "Mara finds the ledger.", know("Mara", true));
    assert_eq!(book.findings()[0].order, StoryOrder::Manuscript);
}
