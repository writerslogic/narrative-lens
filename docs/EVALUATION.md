# Evaluation

The document evidence study separates supplied-evidence reasoning, raw Graph extraction, and maintained report equivalence. Its benchmark drivers report scope and lifetime ablations, independent timestamp checks, and paired comparisons. [Document reasoning study](DOCUMENT_REASONING.md)

Evaluation is engineering evidence, not a measure of literary quality. Most authored cases are synthetic and have no independent human editorial validation. Confidence is heuristic unless an explicitly described calibration is used.

## Regression fixtures

`tests/fixtures/evaluation.json` and `evaluation-v2.json` contain authored cases and annotations. The annotated baseline corpus is in `tests/fixtures`; the finding regression metrics are in [`benchmarks/evaluation-v2-baseline.json`](../benchmarks/evaluation-v2-baseline.json). integration tests enforce supported findings, false-positive limits, and calibration isolation. `uv run --no-project scripts/verify_fixtures.py` checks fixture provenance and hashes. The finding-level suite tests manuscript interpretation, not extraction model quality.

## External references

Pinned ONNX parity evidence in `benchmarks/evidence/` checks selected model/runtime outputs and preprocessing on native and WASI targets. It verifies implementation fidelity for those exports only, not general model accuracy.

## Measurements and limitations

Historical Rust and Node performance records in `benchmarks/` describe particular workloads, profiles, and machines. They are not service guarantees and should not be compared across changed fixtures or environments. Readability follows published formulas and pinned data, but syllables and sentence boundaries remain English heuristics; formula scores do not measure comprehension.

To reproduce active fixture checks, run `uv run --no-project scripts/verify_fixtures.py` and `uv run --no-project scripts/verify_readability_resources.py`. Benchmark corpus preparation and recorded measurements are research tools, not CI smoke tests. Do not tune against held-out results.

The offline reasoning evaluator scores the Nonlinear Narrative Benchmark's event descriptions in telling order against its CAUSES edges. The inputs describe individual events and give each event its own passage. State and chronology substitution supplies annotated state changes and story times first, then adds annotated prerequisites. That last stage checks evidence mapping, witness retrieval and dependency replay. The prerequisites already encode potential causal mechanisms. Annotated questions and resolutions likewise test replay against REVEALS edges. The revision check removes the first event’s nonempty postconditions and measures changes in support against a separate chronological state replay.

