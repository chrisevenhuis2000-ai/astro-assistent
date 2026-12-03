"""In-app updates via GitHub Releases.

Elke release heeft twee bestanden:
  astroassist-<versie>.zip         de app-code (map astroassist/)
  astroassist-<versie>.zip.sha256  controlegetal

De launcher (het .exe-bestand of launcher.py) blijft staan. Een update pakt alleen de
nieuwe app-code uit in <datamap>/app/versions/<versie>/ en zet die als 'current'. Bij de
volgende start laadt de launcher die versie. Start hij niet goed, dan valt de launcher
automatisch terug op de vorige werkende versie.
"""

from __future__ import annotations

import hashlib
import json
import os
import re
import shutil
import zipfile
from dataclasses import dataclass
from pathlib import Path
from typing import Callable

import requests

from . import __version__
from .settings import data_dir

API = "https://api.github.com/repos/{repo}/releases/latest"
ASSET_RE = re.compile(r"^astroassist-(\d+\.\d+\.\d+)\.zip$")


class UpdateError(Exception):
    pass


@dataclass
class ReleaseInfo:
    version: str
    notes: str
    zip_url: str
    sha_url: str | None
    page_url: str
    size: int


def vtuple(v: str) -> tuple[int, ...]:
    return tuple(int(x) for x in re.findall(r"\d+", v)[:3]) or (0,)


def is_newer(candidate: str, current: str) -> bool:
    return vtuple(candidate) > vtuple(current)


def app_root() -> Path:
    p = data_dir() / "app"
    (p / "versions").mkdir(parents=True, exist_ok=True)
    return p


def load_state() -> dict:
    f = app_root() / "state.json"
    try:
        return json.loads(f.read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return {}


def save_state(state: dict) -> None:
    f = app_root() / "state.json"
    tmp = f.with_suffix(".tmp")
    tmp.write_text(json.dumps(state, indent=2), encoding="utf-8")
    os.replace(tmp, f)


def launcher_version() -> int:
    try:
        return int(os.environ.get("ASTROASSIST_LAUNCHER_VERSION", "0"))
    except ValueError:
        return 0


def check(repo: str, timeout: float = 15) -> ReleaseInfo | None:
    """Nieuwste release ophalen. Geeft None als er geen bruikbare release is."""
    try:
        r = requests.get(API.format(repo=repo), timeout=timeout,
                         headers={"Accept": "application/vnd.github+json"})
    except requests.RequestException as exc:
        raise UpdateError(f"Geen verbinding met GitHub ({exc.__class__.__name__})") from exc
    if r.status_code == 404:
        raise UpdateError(f"Geen releases gevonden voor {repo} (bestaat de repo en is hij publiek?)")
    if r.status_code != 200:
        raise UpdateError(f"GitHub gaf fout {r.status_code}")
    rel = r.json()
    zip_asset = sha_asset = None
    version = None
    for a in rel.get("assets", []):
        m = ASSET_RE.match(a.get("name", ""))
        if m:
            zip_asset, version = a, m.group(1)
    if not zip_asset:
        return None
    for a in rel.get("assets", []):
        if a.get("name") == zip_asset["name"] + ".sha256":
            sha_asset = a
    return ReleaseInfo(
        version=version, notes=rel.get("body") or "", zip_url=zip_asset["browser_download_url"],
        sha_url=sha_asset["browser_download_url"] if sha_asset else None,
        page_url=rel.get("html_url", ""), size=int(zip_asset.get("size", 0)),
    )


def download(info: ReleaseInfo, progress: Callable[[int, int], None] | None = None) -> Path:
    dest = app_root() / "downloads"
    dest.mkdir(exist_ok=True)
    path = dest / f"astroassist-{info.version}.zip"
    h = hashlib.sha256()
    try:
        with requests.get(info.zip_url, stream=True, timeout=30) as r:
            r.raise_for_status()
            total = int(r.headers.get("Content-Length", info.size or 0))
            done = 0
            with open(path, "wb") as f:
                for chunk in r.iter_content(64 * 1024):
                    f.write(chunk)
                    h.update(chunk)
                    done += len(chunk)
                    if progress:
                        progress(done, total)
        if not info.sha_url:
            raise UpdateError("Release heeft geen .sha256-bestand; update niet veilig te controleren")
        expected = requests.get(info.sha_url, timeout=15).text.split()[0].strip().lower()
    except requests.RequestException as exc:
        raise UpdateError(f"Downloaden mislukt ({exc.__class__.__name__})") from exc
    if h.hexdigest() != expected:
        path.unlink(missing_ok=True)
        raise UpdateError("Controlegetal klopt niet: download beschadigd. Probeer het opnieuw.")
    return path


def _read_payload_meta(text: str) -> tuple[str, int]:
    v = re.search(r'__version__\s*=\s*"([^"]+)"', text)
    m = re.search(r"MIN_LAUNCHER\s*=\s*(\d+)", text)
    if not v:
        raise UpdateError("Update bevat geen versienummer")
    return v.group(1), int(m.group(1)) if m else 1


def install(zip_path: Path, expected_version: str | None = None) -> str:
    """Pak een app-pakket uit en zet het klaar voor de volgende start. Geeft de versie terug."""
    root = app_root()
    with zipfile.ZipFile(zip_path) as z:
        names = z.namelist()
        for n in names:
            if n.startswith("/") or ".." in Path(n).parts or not n.startswith("astroassist/"):
                raise UpdateError(f"Ongeldig bestand in update: {n}")
        if "astroassist/__init__.py" not in names:
            raise UpdateError("Update bevat geen app")
        version, min_launcher = _read_payload_meta(z.read("astroassist/__init__.py").decode("utf-8"))
        if expected_version and version != expected_version:
            raise UpdateError(f"Versie in pakket ({version}) is niet {expected_version}")
        lv = launcher_version()
        if lv and min_launcher > lv:
            raise UpdateError("Deze versie heeft een nieuwe installer nodig. Download de installer "
                              "van de releasepagina.")
        target = root / "versions" / version
        tmp = root / "versions" / f"{version}.tmp"
        shutil.rmtree(tmp, ignore_errors=True)
        z.extractall(tmp)
    shutil.rmtree(target, ignore_errors=True)
    os.replace(tmp, target)

    state = load_state()
    prev = state.get("current")
    state.update({"previous": prev if prev != version else state.get("previous"), "current": version,
                  "boot": {"version": version, "ok": False, "attempts": 0}})
    state["bad"] = [b for b in state.get("bad", []) if b != version]
    save_state(state)
    _cleanup(state)
    return version


def _cleanup(state: dict) -> None:
    keep = {state.get("current"), state.get("previous")}
    for d in (app_root() / "versions").iterdir():
        if d.is_dir() and d.name not in keep:
            shutil.rmtree(d, ignore_errors=True)
    shutil.rmtree(app_root() / "downloads", ignore_errors=True)


def mark_boot_ok() -> None:
    """Door de app aangeroepen zodra het venster goed draait."""
    state = load_state()
    boot = state.get("boot")
    if boot and boot.get("version") == __version__:
        boot["ok"] = True
        save_state(state)


def rollback() -> str | None:
    state = load_state()
    prev = state.get("previous")
    cur = state.get("current")
    if not prev or not (app_root() / "versions" / prev).exists():
        # terug naar de versie die in de installer zit
        state["current"] = None
    else:
        state["current"] = prev
        state["previous"] = None
        state["boot"] = {"version": prev, "ok": True, "attempts": 0}
    if cur:
        state.setdefault("bad", []).append(cur)
    save_state(state)
    return state.get("current")
