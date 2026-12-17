use super::finding::Severity;
use crate::{Error, Result};
use serde::{Deserialize, Serialize};

#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleMethod {
    ExactPattern,
    DictionaryMembership,
    FormulaWithHeuristicInputs,
    AuthorLexicon,
    TemplateHeuristic,
    ExplicitStateMachine,
    EvidenceDependency,
    ModelProbability,
    AdapterOnly,
}

#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuleDefinition {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub analyzer: &'static str,
    pub default_severity: Severity,
    pub requires_model: bool,
    pub facade_available: bool,
    pub method: RuleMethod,
    pub limitation: &'static str,
}

macro_rules! registry {
    ($($variant:ident => ($id:literal, $name:literal, $description:literal, $analyzer:literal,
        $severity:ident, $method:ident, $limitation:literal)),+ $(,)?) => {
        #[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        pub enum RuleId {
            $(#[serde(rename = $id)] $variant),+
        }
        impl RuleId {
            pub const ALL: &'static [Self] = &[$(Self::$variant),+];
            pub const fn as_str(self) -> &'static str {
                match self { $(Self::$variant => $id),+ }
            }
            pub fn definition(self) -> RuleDefinition {
                match self { $(Self::$variant => {
                    let method = RuleMethod::$method;
                    RuleDefinition {
                        id: $id, name: $name, description: $description, analyzer: $analyzer,
                        default_severity: Severity::$severity,
                        requires_model: method == RuleMethod::ModelProbability,
                        facade_available: method != RuleMethod::AdapterOnly,
                        method, limitation: $limitation,
                    }
                }),+ }
            }
        }
        impl std::str::FromStr for RuleId {
            type Err = Error;
            fn from_str(value: &str) -> Result<Self> {
                match value { $($id => Ok(Self::$variant)),+, _ => Err(Error::InvalidInput("unknown rule ID".into())) }
            }
        }
        impl From<RuleId> for String {
            fn from(value: RuleId) -> Self { value.as_str().into() }
        }
        pub const RULES: &[&str] = &[$($id),+];
    };
}

