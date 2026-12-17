"""Referentiewaarden uit de Python-app (PyEphem) voor de pariteitstests van de Rust-versie.

    python tools/rust_parity_fixtures.py

schrijft rust/crates/nachtwacht-core/tests/fixtures/parity.json en data/catalog.json.
"""

from __future__ import annotations

import json
import sys
from datetime import datetime, timezone
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT))

from astroassist import astro  # noqa: E402
from astroassist.catalog import TARGETS  # noqa: E402
from astroassist.settings import DEFAULTS  # noqa: E402

CORE = ROOT / "rust" / "crates" / "nachtwacht-core"


def iso(d):
    return d.isoformat().replace("+00:00", "Z") if d else None


def main() -> None:
    (CORE / "data").mkdir(parents=True, exist_ok=True)
    cat = [dict(name=t.name, common=t.common, kind=t.kind, ra_h=t.ra_h, dec_d=t.dec_d,
                size_w=t.size_w, size_h=t.size_h, mag=t.mag) for t in TARGETS]
    (CORE / "data" / "catalog.json").write_text(json.dumps(cat, indent=1, ensure_ascii=False) + "\n",
                                                encoding="utf-8")
    places = [("Utrecht", 52.09, 5.12, 10), ("Kaapstad", -33.92, 18.42, 0), ("Tromsø", 69.65, 18.96, 0)]
    days = ["2026-01-15", "2026-03-21", "2026-06-21", "2026-11-12", "2026-12-17"]
    names = ["M31", "M42", "M81", "M8", "NGC 7000", "M57"]
    horizon = DEFAULTS["horizon"]
    optics = DEFAULTS["optics"]
    out = {"nights": [], "targets": [], "polaris": []}
    for pname, lat, lon, el in places:
        for day in days:
            noon = datetime.fromisoformat(day + "T12:00:00+00:00")
            n = astro.night_for(lat, lon, el, noon)
            out["nights"].append(dict(
                place=pname, lat=lat, lon=lon, elevation=el, noon=iso(noon),
                sunset=iso(n.sunset), sunrise=iso(n.sunrise), dark_start=iso(n.dark_start),
                dark_end=iso(n.dark_end), moon_illum=n.moon_illum, moonrise=iso(n.moonrise),
                moonset=iso(n.moonset), dark_hours=n.dark_hours,
                moonless_dark_hours=n.moonless_dark_hours, moon_waxing=n.moon_waxing,
                moon_alt=[[iso(t), a] for t, a in n.moon_alt[::6]]))
            if pname != "Utrecht":
                continue
            for name in names:
                t = next(x for x in TARGETS if x.name == name)
                p = astro.plan_target(t, lat, lon, el, n, horizon, optics)
                out["targets"].append(dict(
                    noon=iso(noon), name=name, transit=iso(p.transit), transit_alt=p.transit_alt,
                    max_alt=p.max_alt, usable_hours=p.usable_hours, usable_from=iso(p.usable_from),
                    usable_to=iso(p.usable_to), moon_sep=p.moon_sep, fov_fill=p.fov_fill,
                    curve=[[iso(a), b, c] for a, b, c in p.curve[::6]]))
    for when in ["2026-01-01T22:00:00", "2026-06-01T01:30:00", "2026-12-17T20:15:00", "2030-09-09T03:00:00"]:
        w = datetime.fromisoformat(when + "+00:00")
        pp = astro.polaris_position(52.09, 5.12, w)
        out["polaris"].append(dict(when=iso(w), lat=52.09, lon=5.12, hour_angle_h=pp.hour_angle_h,
                                   clock_sky=pp.clock_sky, distance_deg=pp.distance_deg, lst_h=pp.lst_h))
    (CORE / "tests" / "fixtures" / "parity.json").write_text(json.dumps(out, indent=1) + "\n", encoding="utf-8")
    print("ok:", len(out["nights"]), "nachten,", len(out["targets"]), "doelen")


if __name__ == "__main__":
    main()
