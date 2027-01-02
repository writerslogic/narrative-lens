# Integration

## Requirements

| Target | Minimum |
| --- | --- |
| Rust core, `cli`, `bindings` | Rust 1.89 |
| Native ONNX | Rust 1.92 |
| wasm32 ONNX (`tract`) | Rust 1.91 |
| Node | Node.js 18 or later; packaged addons cover macOS x64/arm64, Linux x64 glibc, and Windows x64 MSVC |

Default Rust and Node analysis is local and needs no model, API key, or network access. Narrative Graph and BluePencil provide selected low-level primitives; see [capability ownership](ARCHITECTURE.md#boundaries) for the boundary.

## Rust

```toml
[dependencies]
narrative-lens = "0.12.0"
```

Standalone functions live under `craft`, `structure`, and `continuity`. For coordinated reports, construct `manuscript::Manuscript` and call `manuscript::analyze_manuscript`; reuse `AnalysisContext` for revisions when appropriate. The [Rust manuscript example](../examples/manuscript.rs) demonstrates the facade.

## Node

```sh
npm install narrative-lens
```

```js
import { analyzeManuscriptAsync } from 'narrative-lens';
const report = await analyzeManuscriptAsync({
  documentId: 'novel', scenes: [{ id: 'one', text: 'She was was tired.' }],
});
```

The package exports CommonJS and ESM entry points and includes four native addon targets. Async facade calls run analysis on libuv workers; JSON conversion and result materialization still use the event loop. See the [Node manuscript example](../examples/manuscript.mjs).

## Language

Set `configuration.language` to the prose's BCP 47 tag, such as `es` or `pt-BR`; it defaults to `en`. Narrative Graph reads English, Spanish, Portuguese, Italian, German, French and Chinese and falls back to its English reader for other languages. Outside English only `NL-GRAMMAR-WHITESPACE`, `NL-PROSE-LEXICON` and `NL-PACING-LONG` are assessed, and `NL-PACING-LONG` is not assessed in scripts written without spaces between words. `NL-VOICE-NARRATOR` and `NL-GRAMMAR-REPETITION` are also assessed in German, French, Spanish, Italian and Portuguese from each scene's parse: set `scene.words` to its Universal Dependencies words, each with `span` (the UTF-8 byte range of the token that spells it, in order), `upos`, `feats`, `deprel`, `head` (the index of its governor among the scene's words, absent for a root) and `lemma`. Narrative Graph's `ud` feature produces them (`UdModel::parse`), and Lens can run it: with the `ud` feature, `SceneParser::new(model).fill(&mut manuscript)` parses each scene without words in the model's language and reuses the parse of a scene whose text has not changed since its last call; the CLI takes `--parser-model FILE`, and Node's `ManuscriptContext` takes `loadParser(path)`. Models (`.ngud`, one per language) are not bundled. Scenes without words are left out of both rules, with the coverage reason `scenes_without_a_parse`. A `ManuscriptSession` text edit drops the scene's words, since they describe the old text; send the new parse with a `Replace` edit. Chosen rules the language leaves out are listed in a `language` coverage entry with the reason `language_not_supported`.

## Spelling

Default review gives priority to corrections used elsewhere in the same scene. A swap or doubled letter can identify a rare dictionary word even when the frequency table omits it. Short ambiguous substitutions and plausible inflections need stronger evidence. The review also checks for missing spaces and leaves out likely dialect and language switches. Explicitly include `NL-GRAMMAR-SPELLING` in `configuration.rules` for broader dictionary suggestions. An explicit rule list selects only the listed rules.

## Continuous manuscript analysis

Keep one `ManuscriptSession` per open manuscript. Submit a manuscript once, then send revision-checked scene edits and call `step` on the application's schedule. A text edit uses half-open UTF-16 offsets into the scene at the expected revision. Structural edits use scene IDs and zero-based discourse positions. The session reports removals immediately after an edit. Apply upserts by fingerprint and check the revision on each delta. A cancelled step may include work that completed before cancellation.

For standalone analysis, use `ManuscriptSession::new` in Rust or `new ManuscriptSession()` in Node. A session can read missing inputs locally. `set_upstream` replaces both inputs. Use `patch_upstream` to update either one while preserving the other. Reattaching equal data with the same source keeps the revision.

Use `ManuscriptSession::hosted` or `new ManuscriptSession({ hosted: true })` when the application supplies all readings. Missing evidence stays missing. The session reports the affected scenes and defers dependent findings.

1. Get `input_request(revision, id)` or `inputRequest(revision, id)` **before** starting either reader. Keep its text revision, sources, measurement request and optional grammar selection with the job. Each source binds the SHA-256 of the exact scene bytes to the reader and settings. Include any Graph coverage gaps and append a unique `:suffix` to the method for external settings or corrections.
2. Attach each result with `patch_upstream` or `patchUpstream` at the current session revision. Send the original text revision and corresponding source. In Rust, use `SceneMeasurements::from_bluepencil` with measurements and grammar from one engine sequence. In Node, pass `{ measurements: { measurements, grammar }, readabilitySource }` or `{ narrativeUtf16: document, narrativeSource }` alongside `sceneId` and `textRevision`. Use `narrative` for Graph byte coordinates. Omit an unchanged input and pass `null` to withdraw it.
3. Use `scene_inputs` or `sceneInputs` to inspect coverage and revisions. A language change withdraws supplied Graph evidence. Apply author feedback in the host's Graph job and send the new reading. Hosted sessions reject `set_graph_feedback` and replacements without source metadata.

Rust callers can borrow current scene readings with `scene` and inspect sentence ranges and narration with `sentences`. After stepping, `state_findings` compares English scenes using optional story days and clock minutes. It returns quoted byte ranges, unassessed scenes and a truncation flag. A gap stops comparisons across that scene. The `continuity::story_rules` module also supports claim comparisons, relationship histories and dialogue beliefs.

Run `step_with_backend` on a worker. Advance the backend revision when weights, tokenization or inference settings change. Use `Cancellation::from_flag` for superseded jobs. Do inference outside database transactions and session locks, then recheck the project, sources, settings and Lens revision before publication. Node sessions also run analysis on a worker. Localized edits transfer only the scene ID, coordinates and replacement text.

### Document evidence

Use `setNarrativeEvidence(revision, payload)` for propositions and links extracted across scenes. Build the extraction text by joining the submitted scene texts in discourse order with exactly two LF bytes. The payload's `source` contains an `extractionId`, the lowercase SHA-256 of that UTF-8 text, and the array returned by `narrativeSourceScenes(revision)`. Submit the result against the same revision.

Each `statement` in `statements` has an occurrence ID, a half-open document UTF-8 `span`, a fact, and `semantics.scope`. An optional `trigger` uses the same coordinates and lies within the statement. Each item in `relations` has its own ID and kind, the two statement IDs in `from` and `to`, and the document coordinates of its `cue`. Each span has one original scene owner. A link can connect different scene owners and have its cue in a third scene. For an extraction clause that crosses a scene boundary, use its exact predicate span as the statement anchor. The report maps every observation and cue to half-open scene-local UTF-8 and UTF-16 ranges. [Input and report schema](../contracts/manuscript.schema.json)

An accepted extraction replaces the scene-derived observations for the narrative dependency rule. Scene measurements, other analyzers, and existing annotations retain their entry points. Text changes, scene insertion, removal, or movement, and changes to character identities invalidate the extraction. After reacquiring source versions and extracting the new text, attach the replacement. A stale or invalid replacement leaves the current session intact. Pass `null` to clear the supplied extraction. Use persistent occurrence and relation IDs when their semantic references survive an edit. Rust callers can use `ManuscriptSession::set_narrative_evidence` or `AnalysisContext::analyze_with_document_evidence`.

Rust callers with a whole-document `narrative_graph::DocumentAnalysis` can call `ManuscriptSession::set_graph_document(revision, extraction_id, source_sha256, &graph)`. Analyze the exact scene texts joined in discourse order with two LF bytes and pass the lowercase SHA-256 of those UTF-8 bytes. The method checks that digest, then projects propositions, assertion scope, state changes, dated intervals, and source-cued links through the revision-checked document evidence path. For longer manuscripts, call `manuscript::extract_graph(&text, &options)` on the joined text. Lens runs Graph on sections of at most 1 MiB, preferring paragraph breaks, and restores all evidence to the original UTF-8 byte coordinates. Graph carries English name evidence forward. At each boundary Lens asks Graph to read the complete passage between the nearest propositions, with up to 4 KiB of surrounding context on each side. It keeps a cross-boundary link only when both propositions match the original readings, including actor, speaker and modality. Links can be missed if the endpoints and intervening prose exceed one Graph input or the readings disagree. Character profiles and aggregates remain local to each section.

For an oversized scene, `ManuscriptSession::set_graph_feedback` accepts shared settings such as narrator, names and cancellation. Use `set_graph_feedback_by_section` for mention, speaker or addressee spans. The callback gets a scene-relative UTF-8 byte offset, a slice of the original text and the learned Graph context. Supply ranges relative to that slice. Boundary checks can overlap sections, so use the offset for each call. A failed section leaves the previous evidence and revision intact.

Lens links states across scenes through Graph’s entity IDs and unambiguous character mentions at the exact holder span. Unresolved holders stay local to each scene. Use `configuration.entityCorrections` to assign two exact phrases to the same canonical name when the author confirms they identify one person or object. The latest decision for a phrase takes precedence.

Scene analysis uses the scene’s `chronology` when supplied. Otherwise it can order state observations by explicit years or ISO dates in Graph’s time arguments. Overlapping years leave the order unresolved. A change from quiet to restless ends the evidence for quiet until another passage restores it. Each transition still needs independent support for its prior state.

The report's `evidenceSource` identifies the active extraction, even when observations and conclusions are reusable. The `relations` table retains directed endpoints and cue evidence. Inferences cite observations and relations through `proofs` or `counterproofs`. Each entry is a conjunction of required sources with the anchor implicit. Multiple entries give alternative witnesses. [Semantics and evaluation](DOCUMENT_REASONING.md)

Callers select a phase and can prioritize visible scene IDs. `visibleOnly` caps the step at local work even after all scenes are locally ready. Work units are local scenes or global passes. The elapsed limit is cooperative at work boundaries, including model batches. The retained-byte budget covers cached analysis and supplied evidence. Source text, published report and finding objects, temporary work and model weights have separate lifetimes. While model work remains pending, `currentReport` returns a provisional report. When a step's time runs out during model work, the step publishes the model findings it has so far, and its `nli` coverage entry gives the number of pairs checked and the diagnostic `deep_analysis_pending`. Each further step checks more pairs, those in visible scenes first and at least one batch whatever the time limit, until the session reaches `deep`. When `retainedBytes` leaves no room to keep the scores between steps, one step checks every pair, past the time limit; it can still be cancelled. Show the findings of each delta as they arrive. The finished report is the same as that of one uninterrupted analysis. `currentFindings` returns the findings still supported by the current revision.

NLI retrieves opposing observations using proposition identity, chronology lanes and evidence boundaries. A retained proposition index refreshes edited scenes and the neighboring observations they affect. Deltas expose the number of scenes refreshed through `semanticScenesRefreshed`. `nliWindowScenes` remains accepted for configuration compatibility. `nliPairs`, `nliSentencesPerScene` and `modelInputBytes` bound inference and appear in coverage when they limit input.

Scene `chronology` gives each scene a `lane` and a `key`. Scenes order within a lane by comparing keys as strings, byte by byte, so `"10"` sorts before `"2"`. Use zero-padded keys of equal width for numeric order.

## Editorial feedback

Call `editorialReview(revision, request)` on a Node session or `editorial_review` in Rust. The review presents current findings with the source evidence, analyzer method, its limitations, the reader-facing consequence and a revision option. Coverage and assessment indicate how much analysis has run. Visible scenes and explicitly focused rules guide ranking. Consequential continuity findings retain priority. A model suggestion with the same source pair as a visible explicit continuity finding is combined into one review item by default.

Connect your existing author review action to `recordFeedback` with the current revision, finding fingerprint, drafting stage and verdict. `useful` and `too_broad` gradually adjust priority for that rule at that drafting stage. The learning window uses up to 24 recent distinct judgments per rule and stage. `incorrect` and `intentional` mark an exact finding as reviewed; `defer` applies at the selected stage. Source changes make an exact decision eligible for another review. Raw reports and confidence scores stay available alongside the editorial view.

Set `viewpoint` on a scene to the name of its viewpoint character when the author has recorded one. `NL-VOICE-NARRATOR` checks the narration against it. List other names for the character as `entityCorrections` assigned to the same name. Leave it out when two characters share the name. The record can be the mistake, so present the finding as a question.

StoryLogic or another caller persists the document-bound `feedbackSnapshot` and restores it into the next session. Use `forgetFeedback` to undo a recorded decision. Changes to analysis input still use the manuscript controls, such as identity corrections and scene intentions. Confirmed story facts belong in the existing structured author proposition and knowledge-event APIs, where truth, actor, and applicability can be declared explicitly.

## Local models

Enable Cargo feature `onnx` for optional SBERT embeddings, named-entity recognition, natural-language inference, and emotion analysis. Supply `model.onnx` and `tokenizer.json` explicitly through the model setters or verified loader; weights are not bundled, discovered, or downloaded. Native targets use ONNX Runtime (`ort`) for these models and `tract` for the Narrative Graph multi-task model (mentions, coreference, quotation speakers); wasm32 uses `tract` for all of them. Compatibility depends on the model profile, tokenizer settings, labels, and target runtime. The verified loader checks byte hashes and declared preprocessing/profile metadata; that check is not an accuracy guarantee. Legacy setters are unverified. Consult [Architecture](ARCHITECTURE.md) and the public model types before selecting an export.

## Speaker attribution

`craft::dialogue::extract_dialogue_checked(text, scene_id, cast, options)` returns a `DialogueExtractionResult` (camelCase JSON). The speaker model (`continuity::speakers`, feature `onnx`) is asked first, then the narrative model for the quotations the speaker model did not score. Where an explicit speech tag resolves, the tag names the speaker (`line.method` is `explicit_tag`). When the model names the same character as the tag, the line also carries the model's `probability`, `speakerCharacter` and `basis`; when it names another character, the tag stands, the line keeps the `heuristic` basis without probability, and `diagnostics` gains `speaker_tag_model_disagreement`. Quotations without a resolved tag take the model's speaker, and the proximity and alternation rules fill what no model scores. Without a configured model, every attributed line has the `heuristic` basis.

Fields of `DialogueExtractionResult`:

| Field | Type | Meaning |
| --- | --- | --- |
| `availability` | `"complete"`, `"partial"`, `"unavailable"` | `partial` when `diagnostics` holds a model fallback, an unattributed quotation, an unverified heuristic speaker, a tag and model that disagree, or an unresolved or conflicting adjacent speech tag (a line a model attributed can still be `partial` for that reason). |
| `diagnostics` | string[] | Sorted, de-duplicated codes (see below). |
| `lines` | `LocatedDialogueLine[]` | One per quotation, sorted by `range.byteStart`. |
| `modelIdentity` | `ModelIdentity`, absent when no line has a model basis | The verified model behind the lines with a model basis: the speaker model when any line has basis `speaker_model`, otherwise the narrative model. A model that was consulted but attributed no line is not reported. |
| `narrativeModelIdentity` | `ModelIdentity`, absent unless both models attributed lines | The narrative model, when lines with basis `narrative_model` occur beside lines with basis `speaker_model`. Bind each line to the model its `basis` names; cache a `narrative_model` line by this identity, not by `modelIdentity`. |

Fields of each `LocatedDialogueLine`:

| Field | Type | Unit or values | Meaning |
| --- | --- | --- | --- |
| `range` | `TextRange` | `byteStart`/`byteEnd`: UTF-8 bytes; `utf16Start`/`utf16End`: UTF-16 code units; zero-based, half-open, into the exact scene text | The quotation, without its delimiters or outside whitespace. |
| `quotationRange`, `attributionRange` | `TextRange` or null | same | The full quoted scope and the speech tag, when there is one. |
| `line.quote` | string | | The text selected by `range`. |
| `line.speaker` | string | A cast name, a name the model read from the text, or `"Unknown"` | The speaker name. A model character is mapped to the one cast entry whose name equals the model's name or alias or contains it as whole words ("Mara" for "Mara Quill"); with no such entry or several, the model's own name is reported. |
| `speakerCharacter` | string, absent unless the basis is `speaker_model` | The speaker model's character id for `line.speaker` | Stable only within one analysis of one text; the same character can have another id in another scene, so it is not a cross-scene key. Key a book on `line.speaker` with the cast. |
| `probability` | number, absent for heuristic attribution and for a tag the model contradicts | 0 to 1 | The model's probability of this speaker. |
| `line.confidence` | number | 0 to 1 | Uncalibrated rule weight or model probability; never a calibrated probability for heuristic lines. |
| `basis` | `"speaker_model"`, `"narrative_model"`, `"heuristic"`, absent when no speaker was found | | What attributed the speaker. New values may be added. |
| `line.method` | string | | The rule or model that produced `line.speaker`. |
| `line.tagVerb` | string, absent without an explicit speech tag | | The tag's speech verb. |
| `line.sceneId` | integer | | The caller's scene id. |
| `kind` | `"direct"`, `"indirect"` | | Quoted or reported speech. |

Fields of `modelIdentity`: `kind` (`"speaker_multihead"` or `"narrative_multitask"`), `verification` (`"verified_manifest_v1"` or `"unverified_legacy"`) and `manifest`, which for a verified model holds `modelSha256` and `tokenizerSha256` (lowercase hex SHA-256 of the model and tokenizer files), `maxTokens`, `paddingTokenId`, `profile`, and for the speaker model `rosterSlots`, `quantization` (`"none"`, `"weight_only_int8"`) and `inputs`. `ModelIdentity::model_id()` returns `modelSha256`; it is the key to bind a cached result to the model. An identity is evidence of provenance, not of accuracy. Reported accuracy for a model is an aggregate over its evaluation set and does not predict a single line.

Quotations without a model score. The speaker model lists every quotation it finds; a quotation that no scoring window covered has no model answer, so the next source is asked. A line with no speaker from any source has `line.speaker` `"Unknown"`, no `basis`, and adds `speaker_attribution_incomplete` to `diagnostics`. Lines attributed by `proximity` or `pattern` rules add `heuristic_speakers_unverified`. Treat `heuristic` lines as unverified.

Texts above the limits. Narrative Graph refuses text longer than 1 MiB (1,048,576 bytes) for the speaker and narrative models. Dialogue extraction then does not fail: each refusal appears in `diagnostics` as `model_fallback:<code>` (for example `model_fallback:speaker_text_limit`), `availability` is `partial`, and no line has a model basis for the whole text. Lines with an explicit tag or a proximity or alternation match keep the `heuristic` basis; the others are `"Unknown"` with no basis. A model that is not configured adds no diagnostic. A text of exactly 1 MiB is still attributed by the model. Extraction itself rejects a scene text above 16 MiB or a cast above 256 names with an error. The manuscript facade reads oversized scenes in sections and reports `graph_text_limit` when it does. Run a model-backed check with `LENS_SPEAKER_MODEL` (a model directory) and `LENS_SPEAKER_TEXT` (a text file); weights and text are never bundled. `tests/speaker_contract.rs` pins this JSON shape.

## CLI

The optional Cargo `cli` feature builds `narrative-lens`, a filesystem adapter for text and Markdown. It emits terminal, JSON, or SARIF results and supports rule selection, suppressions, severity thresholds, baselines, and failure thresholds. Run `narrative-lens --help` for current flags.

For optional neural coreference, place a pinned `narrative_multitask_v1` export's `model.onnx` and `tokenizer.json` under `models/narrative-multitask-onnx/`. An ONNX-enabled CLI accepts the model root and its manifest. Narrative Graph runs the model on tract after checking both files against the manifest digests.

```sh
narrative-lens --coreference --model-root models --model-profile pins.json chapter.txt
```

The JSON report includes mention links by scene ID, source ranges, and the verified model identity. With no model, `--coreference --characters Alice,Jane` uses the existing heuristic resolver. Node callers can load the same manifest with `await loadVerifiedModel('narrative_multitask', 'models', manifest)` before calling `resolveCoreferences`. The published v2 model includes the tokenizer and manifest. [Pinned artifact hashes](https://github.com/writerslogic/narrative-lens/blob/c24447ec5f2f3e37d46051f9e2e9fa13e6a60264/docs/benchmarks/narrative-model-source.json)

## Declarations and package

Node declarations are generated from the Rust bindings and result contracts; JSON schemas in [`contracts/`](../contracts/) are used by contract validation. The npm `files` allowlist includes runtime entry points, declarations, notices, and the four supported native addons while excluding development material. Release workflows validate packed artifacts on supported platforms before publication.

## Narrative reasoning and revisions

The manuscript report’s `narrative` field contains ordered passage observations, evidence-linked inferences and scene progression. Each inference identifies its anchor, supporting and conflicting observation indices, status and explanation. Logical subjects include actor knowledge, belief, intention, testimony, narration and author truth. A telling can explain a later knowledge claim. Recipient uptake needs its own evidence. Reader signals describe disclosed information. Use `readerThrough(revision, sceneId)` to get signals available through one scene.

Narrative Graph supplies the automatic observations. The engine can link a proposal to a subsequent marriage account involving the same parties, reconcile a character’s statement with an earlier position, and distinguish an explicit causal connective from temporal succession. Source-bound annotations extend the upstream vocabulary. Rust snapshot callers can supply graphs, measurements and annotations together through `AnalysisContext::analyze_with_evidence`. A session accepts annotations as a revision-checked scene edit. For example, a decision to destroy a letter can require the character’s prior knowledge of its contents.

```js
await session.update(revision, {
  kind: 'annotate', sceneId: 'furnace', textRevision: 1,
  observations: [{
    id: 'destroy-letter',
    source: { sceneId: 'furnace', utf16Start: 0, utf16End: 22, quote: 'She burned the letter.' },
    fact: { role: 'decision', actor: 'mara', thread: 'destroy the letter' },
    premises: [{ relation: 'prerequisite', fact: {
      role: 'knowledge', actor: 'mara', thread: 'who signed the letter'
    } }]
  }]
})
```

Use stable proposition names and canonical participant IDs. Replacing a scene’s annotations is atomic. Splices rebase intact passages and retract overlapping annotations. Author truth is private unless explicitly marked `readerVisible`. Optional story intervals bound the onset of a state using lexically ordered keys within a lane and perspective. A `validThrough` key limits how long that observation can establish a premise, inclusively. Overlap and unrelated timelines can leave prerequisites indeterminate. An explicitly nonlinear manuscript without comparable times supports within-scene ordering. Open questions remain open through the supplied ending unless there is affirmative evidence of abandonment.

The `NL-NARRATIVE-DEPENDENCY` rule selects the reading and its root findings. Its score records an exact failed evidence requirement. Narrative inference uses categorical support, without probability estimates. For a dependency, the anchor and its distinct premise rows are jointly required. Witnesses within a positive premise row are alternatives. The report retains up to twelve representative witnesses per state or signal class. Reanalysis considers older witnesses when recent evidence is withdrawn. An inference’s optional `supportGroups` lists exclusive ends of jointly required witness groups within `support`. Additional passages give context. `narrativeImpacts` compares these explanations across revisions, including surviving witnesses and downstream dependencies reached through `via`. Quote and scene references locate each path in the two reports. For nonblocking storage, `currentReportJson()` returns the revision/report tuple as serialized JSON. `sceneObservations` accesses locally prepared evidence before the global reading is ready. A step that analyzes changed scenes publishes their local findings first. For scenes without supplied Graph evidence, the next step, at `local` priority or above, reads that evidence, visible scenes first. Until then `sceneObservations` and `sceneGraphEvidence` have no extracted evidence for those scenes. Steps with `visibleOnly` leave it unread.
## Continuity rules for annotated stories

`continuity::story_rules` (Rust only) checks what a writer recorded against scene dates, reading order and the prose. Every rule is deterministic and returns the passages behind each finding.

| Function | Finds | Two scenes are ordered by |
|---|---|---|
| `knowledge_findings` | a character passing on a fact before learning it, or a value they learned was wrong; two characters in one scene knowing opposite values | story time, an undated scene standing at the latest time read so far |
| `causal_findings` | an effect dated before an ancestor cause behind undated links; an undated effect told before its cause; a cause whose passage was cut or moved | day; reading order only when a date is missing |
| `effect_before_cause_findings` | one link dated at both ends with the effect first | the start times given |
| `cue_findings` | a secret stated before it is told "for the first time"; an item out of reach and then used (English) | day when both are dated and differ, otherwise reading order |
| `declared_fact_findings` | narration that contradicts a recorded fact (English) | the fact's bounds |

Scene and annotation ids are strings and sort as strings. Pass UUIDs in one form, such as lowercase with hyphens, or the order of findings changes. Leave out an annotation whose quotation is no longer in the prose, except a cause given to `causal_findings`, which looks for the missing passage.

A `DeclaredFact` can be about anything: the prose is searched for the writer's own label. `FactKind` says how to compare the value. `Choice` and `Entity` need the other values it could have been, `State` takes the acts the state rules out, and `Text` is never assessed. A finding needs the narrator to state another value for the same named person in wording the reader fully recognizes, so most paraphrases, all pronouns and all speech are missed. `FactReport::unassessed` lists facts that were not checked, with the reason; a fact in neither list was checked and not contradicted.

Precision was checked by hand on what the readers took from 84 public-domain novels (218,306 narration sentences). The novels have no character sheets, so this measures whether a sentence was read correctly, not whether a writer would agree with a finding. Four more colour readings came from labels the run invented and nobody would record, such as "locks were", and are left out.

| Reader | Readings | Correct |
|---|---|---|
| Eye and hair colour | 4 | 4 |
| Colour of anything else | 9 | 9 |
| State: acts such as running, speaking, or using an arm | 86 | 86 |
| Choice | 47 sentences of a form it reads | not measured: only two named something a choice list would hold, an occupation |
| Age, count, date, entity | 0 | not measured: fixtures only |

To repeat the run, set `NARRATIVE_LENS_NOVELS` to the folders of text files and run the ignored test `continuity::story_rules::declared_facts::tests::novels`.

## Semantic continuity analysis

`analyzeManuscriptContinuity(manuscript, provider, { model })` runs a source-backed continuity review for location, custody, and knowledge. For a retained manuscript, call `session.analyzeContinuity(revision, provider, { model })` and use the returned revision for edits. The provider accepts an OpenAI-compatible JSON-schema completion request and an abort signal.

```js
import { ManuscriptSession } from 'narrative-lens'

const session = new ManuscriptSession()
const revision = await session.submit(manuscript)
const provider = async (request, { signal }) => {
  const response = await fetch('http://127.0.0.1:8080/v1/chat/completions', {
    method: 'POST',
    headers: { 'content-type': 'application/json' },
    body: JSON.stringify(request),
    signal,
  })
  if (!response.ok) throw new Error(`Continuity provider HTTP ${response.status}`)
  return response.json()
}
const result = await session.analyzeContinuity(revision, provider, { model: localModel })
console.log(result.trace.findings)
```

The provider receives text from bounded source windows, including Graph predictions for interpretation. The trace records the source passages, Graph coordinates, proposed pairs, separately interpreted assertions, validation decisions, and evidence admitted to Lens. `report` contains the standard manuscript output at the returned revision. `projectionDelta` records installation of the model projection alongside existing evidence and `analysisDelta` records the final session step. Source or Graph changes invalidate the revision-bound model projection. Run the analysis again when the caller needs model-assisted findings for the new revision.

Each pair needs grounded state meanings, common identity, and a supported story-time link. Compatible transitions, attribution, and unresolved interpretations remain visible in the trace. Source windows and the manuscript's `modelInputBytes` and `nliPairs` limits bound the work. Cross-window and omitted passages have incomplete coverage. `witnessPairs` is an optional diagnostic input using one-based passage numbers. It bypasses proposal generation and retains the same interpretation and solving steps.

`trace.pairs` shows the two independently grounded readings for each proposal. `grounding` preserves exact source substrings and identifies the endpoint that could not be grounded. The supplied spelling and punctuation remain in all citations. The report identifies the native findings using the primary source span, so identical warnings at different source locations retain separate evidence.

Call `extractContinuityObservations(manuscript, provider, { model })` or `session.extractContinuityObservations(revision, provider, { model })` to read states independently of any contradiction proposal. The provider schema requests the governing clause, predicate, subject, assigned state or proposition, and source-bound qualifiers. Lens grounds each field in the source. An unambiguous clause can recover its passage number from the exact clause and predicate. A location reading can cite both a locative expression and the place it refers to. A narrated movement can identify the person or object moved, a named origin or destination, and the action that completes the movement. Lens also recognizes explicit awareness clauses and proposes literal custody readings for objects held in physical contact. Lens batches grounded readings for support after observation and clause recovery. It verifies movement using the exact mover, path, boundary, and completing action. The result includes complete knowledge propositions, each reading's support status and any validated time cue. Coverage identifies omitted passages and observation limits. A provider exception rejects the request. Malformed model responses appear in the stage trace.

The experimental `strategy: 'observations'` uses nearby passages, shared terms, Graph mentions and applicability cues to focus observation extraction on a bounded set of passages. The extractor reads each selected passage with its neighbors. If one passage has a supported state and another eligible passage lacks a grounded interpretation in that domain, the provider can read overlooked clause segments. Each returned predicate must belong to its selected segment and pass the same support checks. `trace.clauseRecovery` records those requests. `trace.retrieval` records the passage windows and which candidate pairs each filter rejected. A row covers pairs from `b` through `last` with the same `a`. The trace bounds the detailed exclusions and counts the omitted pairs. State meanings, scope, correspondence and timing each need support before Lens receives evidence. Findings include exact contextual evidence for independently resolved event references. `witnessPairs` can restrict the evaluated passages under either strategy.

`strategy: 'screened'` asks short Yes or No questions and reads the log probabilities of the first answer token, so the provider must return `top_logprobs` for that token. Disable model reasoning in the provider, for example `reasoning_effort: 'none'` for a Qwen3 hybrid model on Ollama. Each source window is sent as numbered sentences, followed by one question, so a server with prompt caching reuses the window across questions. Lens first asks of every sentence of three or more words whether another sentence contradicts it. For the highest-scoring sentences it asks which sentence contradicts them, then checks the most likely partners with three questions: whether the two sentences contradict each other, whether both can be true, and whether time, different referents or reported speech reconcile them. A pair's score is the lowest of the three log10 odds, and pairs below `threshold` are not reported. The default of −5 was calibrated with qwen3:4b-instruct (Q4_K_M); calibrate again for another model. When a sentence passes, Lens checks every other sentence in the window as its partner. Each passage supports at most one finding, from its strongest pair. A final question classifies the conflict as location, custody or knowledge, and Lens does not report other conflicts. Each reported pair becomes two opposing narrated statements, and the native reasoner emits the `NL-NARRATIVE-DEPENDENCY` finding. `trace.pairs` keeps every checked pair with its scores and outcome. A pair spanning two windows is not compared.

`graphMs` measures Graph extraction during source preparation, and `sourceMs` also includes collecting and anchoring the source. `modelMs` measures live completion calls and is null when all work used retained responses or no call was needed. `projectionMs` measures the remaining projection work. `solverMs` records the native reasoning pass and `retainedStepMs` includes the whole session analysis after attaching the projection.

Set `modelRevision` to the immutable model and provider configuration you use for the request. The session can then reuse a decoded completion when the complete request, provider function, model ID, and model revision match. It grounds the response again against the current manuscript revision. The trace marks hits with `cacheHit` and reports `modelCacheBytes` for cached response text and keys, separate from native retained bytes. `clearCache()` or submitting a new manuscript clears the responses.

### Local passage retrieval and Graph conflicts

With a submitted manuscript, call `await session.continuityCandidates(revision)` to inspect proposed pairs without a completion provider. Passage numbers are one-based. For each pair, look up `passages[a - 1]` and `passages[b - 1]` for the scene IDs, exact text and byte spans. The call leaves the revision and report intact. `retrieval` records context windows and bounded exclusion diagnostics. Inspect `omittedScenes` and `omittedHints` for input coverage. A candidate is a lead for inspection.

The observations strategy uses this same shortlist. The paired strategy supplements the provider's nominations with Graph references when the window has unused capacity. Both respect the configured pair limit. Related events, a common argument, and a shared actor can connect passages beyond the usual twelve-passage distance within a context window. The nearest four prior occurrences of each reference bound the additional search. Candidate retrieval and evidence admission have separate traces.

Call `await analyzeManuscriptContinuity(manuscript)` or `await session.analyzeContinuity(revision)` for local Graph analysis. A run installs revision-bound evidence and returns a new revision. The explicit form is `session.analyzeContinuity(revision, undefined, { strategy: 'graph', signal })`. For example, “At noon, Ada held the key. At the same instant, Ada did not hold the key.” supplies two opposing states, a named owner, a matching object and an explicit clock. Graph supplies proposition arguments, polarity and narration scope. Lens checks the references and the time link before passing the claims to its existing reasoner. This local path covers adjacent direct English statements about location, custody and knowledge in a single scene. It abstains on changes of time, reported claims, and ambiguous arguments. Check `trace.findings` for continuity warnings, and `trace.pairs` for their interpretations. The standard manuscript report can also contain findings from other rules.

### Decision explanations and revision previews

Generate a current report with `NL-NARRATIVE-DEPENDENCY` enabled. Keep its revision and reading together when resolving the returned indices.

```js
const [revision, report] = await session.currentReport()
const { observations, inferences } = report.narrative
for (const row of await session.decisions(revision)) {
  const choice = observations[row.decision]
  const objective = row.disclosedGoal == null ? null : observations[row.disclosedGoal]
  const grounds = row.grounds.map(i => inferences[i])
  const sources = row.sources.map(i => inferences[i])
  console.log(choice.source, objective?.source, grounds, sources, row.questions, row.truncated)
}

const cut = await session.previewEdit(revision, { kind: 'remove', sceneId: 'arrival' })
for (const impact of cut.impacts) {
  console.log(impact.change, impact.beforeEvidence, impact.afterEvidence, impact.via)
  console.log(cut.repairScenes[impact.anchor], cut.suggestions[impact.anchor])
}
```

An asserted Graph resolution with attributable content can supply a decision. Grounds point to motives and requirements, including their status, explanations, conflicting passages and alternative proofs. Follow each observation index to its source quote. A disclosed goal records what the reader has encountered earlier in the telling. Story-time support comes from the reasoner. An open question invites review when evidence runs out. A truncated trace has incomplete coverage or reached the 128-step explanation limit.

`previewEdit` accepts the same scene removal and move inputs as `update`. Its revision is the live baseline. The preview reuses scene evidence and cached reasoning components, applies the edit in isolation and compares the two readings. Only surviving passages receive repair suggestions. A retained consequence still has support. Check `via` for the affected dependency path. Use `requiresExtraction` to detect invalidated document evidence. In that case, pass a fresh post-edit document extraction as the third argument, using the edited scene order, the surviving text revisions and the digest of the edited text. A stale extraction fails validation. Check `reasoningLimited` before acting on a comparison with incomplete evidence. Use `update` to apply a chosen edit.

Rust exposes the same operations through `NarrativeReading::decisions`, `ManuscriptSession::decisions`, `preview_edit` and `preview_with_evidence`. The preview accepts the session's cancellation token.
