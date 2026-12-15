# Raw continuity evaluation

[task.json](task.json) freezes the detection task, corpus selection, grounding requirement, and acceptance criteria. The confirmation set contains 177 excerpts in 118 work clusters. It includes 14 in-scope reference violations, 95 published negatives, and 68 controls whose published labels are ambiguous or outside the task. The separate reviewer assigned scope and checked the required passages before seeing predictions. The short corpus and previously evaluated long works are development inputs. The manifest records every excluded long work and the reason for exclusion. [FlawedFictions data and annotation protocol](https://arxiv.org/html/2504.11900v3#A2)

The study scores recovery of recorded violations. A match requires the category, independent passages on both sides, and any additional constraint in the annotation. Unmatched warnings count against precision. The corpus has one published inconsistency label per positive work, so an unmatched warning can also represent an unadjudicated issue. Review the reasons and exact passages alongside the counts. Precision and recall intervals use Wilson scores, and paired F1 intervals resample whole work clusters.

## Run the comparison

Use the pinned [corpora and Graph adapter](../../docs/DOCUMENT_REASONING.md#reproduction). Provide the frozen local Lens addon and one built from this checkout. Both addons use the registry-only production manifest. The study uses the pre-change document-enabled source snapshot from this checkout, based on Git commit `78a91c8`. Its local archive is `target/raw-continuity/incumbent-source.tar.gz`, SHA-256 `26d505fdfd157fb2301b7dcf3d6d5cde52189e1c97dc931bddede93d49671e68`.

```sh
node benchmarks/raw-continuity/corpus.mjs "$SHORT_JSON" "$LONG_JSON" > "$STUDY_DIR/manifest.json"
cmp "$STUDY_DIR/manifest.json" benchmarks/raw-continuity/confirmation-manifest.json

cargo build --locked --release --features node-api --lib --target-dir "$STUDY_DIR/candidate"
cp "$STUDY_DIR/candidate/release/libnarrative_lens.so" "$STUDY_DIR/candidate.node"
```

The original research projection uses whole-story candidate selection and pair-level interpretation on a local llama.cpp server. The verifier supplies separate readings and a source for the timing. It receives manuscript text and predicted candidates. It can also use a cross-encoder to rank candidate pairs from the unchanged Graph extraction and source text. Cold model and Graph runs are recorded separately from the retained session steps.

```sh
node benchmarks/raw-continuity/pairs.mjs "$LONG_JSON" "$GRAPH_ADAPTER" \
  --manifest benchmarks/raw-continuity/confirmation-manifest.json \
  > "$STUDY_DIR/pairs.jsonl"

uv run --no-project --python 3.12 --with 'onnxruntime==1.24.4' --with 'tokenizers==0.22.1' \
  python benchmarks/raw-continuity/nli.py "$NLI_MODEL_DIRECTORY" \
  < "$STUDY_DIR/pairs.jsonl" > "$STUDY_DIR/ranked.jsonl"

node benchmarks/raw-continuity/predict.mjs guided "$LOCAL_PORT" "$LONG_JSON" "$GRAPH_ADAPTER" \
  "$STUDY_DIR/candidate.jsonl" --model "$MODEL_ID" --pairs "$STUDY_DIR/ranked.jsonl" \
  --manifest benchmarks/raw-continuity/confirmation-manifest.json

node benchmarks/raw-continuity/predict.mjs direct "$LOCAL_PORT" "$LONG_JSON" "$GRAPH_ADAPTER" \
  "$STUDY_DIR/direct.jsonl" --model "$MODEL_ID" \
  --manifest benchmarks/raw-continuity/confirmation-manifest.json

node benchmarks/raw-continuity/compare.mjs "$LONG_JSON" "$GRAPH_ADAPTER" \
  "$STUDY_DIR/candidate.node" "$FROZEN_ADDON" "$STUDY_DIR/candidate.jsonl" "$STUDY_DIR/results" \
  --direct "$STUDY_DIR/direct.jsonl" --pagegod "$PAGEGOD_V44"
```

Use `config.json`, `tokenizer.json`, and `onnx/model_quint8_avx2.onnx` from cross-encoder/nli-deberta-v3-small revision `fa2804872c3b4bd748f38c0185cc85775361e735`. The model files and Python environment stay in the study directory or cache. The PageGod comparison uses the prose-tolerant scanner at Git commit `170dfbc7de74f71f5e0b9e5995cebcbcecae5869`. It receives the corpus's original paragraph boundaries and citations map back to their source offsets. [Cross-encoder release](https://huggingface.co/cross-encoder/nli-deberta-v3-small/tree/fa2804872c3b4bd748f38c0185cc85775361e735), [PageGod scanner](https://github.com/PAGEGOD/pagegod-narrative-scanner/tree/170dfbc7de74f71f5e0b9e5995cebcbcecae5869)

The comparison replays both solvers against unchanged Graph predictions and against the additional learned predictions. The frozen addon receives the same observations and source spans. Its compatibility representation keeps temporal coverage as overlap and leaves the choice and correspondence links unavailable. The ablations independently remove semantic correspondence, temporal coverage, source scope, and alternative readings. The registry-only replay uses normal scene extraction.

## Development diagnosis and public package comparison

The original 177-work Graph-state comparison had 14 false negatives and no detections in candidate Lens, frozen Lens, or the four ablations. The direct-model comparator was run in a separate arm with the frozen raw prompt. It scored 3 true positives, 189 false positives, and 11 false negatives across the same 177 works. Twelve inputs were rejected by the model provider and counted as invalid. [Original comparison](../evidence/raw-continuity-original.json) · [Direct-model comparison](../evidence/raw-continuity-generative.json)

The 13-work development checkpoint records separate traces with predicted pairs, supplied witness locations, and checked typed source observations. Both model conditions left applicability unsettled. The typed run produced one location finding and left ambiguous identity and spatial scope unresolved. All inspected works remain development material. [Checkpoint and artifacts](../evidence/raw-continuity-checkpoint.json)

The public package runner invokes `analyzeManuscriptContinuity` with plain manuscript text and a local Chat Completions provider. It records the native addon digest, proposed pairs, source grounding, intermediate decisions, and emitted findings. For a controlled fresh comparison, build the corpus using the sources, checksums, and command in the [fresh-prose packet](fresh-prose-README.md). That packet contains 30 edited violations and 43 controls across 30 work clusters. The [ContraDoc packet](fresh-contradoc-README.md) is a separate narrative-summary supplement with two in-scope positives.

```sh
NAPI_RS_NATIVE_LIBRARY_PATH="$CANDIDATE_ADDON" \
  node benchmarks/raw-continuity/public-predict.mjs "$LOCAL_PORT" "$FRESH_CORPUS" \
  "$STUDY_DIR/public.jsonl" --model "$MODEL_ID" --manifest "$FRESH_MANIFEST"

NAPI_RS_NATIVE_LIBRARY_PATH="$CANDIDATE_ADDON" \
  node benchmarks/raw-continuity/public-predict.mjs "$LOCAL_PORT" "$FRESH_CORPUS" \
  "$STUDY_DIR/direct.jsonl" --model "$MODEL_ID" --manifest "$FRESH_MANIFEST" --direct

node benchmarks/raw-continuity/compare-public.mjs "$FRESH_CORPUS" "$GRAPH_ADAPTER" \
  "$CANDIDATE_ADDON" "$FROZEN_ADDON" "$STUDY_DIR/public.jsonl" "$STUDY_DIR/public-comparison" \
  --manifest "$FRESH_MANIFEST" --annotations "$FRESH_ANNOTATIONS" --direct "$STUDY_DIR/direct.jsonl" \
  --pagegod "$PAGEGOD_V44"
```

The scorer compares the complete package path with both registry-only solvers and a direct-model run. The projected-evidence arms compare native solvers on the same model-supplied observations using the documented lowering for the frozen schema. Further arms withdraw alignment or temporal support. The acceptance thresholds remain 90% grounded precision, 50% grounded recall, and positive paired lower bounds against frozen Lens and the strongest applicable comparator.

For a new local run, set `LENS_LOCAL_MODEL_TIMEOUT_MS` to the same request deadline for both arms. Add `--strategy observations --completions FILE` to measure the observation-first package path and retain its request hashes, model decisions, token usage, and transport errors. Save the model artifact digest, server arguments, and the exact source and addon with the predictions. A run with an invalid completion still counts its missed positives.

`constory-adapt.mjs CORPUS MANIFEST JUDGE_CSV RAW_COMPLETIONS` prepares a supplemental comparison from a completed ConStory-Checker run. Score its JSONL with `score.mjs --mode constory`. The adapter maps the published memory and knowledge categories to knowledge and the simultaneous-placement category to location. ConStory-Checker has no dedicated custody category. All works stay in the denominator, and both quotations must locate exactly in the source under the same scorer. The adapter records failures from the raw responses even when the upstream parser returned empty lists.

The completed 73-excerpt controlled comparison found no violations through either public projection. Eleven of 30 positive excerpts had the reference pair proposed. Both endpoint quotes were grounded on three excerpts, and none had a valid typed interpretation and applicability proof. The strongest direct comparator scored 8 true positives, 46 false positives, and 22 false negatives, with 15 invalid outputs and false warnings on 40 works. Lens trailed it by 19.05 F1 points, with a work-cluster 95% interval of −30.95 to −8.60. The packet moved to development after inspection. [Results and exact provenance](../evidence/raw-continuity-prospective-run.json)

Score a completed stronger direct arm alongside the other comparators with `compare-public.mjs --direct-stronger FILE`. The public and witness arms use the public API and the same semantic provider request. On selected inspected works, `diagnostic-witnesses.mjs` produces passage numbers without annotations or expected verdicts. For controls it reuses explicitly traceable predicted pairs. The `typed` arm sends separately reviewed statements and source intervals through `ManuscriptSession` with notes excluded from the input.

```sh
node benchmarks/raw-continuity/diagnostic-witnesses.mjs "$STUDY_DIR/public.jsonl" \
  "$FRESH_ANNOTATIONS" "$FRESH_MANIFEST" "$STUDY_DIR/development" \
  --ids-file benchmarks/raw-continuity/controlled-development-ids.json

NAPI_RS_NATIVE_LIBRARY_PATH="$CANDIDATE_ADDON" \
  node benchmarks/raw-continuity/public-predict.mjs "$LOCAL_PORT" "$FRESH_CORPUS" \
  "$STUDY_DIR/witness.jsonl" --model "$MODEL_ID" --manifest "$STUDY_DIR/development-manifest.json" \
  --witnesses "$STUDY_DIR/development-locations.json"

NAPI_RS_NATIVE_LIBRARY_PATH="$CANDIDATE_ADDON" \
  node benchmarks/raw-continuity/controlled-typed.mjs "$FRESH_CORPUS" > "$STUDY_DIR/typed.jsonl"
```

For the diagnostic scorer, pass `--mode witness` with its selection manifest and prediction file, or `--mode typed` with the six independently checked works and the typed prediction file. Supplying the exact locations produced no findings on 12 positive cases. The typed diagnostic produced four findings. Three met the frozen citation requirements. These probes estimate headroom on selected development excerpts. [Diagnostic counts and source provenance](../evidence/raw-continuity-controlled-development.json)

`public-replay.mjs` exercises create, attribution withdrawal, conflict relocation, and correction through the public package and retained session with a local provider. An optional last argument reuses a completed replay's measured model predictions to compare warm incremental and fresh analysis. The warm run still measures Graph, projection, and native solver costs.

The signed-state and qualifier checks can be compared on identical measured upstream outputs. The replay verifies agreement on source passages, Graph observations, proposed pairs, and every raw observation and link used by the prover. The report carries the original model latency alongside the new projection and solver measurements.

```sh
NAPI_RS_NATIVE_LIBRARY_PATH="$CANDIDATE_ADDON" \
  node benchmarks/raw-continuity/replay-predictions.mjs "$FRESH_CORPUS" "$STUDY_DIR/public.jsonl" \
  > "$STUDY_DIR/verified-projection.jsonl"
```

Two development probes recover a knowledge prerequisite and a custody conflict from the same model output after the signed-state checks. A separate audit checked the exact sources and rejected dropped qualifiers, ambiguous near-gate placements, and an unrelated memory action. [Role and retention evidence](../evidence/raw-continuity-qualification.json)

The public enclosure example recovered a first-person inside/outside conflict from actual Qwen predictions and kept an inside/at control quiet. The replay gives both projections identical upstream decisions and retains the source wording and offsets. [Complete trace and comparison](../evidence/raw-continuity-enclosure.json)

```sh
NAPI_RS_NATIVE_LIBRARY_PATH="$CANDIDATE_ADDON" \
  node benchmarks/raw-continuity/enclosure-replay.mjs "$RECORDED_ENCLOSURE_JSONL" "$PRIOR_INDEX_MJS"
```

## Screened strategy (December 2026)

`fresh2-split.json` divides the fresh2 works before any screened run: works whose cases the developer had read are in development, and eight further works per category, chosen by hash, are held out (23 positives, 53 excerpts). Screening used qwen3:4b-instruct (Q4_K_M) on a local Ollama server. Tuning used only the development split. The held-out split was run once; the thresholds below rescore that run.

| Split | Threshold | Findings | Correct pair and category | False on controls | Precision | Recall | With `additional` passages |
|---|---|---|---|---|---|---|---|
| Development (22 positives) | −7 | 14 | 12 | 0 | 0.86 | 0.55 | P 0.57, R 0.36 |
| Development | −5 | 7 | 7 | 0 | 1.00 | 0.32 | P 0.71, R 0.23 |
| Held out (23 positives) | −7 | 21 | 7 | 6 | 0.33 | 0.30 | P 0.14, R 0.13 |
| Held out | −5 | 5 | 4 | 0 | 0.80 | 0.17 | P 0.40, R 0.09 |

The held-out run used −7, the default at the time. Its precision did not carry over from development, so the default became −5. That choice was made after seeing the held-out result, so the held-out row at −5 is not an independent estimate. Two held-out excerpts (one positive) failed on a nested quotation and count as no finding; the failure is fixed and the split was not run again. The previous paired strategy found none of the 45 positives.

With that result recorded, both halves of fresh2 are development material from 14 December 2026. Later accuracy claims need a packet that no developer has read.

