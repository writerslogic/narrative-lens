# Supplemental ContraDoc confirmation

This packet applies [task version 1](task.json) to the edited plot summaries in ContraDoc's story domain. ContraDoc used two human verifiers for each accepted general contradiction. A separate model reviewer applied the narrower task and checked both quoted passages for eligible positives before system scoring. The original full-prose confirmation has its own manifest and annotations. [ContraDoc paper](https://aclanthology.org/2024.naacl-long.362/) · [ContraDoc data](https://github.com/ddhruvkr/CONTRADOC/tree/d1c42d1e433595dd6e98fab7b669722cdc050b1d)

The manifest groups variants by the published NarrativeQA work title. Every one of the 284 story rows matched its source summary at five-word-shingle Jaccard overlap of at least 0.87. The mapping uses the summary text and the NarrativeQA catalog. Matching source-title and distinctive character names against both FlawedFictions corpora identified the Jeremy Fisher and Samuel Whiskers works. The manifest records those two exclusions and thirteen rows from non-narrative works. NarrativeQA provides the underlying Wikipedia summaries under CC BY-SA 3.0. ContraDoc releases its dataset under Apache 2.0. [NarrativeQA catalog and attribution](https://github.com/google-deepmind/narrativeqa/tree/904246f6d1fe99a99a08a03501fe3e619af2cee5/third_party/wikipedia) · [ContraDoc license](https://github.com/ddhruvkr/CONTRADOC/blob/d1c42d1e433595dd6e98fab7b669722cdc050b1d/LICENSE)

The 269 eligible rows span 177 works. The 135 published positives include one knowledge and one location inconsistency under task version 1, 21 ambiguous cases, and 112 issues outside the task. All 134 eligible published negatives are retained. The two scoped positives come from different works and give limited recall evidence. Report this track separately from complete raw fiction.

## Reproduction

```sh
mkdir -p target/raw-continuity/contradoc-upstream
curl -fsSL https://raw.githubusercontent.com/ddhruvkr/CONTRADOC/d1c42d1e433595dd6e98fab7b669722cdc050b1d/ContraDoc.json -o target/raw-continuity/contradoc-upstream/ContraDoc.json
curl -fsSL https://raw.githubusercontent.com/google-deepmind/narrativeqa/904246f6d1fe99a99a08a03501fe3e619af2cee5/documents.csv -o target/raw-continuity/contradoc-upstream/documents.csv
curl -fsSL https://raw.githubusercontent.com/google-deepmind/narrativeqa/904246f6d1fe99a99a08a03501fe3e619af2cee5/third_party/wikipedia/summaries.csv -o target/raw-continuity/contradoc-upstream/summaries.csv
uv run --no-project --offline python benchmarks/raw-continuity/fresh-contradoc-prepare.py \
  target/raw-continuity/contradoc-upstream \
  target/raw-continuity/fresh-contradoc-corpus.json \
  target/raw-continuity/fresh-contradoc-manifest.json
cmp target/raw-continuity/fresh-contradoc-manifest.json benchmarks/raw-continuity/fresh-contradoc-manifest.json
```

Pass the generated corpus to the comparison scorer with `--manifest benchmarks/raw-continuity/fresh-contradoc-manifest.json` and `--annotations benchmarks/raw-continuity/fresh-contradoc-annotations.json`.
