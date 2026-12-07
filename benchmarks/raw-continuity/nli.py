import argparse
import json
from pathlib import Path
import sys

import numpy as np
import onnxruntime as ort
from tokenizers import Tokenizer


def ranked_pairs(tokenizer, session, pairs, batch_size, hypotheses):
    text = [(row["textA"], row["textB"]) for row in pairs]
    token_inputs = {reference.name for reference in session.get_inputs()}
    outputs = []
    for start in range(0, len(text), batch_size):
        chunk = text[start : start + batch_size]
        encoded = tokenizer.encode_batch(chunk + [(b, a) for a, b in chunk])
        vectors = {
            "input_ids": [part.ids for part in encoded],
            "attention_mask": [part.attention_mask for part in encoded],
            "token_type_ids": [part.type_ids for part in encoded],
        }
        logits = session.run(None, {
            name: np.asarray(vectors[name], dtype=np.int64) for name in token_inputs
        })[0]
        exp = np.exp(logits - logits.max(axis=1, keepdims=True))
        probs = exp / exp.sum(axis=1, keepdims=True)
        outputs.extend(zip(probs[: len(chunk)], probs[len(chunk) :], strict=True))
    return [
        {**pair, "nliA": float(a[0]), "nliB": float(b[0]),
         **({"entailment": float(a[1]), "neutral": float(a[2])} if hypotheses else {})}
        for pair, (a, b) in zip(pairs, outputs, strict=True)
    ]


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("directory", type=Path)
    parser.add_argument("--threads", default=6, type=int)
    parser.add_argument("--batch", default=24, type=int)
    parser.add_argument("--hypotheses", action="store_true")
    args = parser.parse_args()
    labels = json.loads((args.directory / "config.json").read_text())["id2label"]
    if labels != {"0": "contradiction", "1": "entailment", "2": "neutral"}:
        raise ValueError("unexpected NLI label order")
    tokenizer = Tokenizer.from_file(str(args.directory / "tokenizer.json"))
    tokenizer.enable_padding()
    tokenizer.enable_truncation(max_length=192)
    options = ort.SessionOptions()
    options.intra_op_num_threads = args.threads
    options.inter_op_num_threads = 1
    session = ort.InferenceSession(
        args.directory / "model_quint8_avx2.onnx",
        sess_options=options,
        providers=["CPUExecutionProvider"],
    )
    for line in sys.stdin:
        row = json.loads(line)
        print(json.dumps({"id": row["id"], "pairs": ranked_pairs(
            tokenizer, session, row["pairs"], args.batch, args.hypotheses
        )}), flush=True)


if __name__ == "__main__":
    main()
