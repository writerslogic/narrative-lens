# Third controlled prose confirmation packet

This packet applies the unchanged [task](task.json) to 96 excerpts from 36 English public-domain works, one work per cluster. Each work contributes one positive created by a single local sentence insertion and one paragraph-complete original control. Twenty-four works also contribute a matched benign insertion that preserves continuity, eight in each category. There are 12 positives in each of knowledge, possession and location and 60 negatives. Bootstrap the 36 work clusters so that the variants of each work stay together.

The author of the cases was independent of detector development and did not read detector code, results or probe output. Works were fixed before their prose was read: the nine reserve works that the second packet never used came first, followed by 27 Project Gutenberg works. One planned edition resolved to a different work on download and was replaced before any prose was read, as recorded in [sources](fresh3-sources.json). After writing all cases, each positive was checked for a reading in which both statements hold (elapsed time, a different person or object, a lie or guess) and each original control for accidental contradiction. The labels are author-checked and have no separate human adjudication. [Frozen annotations](fresh3-annotations.json) [Frozen manifest](fresh3-manifest.json) [Edition archive](fresh3-archive.json)

Excerpts run from 252 to 656 words. The generated corpus has the schema of `fresh2-corpus.json`, with opaque `prose-` identifiers.

## Rebuild and verify

Run from the repository root with Node.js 24 or later. Download the archived editions if missing, one request at a time. The default builder validates the sources, archive, manifest and annotation bytes against the frozen files and every quoted span against the corpus loader.

```sh
archive=/Volumes/C/narrative-continuity/fresh3-sources
mkdir -p "$archive"
node -e 'for (const {ebook, url} of require("./benchmarks/raw-continuity/fresh3-archive.json")) console.log(ebook, url)' |
  while read -r ebook url; do
    [ -s "$archive/$ebook.txt" ] || { curl -fLsS -A 'Mozilla/5.0 (compatible; text-fetch)' "$url" -o "$archive/$ebook.txt" || exit 1
      printf '%s\n' "$url" > "$archive/$ebook.url"; sleep 3; }
  done

node benchmarks/raw-continuity/fresh3-build.mjs --sources "$archive" --output /Volumes/C/narrative-continuity/fresh3-corpus.json
node benchmarks/raw-continuity/fresh3-overlap.mjs /Volumes/C/narrative-continuity/fresh2-corpus.json /Volumes/C/narrative-continuity/fresh3-corpus.json
```

The corpus has SHA-256 `7bbe14c9f7675f9b72a69c1b2864fbba3ed030f7b3f479d16a525607b186c223`. Score it once with `fresh3-manifest.json` and `fresh3-annotations.json` using the existing comparison driver, keeping all variants of a work in one cluster. Reading cases for diagnosis turns this packet into development material.
