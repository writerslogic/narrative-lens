# Maintaining justified narrative conclusions

Lens checks whether scoped, source-linked propositions jointly justify a narrative conclusion at a given story time. It can also identify the passages and constraints that make two placements incompatible. Results are maintained across manuscript revisions and checked against fresh analysis. Graph supplies propositions, stance, participants, and relation cues. Lens performs the constraint checks and maintains their justifications. Retrieval is unnecessary for these checks.

## Semantics

- **Story order.** Each interval bounds the placement of one occurrence in a lexically ordered lane. A typed `before` adds a strict ordering constraint only between comparable, established endpoints. A possible, embedded, or reported event supplies no such edge. Discourse order determines observation indices. It supplies no story-time constraint for document evidence. A declared overlap is corroborated when the endpoints have independently guaranteed overlapping validity.
- **State.** A prior state is available when the evidence puts it before the point of use and it survives intervening evidence. An explicit `validThrough` guarantees the state from the latest possible start through that endpoint. Opposing guaranteed intervals can conflict. Differing values at separable times allow a change. A stated transition contributes its result and ends the named former value at its own placement. Its former value needs a separate sentence, even when extraction identifies multiple spans in the transition. Incomparable alternatives, competing current values, and expired support leave prerequisites unresolved.
- **Causation.** A typed causal claim needs attributable, independent endpoint evidence and a corroborated earlier antecedent. A reverse placement can contradict it. A missing condition remains unresolved. A path of temporal edges can corroborate timing without creating a causal claim. An explicit state prerequisite can also be established by a state known to hold at the point of use.
- **Authority.** Unqualified narration, author confirmation, narrated viewpoints, attributed testimony, belief, knowledge, and possible or embedded content have distinct roles. Only author confirmation and actual narration supply world assignments for their context. A content link prevents the subordinate clause from independently establishing a world occurrence. Testimony can support prior access for its named listener. Independent world evidence can conflict with a character's belief even when the telling reveals the world evidence later.

The temporal check builds a sparse graph of occurrence nodes and ordered clock bounds. Placement bounds contribute non-strict arcs. Explicit earlier-than constraints and distinct date ticks contribute strict arcs. A strongly connected region containing a strict arc is inconsistent. A counterproof supplies a reverse path and the disputed arc with the source of each constraint. Other queries use uncontested paths. The state solver checks a frontier of supported earlier assignments, including defeats and expiration, and returns witnesses, opposing witnesses, or an unresolved status. Exact support and counterproofs refer to both passage and cue tables. Document decisions are categorical and coverage records when evidence or work limits prevent assessment.

