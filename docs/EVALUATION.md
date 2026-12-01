# Evaluation

Evaluation is engineering evidence, not a measure of literary quality. Most authored cases are synthetic and have no independent human editorial validation. Confidence is heuristic unless an explicitly described calibration is used.

## Regression fixtures

`tests/fixtures/evaluation.json` and `evaluation-v2.json` contain authored cases and annotations. The annotated baseline corpus is in `tests/fixtures`; the finding regression metrics are in [`benchmarks/evaluation-v2-baseline.json`](../benchmarks/evaluation-v2-baseline.json). integration tests enforce supported findings, false-positive limits, and calibration isolation. `uv run --no-project scripts/verify_fixtures.py` checks fixture provenance and hashes. The finding-level suite tests manuscript interpretation, not extraction model quality.

## External references

Pinned ONNX parity evidence in `benchmarks/evidence/` checks selected model/runtime outputs and preprocessing on native and WASI targets. It verifies implementation fidelity for those exports only, not general model accuracy.

## Measurements and limitations

Historical Rust and Node performance records in `benchmarks/` describe particular workloads, profiles, and machines. They are not service guarantees and should not be compared across changed fixtures or environments. Readability follows published formulas and pinned data, but syllables and sentence boundaries remain English heuristics; formula scores do not measure comprehension.

To reproduce active fixture checks, run `uv run --no-project scripts/verify_fixtures.py` and `uv run --no-project scripts/verify_readability_resources.py`. Benchmark corpus preparation and recorded measurements are research tools, not CI smoke tests. Do not tune against held-out results.

The offline reasoning evaluator accepts the published anonymized Nonlinear Narrative Benchmark JSONs and a LitBank BRAT event directory. It compares directed explanation candidates with the withheld CAUSES edges. One condition supplies annotated preconditions, postconditions and story times. A separate assisted condition pairs annotated questions and resolutions against withheld REVEALS edges. The revision test removes the first event’s nonempty postconditions and compares reported dependency losses with an independent chronological replay of the state flags. The end-to-end condition supplies event descriptions in telling order. Chronological adjacency has access to the gold order. Discourse adjacency has access to presentation order. Prefix discrimination compares the stock engine’s open expectation count, remaining relative position, and the current passage’s interrogative cue count against the annotated presence of unresolved questions. This measures observable information dynamics. Human suspense ratings require a separate reader study. The LitBank task measures localized event triggers against all annotated realis events. A gold trigger must fall inside the upstream predicate span. Results from the two tasks have different denominators.

Run `node scripts/evaluate_reasoning.mjs NONLINEAR_JSON_DIR LITBANK_BRAT_DIR` with the release addon. The nonlinear evaluation excludes schema-development work S01. The literary event cohort uses the existing 24-work author-disjoint split. Sources are the [Nonlinear Narrative Benchmark](https://github.com/Starscream-11813/LLM-nonlinear-storytelling/tree/91aebc5b057e02aa5b32403eb58b4c742ab11fbb) and [LitBank](https://github.com/dbamman/litbank/tree/3e50db0ffc033d7ccbb94f4d88f6b99210328ed8).

For interactive latency, pass the same frozen manuscript to `node scripts/benchmark_session.mjs FILE context 1 100` and `node scripts/benchmark_session.mjs FILE session 1 100` on an idle host. The third argument scales the scene set and the fourth sets the edit count. The harness measures submission, first localized result, complete analysis, unchanged queries, active timer intervals and peak process RSS before validation. It compares the final incremental report with fresh analysis. Context completion includes transporting its report. Session completion records availability of the revision’s complete native report.


An optional third directory holds the two CC BY 4.0 JSON files from León, Gervás, Delatorre and Tapscott’s [two-annotator short-plot dataset](https://doi.org/10.5281/zenodo.18791170). The evaluator takes one annotator’s sentence dependencies as input and retracts each aligned observation in turn. It compares the resulting affected passages with the transitive dependencies of each annotator separately. Alignment requires unique matching sentences after Unicode and whitespace normalization. The first schema-inspection story is excluded. This condition measures changes to explanations in Spanish-language evidence supplied by annotators.
