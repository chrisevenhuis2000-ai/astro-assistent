import math
import os
import sys
import zipfile
from datetime import datetime, timezone
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT))


@pytest.fixture()
def home(tmp_path, monkeypatch):
    monkeypatch.setenv("ASTROASSIST_HOME", str(tmp_path / "home"))
    monkeypatch.setenv("ASTROASSIST_LAUNCHER_VERSION", "1")
    return tmp_path / "home"


def make_payload(tmp_path, version, min_launcher=1, broken=False):
    z = tmp_path / f"astroassist-{version}.zip"
    with zipfile.ZipFile(z, "w") as f:
        for p in (ROOT / "astroassist").rglob("*.py"):
            rel = p.relative_to(ROOT).as_posix()
            text = p.read_text(encoding="utf-8")
            if rel == "astroassist/__init__.py":
                text = text.replace('__version__ = "', f'__version__ = "{version}"  # ').replace(
                    "MIN_LAUNCHER = 1", f"MIN_LAUNCHER = {min_launcher}")
            if broken and rel == "astroassist/app.py":
                text = "raise RuntimeError('kapot')\n"
            f.writestr(rel, text)
    return z


def test_install_and_launcher_picks_update(home, tmp_path):
    from astroassist import updater
    import launcher
    updater.install(make_payload(tmp_path, "9.0.0"), "9.0.0")
    folder, version, is_update = launcher.choose(home / "app")
    assert version == "9.0.0" and is_update
    assert (folder / "astroassist" / "app.py").exists()


def test_update_needing_new_launcher_is_refused(home, tmp_path):
    from astroassist import updater
    with pytest.raises(updater.UpdateError):
        updater.install(make_payload(tmp_path, "9.0.0", min_launcher=5), "9.0.0")


def test_zip_slip_refused(home, tmp_path):
    from astroassist import updater
    z = tmp_path / "astroassist-9.0.0.zip"
    with zipfile.ZipFile(z, "w") as f:
        f.writestr("astroassist/__init__.py", '__version__ = "9.0.0"')
        f.writestr("../evil.py", "x")
    with pytest.raises(updater.UpdateError):
        updater.install(z)


def test_crashing_update_falls_back(home, tmp_path):
    from astroassist import updater
    import launcher
    updater.install(make_payload(tmp_path, "9.0.0"), "9.0.0")
    # twee keer gestart zonder dat de app 'ok' meldde
    for _ in range(launcher.MAX_BOOT_ATTEMPTS):
        launcher.choose(home / "app")
    folder, version, is_update = launcher.choose(home / "app")
    assert not is_update
    assert "9.0.0" in updater.load_state()["bad"]


def test_rollback_to_previous(home, tmp_path):
    from astroassist import updater
    import launcher
    updater.install(make_payload(tmp_path, "9.0.0"), "9.0.0")
    updater.install(make_payload(tmp_path, "9.1.0"), "9.1.0")
    assert updater.rollback() == "9.0.0"
    _, version, _ = launcher.choose(home / "app")
    assert version == "9.0.0"


def test_version_compare():
    from astroassist.updater import is_newer
    assert is_newer("0.10.0", "0.9.9")
    assert not is_newer("0.1.0", "0.1.0")


def test_collimation_measures_offset():
    from astroassist import collimation as c
    r = c.analyse(c.make_test_donut(dx=8, dy=0))
    assert r.ok
    assert abs(r.offset_px - 8) < 1.5
    assert c.direction_word(r.angle_deg) == "rechts"
    r0 = c.analyse(c.make_test_donut(dx=0, dy=0))
    assert r0.offset_frac < 0.02


def test_fits_reader(tmp_path):
    import numpy as np
    from astroassist import collimation as c
    data = (c.make_test_donut(w=200, h=100, cx=100, cy=50, r_out=30, r_in=10)).astype(">i2")
    header = [f"{'SIMPLE':8}= {'T':>20}", f"{'BITPIX':8}= {16:>20}", f"{'NAXIS':8}= {2:>20}",
              f"{'NAXIS1':8}= {200:>20}", f"{'NAXIS2':8}= {100:>20}", "END"]
    h = "".join(x.ljust(80) for x in header).ljust(2880).encode()
    raw = data.tobytes()
    raw += b"\0" * (-len(raw) % 2880)
    p = tmp_path / "t.fits"
    p.write_bytes(h + raw)
    arr = c.read_fits(p)
    assert arr.shape == (100, 200)
    assert np.allclose(arr, data.astype(np.float32))


