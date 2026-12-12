# /// script
# requires-python = ">=3.11"
# dependencies = ["numpy>=2,<3", "scikit-learn>=1.6,<2"]
# ///
"""Fit and score the discourse-mode head on sentence embeddings.

    uv run --no-project scripts/discourse_fit.py ITEMS.jsonl EMBEDDINGS.jsonl \
        --train TRAIN.tsv --gold GOLD.tsv --holdout 1260,98 [--second SECOND.tsv] \
        [--lexical LEXICAL.jsonl] [--weights OUT.json] [--model-sha256 HEX]

TRAIN.tsv labels the training books; GOLD.tsv labels the held-out books, which
never reach fitting or model selection. The regularization strength and the use
of the previous sentence are chosen by leave-one-book-out validation on the
training books only. `--second` reports agreement of a second annotator with the
gold labels. `--lexical` scores the rule-based classifier on the same sentences.

When the `--lexical` rows carry `quoted` (the share of each sentence inside
quotation marks, from `discourse-tool lexical`), sentences at 0.5 or more are
dialogue by rule: they are left out of training, and every held-out score of the
head is for the combined system (quoted by rule, the rest by the head). The
`holdoutNarration*` entries score only the sentences the head decides.
"""

import argparse
import json
from collections import Counter
from pathlib import Path

import numpy as np
from sklearn.linear_model import LogisticRegression
from sklearn.metrics import cohen_kappa_score

MODES = ["action", "dialogue", "description", "interiority", "exposition", "free_indirect"]


def read_tsv(path):
    rows = (line.split("\t") for line in Path(path).read_text().splitlines() if line.strip())
    return {row[0]: row[1].strip() for row in rows}


def scores(truth, predicted):
    """Accuracy over all, macro-F1 over MODES, precision and coverage of non-abstained."""
    per_class = []
    for mode in MODES:
        tp = sum(t == mode and p == mode for t, p in zip(truth, predicted))
        fp = sum(t != mode and p == mode for t, p in zip(truth, predicted))
        fn = sum(t == mode and p != mode for t, p in zip(truth, predicted))
        per_class.append(0.0 if tp == 0 else 2 * tp / (2 * tp + fp + fn))
    labeled = [(t, p) for t, p in zip(truth, predicted) if p is not None]
    return {
        "n": len(truth),
        "accuracy": round(sum(t == p for t, p in zip(truth, predicted)) / len(truth), 3),
        "macroF1": round(sum(per_class) / len(MODES), 3),
        "f1": dict(zip(MODES, (round(x, 2) for x in per_class))),
        "coverage": round(len(labeled) / len(truth), 3),
        "precisionWhenLabeled": round(sum(t == p for t, p in labeled) / max(len(labeled), 1), 3),
    }


def features(rows, vectors, with_previous):
    e = np.array([vectors[r["id"]]["e"] for r in rows])
    if not with_previous:
        return e
    return np.hstack([e, np.array([vectors[r["id"]]["p"] for r in rows])])


def fit(x, y, c):
    mean, std = x.mean(axis=0), x.std(axis=0) + 1e-6
    model = LogisticRegression(C=c, max_iter=3000, class_weight="balanced")
    model.fit((x - mean) / std, y)
    return model, mean, std


