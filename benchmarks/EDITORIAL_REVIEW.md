# Independent editorial review

Use manuscripts authorized for local study. Freeze the draft stage, note limit, development hashes, controls, issue annotations, and any rule thresholds before generating findings. Record intentional inconsistencies and unfinished arcs as controls when appropriate. Include every required passage for a positive, including the time cue or an intervening state when essential. The key contains reference labels and fingerprints. Give each editor a separate copy of the packet and keep the key private.

## Prepare a study

The following abbreviated input shows one annotated issue. Add independent manuscripts, including clean controls with an empty issues array. Supply the SHA-256 hashes of all development texts, each computed from scene text joined by two newlines. Every issue needs a unique ID within its manuscript and a rule ID. Add a scene-relative zero-based UTF-16 start when a quotation repeats. A role can require primary, conflict or context evidence. The optional gate gives the thresholds for that study.

```json
{
  "stage": "revision",
  "maxNotes": 12,
  "developmentHashes": [],
  "gate": { "minWorks": 25, "minControls": 20, "minIssues": 20,
    "minUsefulRate": 0.8, "minRecall": 0.5, "maxHarmRate": 0.02, "maxControlRate": 0.05 },
  "works": [{
    "manuscript": { "documentId": "example", "scenes": [
      { "id": "departure", "text": "Iris left left the quay." }
    ], "configuration": { "rules": ["NL-GRAMMAR-REPETITION"] } },
    "issues": [{ "id": "typo", "ruleId": "NL-GRAMMAR-REPETITION",
      "passages": [{ "sceneId": "departure", "quote": "left", "utf16Start": 10 }] }]
  }]
}
```

```sh
node benchmarks/editorial-review.mjs prepare study.json target/editors
node benchmarks/editorial-review.mjs score target/editors.key.json editor-a.json editor-b.json
```

The first command runs local sessions and writes a private key and an anonymous packet. Reviewers read the relevant manuscript and proposed revision independently. Each returns the stage, a distinct reviewer ID and exactly one row per note. Each row contains the original ID, a verdict (`useful`, `too_broad`, `incorrect`, `intentional` or `defer`) and three booleans. Mark `justified` when the citations establish the interpretation at the relevant time and perspective. Mark `actionable` when the revision identifies a specific change the writer can make. Mark `harmful` when following it would damage a valid reading, reveal information prematurely or introduce a new inconsistency.

A useful note requires unanimous usefulness, justification and actionability. One report of harm flags the note. Grounded recall credits a preregistered issue once when one useful finding cites all required passages in the same manuscript. Unreported issues count as misses even when no note was displayed. The scorer reports two-sided support, reviewer disagreement, harmful false alarms, control alerts and per-rule candidates under the frozen thresholds. A default candidate is a result for human review. The scorer leaves production rules and individual authors’ preference histories alone.

## Reproduce the development study

Build the native addon and set `NAPI_RS_NATIVE_LIBRARY_PATH` to its absolute path. Use the [frozen corpus instructions](raw-continuity/fresh2-README.md) to prepare the excerpts. Use fresh output filenames when changing the implementation because prediction runs resume by document ID.

```sh
corpus=target/raw-continuity/fresh2-corpus.json
manifest=benchmarks/raw-continuity/fresh2-manifest.json
labels=benchmarks/raw-continuity/fresh2-annotations.json
for action in retrieval graph
do
  output=target/local-$action.jsonl
  mode=retrieval
  if [ "$action" = graph ]; then mode=public; fi
  node benchmarks/raw-continuity/public-predict.mjs "$action" "$corpus" "$output" --manifest "$manifest"
  node benchmarks/raw-continuity/score.mjs "$corpus" unused --mode "$mode" --predictions "$output" \
    --manifest "$manifest" --annotations "$labels"
done
```

The retrieval score counts an issue when both annotated passages appear together in a proposed pair. The graph run evaluates the full local manuscript report. The continuity packet below uses this same local analysis before applying the editorial note limit. If it contains zero notes, every issue was missed and usefulness is unmeasured.

```sh
node benchmarks/editorial-review.mjs continuity target/raw-continuity/fresh2-corpus.json target/editors \
  benchmarks/raw-continuity/fresh2-annotations.json benchmarks/raw-continuity/fresh2-manifest.json
```

This mode checks the hashes and maps the corpus's existing opposing passages and required context into the study. The resulting 103-manuscript packet covers 45 annotated cases and 58 controls. The original annotations came from a model reviewer. Only completed, independently rated packets can establish the editorial usefulness measures. A new study needs fresh manuscripts and separately recorded human issue annotations for that claim.
