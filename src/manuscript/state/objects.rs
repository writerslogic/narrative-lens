use super::super::continuity::argument;
use super::people::explicit_name;
use super::{Anchor, MAX_TRACKED, Passage, StateReport};
use narrative_graph::{Proposition, PropositionArgument, SemanticRole};
use std::borrow::Cow;
use std::collections::{HashMap, hash_map::Entry};

const UNCERTAIN: &[&str] = &[
    "remembered",
    "recalled",
    "memory",
    "dreamed",
    "dreamt",
    "imagined",
    "would",
    "could",
    "might",
    "if",
    "wished",
    "whether",
    "perhaps",
    "never",
    "not",
    "almost",
    "nearly",
    "pretended",
];
const REPLACED: &[&str] = &[
    "new",
    "another",
    "replacement",
    "copy",
    "spare",
    "second",
    "recovered",
];
const RESTORED: &[&str] = &[
    "replica",
    "duplicate",
    "rebuilt",
    "repaired",
    "mended",
    "remade",
    "restored",
    "replaced",
    "reforged",
    "fresh",
];
const RETURNED: &[&str] = &[
    "back",
    "returned",
    "retrieved",
    "reclaimed",
    "regained",
    "found",
    "borrowed",
    "bought",
    "stole",
    "took",
    "snatched",
];
const DESTROYED: &[&str] = &[
    "destroyed",
    "melted",
    "burned",
    "burnt",
    "smashed",
    "shattered",
    "crushed",
    "shredded",
    "dissolved",
    "incinerated",
    "demolished",
    "obliterated",
];
const GIVEN: &[&str] = &[
    "gave",
    "handed",
    "sold",
    "surrendered",
    "lent",
    "loaned",
    "passed",
    "traded",
    "lost",
    "dropped",
    "abandoned",
    "pawned",
    "bequeathed",
];
const HANDLED: &[&str] = &[
    "drew",
    "held",
    "gripped",
    "wielded",
    "clutched",
    "brandished",
    "raised",
    "swung",
    "unsheathed",
    "used",
    "wore",
    "pocketed",
    "produced",
    "opened",
    "read",
    "lifted",
    "carried",
];

#[derive(Default)]
pub(super) struct Objects<'a> {
    items: HashMap<Cow<'a, str>, Item<'a>>,
    tracked: usize,
}

#[derive(Default)]
struct Item<'a> {
    destroyed: Option<Anchor<'a>>,
    reported: bool,
    self_report: Option<&'a str>,
    // A consumed entry suppresses repeat reports for this giver and object.
    given: HashMap<&'a str, Option<Anchor<'a>>>,
}

fn is(word: &str, choices: &[&str]) -> bool {
    choices
        .iter()
        .any(|choice| word.eq_ignore_ascii_case(choice))
}

fn into_fire(p: &Passage<'_, '_>, claim: &Proposition, theme: &PropositionArgument) -> bool {
    let Some(dest) = argument(claim, SemanticRole::Destination) else {
        return false;
    };
    theme.span[1] < dest.span[0]
        && p.slice([theme.span[1], dest.span[0]])
            .trim()
            .eq_ignore_ascii_case("into")
        && p.words_in(dest.span).last().is_some_and(|&last| {
            is(
                p.word(last),
                &["furnace", "fire", "flames", "forge", "kiln", "pyre"],
            )
        })
}

fn actor<'a>(p: &Passage<'a, '_>, claim: &Proposition) -> Option<(&'a str, &'a str)> {
    let agent = argument(claim, SemanticRole::Agent)?;
    let name = explicit_name(p, agent.span)?;
    if agent.entity.as_deref()? != name.id {
        return None;
    }
    Some((p.identity(name)?, p.slice(name.span)))
}

fn earlier<'a>(prior: Anchor<'a>, now: Anchor<'a>) -> bool {
    prior.precedes(now) && (prior.id != now.id || prior.span != now.span)
}

struct Object<'a> {
    head: Cow<'a, str>,
    definite: bool,
    determined: bool,
    same: bool,
}

fn object<'a>(
    p: &Passage<'a, '_>,
    arg: &PropositionArgument,
    check_identity: bool,
) -> Option<Object<'a>> {
    if arg.entity.is_some() {
        return None;
    }
    let words = p.words_in(arg.span);
    // Graph keeps the identifying relative clause inside the Theme.
    let same = match words {
        [noun @ .., _, had, damage]
            if check_identity
                && p.word(*had).eq_ignore_ascii_case("had")
                && is(p.word(*damage), DESTROYED)
                && p.matches(noun, &["same", "original"]) =>
        {
            Some(noun)
        }
        _ => None,
    };
    let words = same.unwrap_or(words);
    let first = p.word(*words.first()?);
    let definite = is(first, &["the", "his", "her", "their", "my", "our", "its"]);
    let determined = definite || is(first, &["this", "that"]);
    let noun = match &words[usize::from(determined)..] {
        [body @ .., end]
            if !body.is_empty() && is(p.word(*end), &["up", "away", "back", "home"]) =>
        {
            body
        }
        rest => rest,
    };
    let head = p.word(*noun.last()?);
    if noun.len() > 3 || head.len() <= 2 {
        return None;
    }
    let head = if head.chars().any(char::is_uppercase) {
        Cow::Owned(head.to_lowercase())
    } else {
        Cow::Borrowed(head)
    };
    Some(Object {
        head,
        definite,
        determined,
        same: same.is_some(),
    })
}

