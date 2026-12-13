# Discourse-mode data

Work in progress on branch `feat/discourse-modes`. Nothing here is validated by a human yet.

- `GUIDE.md`: the labeling guide.
- `items.jsonl`: 900 sentences, 150 per book, sampled uniformly with a fixed seed by
  `cargo run --release --features onnx --bin discourse-tool -- sample CORPUS_DIR items.jsonl 150`
  from the six public-domain novels in narrative-graph's `tests/corpus` (Gutenberg 1260, 1342, 158, 2701, 768, 98).
- `labels-gold-claude.tsv`: the 300 sentences of the held-out books (1260 Jane Eyre, 98 A Tale of Two Cities),
  labeled by Claude under the guide without seeing any classifier output. One annotator, not a human.
- `labels-teacher-qwen3-14b.tsv`: all 900 labeled by a local model (`scripts/discourse_teacher.py`, ollama, resumable).

Derived files live in `target/discourse/` (ignored): `embeddings.jsonl` from
`scripts/discourse_embed_reference.py` and `lexical.jsonl` from `discourse-tool lexical ITEMS.jsonl CORPUS_DIR OUT.jsonl`, which classifies each sentence inside its paragraph.

Fit and score:

    uv run --no-project scripts/discourse_fit.py tests/fixtures/discourse/items.jsonl target/discourse/embeddings.jsonl \
      --train tests/fixtures/discourse/labels-teacher-qwen3-14b.tsv --gold tests/fixtures/discourse/labels-gold-claude.tsv \
      --holdout 1260,98 --second tests/fixtures/discourse/labels-teacher-qwen3-14b.tsv --lexical target/discourse/lexical.jsonl

Known problems:

- `discourse-tool embed` fails on this macOS 27 arm64 host: ONNX Runtime selects the CoreML provider and the
  MiniLM embedding model errors at run ("Unable to compute the prediction using a neural network model"). The
  reference script uses the CPU provider. Parity between it and the crate backend is not yet checked.
- About half of uniformly sampled sentences are quoted speech, which is detected from quotation spans, so the head
  is trained and judged on narration sentences only.

Measured 2026-12-11 on the 300 held-out sentences (296 scored; gold labels by Claude, one annotator, not a human).
Reports are regenerated into `target/discourse/` by the commands above and by
`uv run --no-project scripts/discourse_score.py LABELS.tsv target/discourse/lexical.jsonl [--narration]`.

| System | Accuracy | Coverage | Precision when labeled | Macro-F1 |
| --- | --- | --- | --- | --- |
| Rules, first version, sentence alone | 0.311 | 0.838 | 0.371 | 0.282 |
| Rules now (`classify_sentences`, paragraph quotation spans) | 0.622 | 0.784 | 0.793 | 0.392 |
| Quotation spans plus linear head on MiniLM embeddings, no threshold | 0.689 | 1.000 | 0.689 | 0.428 |
| Local teacher (qwen3:14b) scored as a classifier | 0.716 | 1.000 | 0.716 | 0.560 |

- The gain of the rules is quoted speech: dialogue F1 0.92. On the 135 sentences outside quotation spans the rules
  label 54% at 0.62 precision (accuracy 0.33), and exposition F1 is 0.0. The threshold (`SENTENCE_MIN_SCORE`,
  `SENTENCE_MIN_LEAD`) was chosen on training books 1342 and 158 against teacher labels; the gold set was scored after.
  The aggregate confusion matrix of the first version on the gold set was seen before the rules were changed, so the
  gold figures are not from a fully blind test.
- The head is not good enough to ship and has no Rust runtime. Trained on the 257 teacher-labeled narration sentences
  of the four training books, it reaches 0.47 accuracy on held-out narration (macro-F1 0.375; leave-one-book-out
  macro-F1 0.397 on training books), and the threshold that validates at 0.90 precision keeps 3% of narration.
  The teacher agrees with the gold labels on 0.707 of sentences (kappa 0.607), which caps what these labels can teach.
  A useful head needs a few thousand narration sentences with labels better than the teacher's.
- 20 gold sentences are stories told inside a long quotation (Rochester's account, Manette's letter). The gold labels
  give them the mode of their content; the classifier calls them dialogue because they are inside quotation marks.
  They count as errors above.
- Gold label mix: dialogue 149, action 67, interiority 32, exposition 26, description 17, free_indirect 5, other 4.
  Five free-indirect cases are too few to score that class.
