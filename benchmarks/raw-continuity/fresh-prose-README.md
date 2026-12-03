# Supplemental controlled fiction passages

The frozen [task version 1](task.json) governs what counts as a conflict and which passages are required. This packet uses 30 original fiction works selected before prediction. Each supplies one contiguous, paragraph-complete passage, one copy with a single local continuity edit, and, for 13 works, a second copy with a plausible neighboring edit. The 73 passages contain 10 knowledge, 10 possession, and 10 location conflicts, plus 43 controls. Their lengths range from 266 to 887 words, with a median of 604. [Work selection](fresh-prose-sources.json) · [Sources and checksums](fresh-prose-archive.json) · [Frozen manifest](fresh-prose-manifest.json)

The controls include beliefs, reported claims, dreams, uncertain recognition, separate original and replica objects, and transfers that the narrative actually describes. The model reviewer independently of solver development chose the passages, authored the changes and checked every gold label before seeing predictions. The labels have no separate human adjudication. This stress test measures recovery of designed conflicts in real prose contexts. Estimates for naturally occurring manuscript errors still come from the separately frozen confirmation data. Interpret paired intervals with the original work as the resampling unit. [Edit specifications](fresh-prose-cases.mjs) · [Grounding and reasons](fresh-prose-annotations.json)

The named source works had zero title matches against the 191 titles in the ContraDoc source catalog. The 614 FlawedFictions texts have no consistent title fields, so the overlap audit uses distinctive name mentions and shared sequences of eight normalized words. The three candidates were manually checked. One reference to the queen of hearts is a playing card in Andersen’s tale about a jumping contest. The two Dracula matches are unrelated common phrases in stories about twelve brothers and a festival on the Yangtze. These checks screen dataset overlap. They cannot establish whether a pretrained model has encountered the public books. [Overlap audit](fresh-prose-overlap.mjs)

## Reproduction

Run these commands from the repository root with Node.js 24. The untouched source editions are downloaded to an ignored directory. The builder verifies source, gold and manifest checksums against the frozen files and checks that each positive is representable with separate numbered opposing passages and, where needed, a third cue. The excerpt normalization joins wrapped text within each paragraph. [Project Gutenberg permission policy](https://www.gutenberg.org/policy/permission.html)

```sh
mkdir -p target/raw-continuity/fresh-prose
jq -r '.[] | [.ebook, .url] | @tsv' benchmarks/raw-continuity/fresh-prose-archive.json |
  while IFS="$(printf '\t')" read -r ebook url; do
    curl -fsSL --retry 2 "$url" -o "target/raw-continuity/fresh-prose/$ebook.txt" || exit 1
    printf '%s\n' "$url" > "target/raw-continuity/fresh-prose/$ebook.url"
  done
node benchmarks/raw-continuity/fresh-prose-build.mjs
node benchmarks/raw-continuity/fresh-prose-overlap.mjs "$SHORT_JSON" "$LONG_JSON"
```

Use `target/raw-continuity/fresh-prose-corpus.json` with the raw continuity runner, and pass `--manifest benchmarks/raw-continuity/fresh-prose-manifest.json` and `--annotations benchmarks/raw-continuity/fresh-prose-annotations.json` to the scorer. The record IDs contain no class or edit marker. Provide each story to the model by itself and use annotations only for scoring. [Runner documentation](README.md)
