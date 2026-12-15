//! Discourse mode: what a paragraph is doing (action, dialogue, description,
//! interiority, exposition, free indirect discourse) and how story time moves.
//!
//! Each narration sentence is scored on its own evidence and the shares are
//! summed by word count, so a mixed paragraph reports a real blend. Quoted
//! speech comes from the dialogue extractor's spans, so apostrophes and
//! contractions never count as speech. A paragraph with too little evidence, or
//! a near tie, is reported as unassessed rather than guessed.
//!
//! The scores are deterministic lexical heuristics, not a language model. The
//! held-out accuracy against agent-authored labels is in `docs/EVALUATION.md`.

use std::collections::HashSet;
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

use super::lexicon::is_word_char;
use crate::Result;
use crate::manuscript::TextRange;
use crate::substrate::offsets::OffsetIndex;
use crate::substrate::utils::{round3, sentence_spans};

#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiscourseMode {
    Action,
    Dialogue,
    Description,
    Interiority,
    Exposition,
    FreeIndirect,
}

const MODES: [DiscourseMode; 6] = [
    DiscourseMode::Action,
    DiscourseMode::Dialogue,
    DiscourseMode::Description,
    DiscourseMode::Interiority,
    DiscourseMode::Exposition,
    DiscourseMode::FreeIndirect,
];

#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TemporalMode {
    /// Story time unfolds at the pace of telling.
    Scenic,
    /// A span of story time is compressed.
    Summary,
    /// Story time stops (description, reflection).
    Pause,
    /// A stated skip over time.
    Ellipsis,
}

#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModeShare {
    pub mode: DiscourseMode,
    /// Fraction of the paragraph's words, 0 to 1.
    pub share: f64,
}

#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParagraphDiscourse {
    pub range: TextRange,
    pub word_count: usize,
    /// `None` when evidence is too thin or two modes are too close to call.
    pub primary: Option<DiscourseMode>,
    /// Top share minus runner-up share; 0 when unassessed for lack of evidence.
    pub margin: f64,
    pub secondary: Option<DiscourseMode>,
    pub shares: Vec<ModeShare>,
    pub temporal: Option<TemporalMode>,
    pub quoted_share: f64,
}

#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModeTransition {
    pub from_paragraph: usize,
    pub to_paragraph: usize,
    pub from: DiscourseMode,
    pub to: DiscourseMode,
}

#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SceneDiscourse {
    pub paragraphs: Vec<ParagraphDiscourse>,
    /// Word-weighted share of each mode across assessed paragraphs.
    pub ratios: Vec<ModeShare>,
    pub transitions: Vec<ModeTransition>,
    /// Transitions per assessed paragraph pair; 0 for a scene that never changes mode.
    pub mode_change_rate: f64,
    pub free_indirect_density: f64,
    pub scenic_ratio: f64,
    pub unassessed_paragraphs: usize,
}

const MIN_WORDS: usize = 4;
const MIN_EVIDENCE: f64 = 0.8;
const MIN_MARGIN: f64 = 0.06;
const SECONDARY_SHARE: f64 = 0.25;
const DIALOGUE_SHARE: f64 = 0.5;
const SOFTMAX_SCALE: f64 = 1.0;

