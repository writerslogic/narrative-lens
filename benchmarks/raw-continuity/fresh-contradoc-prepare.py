import argparse
import csv
import hashlib
import html
import json
import re
import unicodedata
from collections import Counter, defaultdict
from pathlib import Path


SOURCES = {
    "ContraDoc.json": "def2213b8c6314353614ddadd0c8bbefeb883a2ccd4ebfcacacf10e8754e158c",
    "documents.csv": "6dffa4cc0b5c9963fe3a097c87f04aa7767da36627500cc7a0d69e2405e1144a",
    "summaries.csv": "87d12b849219015c4fe717e95c707671d802c181145e8ba2acc11dff23ea7c75",
}
NON_NARRATIVE = {
    "Abraham Lincoln's first inaugural address",
    "Agatha Christie",
    "Copyright Act of 1976",
    "Degeneration (Nordau)",
    "Josephus's Discourse to the Greeks concerning Hades",
    "Perpetual Peace: A Philosophical Sketch",
    "The Condition of the Working Class in England",
    "The Different Forms of Flowers on Plants of the Same Species",
    "The Discovery of the Future",
    "The Formation of Vegetable Mould through the Action of Worms",
    "The Promise of World Peace",
    "War and the Future",
}
OVERLAP = {
    "The Tale of Mr. Jeremy Fisher": "flawed_fictions_65",
    "The Tale of Samuel Whiskers or The Roly-Poly Pudding": "flawed_fictions_long_197",
}


def digest(data):
    return hashlib.sha256(data).hexdigest()


def clean(text):
    text = re.sub(r"</?(?:p|li|br|m|em|i|b|strong)(?:\s*/)?\s*>", " ", text, flags=re.I)
    return " ".join(html.unescape(text).split())


def shingles(text):
    tokens = re.findall(r"[^\W_]+", unicodedata.normalize("NFKC", text).lower())
    return set(zip(tokens, tokens[1:], tokens[2:], tokens[3:], tokens[4:]))


def align_summary(text, index, references):
    grams = shingles(text)
    candidates = Counter(i for gram in grams for i in index.get(gram, ()))
    ranked = sorted(
        (
            overlap / (len(grams) + len(references[i]) - overlap),
            i,
        )
        for i, overlap in candidates.items()
    )
    assert ranked, "missing NarrativeQA source"
    best, i = ranked[-1]
    assert best >= 0.8, "insufficient NarrativeQA source overlap"
    if len(ranked) > 1:
        assert best - ranked[-2][0] >= 0.25, "ambiguous NarrativeQA source"
    return i


def pack(upstream):
    for filename, expected in SOURCES.items():
        assert digest((upstream / filename).read_bytes()) == expected, filename
    with (upstream / "documents.csv").open(encoding="utf-8", newline="") as file:
        metadata = {row["document_id"]: row for row in csv.DictReader(file)}
    with (upstream / "summaries.csv").open(encoding="utf-8", newline="") as file:
        summaries = list(csv.DictReader(file))
    references = []
    index = defaultdict(list)
    for i, row in enumerate(summaries):
        grams = shingles(row["summary"])
        references.append(grams)
        for gram in grams:
            index[gram].append(i)
    data = json.loads((upstream / "ContraDoc.json").read_bytes())
    corpus = []
    included = []
    excluded = []
    for label, rows in sorted(data.items()):
        for source_id, row in sorted(rows.items()):
            if row["doc_type"] != "story":
                continue
            assert label in {"neg", "pos"} and row["unique id"] == source_id
            i = align_summary(row["text"], index, references)
            doc_id = summaries[i]["document_id"]
            title = metadata[doc_id]["wiki_title"]
            assert title and metadata[doc_id]["kind"] == "gutenberg"
            cluster = unicodedata.normalize("NFKC", title).casefold()
            example = {"id": "contradoc_" + source_id, "cluster": cluster, "title": title}
            if title in NON_NARRATIVE:
                excluded.append({**example, "reason": "non-narrative source"})
                continue
            if title in OVERLAP:
                excluded.append(
                    {**example, "reason": "same work in FlawedFictions", "overlap": OVERLAP[title]}
                )
                continue
            text = clean(row["text"])
            assert text, source_id
            included.append({**example, "documentId": doc_id, "sha256": digest(text.encode())})
            ref = row.get("ref sentences") or []
            if isinstance(ref, str):
                ref = [ref]
            corpus.append(
                {
                    "example_id": example["id"],
                    "story": text,
                    "cont_error": int(label == "pos"),
                    "cont_error_expl": "Published ContraDoc " + label,
                    "cont_error_lines": clean(row.get("evidence") or ""),
                    "contradicted_lines": "</li>".join(clean(s) for s in ref),
                }
            )
    assert len(included) + len(excluded) == 284
    manifest = {
        "taskVersion": 1,
        "domain": "Supplemental edited narrative summaries",
        "inputSha256": SOURCES,
        "included": included,
        "excluded": excluded,
    }
    return corpus, manifest


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("source_directory", type=Path)
    parser.add_argument("corpus", type=Path)
    parser.add_argument("manifest", type=Path)
    args = parser.parse_args()
    corpus, manifest = pack(args.source_directory)
    for path, contents in [(args.corpus, corpus), (args.manifest, manifest)]:
        path.write_text(json.dumps(contents, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()
