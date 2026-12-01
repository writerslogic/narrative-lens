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
narrative-lens = "0.2"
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

## Continuous manuscript analysis

Keep one `ManuscriptSession` per open manuscript. Submit a manuscript once, then send revision-checked scene edits and call `step` on the application's schedule. A text edit uses half-open UTF-16 offsets into the scene at the expected revision. Structural edits use scene IDs and zero-based discourse positions. The session reports removals immediately after an edit. Apply upserts by fingerprint and check the revision on each delta. A cancelled step may include work that completed before cancellation.

Rust callers own the session and can run it on a background worker. `scene` borrows the source, versions, supplied Narrative Graph evidence and available metrics. `set_upstream` binds upstream data to the scene's text revision, including shared `Arc<DocumentAnalysis>` and BluePencil readability. `step_with_backend` accepts a local backend and a caller-controlled backend revision. Advance it when model weights, tokenizer or inference settings change.

The Node session runs worker-side parsing, edits, analysis and serialization. It accepts objects or pre-serialized JSON inputs. `setUpstream` accepts Narrative Graph byte coordinates in `narrative` and the upstream Node binding's UTF-16 coordinates in `narrativeUtf16`. Initial submission and materializing large reports still transfer data across the Node boundary. Localized edits send only their replacement text, coordinates and scene ID.

Callers select a phase and can prioritize visible scene IDs or set `visibleOnly` for selective local analysis. Work units are local scenes or global passes. The elapsed limit is cooperative at work boundaries, including model batches. The retained-byte budget covers cached analysis and supplied evidence. Source text, published report and finding objects, temporary work and model weights have separate lifetimes. `currentReport` may return a provisional report while model work remains pending. `currentFindings` returns the findings still supported by the current revision.

NLI retrieves opposing observations using proposition identity, chronology lanes and evidence boundaries. A retained proposition index refreshes edited scenes and the neighboring observations they affect. Deltas expose the number of scenes refreshed through `semanticScenesRefreshed`. `nliWindowScenes` remains accepted for configuration compatibility. `nliPairs`, `nliSentencesPerScene` and `modelInputBytes` bound inference and appear in coverage when they limit input.

## Editorial feedback

Call `editorialReview(revision, request)` on a Node session or `editorial_review` in Rust. The review presents current findings with the source evidence, analyzer method, its limitations, the reader-facing consequence and a revision option. Coverage and assessment indicate how much analysis has run. Visible scenes and explicitly focused rules guide ranking. Consequential continuity findings retain priority. A model suggestion with the same source pair as a visible explicit continuity finding is combined into one review item by default.

Connect your existing author review action to `recordFeedback` with the current revision, finding fingerprint, drafting stage and verdict. `useful` and `too_broad` gradually adjust priority for that rule at that drafting stage. The learning window uses up to 24 recent distinct judgments per rule and stage. `incorrect` and `intentional` mark an exact finding as reviewed; `defer` applies at the selected stage. Source changes make an exact decision eligible for another review. Raw reports and confidence scores stay available alongside the editorial view.

StoryLogic or another caller persists the document-bound `feedbackSnapshot` and restores it into the next session. Use `forgetFeedback` to undo a recorded decision. Changes to analysis input still use the manuscript controls, such as identity corrections and scene intentions. Confirmed story facts belong in the existing structured author proposition and knowledge-event APIs, where truth, actor, and applicability can be declared explicitly.

## Local models

Enable Cargo feature `onnx` for optional SBERT embeddings, named-entity recognition, natural-language inference, and emotion analysis. Supply `model.onnx` and `tokenizer.json` explicitly through the model setters or verified loader; weights are not bundled, discovered, or downloaded. Native targets use ONNX Runtime (`ort`); wasm32 uses `tract`. Compatibility depends on the model profile, tokenizer settings, labels, and target runtime. The verified loader checks byte hashes and declared preprocessing/profile metadata; that check is not an accuracy guarantee. Legacy setters are unverified. Consult [Architecture](ARCHITECTURE.md) and the public model types before selecting an export.

## CLI

The optional Cargo `cli` feature builds `narrative-lens`, a filesystem adapter for text and Markdown. It emits terminal, JSON, or SARIF results and supports rule selection, suppressions, severity thresholds, baselines, and failure thresholds. Run `narrative-lens --help` for current flags.

For optional neural coreference, place a pinned `narrative_multitask_v1` export's `model.onnx` and `tokenizer.json` under `models/narrative-multitask-onnx/`. An ONNX-enabled CLI accepts the model root and its manifest.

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

The `NL-NARRATIVE-DEPENDENCY` rule selects the reading and its root findings. Its score records an exact failed evidence requirement. Narrative inference uses categorical support, without probability estimates. For a dependency, the anchor and its distinct premise rows are jointly required. Witnesses within a positive premise row are alternatives. The report retains up to twelve representative witnesses per state or signal class. Reanalysis considers older witnesses when recent evidence is withdrawn. An inference’s optional `supportGroups` lists exclusive ends of jointly required witness groups within `support`. Additional passages give context. `narrativeImpacts` compares these explanations across revisions, including surviving witnesses and downstream dependencies reached through `via`. Quote and scene references locate each path in the two reports. For nonblocking storage, `currentReportJson()` returns the revision/report tuple as serialized JSON. `sceneObservations` accesses locally prepared evidence before the global reading is ready.
