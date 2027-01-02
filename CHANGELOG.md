# Changelog

Format: [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) +
[Conventional Commits](https://www.conventionalcommits.org/).

## [Unreleased]

## [0.12.0] - 2027-01-02

### Added

- Change a scene's Narrative Graph evidence and BluePencil measurements
  independently with `patch_upstream` in Rust and `patchUpstream` in Node.
- Create a hosted session with `ManuscriptSession::hosted` or
  `new ManuscriptSession({ hosted: true })` when the application supplies every
  Narrative Graph reading and measurement. The session reports missing and
  partial inputs and never reads Graph evidence itself.
- Bind supplied evidence to the exact scene text, method and coverage with
  `EvidenceSource`, and inspect each scene's inputs with `scene_inputs` or
  `sceneInputs`. Use `input_request` or `inputRequest` for the source stamps,
  BluePencil measurements and grammar settings.
- Check dated scenes, conflicting claims, relationships and dialogue in Rust.
  `state_findings` links each finding to the exact scene passages.

### Changed

- Require BluePencil 0.11.2 and Narrative Graph 0.12.4. The Graph type behind
  `manuscript::NarrativeGraphAnalysis` changes to that release, and speaker
  attribution can differ from 0.11.0.
- Supplying a Graph reading equal to the attached one keeps the revision.
- Changing the manuscript's language withdraws supplied Graph readings, which
  were made in the previous one.
- A measurement update preserves Graph evidence and unrelated reasoning.
  Scene deltas include affected inputs and the number of Graph reads.
- Use BluePencil for sentence and word ranges, readability, grammar and
  spelling. Narrative Graph supplies quotation scopes, mentions and speaker cues.
- Local findings for a changed scene arrive before its Narrative Graph reading.
  The next step at `local` priority or above, without `visibleOnly`, reads the
  scene. Its extracted evidence in `sceneObservations` and `sceneGraphEvidence`
  is available from then on.
- Speed up person extraction, causality, readability and report validation.
- The tract backend reports tokenization and input-limit failures with the same
  codes as the ONNX Runtime backend.

## [0.11.0] - 2026-12-30

### Added

- Inspect candidate passage pairs and check direct, simultaneous conflicts in
  location, possession and knowledge locally, without a completion provider.
- Trace character decisions to earlier goals, supporting passages and missing
  premises. Preview scene removals and moves before applying them, including
  alternative support and downstream passages that may need revision.
- Prepare blinded editorial reviews and score independent ratings against
  required passages, missed issues and controls.

### Changed

- Breaking: require Narrative Graph 0.11.0 and BluePencil 0.10.0. The type behind
  `manuscript::NarrativeGraphAnalysis` changes to that release, and speaker attribution and
  character IDs can differ from 0.9.1. Speakers that Narrative Graph only guesses at are not
  used as evidence.
- Analyze long scenes in chunks while preserving scene-relative evidence spans.

### Fixed

- Track both the new state and the withdrawal of the prior state after an
  explicit change. A first mention of an activity ending can establish its
  prior state without a missing-setup warning.

## [0.10.0] - 2026-12-23

### Added

- Narrative scene readers can inspect the upstream voice evidence. The
  whole-document projection uses it to distinguish testimony, thought and
  embedded writing, and preserves the supported speaker and live listener.

### Changed

- Require Narrative Graph 0.9.1 and BluePencil 0.9.0.

## [0.9.0] - 2026-12-18

### Changed

- Require Narrative Graph 0.8.1 and BluePencil 0.8. Narrative Graph 0.8 adds part-of-speech tagging
  (`pos` feature); BluePencil 0.8 reads English with it. Lens output is unchanged.

## [0.8.2] - 2026-12-18

### Added

- `substrate::text::stopwords_for(language)` returns the stopwords for each language Narrative Graph reads: English (the `stopwords` list), Chinese (simplified and traditional), Spanish, Portuguese, Italian, German and French. A language without a list gets an empty set.

## [0.8.0] - 2026-12-17

### Added

- `configuration.language` takes the prose's BCP 47 tag, such as `es` or `pt-BR`; the default is `en`. Narrative Graph reads the manuscript with its reader for that language. Rules that read English words, English extraction or an English model are not assessed in another language. `RuleId::supports` tells which rules a language allows.
- `Scene.words` carries a scene's Universal Dependencies parse. In German, French, Spanish, Italian and Portuguese, `NL-VOICE-NARRATOR` reads the person of pronouns, and of verbs without a subject where the language drops subjects. `NL-GRAMMAR-REPETITION` reports only function words that the parse gives the same tag and relation, with the same head or one copy attached to the other. A scene without a parse is reported in coverage as `scenes_without_a_parse`.
- The `ud` feature adds `SceneParser`, which parses scenes that lack `words` with a Narrative Graph model from the `Writerslogic/narrative-graph-ud` Hugging Face repository. The CLI takes `--parser-model FILE`, and the Node package's `ManuscriptContext.loadParser(path)` loads one. Models are not bundled.

### Changed

- `Scene` has a new public field, `words`, and `Configuration` a new public field, `language`.
- A `ManuscriptSession` text edit drops the scene's parse, and a scene's cached readings are keyed by language and parse, so the same text is read again in another language.
- Readability keeps decomposed accents, the Devanagari virama and nukta, and the joiners inside Persian words within a word.
- Require Narrative Graph 0.7.4 and BluePencil 0.7.

## [0.7.3] - 2026-12-17

### Changed

- Require BluePencil 0.6 and lock 0.6.1. The type behind `manuscript::BluePencilReadability` follows that release.

## [0.7.2] - 2026-12-16

### Changed

- Update the pinned Narrative Graph dependency to 0.7.3. Its new names-and-dialogue-only extraction mode is available through Narrative Graph; Lens continues to use the full document analysis for manuscript reasoning.

## [0.7.1] - 2026-12-16

### Added

- Rust sessions can attach a whole-document Narrative Graph analysis with `ManuscriptSession::set_graph_document`, preserving source-cued links, assertion scope, dated intervals, and state transitions across scenes.

### Changed

- Use the published `narrative-graph` 0.7.2 extraction and evidence APIs.

## [0.7.0] - 2026-12-16

### Added

- Project supported Narrative Graph propositions and their content, state-change, and causal evidence into manuscript reasoning. Quoted or reported claims retain attribution; hypothetical and uncertain claims do not become world facts.
- Expose retained scene proposition evidence through `ManuscriptSession.sceneGraphEvidence` in Node.

### Changed

- Breaking: use `narrative-graph` 0.7.0; the type behind `manuscript::NarrativeGraphAnalysis` follows its updated public evidence schema.
- License new releases under AGPL-3.0-only. Separate commercial licenses are available by request at licensing@writerslogic.com. Earlier releases retain their published license.

## [0.6.0] - 2026-12-15

### Added

- `NL-VOICE-NARRATOR` reports a scene whose narrator differs from the rest of the manuscript: one told by an "I" in a third-person book, or one without an "I" in a first-person book. It needs eight scenes with a clear narrator, reports at most three, and leaves out the first and last scenes, letters, diaries, scripts, and scenes whose "I" is a character's unmarked thought. English only. Breaking: `RuleId` has a new variant, `VoiceNarrator`, and reports have a `voice` coverage entry.
- `manuscript::Scene::viewpoint` (JSON `viewpoint`, also in CLI manifests) names the viewpoint character the author recorded. `NL-VOICE-NARRATOR` then reports an "I" that speaks of that character as someone else, in a manuscript of any length, and compares a scene with the character's other scenes, so it also works in books that alternate narrators. Entity corrections assigned to the name count as other names for the character. Breaking for code that builds `Scene` without `Scene::new`.

### Fixed

- `craft::narration::tense_consistency` and `viewpoint_consistency` no longer fail on a speech of more than 32 paragraphs, or read such a speech as narration. `viewpoint_consistency` takes the narrator's person from pronouns in the narration, so a first-person narrator who mostly describes others is no longer called third person.

### Changed

- Breaking: depend on `narrative-graph` 0.6; the type behind `manuscript::NarrativeGraphAnalysis` changes to that release. Character IDs can differ from 0.5, so match stored IDs again. Speakers and shared surnames are resolved more carefully, and analysis is faster. Relations that a character only dreams, wishes or supposes no longer count as narrated, and a claim the narration credits to someone (`According to Clara, ...`) counts as that character's statement.
- Manuscript analysis runs scenes on several threads, at most one per available core and one per 8 KiB of text. Results, their order and the first error reported are the same as on one thread. The steps of a `ManuscriptSession` do the same, so a novel opens in about a sixth of the time. Targets without threads stay serial.
- A `ManuscriptSession` publishes model findings as they are ready. A step whose time runs out during model work returns the findings so far as a provisional result, with the pairs checked in the `nli` coverage entry, and the next step goes on from there, if the retained-byte budget has room for the scores. The visible scenes are checked first. Before, they all came together after the last pair.
- Analysis with known characters, the first spelling check and the command-line program's start are faster, and the program and the Node addon are smaller. Output is unchanged.
- The mechanics checks, in manuscript reports and `grammar::check`, report far less that is not a mistake (see `docs/EVALUATION.md`):
  - `NL-GRAMMAR-REPETITION` leaves out runs of three or more, cries and sounds, names, words often doubled for emphasis (`very very`), and words that grammar doubles (`had had`, `came in in the evening`, `gave her her coat`).
  - `NL-GRAMMAR-SPELLING` reports an unknown word only when it resembles a listed one. Coinages, regular derivations (`moonlessness`), archaic forms, drawn-out words (`sooo`), short words in foreign passages, and words beside marks of dialect (`lookin’`, `th’`, `ain’t`) are left out. Manuscript reports also leave out a word used three times or more and only in speech, as part of a character's voice. A misspelling that resembles no listed word is no longer reported.
  - `NL-GRAMMAR-WHITESPACE` leaves out double spaces after sentences where most sentences in the scene have them, ornaments such as `*  *  *`, and columns.
- `NL-PACING-LONG` and `NL-READABILITY-COMPLEX` judge a scene against the rest of the manuscript: with eight or more adequately long scenes and no author-set limit, a scene is reported when it is over the limit and also stands apart from the others, and one manuscript-wide finding says when most scenes are over it. Sessions report these findings in the global pass. An author-set limit and shorter manuscripts work as before.

## [0.5.0] - 2026-12-14

### Added

- `continuity::story_rules` checks a writer's annotations for contradictions: knowledge used before it is learned or after it is disproved, effects placed before their causes, causes whose passage was cut or moved, secrets told before their first telling, and items used while out of reach. Rust only.
- `continuity::story_rules::declared_fact_findings` checks recorded facts about a character (choices, colours, numbers, dates, related entities, and states with the acts they rule out) against the narration, within the scenes each fact holds for. English only; facts it cannot check are returned with the reason. See `docs/INTEGRATION.md` "Continuity rules for annotated stories".

### Changed

- Breaking: depend on `bluepencil` 0.5; the type behind `manuscript::BluePencilReadability` changes to that release. Syllables are now counted from the CMU Pronouncing Dictionary before spelling rules, so syllable counts and the readability scores built on them can differ from 0.4.
- The spelling check accepts words from SCOWL (size 70; American, British and Canadian spellings and common variants) instead of a 50,000-word web frequency table, so ordinary inflected and literary words are no longer reported and common misspellings that the table listed (`recieved`, `definately`) are. Suggestions are dictionary words. Parts of hyphenated compounds and words with dropped letters (`goin’`) are not reported.
- A manuscript report has one `NL-GRAMMAR-SPELLING` finding per unknown word, at its first use, with the number of uses in the message. Suppressing that finding covers the word; a stored suppression of a later use no longer matches. Session results before the global pass are merged per scene. `compare_reports` treats the finding as persistent when the first use moves to another scene. `grammar::check` still returns every occurrence.
- `NL-STRUCTURE-MISSING-BEAT` is unassessed, with the coverage diagnostic `scene_purposes_not_supplied`, unless at least one scene has a purpose.
- `NL-GRAMMAR-WHITESPACE` and `grammar::check` no longer report indentation and trailing spaces.

### Removed

- Breaking: cliché, filter-word and passive-voice checks, which BluePencil reports with fuller rules. `prose_quality::collect_prose_examples` no longer returns `cliche`, `filter_word` or `passive_voice`, `text::detect_show_dont_tell` no longer returns `show_dont_tell_filter_word`, `explain::explain_show_dont_tell` no longer has an entry for it, and `text::passive_regex` and `text::contains_passive` are gone.

### Fixed

- Structure beats in manuscript reports compare scene tension on the matcher's 0 to 1 scale. The 0 to 10 scores were clamped to 1, so scenes scoring above 1 looked equally tense and every beat was reported missing.
- Manuscript analysis no longer fails with "invalid upstream narrative coordinates" on a scene where a character quotes someone inside a speech. Lookups of quoted speech also handle the nested quotation, and the error names the invalid field.

## [0.4.1] - 2026-12-14

### Fixed

- The native tract backend (Intel Macs, or any target built with `--cfg lens_tract`) compiles again: `onnx::set_model_directory_verified` did not cover `ModelKind::SpeakerMultihead`, which it now reports as `model_kind_not_in_backend`. CI checks that backend.

## [0.4.0] - 2026-12-12

### Added

- `craft::discourse_mode` labels paragraphs and sentences as action, dialogue, description, interiority, exposition or free indirect discourse. Dialogue comes from quotation spans and is reliable; the narration modes are a weak signal on published prose (see `docs/EVALUATION.md`).
- `craft::narration` reports the narration tense of a scene with the sentences that leave it, and the named characters whose thoughts the narration enters. English only; other text is reported unassessed.
- `craft::emotion::emotion_arc` aggregates the emotion model's output per scene into valence, intensity and the largest shift between scenes.
- `docs/INTEGRATION.md` "Speaker attribution" documents the fields of a dialogue line (byte and UTF-16 span, speaker name, character id, probability, basis, model identity), unscored quotations and over-limit texts; a test pins the serialized shape.
- Dialogue extraction asks the speaker model (`continuity::speakers`) for quotation speakers first, then the narrative model for the quotations it did not score, then the heuristics. `LocatedDialogueLine` gains `speakerCharacter` (the graph character id), `probability` and `basis` (`SpeakerBasis`: `speaker_model`, `narrative_model`, `heuristic`). Quotations are matched to the model by byte span. An explicit speech tag still names the speaker; when the model names the same character the line keeps the model's `probability`, `speakerCharacter` and `basis`, and a tag the model contradicts adds the `speaker_tag_model_disagreement` diagnostic. A model character maps to the one cast entry that equals its name or an alias, or else begins or ends with its name as whole words (or the reverse); a name that fits several entries maps to none, and then neither confirms nor contradicts a tag. Speakers the narrative model's fallback rules supply carry no probability and are not used; `speakerCharacter` is unique within one extraction only. `DialogueExtractionResult.modelIdentity` is present only when a line has a model basis, and `narrativeModelIdentity` identifies the narrative model when both models attributed lines. `speakers::analyze_identified` returns an analysis with the identity of the model that produced it.
- `ModelKind::SpeakerMultihead` (`speaker_multihead`) and `ModelProfile::SpeakerMultiheadV1`: `ModelManifest` carries the speaker model's `rosterSlots`, `quantization` and `inputs`, and `ModelIdentity::model_id()` returns the verified model digest.
- `continuity::speakers` (feature `onnx`): `configure`/`configure_directory` through `onnx::set_model_*_verified`, `available`, `identity`, `analyze` and the `plan`, `run_window` and `decode` window API over Narrative Graph's `SpeakerModel`; a result is rejected when the model is replaced during analysis.
- Input above a cap is truncated and reported instead of failing the analysis: `ner_entities_truncated`, `person_observations_truncated`, `person_candidates_truncated` and `person_surfaces_skipped` (10,000 entities, mentions or phrases; surfaces over 128 bytes), `historical_tokens_truncated` (250,000 tokens), `causal_events_truncated` (10,000 events) and `coreference_truncated` (10,000 mention candidates, reported with `Partial` availability). `NerBatchResult` gains `diagnostics`.
- `THIRD_PARTY_NOTICES` records the CC BY-SA notice for the word frequency data, and the Dale-Chall citation (1995) is corrected.

### Changed

- Breaking: `ModelManifest` gains the public fields `roster_slots`, `quantization` and `inputs`, `LocatedDialogueLine` gains `speaker_character`, `probability` and `basis`, `DialogueExtractionResult` gains `narrative_model_identity`, and `NerBatchResult` gains `diagnostics`, and `ModelProfile` gains the variant `SpeakerMultiheadV1`; struct literals and exhaustive destructuring and `match` on these types must be updated. The re-exported `narrative-graph` types are those of 0.5.
- Breaking: `WorldStateResult` and `WorldStateCurrentResult` report `continuity_score` and `world_complexity` as `Option<f64>` (`null` in JSON and TypeScript), unavailable for empty input.
- Breaking: `CausalAnalysisResult.causal_density` and `plot_coherence` are `Option<f64>`, and `DialogueRealismResult.voice_distinctiveness` is `Option<f64>`; each is `None` when it cannot be measured instead of a constant.
- Breaking: `Error` is `#[non_exhaustive]`, `ModelKind` and `FailureKind` are `#[non_exhaustive]`, and `Error` implements `From<ModelFailure>`.
- Breaking: `validate_structure` and `suggest_best_template` return an error for empty or non-finite tensions; beats match only inside their position window or by a whole-phrase purpose label, so health and the suggested template change.
- Breaking: `build_promise_payoff_ledger`, `theme::detect_themes_smart` and `theme::detect_themes_sbert` return `Result`; a model failure other than an unavailable model is an error instead of empty maps, and more than 10,000 scenes is rejected. `build_promise_payoff_ledger` also rejects a scene count, word counts or setup index that disagree with the supplied scenes.
- Breaking: depend on `bluepencil` 0.4 (replacing `bluepencil-core` 0.2) and `narrative-graph` 0.5; the type behind `manuscript::BluePencilReadability` and the re-exported crate path change to those of `bluepencil` 0.4.
- `ModelManifest::from_json` accepts the speaker export's manifest, which has no `labels`; `labels` defaults to empty.
- Opening analysis counts quotations without the speaker and narrative models, so its `quotation_candidates:*` diagnostics no longer depend on process-wide model state. The voice fingerprint argument of `analyzeOpening` only adds a diagnostic.
- A scene longer than Narrative Graph's 1 MiB text limit is analysed up to the last paragraph boundary within the limit and reports a `graph_text_limit` diagnostic instead of failing the analysis. The diagnostic appears only when the graph analysis ran on the prefix, and a paragraph break at the start of the text no longer prevents cutting at the last line break.
- Sentence segmentation keeps a speech tag with its quote, treats initials as abbreviations and splits on CJK, Arabic and Devanagari terminators; this changes sentence counts and everything derived from them.
- Genre detection uses real text only, applies a similarity floor and reports non-finite metrics as unassessed; explicit genre labels refine a present boolean, and genre labels and compliance share one alias table.
- The `heros_journey` template id seeds its structural beats in the promise ledger.
- Manuscript-scope finding fingerprints (`NL-STRUCTURE-MISSING-BEAT`) no longer depend on the scene list, so they survive scene edits; stored suppressions for these findings must be recorded once more. The editorial feedback digest prefix is `narrative-lens-editorial-v2`, so earlier Incorrect and Intentional dispositions resurface as recheck.
- Voice comparison uses fixed scales and measures word length in characters; same-sounding voice pairs and conversation edges are ordered deterministically.
- The `narrative-lens` CLI keeps its exit status when stdout is a closed pipe, and terminal and SARIF columns on line 1 exclude the byte order mark.
- The build fails on a missing or malformed word frequency table, and `build_freq_table.rs` is packaged.

### Deprecated

- Lossy unchecked wrappers, each superseded by its `_checked` function: `anachronism::analyze_scene`, `coreference::build_character_gender_map`, `ner::ner_extract_entities`, `ner::ner_extract_entities_batch`, `ner::ner_extract_persons`, `timeline::build_timeline`, `timeline::apply_overrides`, `dialogue::extract_dialogue` and `genre_compliance::check_genre_compliance`.

### Removed

- Breaking: unused `substrate::nlp` exports (`compute_tfidf`,
  `calculate_agency_ratio`, `calculate_micro_tension`,
  `calculate_stylometric_vector`, `dialogue_attributed_names`,
  `extract_character_names_regex`, `extract_character_mentions`, `NameMention`,
  `deduplicate_characters`, `merge_character_aliases`,
  `build_cooccurrence_edges`) and the unused `CharacterScenePoint`,
  `WriterNote` and `NoteSeverity` types.
- Breaking: enum variants no analyzer produces: `GapType::{MissingEmotionalTransition,
  UnderdevelopedRelationship, UnresolvedSubplot, UnmotivatedAction}`,
  `ViolationType::{ImpossibleKnowledge, ObjectContinuity, TemporalParadox,
  UnestablishedRelationship, PhysicalImpossibility}` and
  `WorldFact::{ObjectAt, TemporalOrdering}`.
- Breaking: the `types` module with `Options` and `AnalysisResult`, which had no fields or callers.
- Breaking: the stub analyses `continuity::mental_model::build_mental_model`, `craft::subtext::analyze_subtext` and `structure::thematic_argument::track_thematic_argument` with their result types, and the Node functions `buildMentalModel`, `analyzeSubtext` and `trackThematicArgument`.
- Breaking: fields that were constant or always empty. Causal analysis: `CausalLink.link_type` with `CausalLinkType`, `counterfactuals` with `Counterfactual`, and `plot_holes` with `PlotHole`. Epistemic analysis: `character_states` with `EpistemicState`, `peak_suspense_scene`, `information_density` and `manipulation_score`. Narrative entropy: `entropy_curve` with `EntropyPoint`, `entropy_rate_curve`, `subplot_integration` and `pacing_score`. Scene pacing: `entity_density`, `noun_density`, `information_novelty` and `action_density`, and the per-scene and average series built from them (also in the Node `PacingMetrics` input). Dialogue realism: `overall_realism` and `info_dump_count`. Promise ledger: `unearned_count` and `investment_curve`. Opening analysis: `promises_made`. Coreference: `pronoun_resolution_rate` (use `resolution_coverage`). `substrate::wordfreq::vocabulary_sophistication`.

### Fixed

- Characters and names: names ending in punctuation or written in caseless scripts are located; accented names stay whole; a possessive suffix is dropped from person candidates; `Mr.` and `Mrs.` of one surname remain separate characters; causal-engine names match as whole words; name evidence sits at the first word of quoted sentences and an attributed name counts once.
- Model windows: NER windows over the model token limit are split and retried, and a failing legacy chunk is retried row by row, so one over-limit text no longer fails the batch or blanks the rest; the NER cache evicts the least recently used entry. A required model policy is satisfied when no candidates exist to score.
- Continuity: promise resolutions located before their setup are flagged; foreshadow payoff status is reported independent of setup crowding; unspaced-script scenes are reported as outside the epistemic sentence gate; reader and character asymmetries need a supplied assertion on both sides; historical candidates follow scene position and a zero target year is unassessed; polysemous and mis-dated anachronism milestone words abstain; timeline hints require context for ambiguous month words, clock times and bare years; world-state location, lock, trap and possession patterns are tighter and facts are removed by key; the stale graph of pending scenes is ignored in `continuity_source`; the reasoning work limit is reported only when the budget is exhausted; the NLI `candidate_limit` diagnostic reports `model_input_bytes`.
- Craft and readability: Dale-Chall counts inflected and possessive forms of listed words as familiar, FKGL ignores wordless paragraphs, scene-break paragraphs no longer enter `per_paragraph_fkgl` as 0.0; spelling checks only English letters and keeps the earliest findings at the limit; adverb clusters exclude names and common non-adverbs; floating-head dialogue counts only bare quoted lines and recognises dash and guillemet speech; suspense and dialogue shifts are tokenised by words and paired quotes and bursts count once per run; more quote pair styles are recognised, the passive-voice stoplist is wider, word echoes cover the scene tail and characters are counted in content tokens; embedding lookups normalise apostrophes and the data-quality score counts non-space characters; spelling suggestion queries are lowercased like frequency lookups; genre descriptions are cached; prose examples are shared across scenes under one cap and cliches match as whole words; slow and fast scene lists agree with their labels; unique phrases are ranked by frequency before truncation; non-ASCII lexicon terms fold case; word frequencies keep ideographs and drop numbers.
- Opening and structure analysis read the first non-blank line, count punctuated names as introduced characters, and split narrator questions by sentence; theme scenes are embedded through the checked model path and theme scene quartiles are proportional.
- Reports: diagnostics are capped at the validation limit with a `finding_limit` diagnostic, composed inference explanations stay within the report limit, graph observations containing control characters are omitted, legacy confidence is sanitised in `adapt_explanation`, malformed inference rows are skipped when comparing reports, and `window_tokens` overflow in a model manifest is rejected. Cached local data is invalidated when an analysis fails midway. Conflict findings that rely on an inferred correspondence say so in their confidence method.
- Error messages restore the space before numbers.

### Security

- Update serde to 1.0.230 after 1.0.229 was yanked.

## [0.3.0] - 2026-12-07

### Security

- Update serde_json to 1.0.157 (RUSTSEC-2026-0649, RUSTSEC-2026-0650).

### Added

- Attach source-bound document evidence to retained manuscript sessions, including typed continuity states, temporal applicability, and alternative readings.
- Offer an optional source-to-finding continuity pass for Node callers with a completion provider. Its trace records grounding, semantic decisions, solver inputs, and uncertainty.
- Extract source-grounded state readings independently of a proposed conflict. Retained sessions can reuse completions bound to an explicit model revision.
- Ground completed movement, references to places, and the stated event that links a location change to another passage.

### Changed
- Narrative Graph now runs the narrative multi-task model (mentions, coreference, quotation speakers) under its `model` feature, which the `onnx` feature enables. The model configuration, manifests and verified identities are unchanged. Natively the model now runs on tract rather than ONNX Runtime; on the int8 export the two runtimes differ by about as much as ONNX Runtime does between its own optimization levels, so low-confidence links can change. `continuity::narrative::analyze_with_backend` and the `checked::narrative` window API are removed; `narrative_graph::narrative_model::analyze_with` drives the decoding over any window source. `continuity::narrative::analyze_with_check` takes a host check that can cancel between passes.
- Clarify capability ownership: Narrative Graph extracts, BluePencil measures, and Narrative Lens interprets manuscript structure and continuity. Compatibility adapters remain where the pinned dependencies lack reusable extraction APIs.
- Consolidate human documentation, move contracts and retained verification evidence out of `docs/`, and keep consumer examples separate from internal tools.

### Removed
- Retire corpus construction, extraction-model training, review-sheet, extraction benchmark, and superseded experiment utilities. Their immutable historical snapshot is [661f80c5f9d30a846937d3d7ab83f1ceb111824b](https://github.com/writerslogic/narrative-lens/tree/661f80c5f9d30a846937d3d7ab83f1ceb111824b); retained model loading and verification remain supported.

## [0.2.0] - 2026-10-28

### Added
- `manuscript` facade: coordinated findings with original-text evidence, author
  controls, coverage, chronology, incremental `AnalysisContext`, and revision
  comparison. Node exposes `analyzeManuscriptAsync`, `ManuscriptContext.analyzeAsync`,
  and `compareManuscriptReports` (`https://github.com/writerslogic/narrative-lens/blob/661f80c5f9d30a846937d3d7ab83f1ceb111824b/manuscript.d.ts`).
- `cli` feature and `narrative-lens` binary: text/Markdown adapter with terminal,
  JSON, and SARIF output, rule selection, baselines, `--fail-on`, and local model
  selection through `--model-root`/`--model-profile`.
- Author annotations the analyzers treat as ground truth: setup/resolution,
  truth/belief/knowledge, and communication events, validated against the source.
- Verified local model loading with pinned manifests (`loadVerifiedModel`), Ekman-7
  emotion classification, and SBERT/NER/NLI parity tests on wasm32-wasip1.
- `readability::analyze_smog` (McLaughlin 1969 block sampling) and the complete
  pinned Dale-Chall word list with offline provenance verification.
- Given-name gender table (`substrate::given_names`) and Unicode offset validation
  (`substrate::offsets`).
- Evaluation harness: synthetic finding fixtures, the LitBank development-split
  benchmark (`https://github.com/writerslogic/narrative-lens/blob/661f80c5f9d30a846937d3d7ab83f1ceb111824b/examples/evaluate_literary.rs`, `https://github.com/writerslogic/narrative-lens/blob/661f80c5f9d30a846937d3d7ab83f1ceb111824b/scripts/literary_benchmark.py`), and
  recorded Rust/Node performance measurements (`docs/EVALUATION.md`). Reported
  accuracy figures are development-split numbers used for tuning; the holdout split
  has not been scored.
- Release pipeline: `platform-assurance.yml` builds, installs, and smoke-tests the
  assembled tarballs on every declared target and Node 18-26 line; `release.yml`
  publishes only tarballs whose digests and smoke attestations match; crate
  publication requires the release tag to match `Cargo.toml`.
- Component and release-integrity test suites; wasm32 component tests in CI.

### Changed
- Coreference: `they`/`them` binds only to a character whose gender hint is
  `neutral`, a new accepted value alongside `male`/`female`/`unknown`. Without a
  neutral hint the pronoun stays unresolved.
- `build_character_gender_map` / `buildCharacterGenderMap` genders cast names with
  a gendered honorific or a listed given name without textual pronoun evidence;
  other names still need nearby pronouns. The map never emits `neutral`.
- Character entities prefer the fuller canonical (`Hester Prynne` over `Hester`).
  Entity IDs are unchanged, but persisted `EntityCorrection` bins keyed by an old
  bare canonical may land in a different bin.
- Narrative pronoun chains continue across quoted dialogue, and cast entries that
  prefix one another form one alias group, so `resolvedTo` strings for pronouns
  may differ from 0.1.0.
- Minimum supported Rust is 1.89 for the core crate (1.92 for native ONNX, 1.91 for
  wasm ONNX). `ort` is pinned to 2.0.0-rc.15 and `Cargo.lock` is committed.
- Unearned-payoff detection segments climactic sentences with the shared sentence
  splitter instead of splitting on periods.

### Deprecated
- `continuity::epistemic_engine::ReaderEpistemicState`, `manuscript::finding::adapt_explanation`,
  `manuscript::Scene::from_timeline`, `types::Options`, and `types::AnalysisResult` have no
  callers and will be removed in 0.3.0.

### Removed
- Uncalled public helpers: the atmosphere/sensory analysis in `substrate::text`
  (`analyze_atmosphere`, `detect_sensory_words`, `compute_sensory_balance`, `grounding_words`
  and their types), the numeric helpers and duplicate `Genre`/`split_sentences` in
  `substrate::utils`, `common_types::safe_substr`, `text::count_paragraphs`,
  `voice::build_voice_profile_py`/`compare_voices_py`, `pacing::get_action_verbs`/
  `enrich_with_info_density`, and `emotion::classify_text`/`classify_batch`.
- Audit evidence under `docs/audit-2026-10-27/`; the referenced measurement files moved to
  `https://github.com/writerslogic/narrative-lens/blob/661f80c5f9d30a846937d3d7ab83f1ceb111824b/docs/benchmarks/evidence/`, and the benchmark scripts now write new reports to
  `target/evaluation/`.
- `scripts/create_evaluation_v2.mjs`; the fixture it generated is frozen in the repo.

### Fixed
- Supply-chain hardening: pinned action SHAs, `cargo deny` with unsound advisories
  denied, provenance-checked fixtures and readability resources.
- `sha2` 0.11 for the `onnx` feature, which moves `block-buffer` past GHSA-qwgh-2vcv-g2f7.

## [0.1.0] - 2026-09-15

### Added
- Initial extraction of the craft, structure, and continuity analyzers from Emathy's
  meaning engine into a standalone crate.

[Unreleased]: https://github.com/writerslogic/narrative-lens/compare/v0.12.0...HEAD
[0.12.0]: https://github.com/writerslogic/narrative-lens/compare/v0.11.0...v0.12.0
[0.11.0]: https://github.com/writerslogic/narrative-lens/compare/v0.10.0...v0.11.0
[0.6.0]: https://github.com/writerslogic/narrative-lens/compare/v0.5.0...v0.6.0
[0.5.0]: https://github.com/writerslogic/narrative-lens/compare/v0.4.0...v0.5.0
[0.4.1]: https://github.com/writerslogic/narrative-lens/compare/v0.4.0...v0.4.1
[0.4.0]: https://github.com/writerslogic/narrative-lens/compare/v0.3.0...v0.4.0
[0.3.0]: https://github.com/writerslogic/narrative-lens/compare/v0.2.0...v0.3.0
[0.2.0]: https://github.com/writerslogic/narrative-lens/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/writerslogic/narrative-lens/releases/tag/v0.1.0
