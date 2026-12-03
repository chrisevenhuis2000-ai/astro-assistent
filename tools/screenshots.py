"""Maak schermafbeeldingen van alle tabbladen (offscreen), met nepweer en een testster.

    QT_QPA_PLATFORM=offscreen python tools/screenshots.py uitvoer/prefix
"""
import os
import sys
from datetime import datetime, timedelta, timezone
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
os.environ.setdefault("ASTROASSIST_HOME", str(Path(sys.argv[1]).parent / "home"))

from astroassist import weather  # noqa: E402


def fake_fetch(lat, lon, days=3, timeout=15):
    now = datetime.now(timezone.utc).replace(minute=0, second=0, microsecond=0) - timedelta(hours=14)
    out = []
    for i in range(72):
        t = now + timedelta(hours=i)
        cloud = [5, 10, 0, 0, 20, 60, 85, 40, 10, 5, 0, 0][i % 12]
        out.append(weather.Hour(t, cloud, cloud * 0.5, cloud * 0.3, cloud * 0.6, 3 - i % 5, 0.5, 85,
                                12 + i % 7, 25, 5))
    return out


weather.fetch = fake_fetch

# --- nep-hemelbeelden (geen internet nodig): sterren op de juiste plek volgens de projectie
import io  # noqa: E402

import numpy as np  # noqa: E402
from PIL import Image, ImageFilter  # noqa: E402

from astroassist import skyimages as sky  # noqa: E402


def _jpg(arr):
    buf = io.BytesIO()
    Image.fromarray(arr).filter(ImageFilter.GaussianBlur(1.2)).save(buf, "JPEG", quality=88)
    return buf.getvalue()


def fake_survey(survey, ra, dec, fov, width=900, height=600, timeout=40):
    meta = sky.SkyImage(b"", ra, dec, fov, width, height, sky.SURVEYS[survey][2])
    rng = np.random.default_rng(int(ra * 1000) % 99991)
    a = np.full((height, width, 3), (14, 16, 24), np.float32)
    a += rng.normal(0, 3, a.shape)
    yy, xx = np.mgrid[0:height, 0:width]
    if fov < 10:  # doel: nevel in het midden
        r2 = ((xx - width / 2) / (width * 0.12)) ** 2 + ((yy - height / 2) / (height * 0.15)) ** 2
        a += np.exp(-r2)[..., None] * np.array([150, 60, 90])
    for _ in range(int(width * height / 900)):
        x, y = rng.integers(0, width), rng.integers(0, height)
        a[y, x] += rng.uniform(60, 255)
    for ra_s, dec_s, mag in sky.STARS.values():
        x, y = meta.project(ra_s, dec_s)
        if 2 <= x < width - 2 and 2 <= y < height - 2:
            r = max(1, int(7 - mag * 1.5))
            a[int(y) - r:int(y) + r + 1, int(x) - r:int(x) + r + 1] = 255
    meta.data = _jpg(np.clip(a, 0, 255).astype(np.uint8))
    return meta


def fake_wiki(name, size=900, timeout=30):
    arr = np.zeros((500, 700, 3), np.uint8)
    yy, xx = np.mgrid[0:500, 0:700]
    r2 = ((xx - 350) / 160.0) ** 2 + ((yy - 250) / 110.0) ** 2
    arr[..., 0] = np.clip(np.exp(-r2) * 230, 0, 255)
    arr[..., 2] = np.clip(np.exp(-r2 * 0.5) * 160, 0, 255)
    return sky.WikiPhoto(_jpg(arr), sky.wiki_title(name), "Voorbeeld.jpg", "https://en.wikipedia.org/")


sky.survey_image = fake_survey
sky.wiki_photo = fake_wiki
sky.polar_scope_image = lambda timeout=40: fake_survey("dss", *sky.POLARIS, 4.4, 900, 900)
sky.pole_finder_image = lambda timeout=40: fake_survey("mellinger", *sky.POLARIS, 110, 900, 900)

from PySide6.QtCore import QTimer  # noqa: E402
from PySide6.QtWidgets import QApplication  # noqa: E402

from astroassist import app as appmod, collimation  # noqa: E402
from astroassist.settings import Settings  # noqa: E402
from astroassist.ui import theme  # noqa: E402

qa = QApplication(sys.argv[:1])
qa.setFont(theme.app_font())
theme.apply(qa)
if len(sys.argv) > 2 and sys.argv[2] == 'red':
    theme.set_mode('red')
    theme.apply(qa)
win = appmod.MainWindow(Settings())
win.resize(1320, 860)
win.show()


def prep():
    win.coll._analyse(collimation.make_test_donut(w=1200, h=800, cx=600, cy=400, r_out=90, r_in=32, dx=7, dy=-4))


def shoot():
    win.targets.image.set_framing((0.35, -0.15), 25)
    for i in range(win.stack.count()):
        win.nav.setCurrentRow(i)
        for _ in range(20):
            qa.processEvents()
        win.grab().save(f"{sys.argv[1]}_{i}.png")
    win.nav.setCurrentRow(3)
    win.polar.views.setCurrentIndex(1)
    win.polar._view(1)
    win.polar.tick()
    for _ in range(20):
        qa.processEvents()
    win.grab().save(f"{sys.argv[1]}_finder.png")
    qa.quit()


QTimer.singleShot(500, prep)
QTimer.singleShot(3000, shoot)
qa.exec()