def predict(bundle, x, threshold):
    model, mean, std = bundle
    probabilities = model.predict_proba((x - mean) / std)
    best = probabilities.argmax(axis=1)
    return [
        model.classes_[k] if probabilities[i, k] >= threshold else None for i, k in enumerate(best)
    ], probabilities.max(axis=1)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("items")
    parser.add_argument("embeddings")
    parser.add_argument("--train", required=True)
    parser.add_argument("--gold", required=True)
    parser.add_argument("--holdout", required=True)
    parser.add_argument("--second")
    parser.add_argument("--lexical")
    parser.add_argument("--weights")
    parser.add_argument("--model-sha256", default="")
    parser.add_argument("--target-precision", type=float, default=0.9)
    args = parser.parse_args()

    items = [json.loads(line) for line in Path(args.items).read_text().splitlines()]
    vectors = {}
    for line in Path(args.embeddings).read_text().splitlines():
        row = json.loads(line)
        vectors[row["id"]] = row
    holdout = set(args.holdout.split(","))
    train_labels, gold = read_tsv(args.train), read_tsv(args.gold)
    lexical, quoted = {}, set()
    if args.lexical:
        for line in Path(args.lexical).read_text().splitlines():
            row = json.loads(line)
            lexical[row["id"]] = row["mode"]
            if row.get("quoted", 0.0) >= 0.5:
                quoted.add(row["id"])
    train = [
        r
        for r in items
        if r["book"] not in holdout and train_labels.get(r["id"]) in MODES and r["id"] not in quoted
    ]
    test = [r for r in items if r["book"] in holdout and r["id"] in gold]
    scored = [r for r in test if gold[r["id"]] in MODES]
    report = {
        "train": len(train),
        "trainLabels": Counter(train_labels[r["id"]] for r in train),
        "holdoutLabeled": len(test),
        "holdoutScored": len(scored),
        "holdoutQuotedByRule": sum(r["id"] in quoted for r in scored),
        "goldLabels": Counter(gold[r["id"]] for r in test),
    }

    # Model selection on training books only.
    books = sorted({r["book"] for r in train})
    best = None
    for with_previous in (False, True):
        for c in (0.003, 0.01, 0.03, 0.1, 0.3):
            truth, guessed, confidence = [], [], []
            for held in books:
                inner = [r for r in train if r["book"] != held]
                outer = [r for r in train if r["book"] == held]
                bundle = fit(features(inner, vectors, with_previous), [train_labels[r["id"]] for r in inner], c)
                p, conf = predict(bundle, features(outer, vectors, with_previous), 0.0)
                truth += [train_labels[r["id"]] for r in outer]
                guessed += p
                confidence += list(conf)
            macro = scores(truth, guessed)["macroF1"]
            if best is None or macro > best[0]:
                best = (macro, with_previous, c, truth, guessed, confidence)
    macro, with_previous, c, truth, guessed, confidence = best
    report["selected"] = {"withPrevious": with_previous, "C": c, "leaveOneBookOutMacroF1": macro}

    # Lowest threshold whose validated precision reaches the target.
    threshold = 1.0
    for candidate in np.arange(0.3, 0.96, 0.01):
        kept = [(t, g) for t, g, conf in zip(truth, guessed, confidence) if conf >= candidate]
        if kept and sum(t == g for t, g in kept) / len(kept) >= args.target_precision:
            threshold = float(round(candidate, 2))
            break
    report["threshold"] = threshold

    bundle = fit(features(train, vectors, with_previous), [train_labels[r["id"]] for r in train], c)
    x = features(scored, vectors, with_previous)
    truth = [gold[r["id"]] for r in scored]
    def combined(at):
        return [
            "dialogue" if r["id"] in quoted else p for r, p in zip(scored, predict(bundle, x, at)[0])
        ]

    narration = [i for i, r in enumerate(scored) if r["id"] not in quoted]

    def narration_only(predicted):
        return scores([truth[i] for i in narration], [predicted[i] for i in narration])

    report["holdoutModelAll"] = scores(truth, combined(0.0))
    report["holdoutModelThresholded"] = scores(truth, combined(threshold))
    report["holdoutNarrationModelAll"] = narration_only(combined(0.0))
    report["holdoutNarrationModelThresholded"] = narration_only(combined(threshold))
    if args.second:
        second = read_tsv(args.second)
        pairs = [(gold[r["id"]], second[r["id"]]) for r in test if r["id"] in second]
        report["secondAnnotator"] = {
            "n": len(pairs),
            "agreement": round(sum(a == b for a, b in pairs) / len(pairs), 3),
            "kappa": round(float(cohen_kappa_score(*zip(*pairs))), 3),
            "asClassifier": scores(truth, [second.get(r["id"]) for r in scored]),
        }
    if args.lexical:
        rules = [lexical.get(r["id"]) for r in scored]
        report["holdoutLexical"] = scores(truth, rules)
        report["holdoutNarrationLexical"] = narration_only(rules)
    confusion = Counter(zip(truth, combined(0.0)))
    report["confusion"] = {t: [confusion[(t, p)] for p in MODES] for t in MODES}
    print(json.dumps(report, indent=1, default=dict))

    if args.weights:
        model, mean, std = bundle
        Path(args.weights).write_text(
            json.dumps(
                {
                    "version": 1,
                    "embeddingModelSha256": args.model_sha256,
                    "withPrevious": with_previous,
                    "threshold": threshold,
                    "classes": list(model.classes_),
                    # Scaling folded in: logits = W . x + b on raw embeddings.
                    "weights": np.round(model.coef_ / std, 6).tolist(),
                    "bias": np.round(model.intercept_ - (model.coef_ / std) @ mean, 6).tolist(),
                }
            )
        )


if __name__ == "__main__":
    main()
