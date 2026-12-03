"""Maak het update-pakket: dist/astroassist-<versie>.zip + .sha256

    python tools/build_payload.py
"""
import hashlib
import re
import sys
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


def version() -> str:
    text = (ROOT / "astroassist" / "__init__.py").read_text(encoding="utf-8")
    return re.search(r'__version__\s*=\s*"([^"]+)"', text).group(1)


def build(out_dir: Path = ROOT / "dist") -> Path:
    out_dir.mkdir(parents=True, exist_ok=True)
    v = version()
    zpath = out_dir / f"astroassist-{v}.zip"
    with zipfile.ZipFile(zpath, "w", zipfile.ZIP_DEFLATED) as z:
        for f in sorted((ROOT / "astroassist").rglob("*")):
            if f.is_file() and "__pycache__" not in f.parts and f.suffix != ".pyc":
                z.write(f, f.relative_to(ROOT).as_posix())
    digest = hashlib.sha256(zpath.read_bytes()).hexdigest()
    (out_dir / (zpath.name + ".sha256")).write_text(f"{digest}  {zpath.name}\n", encoding="utf-8")
    return zpath


if __name__ == "__main__":
    p = build(Path(sys.argv[1]) if len(sys.argv) > 1 else ROOT / "dist")
    print(p)