Reader-question scoring runs analysis on each prefix separately. It compares open expectations with absolute position, relative position given the supplied length, current-passage interrogative cues and their running mean. LitBank supplies broad realis event annotations on fiction excerpts. Trigger overlap is a comparison across ontologies because the released Graph event API covers four kinds. A gold trigger must fall inside a returned predicate span. [LitBank event guidelines](https://aclanthology.org/P19-1353/).

Run `node scripts/evaluate_reasoning.mjs NONLINEAR_JSON_DIR LITBANK_BRAT_DIR` with the release addon. The nonlinear evaluation excludes schema-development work S01. Supply the exact development directory for each comparison because the LitBank denominator depends on the excerpts supplied. The existing runs on these sources are development evidence. [Nonlinear Narrative Benchmark](https://github.com/Starscream-11813/LLM-nonlinear-storytelling/tree/91aebc5b057e02aa5b32403eb58b4c742ab11fbb), [LitBank](https://github.com/dbamman/litbank/tree/3e50db0ffc033d7ccbb94f4d88f6b99210328ed8).

For a Graph development candidate, run `node scripts/evaluate_graph_projection.mjs STOCK_ADDON CANDIDATE_INDEX GRAPH_CLI NONLINEAR_JSON_DIR`. The candidate adapter exposes revision-matched Graph evidence with byte coordinates through `sceneGraphEvidence`. The script scores document-wide extraction, clause alignment, arguments, cross-scene causal markers, and scene-local projection. Gold endpoints, stated causes and chronology enter in separate substitutions after the raw evaluations. The gold-edge stage measures the reducer's capacity given the labeled causes.

For interactive latency, pass the same frozen manuscript to `node scripts/benchmark_session.mjs FILE context 1 100` and `node scripts/benchmark_session.mjs FILE session 1 100` on an idle host. The third argument scales the scene set and the fourth sets the edit count. The harness measures submission, first localized result, complete analysis, unchanged queries, active timer intervals and peak process RSS before validation. It compares the final incremental report with fresh analysis. Context completion includes transporting its report. Session completion records availability of the revision’s complete native report.

## Default report on published prose

`node scripts/measure_default_report.mjs NOVEL.txt...` counts the findings of the default configuration, split into chapters, and plants one misspelling in each of up to 20 chapters. Published novels are assumed to be clean, so spelling findings on them are false unless the word is dialect, foreign or invented. Project Gutenberg texts 1342, 98, 768, 2701 and 1260 (about 776,000 words):

| | 0.4.0 | 0.5.0 | Earlier default |
| --- | ---: | ---: | ---: |
| All findings | 17,052 | 1,783 | 355 |
| Spelling | 15,857 | 1,476 | 337 |
| Extra spaces | 985 | 132 | 10 |
| Missing beats | 35 | 0 | 0 |
| Planted misspellings found | not measured | 100 of 100 | 100 of 100 |

These five novels were used to choose the word list. The planted words are common misspellings picked by hand.

The Rust manuscript API was measured on the same five books (775,639 words), with the text preparation, planted words and insertion points from `scripts/measure_default_report.mjs`. Each report counts a spelling once per book. Original-text counts measure review volume and can include printing errors, older forms and deliberate voice.

| Review | Findings on original texts | Hand-picked typos detected | Random slips detected | Correct first suggestion for a random slip |
| --- | ---: | ---: | ---: | ---: |
| Default before scene vocabulary and uncommon-word checks | 131 | 100/100 | 1,993/2,494 | 1,700/2,494 |
| Default with those checks | 113 | 100/100 | 2,064/2,494 | 1,896/2,494 |

The random run used Python’s `random.Random(73)` and up to eight different slips per chapter, spaced at least 190 characters apart. It changed lowercase dictionary words of 4–12 letters by deleting, duplicating, swapping neighbouring letters or substituting a random letter. It skipped results in the dictionary or source book and used each altered spelling once across all five books. These books informed the filters.

A separate check used five more Project Gutenberg books (11, 35, 55, 120 and 25344), totalling 251,091 words. It used `random.Random(317)` and processed the input filenames in lexical order. It stripped the Gutenberg headers and footers, normalised whitespace, split on the next space after 12,000 characters and used the same four edits. The figures below count the 934 distinct planted forms. The first-suggestion column counts planted forms whose first replacement was the source word. An undetected typo contributes zero.

| Review | Findings on original texts | Random slips detected | Correct first suggestion |
| --- | ---: | ---: | ---: |
| Explicit spelling rule | 68 | 829/934 | 589/934 |
| Default | 31 | 795/934 | 701/934 |

The current mechanics rules were tuned on 68 other novels and then counted on 142 published novels (12.1 million words) that were not used for tuning:

| Findings in 142 novels | Earlier rules | Current |
| --- | ---: | ---: |
| Spelling | 13,590 | 4,391 |
| Extra spaces | 13,638 | 94 |
| Repeated words, without `had had` and `that that` | 657 | 142 |

These novels did expose one fault, full stops in titles such as "Mr." counted as single-spaced sentence ends, and the extra-spaces count is from after its repair. On 15 further novels, chosen partly for their dialect, leaving out words beside marks of dialect and words used only in speech lowers the spelling findings from 1,496 to 1,060. Most that remain are foreign, dialect or coined words that resemble an English one.

Stricter rules also miss more real mistakes. The earlier rules reported all of the misspellings below and 98% of the doubled words:

| Planted mistakes found | Current |
| --- | ---: |
| Misspellings from the codespell list, one to a sentence | 22,771 of 24,025 (95%) |
| Random keyboard slips, one to a sentence | 12,528 of 14,001 (89%) |
| Random slips in the running text of 96 novels | 22,914 of 24,140 (95%) |
| Words doubled at random places in the 142 novels | 67,079 of 78,169 (86%) |

Doubled words that are often correct account for most of the misses: `in in`, `that that`, `had had`, and `it it`, `you you` and `her her` in most positions.

Outside English the rule reads each scene's parse and reports only a function word (article, preposition, conjunction, auxiliary, particle or non-personal pronoun) doubled with the same tag and relation, and the same head or one copy hung on the other, which leaves out stammers of content words, emphatic doublings such as Italian `piano piano`, and `nous nous`. It was scored on the 2,550 pieces of the 88 novels used for the narrator rule (see below) (`cargo run --release --example repetition_languages`), and on a copy of each piece with one word, chosen at random, typed twice (`plant_repetitions.py`). The same books showed that a same-head check was needed (`von den den Garten` is correct), so these figures are not from unseen text.

| Language | Reports on the books as written | Real doublings among them | Planted function words found |
|---|---:|---:|---:|
| German | 2 | 1 | 155 of 254 (61%) |
| Spanish | 2 | 2 | 249 of 305 (82%) |
| French | 3 | 1 | 126 of 284 (44%) |
| Italian | 9 | 5 | 146 of 173 (84%) |
| Portuguese | 12 | 12 | 133 of 199 (67%) |

The seven wrong reports are two different words spelled alike (`der der Sohn`, a relative pronoun and an article), a character's stammer reported twice, Italian `su su` twice, `mio mio` and `Quello che fu fu`. Four of the Portuguese reports come from the errata tables of three books, which list misprints. The figures are from the second release of the models; with the first, the rule made 19 real and 7 wrong reports and found 833 of 1,218 planted words (68%) against 809 of 1,215 (67%) now. Most misses in German and Portuguese are planted copies that the parse tags differently from the word they double.

## Raw continuity detection

On the 103 inspected excerpts, local retrieval proposed both required passages for 33 of 45 issues in 816 candidate pairs. It found 11 of 15 knowledge pairs, 10 of 15 possession pairs and 12 of 15 location pairs. The local Graph verifier admitted zero pairs. The final report missed all 45 issues and flagged none of the 58 controls. Precision is undefined. The development run exposed two identical false warnings about a first mention of an activity ending. The final run used the revised handling of those transitions. Independent editors have yet to rate the output. [Local reproduction and editorial review protocol](../benchmarks/EDITORIAL_REVIEW.md)

The frozen task requires two correctly grounded passages and any additional decisive cue. It covers knowledge, possession, and location. The original 177-example Graph-only study had zero proposed pairs. A later public API comparison on 103 excerpts from 45 works had zero true positives, zero false warnings, and 45 misses. Its strongest direct-model arm found 11 of the 45 positives with 50 false warnings. The 90% precision and 50% recall requirements remain unmet. The comparison records category counts, work-cluster intervals, invalid outputs and stage costs. [Original Graph study](../benchmarks/evidence/raw-continuity-original.json) [Public API comparison and reproduction](../benchmarks/raw-continuity/fresh2-README.md)

On an inspected *Great Expectations* excerpt with a planted continuation, the public API recovered a location conflict when supplied the two witness locations. The initial model reading missed the push. The revised path recovered that clause, validated the person moved and the boundary crossed, and resolved when the later placement claim applied. The frozen scorer accepted the finding. Withdrawing temporal support removed it, and the frozen solver's compatible replay missed it. The model calls took about 164 seconds in total across the recorded and live stages of this diagnostic. [Trace, measured costs, and ablations](../benchmarks/evidence/raw-continuity-movement-development.json)

A separate seven-excerpt development comparison retrieved three of four positive witness pairs. The public path and frozen Lens each scored 0 true positives and 4 misses. The strongest direct model scored 3 true positives, 1 miss, and 3 invalid outputs. The public path's paired F1 difference was −0.857 across six work clusters, with a 95% interval of −1.000 to −0.400. A subsequent replay on the same inspected *Great Expectations* location example retrieved its own passages, reused responses for identical upstream requests, and resolved the shared event live. The scorer accepted the finding. The previous model responses and the live check account for 588.6 seconds of model time. [Exact source snapshots, stage traces, categories, and comparison command](../benchmarks/raw-continuity/compact-development-README.md)

ConStory-Checker reports 88.4% precision, 55.0% recall and 0.678 F1 on its separate planted-error task. A state-of-the-art claim requires both systems to use the same raw inputs, grounding rules, and work-cluster comparisons. [ConStory-Checker diagnostic evaluation](https://aclanthology.org/2026.findings-acl.410.pdf#page=14)

An optional third directory holds two CC BY 4.0 files of sentence-level plot annotations. The evaluator supplies one annotator’s sentence dependencies and retracts each aligned observation in turn. It compares the resulting impacts with each annotator’s transitive dependencies and reports their agreement. Alignment requires unique matching sentences after Unicode and whitespace normalization. The first schema-inspection story is excluded. The comparison measures changes to explanations under supplied evidence and gives an agreement baseline for interpreting the scores. [Two-annotator short-plot dataset](https://doi.org/10.5281/zenodo.18791170).

## Discourse modes

`craft::discourse_mode` labels paragraphs (`classify_paragraph`, `analyze_scene`) and sentences (`classify_sentences`) as action, dialogue, description, interiority, exposition or free indirect discourse, and tags paragraph story time as scenic, summary, pause or ellipsis. It is rule-based: quoted speech comes from quotation spans, the narration modes from word lists and the grammar cues in `craft::narration`. Text that is not recognisably English is left unassessed.

Two sets of evidence exist, and they disagree about how good the narration modes are.

Published prose, sentence level. 300 sentences sampled uniformly from two novels held out from all tuning (Jane Eyre, A Tale of Two Cities), labeled by one agent annotator under `tests/fixtures/discourse/GUIDE.md`; no human has validated the labels. Accuracy 0.622, with a label on 78% of sentences and 0.793 precision on those. Dialogue F1 is 0.92. On the 135 sentences outside quotation marks the classifier labels 54% at 0.62 precision, and it finds no exposition (F1 0.0). The sentence modes other than dialogue are therefore a weak signal on real prose. `tests/fixtures/discourse/README.md` has the table, the commands, a local model's agreement with the gold labels (0.707, kappa 0.607) and the result of a linear head on sentence embeddings, which was fitted, scored and not shipped.

Authored paragraphs. `tests/discourse_modes.rs` scores `classify_paragraph` against `tests/fixtures/discourse-modes.json` and against the classifier it replaced (Emathy's `analyze_discourse_modes`, predictions frozen in `discourse-modes-baseline.json`). Every passage was written by the agent that wrote the classifier, as a clear example of its mode, so these figures overstate accuracy on real manuscripts and serve as a regression check:

- `dev` (38, tuned on): accuracy 0.816 against 0.474.
- `seen_holdout` (38, read while the word lists were drafted): 0.947 against 0.474.
- `blind` (36, written after the first version was frozen; the rules have changed since, so it is no longer blind): accuracy 0.778 against 0.639, macro-F1 0.804 against 0.607, mode abstained on 11% of paragraphs, temporal accuracy 0.722 against 0.722.

The test asserts that macro-F1 clears the frozen baseline by 0.15 on every split and that blind accuracy and coverage stay above fixed floors.

`NL-VOICE-NARRATOR` was set on 27 public-domain novels, revised after a second set of 30, and then scored on 31 more, all split into chapters (3,330 in total). Over the 88 novels it makes three reports:

- two chapters in which the first-person narrator really is absent (a police report in *The Moonstone*, a doctor's story in *The Moon and Sixpence*), both deliberate;
- one wrong, verse recited inside a long speech in *Babbitt*.

The last 31 novels had one wrong report, *A Portrait of the Artist as a Young Man*, from a fault in reading speech marked by dashes; that fault was fixed afterwards with the thresholds unchanged. They now have none. These books have no accidental changes of narrator, so recall was measured by placing one chapter from a book of the other kind inside each: 401 of 580 (69%) were reported, and 352 of 580 (61%) when the books were cut into pieces of about 1,500 words. Most misses are scenes too short or too mixed to judge. Recall on real slips is unmeasured.

On 31 modern books (1,440 chapters) the rule made no report, and one when they were cut into 2,890 pieces of about 1,500 words. It found fewer planted scenes there: 107 of 255 chapters (42%) and 169 of 315 pieces (54%). It stays silent in books that mix in diaries, transcripts or letters, or that leave speech unmarked.

A further 77 books, mostly modern and all unseen, came without usable chapter breaks and were cut into pieces. The rule as it then stood made four reports in 3,699 pieces of about 1,500 words and five in 1,814 of about 3,000. One was a diary. Four came from one third-person novel that prints its characters' thoughts unmarked (as in "She shut the door. I have to call him."), and one from verse. An "I" whose verbs are mostly in the present, beside a "he" or "she" who acts in the past, is now taken for a character's thought. That leaves two reports at each size: the diary, and three scenes whose first-person narrator goes unmentioned. Planted scenes found went from 287 to 278 of 580 (48%) in the shorter pieces and from 274 to 290 of 490 (59%) in the longer. Speeches after a speaker's name, as in a script or transcript, are no longer read as narration either. The limits for the thought check were chosen with these books included, so the later figures are not from unseen text.

Outside English the rule reads each scene's Universal Dependencies parse (`Scene.words`) with Narrative Graph's speech spans. It was scored on 88 Project Gutenberg novels whose narrator is known, cut into 2,550 pieces of about 3,000 words and parsed by Narrative Graph's `ud` models (`benchmarks/narrator-languages`; `cargo run --release --example narrator_languages`). Gutenberg's double hyphens were set as em dashes. Planting worked as above: one piece from the middle of a book of the other kind, placed in the middle of each book.

| Language | Books (first/third person) | Reports on the books as written | Third-person pieces found in first-person books | First-person pieces found in third-person books |
|---|---|---|---|---|
| German | 7/12 | 0 | 5 of 7 | 6 of 12 |
| Spanish | 9/11 | 1, a diary inside *La Regenta* | 3 of 9 | 8 of 11 |
| French | 9/11 | 0 | 4 of 9 | 8 of 11 |
| Portuguese | 6/9 | 0 | 1 of 6 | 6 of 9 |
| Italian | 5/9 | 0 | 0 of 5 | 4 of 9 |

The figures are from the second release of the models (version 2 of the format). With the first, the rule found one more first-person piece in Spanish and none of the Portuguese third-person pieces, and reported a deliberate memoir chapter in Italian. The rule is assessed in all five languages because it made no wrong report on any of them; in Italian it finds only a first-person scene among third-person ones.

The scores came after three faults found on these books were fixed: speech after a colon or a line-ending dash was read as narration, and imperfect and conditional verbs, which Spanish and Portuguese spell alike for "I" and "he", counted as an "I". The books were also used to choose that fix, so the figures are not from unseen text. Italian and Portuguese find fewer planted pieces because their taggers mark some adjectives and gerunds as first-person verbs, and these Portuguese books use the old spelling. A parse error makes a scene unclear rather than reported.

With `Scene.viewpoint` recorded, the same rule was scored as follows:

| Check | Result |
|---|---|
| First-person novels with the right narrator recorded: 19 used to choose the limit, 11 unseen, 4 modern, and 11 more, mostly modern, in pieces of about 3,000 words | 1 report in 623 chapters, 0 in 307, 1 in 145, 1 in 250 pieces |
| The same novels with another character recorded | found in 359 of 657 chapters (55%), 139 of 329 (42%), 134 of 173 (77%), 217 of 312 pieces (70%) |
| Eight pairs of novels interleaved as alternating narrators | 0 reports in 294 scenes; 93 of 128 planted changes found (73%), none without `viewpoint` |
| A modern novel whose chapters are titled by viewpoint character | 0 reports in 82 chapters; 33 of 40 planted first-person scenes found |

The unseen novels first gave two reports, both for a relative with the narrator's surname; titles such as "Mr." are no longer ignored when names are matched, and the figures are from after that change.

`craft::narration::tense_consistency` and `viewpoint_consistency`, and `craft::emotion::emotion_arc`, have unit tests only. Their precision on manuscripts is unmeasured: the tense and viewpoint checks read surface word forms and do not resolve pronouns, and the arc aggregates the emotion model's outputs without an independent reference.