def test_night_and_target():
    from astroassist import astro, catalog, settings
    d = datetime(2026, 12, 3, 12, tzinfo=timezone.utc)
    n = astro.night_for(52.09, 5.12, 10, d)
    assert 15 <= n.sunset.hour <= 16  # UTC
    p = astro.plan_target(catalog.by_name("M42"), 52.09, 5.12, 10, n, settings.DEFAULTS["horizon"],
                          settings.DEFAULTS["optics"])
    assert 32 < p.max_alt < 33.5
    assert p.transit.hour in (0, 1)  # ~00:25 UTC


def test_polaris_clock_range():
    from astroassist import astro
    pos = astro.polaris_position(52.09, 5.12, datetime(2026, 12, 3, 20, tzinfo=timezone.utc))
    assert 0 <= pos.clock_scope < 12
    assert 0.5 < pos.distance_deg < 0.75


def test_horizon_interpolation():
    from astroassist.astro import horizon_alt
    hz = [[0, 10], [90, 30], [180, 10], [270, 50]]
    assert horizon_alt(hz, 45) == 20
    assert horizon_alt(hz, 315) == 30


def test_weather_parse_and_score():
    from astroassist import weather
    data = {"hourly": {"time": ["2026-12-03T20:00"], "cloud_cover": [0], "cloud_cover_low": [0],
                       "cloud_cover_mid": [0], "cloud_cover_high": [0], "temperature_2m": [2],
                       "dew_point_2m": [0], "relative_humidity_2m": [80], "wind_speed_10m": [10],
                       "wind_gusts_10m": [20], "precipitation_probability": [0]}}
    hours = weather.parse(data)
    assert hours[0].score() == 100


def test_sky_projection_and_polar_orientation():
    from astroassist import skyimages as sky
    from astroassist.skyimages import orientation
    m = sky.SkyImage(b"", *sky.POLARIS, fov=4.4, width=900, height=900, credit="")
    # beeldmidden
    x, y = m.project(*sky.POLARIS)
    assert abs(x - 450) < 1e-6 and abs(y - 450) < 1e-6
    # de pool ligt recht boven Polaris (noord boven), op ~0.74°
    px, py = m.project(0, 90)
    assert abs(px - 450) < 1 and 450 - py == pytest.approx(0.736 * m.px_per_deg, rel=0.02)
    # oost staat links: een ster iets oostelijker (grotere RA) op dezelfde dec heeft kleinere x
    m2 = sky.SkyImage(b"", 83.8, -5.4, 2, 600, 400, "")
    assert m2.project(84.3, -5.4)[0] < 300
    # draaiing: Polaris komt op de gevraagde klokstand
    for clock in (0, 3, 6, 9.5):
        pole_px, rot, sep = orientation(m, (0, 90), clock)
        sx, sy = m.project(*sky.POLARIS)
        a = math.radians(rot)
        dx, dy = sx - pole_px[0], sy - pole_px[1]
        rx, ry = dx * math.cos(a) - dy * math.sin(a), dx * math.sin(a) + dy * math.cos(a)
        got = (90 - math.degrees(math.atan2(-ry, rx))) / 30 % 12
        assert min(abs(got - clock), 12 - abs(got - clock)) < 1e-6
    ra, dec = sky.pole_of_date_j2000()
    assert 89.7 < dec < 90


def test_wiki_titles():
    from astroassist.skyimages import wiki_title
    assert wiki_title("M42") == "Messier 42"
    assert wiki_title("NGC 7000") == "NGC 7000"
    assert wiki_title("M65/M66") == "Leo Triplet"


def test_deproject_roundtrip():
    from astroassist.skyimages import deproject, gnomonic
    for ra0, dec0, ra, dec in ((83.8, -5.4, 84.3, -5.0), (10.7, 41.3, 9.9, 42.0), (37.95, 89.26, 200, 88.9)):
        xi, eta = gnomonic(ra0, dec0, ra, dec)
        r2, d2 = deproject(ra0, dec0, xi, eta)
        assert abs(((r2 - ra + 180) % 360) - 180) < 1e-7 and abs(d2 - dec) < 1e-7
