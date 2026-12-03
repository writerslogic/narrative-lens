# Compact-model continuity development

The comparison has seven inspected excerpts, six work clusters, four positives and three controls. The scores use the frozen knowledge, possession and location task and exact source requirements. The original 177-example Graph-only study is recorded separately. [Task](task.json) [Original comparison](../evidence/raw-continuity-original.json) [Run record and full results](../evidence/raw-continuity-compact-development.json)

| Arm | TP | FP | FN | Invalid excerpts | Excerpts with false warnings |
| --- | ---: | ---: | ---: | ---: | ---: |
| Lens with predicted observations | 0 | 0 | 4 | 1 | 0 |
| Candidate and frozen Lens with registry Graph, each | 0 | 0 | 4 | 0 | 0 |
| Frozen Lens and three candidate ablations on the same projected evidence, each | 0 | 0 | 4 | 1 | 0 |
| Direct local Qwen3.5-4B | 0 | 2 | 4 | 0 | 2 |
| Direct Qwen3.8 Flash Next | 3 | 0 | 1 | 3 | 0 |

No positive pair entered either solver. Both knowledge pairs and the location pair reached the shortlist and failed interpretation. The possession pair fell below the proposal budget. The public path missed two knowledge inconsistencies, one possession inconsistency and one location inconsistency. The direct Qwen3.8 arm found one positive in each category. Qwen3.8 had 100% precision (95% Wilson interval 43.9–100%) and 75% recall (30.1–95.4%). Public Lens had undefined precision and 0% recall (0–49.0%). The paired grounded F1 difference against Qwen3.8 was −0.857 with a 95% work-cluster interval of −1.000 to −0.400. Against either frozen Lens arm the difference and both interval endpoints were zero.

Public Lens p95 wall time was 356.6 s, including 356.4 s of model calls, 3.7 ms of source preparation, 2.0 ms of Graph extraction within source preparation, 195.8 ms of projection and 84.3 ms from attachment through completed retained analysis. Native solver p95 was 0.0013 ms on the empty admitted evidence. The direct models' measured p95 model times were 43.4 s for local Qwen3.5-4B and 68.6 s for Qwen3.8. Stage percentiles summarize different requests or excerpts and need not add up to the total percentile.

## Location replay with predicted inputs

The raw-text API retrieved the courtyard pair without supplied witness locations. Exact prior model responses supplied the grounded placement and completed removal. Lens used the two grounded endpoints and the intervening text to bind the claimed enclosure, then called the model live to resolve whether the lock reference pointed to the completion of that movement. The native finding cited the opposite placement claims, the time cue, the locking action and the enclosing boundary. The scorer recorded 1 TP, 0 FP, 0 FN and 0 invalid outputs. The candidate also found the conflict without the explicit correspondence relation because the two verified states shared a key. The frozen solver and the temporal ablation each missed it. The Wilson intervals for precision and recall are both 20.7–100% on this single edited example.

The previous model responses account for 505.1 s and the live check took 83.4 s. The replay used 0.5 ms in Graph, 0.7 ms in source preparation including Graph, 43.4 ms in projection, 0.2 ms in the solver and 2.9 ms in the retained step. Its 83.5 s wall time omits the time already spent obtaining the reused responses. Both results are development evidence. [Exact trace and ablations](../evidence/raw-continuity-compact-development.json)

An unpublished Linux package found the same conflict with a local model on a cold run from plain manuscript text. The provider calls took 315.4 s. Deleting the inserted sentence withdrew the earlier finding. Reinserting it after a new opening sentence moved the witness pair, and the model returned an empty support list for a correctly transcribed placement. Lens missed the relocated conflict. The current code has a tested fallback for omitted support on a fully grounded declarative placement. The fallback awaits a live revision replay. [Installed-package trace and measurements](../evidence/raw-continuity-compact-development.json)

## Reproduce scoring

From the repository root, restore the recorded prediction files and exact addon, Graph adapter and source bundle from the run record. Use the original seven-excerpt manifest for both direct models and all Lens arms. The scorer checks the content digests and uses the recorded model JSONL responses.

```sh
study=target/raw-continuity/compact-context-development
node benchmarks/raw-continuity/compare-public.mjs target/raw-continuity/fresh-prose-corpus.json \
  target/scoped-reasoning/graph-build/release/lens-research-graph-adapter \
  target/qualification/release-0.2.1-context/narrative-lens.linux-x64-gnu.node target/raw-continuity/incumbent.node \
  "$study/public-development.jsonl" "$study/rescored" --manifest "$study/public-development-manifest.json" \
  --annotations benchmarks/raw-continuity/fresh-prose-annotations.json --direct "$study/direct-development.jsonl" \
  --direct-stronger target/raw-continuity/fresh-prose-gpu/direct-qwen38-text.jsonl
```
