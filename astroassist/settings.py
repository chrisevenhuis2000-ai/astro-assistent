"""Instellingen en vaste mappen. Alles staat in één JSON-bestand in de gebruikersmap."""

from __future__ import annotations

import copy
import json
import os
import sys
from pathlib import Path


def data_dir() -> Path:
    """Map voor instellingen, updates en logs (blijft staan bij updates)."""
    override = os.environ.get("ASTROASSIST_HOME")
    if override:
        base = Path(override)
    elif sys.platform == "win32":
        base = Path(os.environ.get("LOCALAPPDATA", Path.home() / "AppData" / "Local")) / "AstroAssistent"
    else:
        base = Path(os.environ.get("XDG_DATA_HOME", Path.home() / ".local" / "share")) / "astro-assistent"
    base.mkdir(parents=True, exist_ok=True)
    return base


DEFAULTS: dict = {
    "location": {
        "name": "Thuis (balkon)",
        # Midden van Nederland als startpunt; pas aan in Instellingen.
        "lat": 52.09,
        "lon": 5.12,
        "elevation": 10,
    },
    # Horizon van het balkon: lijst van [azimut, minimale hoogte] in graden.
    # Tussen de punten wordt lineair geïnterpoleerd. Standaard overal 20°.
    "horizon": [[0, 20], [90, 20], [180, 20], [270, 20]],
    "optics": {
        "focal_length_mm": 731,
        "aperture_mm": 152,
        "sensor_w_mm": 35.8,
        "sensor_h_mm": 23.9,
        "pixel_um": 6.54,
    },
    "nina": {"host": "localhost", "port": 1888},
    "pipeline": {
        "folder": "",  # map van astro-pipeline (met run_pipeline.bat)
        "python": "",  # leeg = 'python' uit PATH
        "work_dir": "",  # voor logs en resultaten; leeg = uit config.yaml lezen
    },
    "update": {
        "repo": "chrisevenhuis2000-ai/astro-assistent",
        "check_on_start": True,
    },
    "sky": {"survey": "dss"},
    "framing": {},
    "polar": {"inverted_view": True},
    "checklist": {},
}


def _merge(base: dict, extra: dict) -> dict:
    out = copy.deepcopy(base)
    for k, v in extra.items():
        if isinstance(v, dict) and isinstance(out.get(k), dict):
            out[k] = _merge(out[k], v)
        else:
            out[k] = v
    return out


class Settings:
    def __init__(self, path: Path | None = None):
        self.path = path or data_dir() / "settings.json"
        self.data = copy.deepcopy(DEFAULTS)
        if self.path.exists():
            try:
                self.data = _merge(DEFAULTS, json.loads(self.path.read_text(encoding="utf-8")))
            except (OSError, ValueError):
                pass

    def __getitem__(self, key):
        return self.data[key]

    def save(self) -> None:
        tmp = self.path.with_suffix(".tmp")
        tmp.write_text(json.dumps(self.data, indent=2, ensure_ascii=False), encoding="utf-8")
        os.replace(tmp, self.path)