registry! {
    GrammarRepetition => ("NL-GRAMMAR-REPETITION", "Repeated word",
        "Word typed twice in a row with only whitespace between; runs of three or more, cries, and words often doubled for emphasis or by grammar, such as `very very` and `had had`, are not reported. In German, French, Spanish, Italian and Portuguese only function words that each scene's parse gives the same tag and relation, with the same head or one copy attached to the other, are reported.", "grammar", Warning, ExactPattern,
        "A literal repetition can be intentional; author controls can suppress it. Outside English a doubled content word is not reported, and a scene without a parse is not checked."),
    GrammarWhitespace => ("NL-GRAMMAR-WHITESPACE", "Extra spaces",
        "Consecutive ASCII spaces within a line of prose; indentation, trailing spaces, columns, ornaments, and double spaces after sentences where that is the scene's habit are not reported.", "grammar", Info, ExactPattern,
        "Spacing conventions and author formatting can be intentional."),
    GrammarSpelling => ("NL-GRAMMAR-SPELLING", "Dictionary absence",
        "Lowercase word absent from the local dictionary that resembles a listed word, reported once per manuscript; coinages, regular derivations, short words in foreign passages, words beside marks of dialect such as `lookin’` and `ain’t`, and words used three times or more only in speech are not reported.",
        "grammar", Suggestion, DictionaryMembership,
        "Dictionary absence is not proof of a spelling error; suggestions are lexical distances, and a misspelling that resembles no listed word is not reported."),
    GrammarCapitalization => ("NL-GRAMMAR-CAPITALIZATION", "Capitalization adapter",
        "Adapter identity for legacy capitalization findings; the built-in checker does not emit it.",
        "grammar", Suggestion, AdapterOnly,
        "The manuscript facade rejects selection of this rule because it has no detector."),
    ReadabilityComplex => ("NL-READABILITY-COMPLEX", "Scene complexity",
        "Adequately sampled scene exceeds the maximum Flesch–Kincaid grade; without an author-set maximum, in a manuscript of eight or more such scenes, it must also stand apart from them.",
        "readability", Suggestion, FormulaWithHeuristicInputs,
        "English segmentation and syllables are heuristic; formula grades are not reader comprehension measurements."),
    PacingLong => ("NL-PACING-LONG", "Long sentence average",
        "Adequately sampled scene exceeds the average sentence length allowed; without an author-set limit, in a manuscript of eight or more such scenes, it must also stand apart from them.",
        "pacing", Suggestion, FormulaWithHeuristicInputs,
        "Sentence length is a defined surface measurement rather than a pacing-quality verdict."),
    VoiceNarrator => ("NL-VOICE-NARRATOR", "Change of narrator",
        "A scene told by an \"I\" who speaks of its recorded viewpoint character as someone else, or one of at most three scenes told in the first person where the character's other scenes, or the manuscript, are told in the third, or the reverse. The comparison needs five such scenes of the character or eight of the manuscript, and leaves out the first and last scenes, letters and diaries.",
        "voice", Suggestion, TemplateHeuristic,
        "Pronouns outside quoted speech: English words, or in German, French, Spanish, Italian and Portuguese the person of pronouns and of verbs without a subject in each scene's parse; a change of narrator is often deliberate, and a first-person narrator can stay out of sight for a scene."),
    ProseLexicon => ("NL-PROSE-LEXICON", "Author editorial term",
        "Whole-word occurrence in the author-configured editorial lexicon.",
        "prose", Suggestion, AuthorLexicon,
        "A source occurrence proves literal presence, not that the author's word choice is inappropriate."),
    StructureMissingBeat => ("NL-STRUCTURE-MISSING-BEAT", "Unmatched structure beat",
        "Template heuristic cannot match a beat; unassessed unless the author supplies a purpose for at least one scene.",
        "structure", Suggestion, TemplateHeuristic,
        "An unmatched heuristic template beat does not prove a missing narrative event."),
    ContinuityLocked => ("NL-CONTINUITY-LOCKED", "Constrained location",
        "Explicit subject changes location while an observed constraint remains active.",
        "continuity", Warning, ExplicitStateMachine,
        "Reasoning is limited to supported literal observations and chronology lanes, not all implied physical events."),
    ContinuityAttribute => ("NL-CONTINUITY-ATTRIBUTE", "Conflicting attribute",
        "Explicit assertions about a supported physical attribute disagree.",
        "continuity", Warning, ExplicitStateMachine,
        "Observations are bounded extraction patterns; metaphor, testimony and unobserved changes require review."),
    ContinuityObject => ("NL-CONTINUITY-OBJECT", "Object location",
        "Explicit supported-object locations disagree without an observed transfer.",
        "continuity", Warning, ExplicitStateMachine,
        "Absence of an observed transfer does not establish that no transfer occurred."),
    NarrativeDependency => ("NL-NARRATIVE-DEPENDENCY", "Narrative evidence dependency",
        "An explicit causal or epistemic requirement lacks earlier supporting evidence in its story frame.",
        "narrative", Warning, EvidenceDependency,
        "A gap concerns the supplied evidence. An implied or off-page event can explain the action."),
    ContinuityNli => ("NL-CONTINUITY-NLI", "Model contradiction",
        "Optional local NLI model flags a sentence pair; score is an uncalibrated model probability.",
        "nli", Warning, ModelProbability,
        "Candidate retrieval is bounded; supplied model probabilities do not establish contradiction truth or calibration."),
}

impl RuleId {
    /// Whether the rule can assess prose in `language`, a BCP 47 tag. Rules that read English words,
    /// English extraction or an English model serve English only; sentence length means nothing in
    /// scripts written without spaces between words.
    pub fn supports(self, language: &str) -> bool {
        let primary = language.split(['-', '_']).next().unwrap_or(language);
        let is = |code: &str| primary.eq_ignore_ascii_case(code);
        if is("en") {
            return true;
        }
        match self {
            Self::GrammarWhitespace | Self::ProseLexicon => true,
            // Read from the scene's parse; see `docs/EVALUATION.md` for the languages measured.
            Self::VoiceNarrator | Self::GrammarRepetition => {
                ["de", "es", "fr", "it", "pt"].into_iter().any(is)
            }
            Self::PacingLong => !["zh", "ja", "th", "lo", "km", "my"].into_iter().any(is),
            _ => false,
        }
    }
}

pub fn rule_definitions() -> Vec<RuleDefinition> {
    RuleId::ALL.iter().map(|rule| rule.definition()).collect()
}
