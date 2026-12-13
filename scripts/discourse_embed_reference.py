# /// script
# requires-python = ">=3.11"
# dependencies = ["numpy>=2,<3", "onnxruntime>=1.20,<2", "tokenizers>=0.21,<1"]
# ///
"""Reference embeddings for discourse-mode fitting, on ONNX Runtime's CPU provider.

    uv run --no-project scripts/discourse_embed_reference.py ITEMS.jsonl MODEL_DIR OUT.jsonl

Mirrors the crate's embedding profile: the model's own tokenizer.json with
special tokens, the first output as token embeddings, masked mean pooling, no
normalization. Use `discourse-tool embed` instead wherever the crate's backend
runs; this exists because that backend's default provider fails on some hosts.
"""

import json
import sys
from pathlib import Path

import numpy as np
import onnxruntime
from tokenizers import Tokenizer


def main():
    items, model_dir, out = sys.argv[1:4]
    tokenizer = Tokenizer.from_file(str(Path(model_dir) / "tokenizer.json"))
    tokenizer.no_padding()
    session = onnxruntime.InferenceSession(
        str(Path(model_dir) / "model.onnx"), providers=["CPUExecutionProvider"]
    )
    names = {i.name for i in session.get_inputs()}

    def embed(text):
        encoding = tokenizer.encode(text or ".", add_special_tokens=True)
        feed = {
            "input_ids": np.array([encoding.ids], dtype=np.int64),
            "attention_mask": np.array([encoding.attention_mask], dtype=np.int64),
        }
        if "token_type_ids" in names:
            feed["token_type_ids"] = np.array([encoding.type_ids], dtype=np.int64)
        tokens = session.run(None, feed)[0][0]
        mask = np.array(encoding.attention_mask, dtype=np.float64)[:, None]
        return ((tokens * mask).sum(axis=0) / mask.sum()).round(6).tolist()

    with open(out, "w") as handle:
        for line in Path(items).read_text().splitlines():
            row = json.loads(line)
            handle.write(json.dumps({"id": row["id"], "e": embed(row["text"]), "p": embed(row["prev"])}) + "\n")


if __name__ == "__main__":
    main()
