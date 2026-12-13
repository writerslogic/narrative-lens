# /// script
# requires-python = ">=3.11"
# ///
"""Score sentence-level mode predictions against a label file.

usage: discourse_score.py LABELS.tsv PREDICTIONS.jsonl [--books 1260,98] [--narration]

LABELS is `id<TAB>label`; PREDICTIONS has one `{"id", "mode"}` per line, mode
null when the classifier abstained. `other` labels are left out. --narration
drops sentences labeled dialogue.
"""
import argparse
import collections
import json

p = argparse.ArgumentParser()
p.add_argument("labels")
p.add_argument("predictions")
p.add_argument("--books", default="")
p.add_argument("--narration", action="store_true")
a = p.parse_args()
books = set(filter(None, a.books.split(",")))
pred = {}
for line in open(a.predictions, encoding="utf-8"):
    row = json.loads(line)
    pred[row["id"]] = row["mode"]
gold = {}
for line in open(a.labels, encoding="utf-8"):
    parts = line.rstrip("\n").split("\t")
    if len(parts) >= 2 and parts[1] != "other" and (not books or parts[0].split("-")[0] in books):
        if not (a.narration and parts[1] == "dialogue"):
            gold[parts[0]] = parts[1]
n = len(gold)
hit = sum(pred.get(i) == g for i, g in gold.items())
labeled = sum(pred.get(i) is not None for i in gold)
classes = sorted(set(gold.values()))
f1 = []
confusion = collections.defaultdict(collections.Counter)
for i, g in gold.items():
    confusion[g][pred.get(i) or "none"] += 1
for c in classes:
    tp = sum(pred.get(i) == c for i, g in gold.items() if g == c)
    fp = sum(pred.get(i) == c for i, g in gold.items() if g != c)
    fn = sum(pred.get(i) != c for i, g in gold.items() if g == c)
    f1.append(2 * tp / (2 * tp + fp + fn) if tp else 0.0)
print(json.dumps({
    "n": n,
    "accuracy": round(hit / n, 3),
    "coverage": round(labeled / n, 3),
    "precisionWhenLabeled": round(hit / labeled, 3) if labeled else None,
    "macroF1": round(sum(f1) / len(f1), 3),
    "f1": {c: round(v, 3) for c, v in zip(classes, f1)},
    "confusion": {g: dict(row) for g, row in sorted(confusion.items())},
}, indent=1))
