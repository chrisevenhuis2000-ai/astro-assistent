"""Maak app-iconen uit astroassist/assets/nachtwacht.svg.

    python tools/make_icons.py

Schrijft astroassist/assets/icon-<n>.png (app-icoon op een afgeronde nachtblauwe tegel),
astroassist/assets/mark-<n>.png (alleen de uil, transparant) en packaging/nachtwacht.ico.
"""
import os
import sys
from pathlib import Path

os.environ.setdefault("QT_QPA_PLATFORM", "offscreen")
from PySide6.QtCore import QRectF, Qt  # noqa: E402
from PySide6.QtGui import QColor, QGuiApplication, QImage, QLinearGradient, QPainter, QPainterPath  # noqa: E402
from PySide6.QtSvg import QSvgRenderer  # noqa: E402

ROOT = Path(__file__).resolve().parents[1]
ASSETS = ROOT / "astroassist" / "assets"


def render(size: int, tile: bool) -> QImage:
    img = QImage(size, size, QImage.Format_ARGB32_Premultiplied)
    img.fill(Qt.transparent)
    p = QPainter(img)
    p.setRenderHint(QPainter.Antialiasing)
    svg = QSvgRenderer(str(ASSETS / "nachtwacht.svg"))
    if tile:
        r = QRectF(0, 0, size, size)
        path = QPainterPath()
        path.addRoundedRect(r, size * 0.22, size * 0.22)
        g = QLinearGradient(0, 0, size, size)
        g.setColorAt(0, QColor("#141c38"))
        g.setColorAt(1, QColor("#05070f"))
        p.fillPath(path, g)
        m = size * 0.12
        svg.render(p, QRectF(m, m * 0.9, size - 2 * m, size - 2 * m))
    else:
        svg.render(p, QRectF(0, 0, size, size))
    p.end()
    return img


def main():
    app = QGuiApplication(sys.argv[:1])  # noqa: F841
    for n in (16, 32, 48, 64, 128, 256, 512):
        render(n, True).save(str(ASSETS / f"icon-{n}.png"))
    for n in (64, 128):
        render(n, False).save(str(ASSETS / f"mark-{n}.png"))
    try:
        from PIL import Image
        imgs = [Image.open(ASSETS / f"icon-{n}.png") for n in (256, 128, 64, 48, 32, 16)]
        imgs[0].save(ROOT / "packaging" / "nachtwacht.ico", sizes=[(i.width, i.height) for i in imgs],
                     append_images=imgs[1:])
    except ImportError:
        print("Pillow ontbreekt: geen .ico gemaakt")


if __name__ == "__main__":
    main()
