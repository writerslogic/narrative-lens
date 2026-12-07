# Second controlled prose confirmation packet

This supplemental packet applies the unchanged continuity task to 103 excerpts from 45 English public-domain works. Each work contributes one positive created by a single local sentence insertion and one paragraph-complete original control. Thirteen works also contribute a matched insertion that preserves continuity. There are 15 positives in each of knowledge, possession and location and 58 controls. Bootstrap the 45 work clusters so that the variants of each work stay together. The same model reviewer authored the edits and checked their labels independently of solver development, before inspecting any predictions on these excerpts. This packet measures sensitivity to controlled edits. Separate human adjudication and confirmation on naturally occurring defects remain outside its evidence. [Task definition](task.json) [Frozen annotations](fresh2-annotations.json)

The source catalog fixed three ordered groups of 18 before prose was consulted. The first 15 works in each group supplied eligible passages. The final three in each group are reserves, and the archive records every work, its reason for inclusion or reserve, and the exact edition hash. The selection draws on 221 normalized title checks against ContraDoc's NarrativeQA works and the first controlled packet and on name and eight-word-shingle checks against all 614 FlawedFictions rows. The two surfaced matches are incidental. *The Prince and the Pauper* shares three overlapping shingles from the single phrase “day by day and week by week until at last” with `flawed_fictions_long_36`, with different characters and settings. The reserve *Cranford* shares its place name with `flawed_fictions_39`, a Howard P. Stephenson story set on the Vandalia rail line. Work disjointness here concerns the study corpora. These widely published works may be familiar to a model through pretraining. [Source catalog](fresh2-sources.json) [Edition and eligibility archive](fresh2-archive.json) [Overlap check](fresh2-overlap.mjs) [Project Gutenberg permissions](https://www.gutenberg.org/policy/permission.html)

Knowledge witnesses include what a detective disclosed, a recalled conversation or sound, a contemporaneous belief about a transaction, and recognizing a previously unidentified host. Possession includes loss, destruction, retrieval, stamping or examining an item, and passage through a closed opening. Location includes indexed movements in a contiguous scene, visual and auditory evidence, locked spaces, and an actual person distinguished from a substitute. Controls preserve audible events outside a closed room, later transitions, imagination, retrospective or embedded speech, uncertainty, and distinct but related people or objects. The builder checks that each conclusion has separate numbered opposing passages and that each additional required cue is representable as a numbered passage. Excerpts run from 235 to 1,080 words, with a median of 460 words. The generated corpus retains paragraph boundaries and joins wrapped text within paragraphs.

The Otto Quill forensic audit was screened first. It groups 28 broad continuity labels across four works, including character names, ages and defects in the story bible. Its published summaries lack a reproducible raw source packet with the required paired witnesses, and the quoted manuscripts carry separate rights from the desk tooling. The second packet uses public-domain fiction as originally selected for the controlled protocol. [Otto Quill audit](https://ottoquill.com/method/reference/04-forensics/) [Otto Quill rights](https://ottoquill.com/desk/#rights)

## Rebuild and verify

Run from the repository root with Node.js 24. Download the archived copies into the ignored directory if they are missing. The default builder validates the source, manifest and annotation bytes against the frozen files. Use `fresh2-manifest.json` and `fresh2-annotations.json` with the existing comparison driver and keep both paired controls in the same work cluster. The opaque `prose-` identifiers have the existing predictor format.

```sh
archive=target/raw-continuity/fresh2-sources
mkdir -p "$archive"
node -e 'for (const {ebook, url} of require("./benchmarks/raw-continuity/fresh2-archive.json")) console.log(ebook, url)' |
  while read -r ebook url; do
    curl -fLsS "$url" -o "$archive/$ebook.txt" || exit 1
    printf '%s\n' "$url" > "$archive/$ebook.url"
  done

node benchmarks/raw-continuity/fresh2-build.mjs
node benchmarks/raw-continuity/fresh2-overlap.mjs \
  target/scoped-reasoning/data/flawed-fictions.json \
  target/scoped-reasoning/data/flawed-fictions-long.json
```

The generated `target/raw-continuity/fresh2-corpus.json` has SHA-256 `5980fc165d176acc404c474aeb5a32ca7abb8d608c8b5d8ce018f75bef60e05e`. The archive pins 54 original editions including the nine reserves. The manifest includes every generated positive and control. [Frozen manifest](fresh2-manifest.json)

## Frozen comparison

With the three recorded prediction files, both native addons, the Graph adapter and both PageGod scripts at the paths specified in the run record, score every arm with the command below. The scorer checks the source and addon digests. The run record specifies the models, prompts, requests, and source snapshots. [Frozen run](../evidence/raw-continuity-fresh2-run.json) [Scored results](../evidence/raw-continuity-fresh2-results.json)

```sh
base=target/raw-continuity/fresh2-comparison
node benchmarks/raw-continuity/compare-public.mjs target/raw-continuity/fresh2-corpus.json \
  target/scoped-reasoning/graph-build/release/lens-research-graph-adapter \
  target/raw-continuity/public-reviewed.node target/raw-continuity/incumbent.node \
  "$base/public.jsonl" "$base/results" \
  --manifest benchmarks/raw-continuity/fresh2-manifest.json \
  --annotations benchmarks/raw-continuity/fresh2-annotations.json \
  --direct "$base/direct-qwen4b.jsonl" --direct-stronger "$base/direct-qwen38.jsonl" \
  --pagegod target/raw-continuity/pagegod/scanner/experimental/LOCAL_ONLY__ANOMALY_ENGINE_V44_prose_tolerant.py \
  --pagegod target/raw-continuity/pagegod/scanner/LOCAL_ONLY__ANOMALY_ENGINE_V38.py
```

| Arm | TP | FP | FN | Invalid outputs | Works with false warnings |
| --- | ---: | ---: | ---: | ---: | ---: |
| Public Lens and the same-evidence and Graph-only arms | 0 | 0 | 45 | 0 | 0 |
| Direct Qwen3.5-4B | 4 | 93 | 41 | 0 | 83 |
| Direct Qwen3.8 Flash Next | 11 | 50 | 34 | 33 | 47 |
| PageGod V44 and V38, each | 0 | 0 | 45 | 0 | 0 |

The public arm's precision is undefined and its 95% recall interval is 0–7.9%. The strongest runnable arm achieved 18.0% grounded precision (95% CI 10.4–29.5%) and 24.4% recall (14.2–38.7%). The public arm's paired F1 difference was −0.208 (95% work-cluster bootstrap CI −0.317 to −0.103). The 90% precision and 50% recall gate remains open.

Lens proposed the annotated pair for 16 of 45 cases. Both endpoint quotations matched in nine cases. None of those pairs supplied verified typed evidence to Lens. Reading the scored cases for diagnosis makes this packet development material for subsequent implementations.