fn set(words: &[&'static str]) -> HashSet<&'static str> {
    words.iter().copied().collect()
}

macro_rules! lexicon {
    ($name:ident, $($w:literal),+ $(,)?) => {
        fn $name() -> &'static HashSet<&'static str> {
            static L: OnceLock<HashSet<&'static str>> = OnceLock::new();
            L.get_or_init(|| set(&[$($w),+]))
        }
    };
}

lexicon!(
    action_verbs,
    "run",
    "ran",
    "sprint",
    "dash",
    "jump",
    "leap",
    "leapt",
    "vault",
    "climb",
    "grab",
    "seize",
    "snatch",
    "throw",
    "threw",
    "hurl",
    "toss",
    "kick",
    "punch",
    "hit",
    "strike",
    "struck",
    "slam",
    "shove",
    "push",
    "pull",
    "drag",
    "haul",
    "swing",
    "swung",
    "duck",
    "dodge",
    "roll",
    "fire",
    "shoot",
    "shot",
    "draw",
    "drew",
    "wrench",
    "twist",
    "tip",
    "drop",
    "dive",
    "dove",
    "scramble",
    "rush",
    "charge",
    "flee",
    "fled",
    "fight",
    "fought",
    "tackle",
    "stride",
    "knock",
    "slip",
    "slide",
    "slid",
    "spin",
    "spun",
    "catch",
    "caught",
    "lift",
    "fall",
    "fell",
    "crash",
    "burst",
    "break",
    "broke",
    "smash",
    "snap",
    "pour",
    "wipe",
    "pop",
    "carry",
    "tear",
    "tore",
    "rip",
    "cut",
    "stab",
    "brace",
    "hoist",
    "stagger",
    "stumble",
    "lunge",
    "repair",
    "mend",
    "dig",
    "build",
    "travel",
    "march",
    "paddle",
    "row",
    "sail",
    "ride",
    "pack",
    "load",
    "chop",
    "plant",
    "follow",
    "bolt",
    "unlock",
    "lock",
    "kneel",
    "crouch",
    "shut",
    "walk",
    "step",
    "race",
    "sweep",
    "swept",
    "heave",
    "slash",
    "block",
    "tilt",
    "kicked",
    "back",
    "turn",
    "reach",
    "wave",
    "lean",
    "pound",
    "clatter",
    "tap",
    "topple",
    "shatter",
);

lexicon!(
    cognition_verbs,
    "think",
    "thought",
    "wonder",
    "know",
    "knew",
    "realize",
    "realise",
    "understand",
    "understood",
    "suppose",
    "imagine",
    "believe",
    "doubt",
    "wish",
    "hope",
    "fear",
    "remember",
    "recall",
    "feel",
    "felt",
    "sense",
    "notice",
    "decide",
    "suspect",
    "regret",
    "mourn",
    "forget",
    "forgot",
    "dread",
    "trust",
    "want",
    "crave",
    "resent",
    "consider",
    "ponder",
    "reflect",
    "recognize",
    "recognise",
    "grasp",
    "guess",
    "figure",
);

lexicon!(
    emotion_nouns,
    "shame",
    "grief",
    "ache",
    "fear",
    "dread",
    "longing",
    "guilt",
    "sorrow",
    "regret",
    "joy",
    "dismay",
    "unease",
    "relief",
    "pity",
    "envy",
    "anger",
    "love",
    "hatred",
    "doubt",
    "memory",
    "memories",
    "clarity",
    "calm",
    "exhaustion",
);

lexicon!(
    static_verbs,
    "stand",
    "stood",
    "lie",
    "lay",
    "hang",
    "hung",
    "rise",
    "rose",
    "stretch",
    "line",
    "fill",
    "cross",
    "ring",
    "cover",
    "surround",
    "sit",
    "sat",
    "rest",
    "loom",
    "face",
    "wind",
    "wound",
    "lean",
    "hold",
    "held",
    "smell",
    "smelled",
    "look",
    "looked",
    "seem",
    "seemed",
    "appear",
    "appeared",
    "wait",
    "waited",
    "carry",
    "bear",
    "contain",
    "bore",
    "dot",
    "mark",
    "frame",
    "sprawl",
    "cling",
    "clung",
    "remain",
    "stay",
    "own",
);

lexicon!(
    sensory_words,
    "tall",
    "narrow",
    "wide",
    "old",
    "pale",
    "dark",
    "green",
    "red",
    "white",
    "yellow",
    "gray",
    "grey",
    "silver",
    "gold",
    "golden",
    "blue",
    "brown",
    "black",
    "wet",
    "damp",
    "dry",
    "cold",
    "warm",
    "thick",
    "thin",
    "small",
    "large",
    "long",
    "short",
    "rough",
    "smooth",
    "scarred",
    "faded",
    "broken",
    "low",
    "high",
    "deep",
    "bright",
    "dim",
    "soft",
    "hard",
    "sweet",
    "sour",
    "bitter",
    "heavy",
    "stooped",
    "enormous",
    "slender",
    "broad",
    "cracked",
    "rusty",
    "rust",
    "ancient",
    "tiny",
    "huge",
    "gaunt",
    "worn",
    "overgrown",
    "painted",
    "silent",
    "quiet",
    "dusty",
    "dust",
    "smoke",
    "light",
    "shadow",
    "gleam",
    "glitter",
    "scent",
    "smell",
    "odor",
    "color",
    "colour",
    "texture",
    "stone",
    "iron",
    "copper",
    "oak",
    "leather",
    "wool",
    "glass",
    "wire",
);

lexicon!(
    spatial_words,
    "above",
    "below",
    "beyond",
    "beside",
    "across",
    "between",
    "against",
    "along",
    "behind",
    "near",
    "far",
    "atop",
    "beneath",
    "under",
    "over",
    "inside",
    "outside",
    "around",
    "toward",
    "towards",
    "through",
    "within",
    "opposite",
    "ahead",
    "adjacent",
    "center",
    "centre",
    "corner",
    "edge",
    "wall",
    "floor",
    "window",
    "roof",
    "ridge",
    "valley",
    "plain",
    "hills",
    "room",
    "hall",
    "square",
    "garden",
    "kitchen",
);

lexicon!(
    general_words,
    "every",
    "always",
    "never",
    "most",
    "many",
    "few",
    "usually",
    "often",
    "rarely",
    "typically",
    "custom",
    "tradition",
    "required",
    "forbidden",
    "considered",
    "generally",
    "each",
    "whenever",
    "habit",
    "rule",
    "law",
    "legal",
    "however",
    "although",
    "whereas",
    "therefore",
    "thus",
    "since",
    "because",
    "meant",
    "depended",
    "dated",
    "known",
    "called",
    "kept",
    "worked",
    "became",
    "remained",
    "founded",
    "signed",
    "ended",
    "ending",
    "used",
);

lexicon!(
    institution_words,
    "treaty",
    "colony",
    "republic",
    "guild",
    "guilds",
    "company",
    "firm",
    "university",
    "crown",
    "province",
    "provinces",
    "kingdom",
    "empire",
    "council",
    "ledger",
    "ledgers",
    "dynasty",
    "dynasties",
    "settlers",
    "archives",
    "temple",
    "seminary",
    "railway",
    "banks",
    "bank",
    "state",
    "government",
    "church",
    "market",
    "trade",
    "tribute",
    "garrisons",
    "decade",
    "century",
    "centuries",
    "decades",
);

lexicon!(
    time_skip,
    "later",
    "afterward",
    "afterwards",
    "meanwhile",
    "eventually",
    "finally",
);

lexicon!(
    time_units,
    "days",
    "weeks",
    "months",
    "years",
    "decade",
    "decades",
    "century",
    "centuries",
    "winter",
    "spring",
    "summer",
    "autumn",
    "season",
    "seasons",
);

lexicon!(
    fid_words,
    "surely",
    "exhausting",
    "tiresome",
    "hopeless",
    "pointless",
    "nonsense",
    "outrageous",
    "insufferable",
    "impossible",
    "unbearable",
    "ludicrous",
    "shameful",
    "disgraceful",
    "goodness",
    "heavens",
    "honestly",
    "really",
    "certainly",
    "obviously",
    "clearly",
    "perhaps",
    "maybe",
    "absurd",
    "ridiculous",
    "idiot",
    "idiots",
    "damn",
    "simply",
    "scarcely",
    "hardly",
    "possibly",
    "presumably",
    "plainly",
    "ridiculously",
    "stupid",
    "blasted",
    "preposterous",
    "wretched",
    "dreadful",
    "mere",
    "merely",
    "naturally",
    "evidently",
    "indeed",
    "anyway",
    "whatever",
);

lexicon!(
    now_words,
    "now",
    "tomorrow",
    "today",
    "tonight",
    "yet",
    "soon",
    "presently",
    "next",
);

lexicon!(
    speech_words,
    "said",
    "asked",
    "replied",
    "whispered",
    "shouted",
    "muttered",
    "exclaimed",
    "murmured",
    "called",
    "cried",
    "yelled",
    "answered",
    "demanded",
    "insisted",
    "snapped",
    "added",
    "suggested",
    "continued",
    "declared",
    "pleaded",
    "urged",
    "explained",
    "sighed",
    "groaned",
    "stammered",
    "announced",
    "interrupted",
    "protested",
    "agreed",
    "warned",
    "offered",
    "observed",
    "noted",
    "began",
    "says",
    "say",
);

lexicon!(
    first_person,
    "i",
    "me",
    "my",
    "mine",
    "myself",
    "we",
    "us",
    "our",
);

lexicon!(
    copulas, "was", "were", "is", "are", "am", "be", "been", "being",
);

/// Whether `word` (lowercase) or a plain inflection of it is in `lex`.
fn has(lex: &HashSet<&'static str>, word: &str) -> bool {
    if lex.contains(word) {
        return true;
    }
    for suffix in ["ing", "ed", "es", "s", "d"] {
        if let Some(stem) = word.strip_suffix(suffix) {
            if stem.len() >= 2 && (lex.contains(stem) || lex.contains(format!("{stem}e").as_str()))
            {
                return true;
            }
            // doubled consonant: "slammed" -> "slam", "tapped" -> "tap"
            if suffix != "s" && suffix != "es" && suffix != "d" && stem.len() >= 3 {
                let b = stem.as_bytes();
                if b[b.len() - 1] == b[b.len() - 2] && lex.contains(&stem[..stem.len() - 1]) {
                    return true;
                }
            }
        }
    }
    false
}

fn tokens(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let chars: Vec<char> = text.chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        let inner_apostrophe = matches!(c, '\'' | '\u{2019}')
            && i > 0
            && is_word_char(chars[i - 1])
            && chars.get(i + 1).is_some_and(|n| is_word_char(*n));
        if is_word_char(c) || inner_apostrophe {
            if inner_apostrophe {
                cur.push('\'');
            } else {
                cur.extend(c.to_lowercase());
            }
        } else if !cur.is_empty() {
            out.push(std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn is_year(token: &str) -> bool {
    token.len() == 4
        && token
            .parse::<u16>()
            .is_ok_and(|y| (1000..=2100).contains(&y))
}

#[derive(Default, Clone, Copy)]
struct Scores {
    action: f64,
    description: f64,
    interiority: f64,
    exposition: f64,
    free_indirect: f64,
    speech: f64,
}

impl Scores {
    fn as_array(&self) -> [f64; 6] {
        [
            self.action,
            self.speech,
            self.description,
            self.interiority,
            self.exposition,
            self.free_indirect,
        ]
    }
}

fn score_sentence(sentence: &str, first: bool, has_quotes: bool) -> Scores {
    let toks = tokens(sentence);
    let mut s = Scores::default();
    if toks.is_empty() {
        return s;
    }
    let n = toks.len() as f64;
    let cues = super::narration::sentence_cues(sentence);
    let agentive = cues.agentive_past as f64;
    let trimmed = sentence.trim_end_matches(['"', '\'', '\u{201d}', '\u{2019}', ' ']);
    let question = trimmed.ends_with('?');
    let exclaim = trimmed.ends_with('!');

    let mut action: f64 = 0.0;
    let mut cognition: f64 = 0.0;
    let mut stative: f64 = 0.0;
    let mut sensory: f64 = 0.0;
    let mut spatial: f64 = 0.0;
    let mut general: f64 = 0.0;
    let mut institution: f64 = 0.0;
    let mut fid: f64 = 0.0;
    let mut now: f64 = 0.0;
    let mut copula: f64 = 0.0;
    let mut speech: f64 = 0.0;
    let mut emotion: f64 = 0.0;
    let mut years: f64 = 0.0;
    let mut durations: f64 = 0.0;
    let mut first_person_subject = false;
    let mut past: f64 = 0.0;

    for (i, t) in toks.iter().enumerate() {
        let t = t.as_str();
        if has(action_verbs(), t) && !has(static_verbs(), t) {
            action += 1.0;
        }
        if has(cognition_verbs(), t) {
            cognition += 1.0;
        }
        if has(static_verbs(), t) {
            stative += 1.0;
        }
        if sensory_words().contains(t) {
            sensory += 1.0;
        }
        if spatial_words().contains(t) {
            spatial += 1.0;
        }
        if has(general_words(), t) {
            general += 1.0;
        }
        if institution_words().contains(t) {
            institution += 1.0;
        }
        if fid_words().contains(t) {
            fid += 1.0;
        }
        if now_words().contains(t) {
            now += 1.0;
        }
        if copulas().contains(t) {
            copula += 1.0;
        }
        if speech_words().contains(t) {
            speech += 1.0;
        }
        if emotion_nouns().contains(t) {
            emotion += 1.0;
        }
        if is_year(t) {
            years += 1.0;
        }
        if time_units().contains(t) {
            durations += 1.0;
        }
        if first_person().contains(t) && i < 3 {
            first_person_subject = true;
        }
        if matches!(t, "was" | "were" | "had" | "did" | "could" | "would")
            || (t.len() > 3 && t.ends_with("ed"))
        {
            past += 1.0;
        }
    }

    // "as long as anyone could remember" is a generalisation, not a mind.
    if cognition > 0.0
        && toks.iter().any(|t| {
            matches!(
                t.as_str(),
                "anyone" | "everyone" | "nobody" | "people" | "someone"
            )
        })
    {
        general += 1.0;
        cognition = 0.0;
    }
    // A sentence that opens on a stance word voices the character's attitude.
    let opener = toks.first().map(String::as_str).unwrap_or("");
    let opener_second = toks.get(1).map(String::as_str).unwrap_or("");
    let stance_opener = matches!(
        opener,
        "surely"
            | "honestly"
            | "really"
            | "well"
            | "perhaps"
            | "damn"
            | "oh"
            | "why"
            | "what"
            | "how"
    ) || (opener == "of" && opener_second == "course")
        || (opener == "after" && opener_second == "all");

    // Speech tags and beats belong to the dialogue they surround.
    if has_quotes && speech > 0.0 {
        s.speech += 2.0;
    }

    // Action: dynamic verbs, strongest when several chain in one sentence.
    s.action += 1.2 * action.min(4.0) - 0.5 * stative.min(2.0);
    s.action += 1.0 * agentive.min(3.0);
    s.description -= 0.6 * agentive.min(3.0);
    if action >= 2.0 {
        s.action += 0.8;
    }
    if exclaim && action > 0.0 {
        s.action += 0.2;
    }

    // Description: states, qualities and places rather than events.
    s.description += 0.6 * sensory.min(5.0) + 0.5 * spatial.min(4.0) + 0.5 * stative.min(3.0);
    if copula > 0.0 && action == 0.0 && cognition == 0.0 {
        s.description += 0.6;
    }
    s.description -= 0.5 * action.min(3.0);

    // Interiority: attributed thought, feeling and memory.
    s.interiority += 1.8 * cognition.min(3.0) + 0.7 * emotion.min(3.0);
    if first_person_subject && cognition > 0.0 {
        s.interiority += 0.6;
    }

    // Exposition: explanation, institutions, generalities, dates and durations.
    s.exposition +=
        0.7 * general.min(4.0) + 0.9 * institution.min(3.0) + 1.0 * years + 0.5 * durations;
    s.exposition -= 0.4 * action.min(3.0);
    s.exposition += 1.2 * (cues.past_perfect as f64).min(2.0);
    if cues.habitual {
        s.exposition += 1.2;
    }
    if cues.narrated_present == 0
        && cues.present_markers > 0
        && cues.past_markers == 0
        && !cues.second_person
        && cues.person != Some(super::narration::Person::First)
    {
        // Present-tense statement with no narrated act: a general truth or narrator comment.
        s.exposition += 0.9;
    }
    if !has_quotes && cues.second_person && cues.tense != Some(super::narration::Tense::Past) {
        // Address to "you" outside past narration: speech whose quotation marks lie in another sentence.
        s.speech += 2.5;
    }
    if first && durations > 0.0 && cognition == 0.0 {
        s.exposition += 0.3;
    }

    // Free indirect: the character's evaluation in the narrator's voice.
    s.free_indirect += 1.1 * fid.min(3.0);
    if stance_opener {
        s.free_indirect += 1.0;
    }
    if question && !has_quotes {
        s.free_indirect += 1.5;
    }
    if exclaim && !has_quotes {
        s.free_indirect += 1.3;
    }
    if now > 0.0 && past > 0.0 {
        s.free_indirect += 1.2 * now.min(2.0);
    }
    if n <= 4.0 && cognition == 0.0 && action == 0.0 {
        s.free_indirect += 0.6;
    }
    if cognition > 0.0 {
        // Explicit attribution is psychonarration, not free indirect.
        s.free_indirect -= 0.8;
    }
    s
}

struct Evidence {
    shares: [f64; 6],
    evidence: f64,
}

fn aggregate(text: &str, spans: &[(usize, usize)]) -> (Evidence, usize, f64, Vec<String>) {
    let all_words = tokens(text).len();
    let masked = super::narration::mask_spans(text, spans);
    let quoted_words = all_words.saturating_sub(tokens(&masked).len());
    let quoted_share = if all_words == 0 {
        0.0
    } else {
        quoted_words as f64 / all_words as f64
    };

    let has_quotes = !spans.is_empty();
    let mut totals = [0.0f64; 6];
    let mut weight_sum = 0.0;
    let mut evidence = 0.0;
    let mut sentences = Vec::new();
    for (idx, (a, b)) in sentence_spans(&masked).into_iter().enumerate() {
        let sentence = &masked[a..b];
        let words = tokens(sentence).len();
        if words == 0 {
            continue;
        }
        let sc = score_sentence(sentence, idx == 0, has_quotes).as_array();
        // Softmax over the five narration modes plus a neutral baseline at 0.
        let mut exps = [0.0; 6];
        let mut z = 1.0;
        for (k, v) in sc.iter().enumerate() {
            if k == 1 && !has_quotes && *v <= 0.0 {
                continue;
            }
            exps[k] = (v * SOFTMAX_SCALE).exp();
            z += exps[k];
        }
        let w = words as f64;
        for k in 0..6 {
            totals[k] += w * exps[k] / z;
        }
        // Mass the neutral baseline absorbs is evidence the sentence lacked.
        weight_sum += w;
        evidence += w * (1.0 - 1.0 / z);
        sentences.push(sentence.to_string());
    }
    let narration_words = weight_sum;
    let mut shares = [0.0; 6];
    let total_words = narration_words + quoted_words as f64;
    if total_words > 0.0 {
        let narration_mass: f64 = totals.iter().sum();
        // Re-normalise narration shares to the narration word budget, then add speech.
        for k in 0..6 {
            if narration_mass > 0.0 {
                shares[k] = totals[k] / narration_mass * narration_words / total_words;
            }
        }
        shares[1] += quoted_words as f64 / total_words;
    }
    let ev = if narration_words > 0.0 {
        evidence / narration_words
    } else {
        0.0
    };
    // Speech words are certain evidence.
    let ev = (ev * narration_words + quoted_words as f64) / total_words.max(1.0);
    (
        Evidence {
            shares,
            evidence: ev * (all_words as f64).sqrt().min(3.0),
        },
        all_words,
        quoted_share,
        sentences,
    )
}

fn temporal_of(sentences: &[String], primary: DiscourseMode, shares: &[f64; 6]) -> TemporalMode {
    let mut skip = false;
    let mut summary = 0.0;
    for (i, s) in sentences.iter().enumerate() {
        let toks = tokens(s);
        let joined = toks.join(" ");
        if i == 0
            && (joined.starts_with("the next ")
                || joined.starts_with("that night")
                || joined.starts_with("by the time")
                || joined.starts_with("after ")
                || joined.starts_with("later")
                || (toks.iter().any(|t| time_skip().contains(t.as_str()))
                    && toks.iter().any(|t| time_units().contains(t.as_str()))))
        {
            skip = true;
        }
        for (j, t) in toks.iter().enumerate() {
            let t = t.as_str();
            if matches!(
                t,
                "every" | "each" | "always" | "usually" | "often" | "habitually"
            ) {
                summary += 1.0;
            }
            if t == "would"
                && toks
                    .get(j + 1)
                    .is_some_and(|n| !matches!(n.as_str(), "not" | "never" | "have"))
                && toks
                    .iter()
                    .any(|x| matches!(x.as_str(), "every" | "each" | "always"))
            {
                summary += 1.0;
            }
            if matches!(
                t,
                "days" | "weeks" | "months" | "years" | "decade" | "decades"
            ) && j > 0
                && (toks[j - 1].parse::<u32>().is_ok()
                    || matches!(
                        toks[j - 1].as_str(),
                        "three"
                            | "two"
                            | "four"
                            | "five"
                            | "six"
                            | "several"
                            | "many"
                            | "few"
                            | "following"
                            | "next"
                            | "ten"
                            | "forty"
                            | "twenty"
                    ))
            {
                summary += 1.0;
            }
            if is_year(t) {
                summary += 0.5;
            }
        }
    }
    if skip && shares[4] + shares[5] + shares[3] + shares[2] >= shares[0] {
        return TemporalMode::Ellipsis;
    }
    if summary >= 1.0 {
        return TemporalMode::Summary;
    }
    match primary {
        DiscourseMode::Description | DiscourseMode::Interiority => TemporalMode::Pause,
        DiscourseMode::Exposition => TemporalMode::Summary,
        _ => TemporalMode::Scenic,
    }
}

/// Classify one paragraph. `range` in the result spans the whole `text`.
pub fn classify_paragraph(text: &str) -> Result<ParagraphDiscourse> {
    classify_span(text, TextRange::new(text, 0, text.len())?)
}

/// Classify one paragraph, `text`, which lies at `range` in its scene.
fn classify_span(text: &str, range: TextRange) -> Result<ParagraphDiscourse> {
    let spans = super::narration::quote_spans(text)?;

    let (ev, words, quoted_share, sentences) = aggregate(text, &spans);
    let mut ranked: Vec<(DiscourseMode, f64)> = MODES
        .iter()
        .zip(ev.shares.iter())
        .map(|(m, s)| (*m, *s))
        .collect();
    ranked.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));

    let (top, top_share) = ranked[0];
    let runner = ranked[1].1;
    let margin = top_share - runner;
    let speech_dominant = quoted_share >= DIALOGUE_SHARE;
    let assessed = super::narration::looks_english(text) != Some(false)
        && words >= MIN_WORDS
        && (speech_dominant || (ev.evidence >= MIN_EVIDENCE && margin >= MIN_MARGIN));
    let primary = if !assessed {
        None
    } else if speech_dominant {
        Some(DiscourseMode::Dialogue)
    } else {
        Some(top)
    };
    let secondary = primary.and_then(|p| {
        ranked
            .iter()
            .find(|(m, s)| *m != p && *s >= SECONDARY_SHARE)
            .map(|(m, _)| *m)
    });
    let temporal = primary.map(|p| temporal_of(&sentences, p, &ev.shares));
    Ok(ParagraphDiscourse {
        range,
        word_count: words,
        primary,
        margin: round3(margin),
        secondary,
        shares: ranked
            .iter()
            .map(|(mode, share)| ModeShare {
                mode: *mode,
                share: round3(*share),
            })
            .collect(),
        temporal,
        quoted_share: round3(quoted_share),
    })
}

/// One sentence's mode, read with its paragraph's quotation marks in view.
#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SentenceDiscourse {
    pub range: TextRange,
    /// `None` when the sentence is too short or its cues do not settle on a mode.
    pub mode: Option<DiscourseMode>,
    /// Share of the sentence's words inside quotation marks.
    pub quoted_share: f64,
    /// Relative weight of each mode in the words outside quotation marks,
    /// strongest first. What the shares leave short of 1 is weight on no mode.
    pub shares: Vec<ModeShare>,
}

// Chosen on the training books for precision over coverage: a narration
// sentence is labeled only when its leading mode scores at least this much
// and leads the next mode by this much.
const SENTENCE_MIN_SCORE: f64 = 1.3;
const SENTENCE_MIN_LEAD: f64 = 0.5;

/// Mode shares strongest first, and whether the leading mode clears the sentence thresholds.
fn sentence_shares(
    narration: &str,
    first: bool,
    has_quotes: bool,
) -> (Vec<(DiscourseMode, f64)>, bool) {
    let scores = score_sentence(narration, first, has_quotes).as_array();
    let mut shares = [0.0; 6];
    let mut z = 1.0;
    for (k, v) in scores.iter().enumerate() {
        if k == 1 && *v <= 0.0 {
            continue;
        }
        shares[k] = (v * SOFTMAX_SCALE).exp();
        z += shares[k];
    }
    let mut ranked: Vec<(DiscourseMode, f64)> =
        MODES.iter().zip(shares).map(|(m, s)| (*m, s / z)).collect();
    ranked.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    let mut sorted = scores;
    sorted.sort_by(|a, b| b.total_cmp(a));
    let settled = sorted[0] >= SENTENCE_MIN_SCORE && sorted[0] - sorted[1] >= SENTENCE_MIN_LEAD;
    (ranked, settled)
}

/// Classify each sentence of one paragraph. A sentence mostly inside quotation
/// marks is dialogue, including sentences in the middle of a longer speech.
pub fn classify_sentences(paragraph: &str) -> Result<Vec<SentenceDiscourse>> {
    let spans = super::narration::quote_spans(paragraph)?;
    let masked = super::narration::mask_spans(paragraph, &spans);
    let english = super::narration::looks_english(paragraph) != Some(false);
    let offsets = OffsetIndex::new(paragraph)?;
    let mut out = Vec::new();
    for (index, (start, end)) in sentence_spans(paragraph).into_iter().enumerate() {
        let words = tokens(&paragraph[start..end]).len();
        let narration = &masked[start..end];
        let quoted = words.saturating_sub(tokens(narration).len());
        let quoted_share = if words == 0 {
            0.0
        } else {
            quoted as f64 / words as f64
        };
        let (ranked, settled) = sentence_shares(narration, index == 0, !spans.is_empty());
        let mode = if !english || words < MIN_WORDS {
            None
        } else if quoted_share >= DIALOGUE_SHARE {
            Some(DiscourseMode::Dialogue)
        } else {
            settled.then_some(ranked[0].0)
        };
        out.push(SentenceDiscourse {
            range: TextRange::indexed(&offsets, start, end)?,
            mode,
            quoted_share: round3(quoted_share),
            shares: ranked
                .into_iter()
                .map(|(mode, share)| ModeShare {
                    mode,
                    share: round3(share),
                })
                .collect(),
        });
    }
    Ok(out)
}

/// Split `scene` into paragraphs at blank lines (or single newlines when the
/// text has no blank line) and classify each; ranges address the original text.
pub fn analyze_scene(scene: &str) -> Result<SceneDiscourse> {
    let mut bounds = Vec::new();
    let blank_separated = scene.contains("\n\n") || scene.contains("\r\n\r\n");
    let mut start = 0usize;
    let mut offset = 0usize;
    let bytes = scene.as_bytes();
    while offset <= scene.len() {
        let boundary = if offset == scene.len() {
            true
        } else if blank_separated {
            bytes[offset] == b'\n'
                && (bytes.get(offset + 1) == Some(&b'\n')
                    || (bytes.get(offset + 1) == Some(&b'\r')
                        && bytes.get(offset + 2) == Some(&b'\n')))
        } else {
            bytes[offset] == b'\n'
        };
        if boundary {
            let slice = &scene[start..offset];
            let lead = slice.len() - slice.trim_start().len();
            let trimmed = slice.trim();
            if !trimmed.is_empty() {
                bounds.push((start + lead, start + lead + trimmed.len()));
            }
            // Skip the whole run of newlines.
            offset += 1;
            while offset < scene.len() && matches!(bytes[offset], b'\n' | b'\r') {
                offset += 1;
            }
            start = offset;
            continue;
        }
        offset += 1;
    }

    let mut paragraphs = Vec::with_capacity(bounds.len());
    let offsets = OffsetIndex::new(scene)?;
    for (a, b) in bounds {
        let range = TextRange::indexed(&offsets, a, b)?;
        paragraphs.push(classify_span(&scene[a..b], range)?);
    }

    let assessed: Vec<(usize, &ParagraphDiscourse)> = paragraphs
        .iter()
        .enumerate()
        .filter(|(_, p)| p.primary.is_some())
        .collect();
    let mut totals = [0.0f64; 6];
    let mut words = 0.0;
    let mut scenic = 0.0;
    for (_, p) in &assessed {
        let w = p.word_count as f64;
        words += w;
        for sh in &p.shares {
            let k = MODES.iter().position(|m| *m == sh.mode).unwrap_or(0);
            totals[k] += sh.share * w;
        }
        if p.temporal == Some(TemporalMode::Scenic) {
            scenic += w;
        }
    }
    let ratios = MODES
        .iter()
        .enumerate()
        .map(|(k, m)| ModeShare {
            mode: *m,
            share: if words > 0.0 {
                round3(totals[k] / words)
            } else {
                0.0
            },
        })
        .collect();
    let transitions: Vec<ModeTransition> = assessed
        .windows(2)
        .filter_map(|pair| {
            let (ia, a) = pair[0];
            let (ib, b) = pair[1];
            match (a.primary, b.primary) {
                (Some(from), Some(to)) if from != to => Some(ModeTransition {
                    from_paragraph: ia,
                    to_paragraph: ib,
                    from,
                    to,
                }),
                _ => None,
            }
        })
        .collect();
    let pairs = assessed.len().saturating_sub(1);
    let fid_words: f64 = assessed
        .iter()
        .map(|(_, p)| {
            p.shares
                .iter()
                .find(|s| s.mode == DiscourseMode::FreeIndirect)
                .map_or(0.0, |s| s.share)
                * p.word_count as f64
        })
        .sum();
    Ok(SceneDiscourse {
        unassessed_paragraphs: paragraphs.len() - assessed.len(),
        mode_change_rate: if pairs == 0 {
            0.0
        } else {
            round3(transitions.len() as f64 / pairs as f64)
        },
        free_indirect_density: if words > 0.0 {
            round3(fid_words / words)
        } else {
            0.0
        },
        scenic_ratio: if words > 0.0 {
            round3(scenic / words)
        } else {
            0.0
        },
        paragraphs,
        ratios,
        transitions,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contractions_are_not_speech() {
        let p = classify_paragraph(
            "She couldn't see what he'd done and wouldn't ask. The room was dark and narrow, with a low roof.",
        )
        .unwrap();
        assert_eq!(p.quoted_share, 0.0);
        assert_ne!(p.primary, Some(DiscourseMode::Dialogue));
    }

    #[test]
    fn mostly_quoted_paragraph_is_dialogue() {
        let p = classify_paragraph("“Where were you?” she asked. “I called twice.”").unwrap();
        assert_eq!(p.primary, Some(DiscourseMode::Dialogue));
        assert!(p.quoted_share > 0.5);
    }

    #[test]
    fn thin_text_is_unassessed() {
        let p = classify_paragraph("Yes.").unwrap();
        assert_eq!(p.primary, None);
        assert_eq!(p.temporal, None);
    }

    #[test]
    fn scene_ranges_address_the_original_text() {
        let scene = "He ran, slammed the door, and jumped the wall.\n\nThe hall was long and pale, with high windows.";
        let r = analyze_scene(scene).unwrap();
        assert_eq!(r.paragraphs.len(), 2);
        for p in &r.paragraphs {
            let slice = &scene[p.range.byte_start..p.range.byte_end];
            assert_eq!(slice, slice.trim());
        }
        assert_eq!(
            &scene[r.paragraphs[1].range.byte_start..r.paragraphs[1].range.byte_end],
            "The hall was long and pale, with high windows."
        );
    }

    #[test]
    fn shares_sum_to_one_for_assessed_text() {
        let p =
            classify_paragraph("Maya grabbed the rail and swung over the side. “Go!” she shouted.")
                .unwrap();
        let total: f64 = p.shares.iter().map(|s| s.share).sum();
        assert!((total - 1.0).abs() < 0.01, "total {total}");
    }

    #[test]
    fn multibyte_text_does_not_panic() {
        analyze_scene("Zoë’s café was small — “très petit,” she said.\n\nÉlodie ran.").unwrap();
    }

    #[test]
    fn sentences_are_read_with_the_paragraph_quotation_in_view() {
        let p = "\u{201c}I will not go,\u{201d} said Anna. \u{201c}The road is closed. Nobody has passed since Tuesday.\u{201d} She pulled the shutters closed and bolted the door.";
        let sentences = classify_sentences(p).unwrap();
        let mode_of = |needle: &str| {
            sentences
                .iter()
                .find(|s| p[s.range.byte_start..s.range.byte_end].contains(needle))
                .unwrap()
                .mode
        };
        assert_eq!(mode_of("Nobody has passed"), Some(DiscourseMode::Dialogue));
        assert_eq!(mode_of("road is closed"), Some(DiscourseMode::Dialogue));
        assert_eq!(mode_of("pulled the shutters"), Some(DiscourseMode::Action));
    }

    #[test]
    fn non_english_text_is_unassessed() {
        let p = "Elle ouvrit la porte et regarda dans la rue, puis elle rentra chez elle sans rien dire.";
        assert!(
            classify_sentences(p)
                .unwrap()
                .iter()
                .all(|s| s.mode.is_none())
        );
        assert_eq!(classify_paragraph(p).unwrap().primary, None);
    }
}
