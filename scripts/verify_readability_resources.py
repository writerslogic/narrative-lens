# /// script
# requires-python = ">=3.10"
# ///
"""Check pinned readability data from the locked BluePencil release."""
import hashlib
import json
import subprocess
from pathlib import Path

root = Path(__file__).resolve().parents[1]
record = json.loads((root / "src/craft/data/readability-resources.json").read_text())
metadata = json.loads(subprocess.check_output(
    ["cargo", "metadata", "--locked", "--format-version", "1"], cwd=root
))
[producer] = [p for p in metadata["packages"] if p["name"] == "bluepencil"]
assert producer["source"].startswith("registry+")
crate = Path(producer["manifest_path"]).parent
content = (crate / record["resource"]).read_text(encoding="utf-8")
notice = (crate / record["licenseFile"]).read_text(encoding="utf-8")
license_text = notice[notice.index("(The MIT License)"):]
assert hashlib.sha256(content.encode()).hexdigest() == record["resourceSha256"]
assert hashlib.sha256(license_text.encode()).hexdigest() == record["licenseSha256"]
assert license_text.strip() in (root / "THIRD_PARTY_NOTICES").read_text(encoding="utf-8")
words = content.splitlines()
assert len(words) == record["wordCount"] == 2942
assert words == sorted(set(words))
print(f"Verified {len(words)} pinned Dale-Chall entries and the distributed MIT notice")
