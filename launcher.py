"""Launcher van Astro-assistent.

Dit is het enige deel dat in de installer zit en (bijna) nooit verandert. Het kiest welke
versie van de app gestart wordt:

  1. de nieuwste geïnstalleerde update in <datamap>/app/versions/<versie>/, of
  2. de versie die met de installer is meegekomen,

en valt automatisch terug op de meegeleverde versie als een update niet wil starten.
"""

from __future__ import annotations

import json
import os
import re
import sys
from pathlib import Path

LAUNCHER_VERSION = 1
MAX_BOOT_ATTEMPTS = 3


def data_dir() -> Path:
    override = os.environ.get("ASTROASSIST_HOME")
    if override:
        base = Path(override)
    elif sys.platform == "win32":
        base = Path(os.environ.get("LOCALAPPDATA", Path.home() / "AppData" / "Local")) / "AstroAssistent"
    else:
        base = Path(os.environ.get("XDG_DATA_HOME", Path.home() / ".local" / "share")) / "astro-assistent"
    return base


def bundled_dir() -> Path:
    if getattr(sys, "frozen", False):
        return Path(getattr(sys, "_MEIPASS", Path(sys.executable).parent)) / "payload"
    return Path(__file__).resolve().parent


def payload_version(folder: Path) -> tuple[str, int] | None:
    try:
        text = (folder / "astroassist" / "__init__.py").read_text(encoding="utf-8")
    except OSError:
        return None
    v = re.search(r'__version__\s*=\s*"([^"]+)"', text)
    m = re.search(r"MIN_LAUNCHER\s*=\s*(\d+)", text)
    if not v:
        return None
    return v.group(1), int(m.group(1)) if m else 1


def vtuple(v: str) -> tuple[int, ...]:
    return tuple(int(x) for x in re.findall(r"\d+", v)[:3]) or (0,)


def load_state(root: Path) -> dict:
    try:
        return json.loads((root / "state.json").read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return {}


def save_state(root: Path, state: dict) -> None:
    root.mkdir(parents=True, exist_ok=True)
    tmp = root / "state.tmp"
    tmp.write_text(json.dumps(state, indent=2), encoding="utf-8")
    os.replace(tmp, root / "state.json")


def choose(root: Path) -> tuple[Path, str, bool]:
    """Geeft (map, versie, is_update)."""
    bundled = bundled_dir()
    b = payload_version(bundled)
    bundled_v = b[0] if b else "0.0.0"
    state = load_state(root)
    cur = state.get("current")
    bad = set(state.get("bad", []))
    if cur and cur not in bad:
        folder = root / "versions" / cur
        meta = payload_version(folder)
        boot = state.get("boot") or {}
        ok_meta = meta and meta[0] == cur and meta[1] <= LAUNCHER_VERSION
        crashed = boot.get("version") == cur and not boot.get("ok") and \
            boot.get("attempts", 0) >= MAX_BOOT_ATTEMPTS
        if ok_meta and crashed:
            state.setdefault("bad", []).append(cur)
            prev = state.get("previous")
            state["current"] = prev
            save_state(root, state)
            return choose(root)
        if ok_meta and vtuple(cur) > vtuple(bundled_v):
            if boot.get("version") == cur and not boot.get("ok"):
                boot["attempts"] = boot.get("attempts", 0) + 1
                state["boot"] = boot
                save_state(root, state)
            return folder, cur, True
    return bundled, bundled_v, False


def main() -> int:
    root = data_dir() / "app"
    folder, version, is_update = choose(root)
    os.environ["ASTROASSIST_LAUNCHER_VERSION"] = str(LAUNCHER_VERSION)
    os.environ["ASTROASSIST_PAYLOAD"] = str(folder)
    sys.path.insert(0, str(folder))
    try:
        from astroassist.app import run  # noqa: E402
    except Exception:
        if not is_update:
            raise
        # Update laadt niet: markeren als kapot en opnieuw starten met de vorige versie.
        state = load_state(root)
        state.setdefault("bad", []).append(version)
        state["current"] = state.get("previous")
        save_state(root, state)
        os.execv(sys.executable, [sys.executable] + ([] if getattr(sys, "frozen", False) else [__file__])
                 + sys.argv[1:])
        return 1
    return run()


if __name__ == "__main__":
    sys.exit(main())