Revision maintenance groups observations by the facts, requirements, and typed relations that can affect one another. A statement keeps its source owner even when another scene contains a cue that depends on it. Text and structural edits invalidate the extraction snapshot. After a new snapshot is attached, unchanged components can reuse their reasoning results while the report remaps the indices to the current reading and identifies the current extraction. Cancellation preserves consistency of the maintained cache. Reopening reconstructs results from the text and supplied evidence. This application of temporal reason maintenance builds on prior work in interval reasoning and incremental causality. [Allen, 1983](https://cse.unl.edu/~choueiry/Documents/Allen-CACM1983.pdf), [Dean and McDermott, 1987](https://www.sciencedirect.com/science/article/pii/0004370287900610), [Dean and Boddy, 1987](https://cdn.aaai.org/AAAI/1987/AAAI87-035.pdf)

## Evidence and comparisons

The typed study supplies the same propositions, bounds, and links to all symbolic systems. Fifteen scenario families have eight different surface settings each. Queries include relative-order contradictions, invalid date combinations, causal antecedents, prior testimony, viewpoint differences, state validity, and belief. The flat ledger uses the latest compatible state, explicit validity when available, absolute dates, and discourse order as a fallback. The graph baseline checks reachability and cycles with scoped endpoints and date comparisons. Its state requirements match earlier nodes without maintaining state replacements and lifetime. Ablations remove relative links, collapse authority scopes, or remove state replacement and validity. A separate timestamp enumerator checks small satisfiable and inconsistent systems and verifies each returned conflict witness in isolation.

Raw extraction and adjudication use distinct inputs. The Graph adapter consumes the pinned 0.4.0 candidate's proposition records and canonical keys. It extracts each whole text once and transports its source map through the production Lens API. The paired dated and modal controls reproduce the earlier one-scene and split failures. FlawedFictions supplies work-disjoint raw stories and independently developed, human-filtered plot-hole labels and evidence lines. The raw evaluation counts warnings and checks both implicated passages against normalized published evidence sentences. Near-duplicate story clusters are estimated using normalized five-word shingle overlap. The Nonlinear Narrative Benchmark's event descriptions and CaTeRS excerpts are development comparisons. Their labels enter only the scorer. No gold chronology, causes, or premises enter raw extraction. [FlawedFictions paper](https://arxiv.org/abs/2504.11900), [public FlawedFictions dataset](https://huggingface.co/datasets/kahuja/flawed-fictions), [Nonlinear Narrative Benchmark](https://arxiv.org/abs/2610.21468), [CaTeRS](https://aclanthology.org/W16-1007/)

The edit replay changes words and ownership, reorders scenes, splits and merges, removes and restores evidence, and reopens the manuscript. Each edit has one authoritative source snapshot. Retained analysis and fresh analysis use the same snapshot and compare the full reports and exact spans. Measurements include submission, time to a matching finding, evaluated observations, work units, charged retained memory, and process peak RSS. The replay measures reasoning maintenance plus the existing facade. Candidate Graph extraction has its own timing. An additional six public fiction excerpts exercise the same structural operations with fresh Graph extraction after each edit.

### Findings

The supported claim is that Lens maintains justified judgments of temporal conflicts and state prerequisites with separable story time and assertion scope, and can reuse those judgments after changes elsewhere in the manuscript. The 128 small temporal systems supplied 105 inconsistencies and 23 feasible configurations. The exhaustive timestamp enumerator agreed on all 128 and verified all 277 returned counterproofs using their cited constraints alone.

| Supplied-evidence reasoning | Three-way accuracy | Contradiction F1 | Decisive reference judgments with exact evidence |
| --- | ---: | ---: | ---: |
| Lens | 100% | 1.000 | 100% |
| Flat state ledger | 60.0% | 0.400 | 25.0% |
| Graph reachability | 80.0% | 0.857 | 87.5% |
| Lens with relative order removed | 80.0% | 0.667 | 62.5% |
| Lens with assertion scope collapsed | 73.3% | 1.000 | 87.5% |
| Lens with state lifetime removed | 73.3% | 0.667 | 62.5% |

Lens established or contradicted 64 of 120 typed queries and left the 56 genuinely underdetermined queries unresolved. Scope collapse still found all 32 contradictions, but resolved 24 of those 56 underdetermined queries. This separates appropriate abstention from detector F1. Paired bootstrap resampling of the 15 scenario families gave an accuracy difference of +40 points over the flat ledger, 95% interval +20 to +66.7 points, and +20 points over graph reachability, interval 0 to +40 points. These are controlled diagnostics of supplied evidence.

The frozen Lens replay retained two raw `before` links in whole-scene reports and derived zero corresponding sequence inferences. Each whole payload was rejected when submitted to a constituent scene, and extracting scenes separately found zero of those links. The document path carries both links to the reasoner in both segmentations. It establishes the reversed dated sequence and leaves the possible flashback unresolved. Removing the typed link produces zero corresponding sequence inferences. The 1990 passage grounds Nora's 1991 state transition, while a 1992 passage leaves the former state unsettled.

On CaTeRS, the raw candidate mapped 1,429 of 2,272 event heads. For annotated strict order, accepting compatible actual occurrences kept 10 matched edges and reduced unmatched predictions from 11 to eight. Precision moved from 47.6% to 55.6% at 0.92% recall. The paired 95% precision difference spans 0 to +18.1 points. The same pipeline established zero of 227 annotated causes. In the 82-work Nonlinear Narrative Benchmark development replay, 892 of 1,310 gold causal pairs had a predicate in both endpoint passages. The candidate supplied zero cross-passage cause links and Lens established zero gold causal pairs.

On the 414 independent FlawedFictions stories, all 16,222 extracted statements and 2,187 links reached the report. The solver established 155 temporal sequences. Both reference passages had projected propositions for 130 of 207 labeled holes. None had a matched opposing state identity, and four had a typed relation linking the two passages. The system returned zero plot-hole findings and recovered zero reference witness pairs. The current extraction and state vocabulary leave the broad raw-prose task uncovered. Generation scores and results with gold premises cannot close that gap.

The published FlawedFictions comparison reports Claude 3.5 Sonnet at 0.76 classification accuracy, 0.78 F1, and 0.64 two-sided localization on positive cases. On the longer split the authors report o1 at 0.61 accuracy and 0.53 combined classification and localization. These reference runs used their own prompts, decoding, and output budgets. Their human verification supplies independent labels for the raw experiment. [Published results and annotation protocol](https://arxiv.org/html/2504.11900v3#S5)

The local text model abstained on all 30 supplied-evidence queries in the direct prompt and all 15 reserved queries in a prompt with explicit decision rules and a short warrant. Its three-way accuracy was 46.7% on each because that share of reference queries was underdetermined. The model produced 31 abstentions and one invalid answer on the 32-story raw sample. On 12 longer stories it abstained on all items, with 4,190 prompt tokens at p95. Runtime peak RSS was 2.29 GB. The paired comparisons measure this conservative local configuration. The published results provide the stronger text-model reference.

The controlled 78,560-word manuscript matched fresh reports on all 48 edits and reopens, including exact evidence and retractions. Warm edits evaluated 98.8% fewer observations. At p95 they evaluated two observations versus 160 fresh, submitted in 0.057 ms, and reached a validated finding in 10.5 ms. Charged retained memory was 0.72 MB at p95 and observed Node peak RSS was 151 MB with both paths in one process. The 36 raw-prose edit and reopen reports also matched fresh analysis. On the 30 warm raw edits, Lens evaluated 388 observations versus 1,355 fresh, a 71.4% reduction while Graph reran on each snapshot.

On the existing 107,175-word registry-Graph fixture, three alternating 50-edit runs per build preserved fresh equality and evaluated zero observations for the filler edits. Median p95 local delivery increased from 1.72 to 1.86 ms and completion from 3.30 to 3.74 ms. Charged retained memory increased by 10,240 bytes to 1,320,353 bytes. The workloads ran on an Intel Core Ultra 9 185H with Linux and Node 24.21.0. [Recorded measurements](../benchmarks/evidence/document-reasoning.json)

### External protocols

| Work | Applicable comparison and availability |
| --- | --- |
| ConStory-Checker | Its published detector validation reports precision 0.884, recall 0.550 and F1 0.678 on 200 stories with 1,000 injected errors. The public manifest exposes prompts, generated stories and evaluator outputs. The injected-error validation references would be needed to compare detectors on the same items. Error density and rank consistency are generation measurements. [ACL paper and appendix](https://aclanthology.org/2026.findings-acl.410/), [public assets](https://huggingface.co/datasets/jayden8888/ConStory-Bench) |
| STAGE v9 | Cross-scene evolution and reference versus autoregressive character-state updating are close task analogues. The benchmark uses screenplay checkpoints and a semantic judge calibrated against blinded human judgments. The current author GitHub release lists task assets for 151 movies and requires separately sourced script text. The older Hugging Face snapshot lists screenplay files, with different packaging. Score comparison requires matching the current screenplay, checkpoint, and rubric protocol. [Paper and evaluation](https://arxiv.org/html/2601.08510v9), [current author release](https://github.com/roytian1992/STAGE_v0), [earlier data snapshot](https://huggingface.co/datasets/anonymous-stage-dataset/STAGE) |
| TRACIE and causal graphs | TRACIE's public evaluation asks about start or end times of implicit events. It is useful for comparing temporal entailment coverage. CaTeRS instead labels relations on stated event anchors. Semantic Relation Experts evaluates graph-assisted event prediction and causal relation prediction. Those targets differ from maintaining identified prerequisites and evidence under revision. [TRACIE paper](https://aclanthology.org/2021.naacl-main.107/), [TRACIE data and code](https://github.com/allenai/tracie), [Semantic Relation Experts](https://aclanthology.org/2025.acl-long.1269/) |
| LitVISTA | Its gold-anchor protocol measures functional role and attachment recovery, with end-to-end evaluation adding localization. Those tasks fit downstream progression research. The dataset URL advertised in the paper returned HTTP 401 on the public API during this evaluation. [ACL paper](https://aclanthology.org/2026.acl-long.1024/), [advertised dataset](https://huggingface.co/datasets/VividArc/VISTA) |

## Reproduction

Use Node 24 for the study and build the Lens addon from registry dependencies. Candidate sources and model weights belong in the research build.

```sh
cargo build --locked --release --features node-api --lib --target-dir target/document-study/lens
cp target/document-study/lens/release/libnarrative_lens.so target/document-study/lens.node
export NAPI_RS_NATIVE_LIBRARY_PATH="$PWD/target/document-study/lens.node"
node benchmarks/document-reasoning/evaluate.mjs typed
node benchmarks/document-reasoning/evaluate.mjs edits
```

Build the isolated adapter with the supplied private Graph source snapshot whose archive SHA-256 is `bdb95e73ba9e1a1a56d067700bb38c7b2d418b1429e5e0ec2897bfeee8c69406`. The associated Graph CLI SHA-256 is `6ecf5476e024a91f5becf92d9c82bc2bc655c1f824f534a64e209e53026dc2e2`.

```sh
cargo build --locked --offline --release \
  --manifest-path benchmarks/document-reasoning/graph-adapter/Cargo.toml \
  --config "patch.crates-io.narrative-graph.path=\"$LENS_STUDY_GRAPH_SOURCE\"" \
  --target-dir target/document-study/graph

node benchmarks/document-reasoning/evaluate.mjs graph \
  target/document-study/graph/release/lens-research-graph-adapter \
  "$LENS_STUDY_FLAWED_FICTIONS_JSON" "$LENS_STUDY_NONLINEAR_JSON_DIR" "$LENS_STUDY_CATERS_DIR"

node benchmarks/document-reasoning/evaluate.mjs edits \
  target/document-study/graph/release/lens-research-graph-adapter "$LENS_STUDY_FLAWED_FICTIONS_JSON"
```

The historical Graph-to-Lens ablations run from this benchmark directory.
`evaluate_evidence.mjs` compares a Graph CLI with a frozen Lens module.
Its `--event-ablation` flag enables the experimental projection of event
facts and intervals. `evaluate_proposition_oracles.mjs` replaces individual
evidence fields on private, source-annotated cases. The experimental CaTeRS
causal ranker reuses the Graph checkout's corpus parsing and scoring helpers.
Run it in the pinned Graph evaluation Python environment.

```sh
PYTHONPATH="$GRAPH_SOURCE/tests/corpus/tools" \
  python benchmarks/document-reasoning/evaluate_causal_ranker.py "$GRAPH_CLI" "$LENS_STUDY_CATERS_DIR"
```

The FlawedFictions primary split is pinned to dataset revision `733717281afdb715538b753f0f85ef7d55568b85`, file `data/flawed_fictions-00000-of-00001.parquet`, SHA-256 `584033c8475f100b2b4964227cf2c3e1e523549b6881c0398177b6fb8154592b`. Convert it to a JSON array with PyArrow 21.0.0 under Python 3.12. The Nonlinear Narrative Benchmark development input uses `dataset/movies_anon` at commit `91aebc5b057e02aa5b32403eb58b4c742ab11fbb` and excludes the schema-inspection work. The CaTeRS replay uses the 280 stories in the supplied BRAT annotation and text pairs for parts 1 through 14. [CaTeRS data release](https://www.cs.rochester.edu/nlp/rocstories/CaTeRS/)

The longer raw-text sample uses `data/flawed_fictions_long-00000-of-00001.parquet` from the same revision, SHA-256 `164f12d4d9a95680b05b5484133aeec4a34a1a2f8ba886439c731813b5309b62`. It is reported separately as a context-length stress test.

The text comparison uses Qwen3.5-2B Q4_K_M, revision `f6d5376be1edb4d416d56da11e5397a961aca8ae`, model SHA-256 `aaf42c8b7c3cab2bf3d69c355048d4a0ee9973d48f16c731c0520ee914699223`, and llama.cpp build b12909. The typed subset shares Lens's entire typed input. The raw subset receives the complete story. Both use a 16,384-token CPU context, seed 20261201, temperature zero, and a 192-token output cap with schema-constrained direct answers. Invalid outputs are scored separately from abstention. This local model tests full-context reading and evidence citation on the sampled stories. [Model card](https://huggingface.co/Qwen/Qwen3.5-2B), [pinned quantization](https://huggingface.co/unsloth/Qwen3.5-2B-GGUF/tree/f6d5376be1edb4d416d56da11e5397a961aca8ae), [runtime release](https://github.com/ggml-org/llama.cpp/releases/tag/b12909)

```sh
llama-server --model "$LENS_STUDY_MODEL" --host 127.0.0.1 --port 19082 \
  --ctx-size 16384 --parallel 1 --threads 8 --threads-batch 12 --n-gpu-layers 0 \
  --cache-ram 0 --reasoning off --chat-template-kwargs '{"enable_thinking":false}'

node benchmarks/document-reasoning/text-baseline.mjs typed 19082
node benchmarks/document-reasoning/text-baseline.mjs typed-guided 19082
node benchmarks/document-reasoning/text-baseline.mjs raw 19082 "$LENS_STUDY_FLAWED_FICTIONS_JSON" \
  target/document-study/graph/release/lens-research-graph-adapter
node benchmarks/document-reasoning/text-baseline.mjs raw 19082 "$LENS_STUDY_LONG_FICTIONS_JSON" \
  target/document-study/graph/release/lens-research-graph-adapter 6
```
