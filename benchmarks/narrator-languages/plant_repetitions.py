"""Copy each piece with one word typed twice, for scoring NL-GRAMMAR-REPETITION.

usage: uv run python -I plant_repetitions.py DATA_DIR

Writes DATA_DIR/planted/<language>/<id>/<nnn>.txt and DATA_DIR/planted.json, which maps each file to
the byte offset of the copy. The word is chosen at random (seed 7) among lowercase words inside a
sentence, away from punctuation.
"""
import json, pathlib, random, re, sys

data = pathlib.Path(sys.argv[1])
rng = random.Random(7)
offsets = {}
for piece in sorted((data / "pieces").glob("*/*/*.txt")):
    text = piece.read_text()
    spots = [m for m in re.finditer(r"(?<=[^\W\d_] )([^\W\d_A-Z][^\W\d_]*)(?= [^\W\d_])", text) if not m.group(1)[0].isupper()]
    if not spots:
        continue
    m = rng.choice(spots)
    planted = text[: m.end()] + " " + m.group(1) + text[m.end() :]
    out = data / "planted" / piece.relative_to(data / "pieces")
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_text(planted)
    key = str(out.relative_to(data))
    offsets[key] = len(planted[: m.end() + 1].encode())
(data / "planted.json").write_text(json.dumps(offsets, indent=0))
print(len(offsets))