fn track(count: &mut usize, out: &mut StateReport) -> bool {
    if *count >= MAX_TRACKED {
        out.truncated = true;
        return false;
    }
    *count += 1;
    true
}

impl<'a> Objects<'a> {
    pub(super) fn observe(&mut self, p: &Passage<'a, '_>, out: &mut StateReport) {
        use SemanticRole::{Instrument, Patient, Subject, Theme};
        if out.truncated || p.claims.is_empty() || p.has(UNCERTAIN) {
            return;
        }
        let replaced = p.has(REPLACED);
        let restored = replaced || p.has(RESTORED);
        let returned = replaced || p.has(RETURNED);
        let destroys_again = p
            .claims
            .iter()
            .any(|c| is(p.slice(c.proposition.predicate), DESTROYED))
            && !p.has(&["same", "original", "very"]);
        let now = p.anchor;
        for claim in p.claims {
            let prop = &claim.proposition;
            let verb = p.slice(prop.predicate);
            let handled = is(verb, HANDLED);
            let uses_destroyed = !destroys_again
                && (handled
                    || is(
                        verb,
                        &["took", "grabbed", "pulled", "handed", "picked", "unrolled"],
                    ));
            let uses_given = handled || verb.eq_ignore_ascii_case("unlocked");
            let gives = is(verb, GIVEN);
            let destroys = is(verb, DESTROYED);
            let feeds = is(
                verb,
                &[
                    "put", "threw", "tossed", "fed", "cast", "flung", "hurled", "thrust",
                ],
            );
            if !(uses_destroyed || uses_given || gives || destroys || feeds || restored || returned)
            {
                continue;
            }
            let agent = actor(p, prop);
            let target = argument(prop, Theme)
                .or_else(|| argument(prop, Patient))
                .or_else(|| argument(prop, Subject));
            for arg in [target, argument(prop, Instrument)].into_iter().flatten() {
                let direct = arg.role != Instrument;
                let Some(noun) = object(p, arg, direct && uses_destroyed && !restored) else {
                    continue;
                };
                let destroy = direct && (destroys || feeds && into_fire(p, prop, arg));
                let give = direct && gives && noun.definite && agent.is_some();
                let name = noun.head;
                let item = match self.items.entry(name.clone()) {
                    Entry::Occupied(entry) => entry.into_mut(),
                    Entry::Vacant(entry) if destroy || give || noun.same => {
                        if !track(&mut self.tracked, out) {
                            return;
                        }
                        entry.insert(Item::default())
                    }
                    _ => continue,
                };
                if noun.same && item.self_report != Some(now.id) {
                    out.emit(
                        "destroyed_object_used",
                        format!("{name}:{}:self", now.id),
                        vec![name.to_string(), "same sentence".into()],
                        &[now],
                    );
                    item.self_report = Some(now.id);
                }
                if let Some(prior) = item.destroyed.filter(|&prior| earlier(prior, now)) {
                    if restored {
                        item.destroyed = None;
                    } else if uses_destroyed && noun.determined {
                        if !noun.same {
                            out.emit(
                                "destroyed_object_used",
                                format!("{name}:{}:{}", prior.id, now.id),
                                vec![name.to_string(), verb.to_ascii_lowercase()],
                                &[prior, now],
                            );
                        }
                        item.destroyed = None;
                        item.reported = true;
                    }
                }
                if destroy && !item.reported {
                    item.destroyed.get_or_insert(now);
                }
                if returned {
                    let before = item.given.len();
                    item.given
                        .retain(|_, prior| !prior.is_some_and(|a| a.precedes(now)));
                    self.tracked -= before - item.given.len();
                }
                let Some((id, surface)) = agent else {
                    continue;
                };
                if let Some(slot) = item.given.get_mut(id) {
                    if give && slot.is_some() {
                        *slot = Some(now);
                    } else if uses_given && let Some(prior) = slot.filter(|&a| earlier(a, now)) {
                        out.emit(
                            "given_object_used",
                            format!("{id}:{name}:{}:{}", prior.id, now.id),
                            vec![name.into_owned(), surface.into(), verb.to_ascii_lowercase()],
                            &[prior, now],
                        );
                        *slot = None;
                    }
                } else if give {
                    if !track(&mut self.tracked, out) {
                        return;
                    }
                    item.given.insert(id, Some(now));
                }
            }
        }
    }
}
