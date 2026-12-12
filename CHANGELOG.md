# Changelog

Format: [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) +
[Conventional Commits](https://www.conventionalcommits.org/).

## [Unreleased]

### Added

- `docs/INTEGRATION.md` "Speaker attribution" documents every field StoryLogic receives for a dialogue line (byte and UTF-16 span, speaker name, character id, probability, basis, model identity), unscored quotations and over-limit texts; `tests/speaker_contract.rs` pins the serialized shape.
- Dialogue extraction asks the speaker model (`continuity::speakers`) for quotation speakers first, then the narrative model for the quotations it did not score, then the heuristics. `LocatedDialogueLine` gains `speakerCharacter` (the graph character id), `probability` and `basis` (`SpeakerBasis`: `speaker_model`, `narrative_model`, `heuristic`). Quotations are matched to the model by byte span. An explicit speech tag still names the speaker; when the model names the same character the line keeps the model's `probability`, `speakerCharacter` and `basis`, and a tag the model contradicts adds the `speaker_tag_model_disagreement` diagnostic. A model character maps to the one cast entry whose name it equals or shares as whole words; `speakerCharacter` is unique within one extraction only. `DialogueExtractionResult.modelIdentity` is present only when a line has a model basis, and `narrativeModelIdentity` identifies the narrative model when both models attributed lines. `speakers::analyze_identified` returns an analysis with the identity of the model that produced it.
- `ModelKind::SpeakerMultihead` (`speaker_multihead`) and `ModelProfile::SpeakerMultiheadV1`: `ModelManifest` carries the speaker model's `rosterSlots`, `quantization` and `inputs`, and `ModelIdentity::model_id()` returns the verified model digest.
- `continuity::speakers` (feature `onnx`): `configure`/`configure_directory` through `onnx::set_model_*_verified`, `available`, `identity`, `analyze` and the `plan`, `run_window` and `decode` window API over Narrative Graph's `SpeakerModel`; a result is rejected when the model is replaced during analysis.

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

### Changed

- Breaking: `ModelManifest` gains the public fields `roster_slots`, `quantization` and `inputs`, `LocatedDialogueLine` gains `speaker_character`, `probability` and `basis`, and `DialogueExtractionResult` gains `narrative_model_identity`; struct literals and exhaustive destructuring of these types must be updated. The re-exported `narrative-graph` types are those of 0.5.
- `ModelManifest::from_json` accepts the speaker export's manifest, which has no `labels`; `labels` defaults to empty.
- Opening analysis counts quotations without the speaker and narrative models, so its `quotation_candidates:*` diagnostics no longer depend on process-wide model state.
- Depend on `bluepencil` 0.4 (replacing `bluepencil-core` 0.2) and `narrative-graph` 0.5.
- A scene longer than Narrative Graph's 1 MiB text limit is analysed up to the last paragraph boundary within the limit and reports a `graph_text_limit` diagnostic instead of failing the analysis. The diagnostic appears only when the graph analysis ran on the prefix, and a paragraph break at the start of the text no longer prevents cutting at the last line break.
- Breaking: `Error` is `#[non_exhaustive]`.
- Breaking: `validate_structure` and `suggest_best_template` return an error for empty or
  non-finite tensions; beats match only inside their position window or by a whole-phrase
  purpose label, so health and the suggested template change.
- Breaking: `build_promise_payoff_ledger` and `theme::detect_themes_smart` return `Result`;
  `ModelKind` and `FailureKind` are `#[non_exhaustive]`; `Error` implements
  `From<ModelFailure>`.
- The `heros_journey` template id seeds its structural beats in the promise ledger.
- Sentence segmentation keeps a speech tag with its quote, treats initials as abbreviations
  and splits on CJK, Arabic and Devanagari terminators; this changes sentence counts and
  everything derived from them.

## [0.3.0] - 2026-12-07

### Security

- Update serde_json to 1.0.157 (RUSTSEC-2026-0649, RUSTSEC-2026-0650).

### Added

- Attach source-bound document evidence to retained manuscript sessions, including typed continuity states, temporal applicability, and alternative readings.
- Offer an optional source-to-finding continuity pass for Node callers with a completion provider. Its trace records grounding, semantic decisions, solver inputs, and uncertainty.
- Extract source-grounded state readings independently of a proposed conflict. Retained sessions can reuse completions bound to an explicit model revision.
- Ground completed movement, references to places, and the stated event that links a location change to another passage.

### Changed
- Narrative Graph now runs the narrative multi-task model (mentions, coreference, quotation speakers) under its `model` feature, which the `onnx` feature enables. The model configuration, manifests and verified identities are unchanged. Natively the model now runs on tract rather than ONNX Runtime; on the int8 export the two runtimes differ by about as much as ONNX Runtime does between its own optimization levels, so low-confidence links can change. `continuity::narrative::analyze_with_backend` and the `checked::narrative` window API are removed; `narrative_graph::narrative_model::analyze_with` drives the decoding over any window source.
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

[Unreleased]: https://github.com/writerslogic/narrative-lens/compare/v0.2.0...HEAD
[0.2.0]: https://github.com/writerslogic/narrative-lens/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/writerslogic/narrative-lens/releases/tag/v0.1.0
