# /// script
# requires-python = ">=3.11"
# ///
"""Label discourse-mode items with a local model through ollama.

    uv run --no-project scripts/discourse_teacher.py ITEMS.jsonl OUT.tsv [--model qwen3:14b] [--books 1342,158]

The model sees the labeling guide, the sentence before and after, and the
sentence. Nothing leaves this machine: the endpoint is the local ollama server.
Finished ids in OUT.tsv are skipped, so an interrupted run resumes.
"""

import argparse
import json
import urllib.request
from pathlib import Path

LABELS = ["action", "dialogue", "description", "interiority", "exposition", "free_indirect", "other"]
GUIDE = (Path(__file__).resolve().parent.parent / "tests/fixtures/discourse/GUIDE.md").read_text()
SCHEMA = {"type": "object", "properties": {"label": {"type": "string", "enum": LABELS}}, "required": ["label"]}


def ask(model, item):
    prompt = (
        f"{GUIDE}\n\n~ {item['prev']}\n> {item['text']}\n+ {item['next']}\n\n"
        "Answer with the label for the > sentence."
    )
    body = json.dumps(
        {
            "model": model,
            "stream": False,
            "think": False,
            "format": SCHEMA,
            "options": {"temperature": 0, "seed": 7, "num_ctx": 4096},
            "messages": [{"role": "user", "content": prompt}],
        }
    ).encode()
    request = urllib.request.Request(
        "http://127.0.0.1:11434/api/chat", data=body, headers={"Content-Type": "application/json"}
    )
    with urllib.request.urlopen(request, timeout=300) as response:
        answer = json.loads(response.read())["message"]["content"]
    label = json.loads(answer).get("label")
    return label if label in LABELS else "other"


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("items")
    parser.add_argument("out")
    parser.add_argument("--model", default="qwen3:14b")
    parser.add_argument("--books", default="")
    args = parser.parse_args()
    books = set(filter(None, args.books.split(",")))
    out = Path(args.out)
    done = {line.split("\t")[0] for line in out.read_text().splitlines()} if out.exists() else set()
    with out.open("a") as handle:
        for line in Path(args.items).read_text().splitlines():
            item = json.loads(line)
            if item["id"] in done or (books and item["book"] not in books):
                continue
            handle.write(f"{item['id']}\t{ask(args.model, item)}\n")
            handle.flush()


if __name__ == "__main__":
    main()
