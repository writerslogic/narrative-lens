"""Fetch the novels in books.json from Project Gutenberg and cut them into scenes.

usage: uv run python -I prepare.py DATA_DIR [WORDS]

Writes DATA_DIR/raw/<id>.txt and DATA_DIR/pieces/<language>/<id>/<nnn>.txt: the text between
Gutenberg's start and end markers, one paragraph per line with em dashes for its double hyphens,
cut at paragraph ends into pieces of about WORDS words (default 3000).
"""
import json, pathlib, re, sys, time, urllib.request

data = pathlib.Path(sys.argv[1])
words = int(sys.argv[2]) if len(sys.argv) > 2 else 3000
books = json.loads((pathlib.Path(__file__).parent / "books.json").read_text())

def fetch(book: str) -> str:
    path = data / "raw" / f"{book}.txt"
    if not path.exists():
        url = f"https://www.gutenberg.org/cache/epub/{book}/pg{book}.txt"
        request = urllib.request.Request(url, headers={"User-Agent": "corpus-fetch/1.0"})
        with urllib.request.urlopen(request, timeout=60) as response:
            path.write_bytes(response.read())
        time.sleep(2)
    return path.read_text(encoding="utf-8-sig")

def body(text: str) -> str:
    text = text.replace("\r\n", "\n")
    start = re.search(r"^\*\*\* ?START OF.*$", text, re.M)
    end = re.search(r"^\*\*\* ?END OF.*$", text, re.M)
    return text[start.end() if start else 0 : end.start() if end else len(text)]

def paragraphs(text: str):
    for block in re.split(r"\n\s*\n", text):
        line = " ".join(l.strip() for l in block.splitlines() if l.strip())
        line = re.sub(r"\[(Illustration|Ilustración|Illustrazione|Ilustração|Abbildung)[^\]]*\]", "", line).strip()
        # Gutenberg transcribes the em dash as two hyphens.
        line = re.sub(r"-{2,}", "\u2014", line.replace("_", ""))
        if line:
            yield line

(data / "raw").mkdir(parents=True, exist_ok=True)
for language, kinds in books.items():
    for kind, titles in kinds.items():
        for book in titles:
            out = data / "pieces" / language / book
            out.mkdir(parents=True, exist_ok=True)
            for old in out.glob("*.txt"):
                old.unlink()
            piece, count, n = [], 0, 0
            for p in paragraphs(body(fetch(book))):
                piece.append(p)
                count += len(p.split())
                if count >= words:
                    (out / f"{n:03}.txt").write_text("\n".join(piece) + "\n")
                    piece, count, n = [], 0, n + 1
            if count >= words // 3:
                (out / f"{n:03}.txt").write_text("\n".join(piece) + "\n")
                n += 1
            print(language, kind, book, n, flush=True)
