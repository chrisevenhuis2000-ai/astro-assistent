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
    for i in range(win.stack.count()):
        win.nav.setCurrentRow(i)
        for _ in range(20):
            qa.processEvents()
        win.grab().save(f"{sys.argv[1]}_{i}.png")
    qa.quit()


QTimer.singleShot(500, prep)
QTimer.singleShot(3000, shoot)
qa.exec()
