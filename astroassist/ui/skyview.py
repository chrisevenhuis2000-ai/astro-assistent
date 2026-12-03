"""Widgets voor hemelbeelden: doelfoto met je beeldveld, poolzoeker met echte sterren, zoekkaart."""

from __future__ import annotations

import math

import numpy as np
from PySide6.QtCore import QPointF, QRectF, Qt, Signal
from PySide6.QtGui import QBrush, QColor, QFont, QImage, QPainter, QPainterPath, QPen, QPixmap
from PySide6.QtWidgets import QWidget

from .. import skyimages as sky
from . import theme


def to_qimage(data: bytes) -> QImage:
    img = QImage()
    img.loadFromData(data)
    return img.convertToFormat(QImage.Format_RGB32)


def tint_red(img: QImage) -> QImage:
    """Zelfde helderheid, maar alleen rood: voor de rode nachtmodus."""
    img = img.convertToFormat(QImage.Format_RGB32)
    w, h = img.width(), img.height()
    a = np.frombuffer(img.constBits(), np.uint8, count=img.sizeInBytes()).reshape(h, img.bytesPerLine() // 4, 4)
    lum = a[:, :w, :3].max(axis=2)
    out = np.zeros((h, w, 4), np.uint8)
    out[..., 2] = lum           # BGRA: rood
    out[..., 3] = 255
    res = QImage(out.data, w, h, w * 4, QImage.Format_RGB32)
    return res.copy()


class _Cached:
    """Houdt één beeld bij en zet het om naar rood wanneer de nachtmodus aan staat."""

    def __init__(self):
        self.src: QImage | None = None
        self._pm: QPixmap | None = None
        self._mode = None

    def set(self, img: QImage | None):
        self.src, self._pm = img, None

    def pixmap(self) -> QPixmap | None:
        if self.src is None or self.src.isNull():
            return None
        if self._pm is None or self._mode != theme.mode:
            self._mode = theme.mode
            self._pm = QPixmap.fromImage(tint_red(self.src) if theme.mode == "red" else self.src)
        return self._pm


def _message(p: QPainter, rect: QRectF, text: str):
    p.setPen(theme.q("muted"))
    p.drawText(rect.adjusted(20, 20, -20, -20), Qt.AlignCenter | Qt.TextWordWrap, text)


class ImagePanel(QWidget):
    """Doelbeeld. In surveymodus komt het kader van je camera erop; dat kun je verslepen en draaien.

    offset = verschuiving van het kadermidden in graden (xi oost, eta noord),
    rot = positiehoek in graden, tegen de klok in vanaf noord (zoals NINA).
    """

    framing_changed = Signal(float, float, float)

    def __init__(self):
        super().__init__()
        self.setMinimumSize(260, 180)
        self.setMouseTracking(True)
        self.img = _Cached()
        self.meta: sky.SkyImage | None = None
        self.frame: tuple[float, float] | None = None  # beeldveld (b, h) in graden
        self.size_arcmin: tuple[float, float] | None = None
        self.text = ""
        self.offset = (0.0, 0.0)
        self.rot = 0.0
        self._drag = None
        self._geom = None  # (dst-rect, schermpixels per graad)

    def show_message(self, text: str):
        self.img.set(None)
        self.meta, self.text = None, text
        self.update()

    def show_survey(self, meta: sky.SkyImage, frame, size_arcmin, offset=(0.0, 0.0), rot=0.0):
        self.meta, self.frame, self.size_arcmin, self.text = meta, frame, size_arcmin, ""
        self.offset, self.rot = tuple(offset), float(rot)
        self.img.set(to_qimage(meta.data))
        self.setCursor(Qt.OpenHandCursor)
        self.update()

    def show_photo(self, data: bytes):
        self.meta, self.frame, self.text = None, None, ""
        self.img.set(to_qimage(data))
        self.unsetCursor()
        self.update()

    def set_framing(self, offset, rot, emit=True):
        if not self.meta:
            return
        lim = self.meta.fov / 2
        limh = lim * self.meta.height / self.meta.width
        self.offset = (max(-lim, min(lim, offset[0])), max(-limh, min(limh, offset[1])))
        self.rot = ((rot + 180) % 360) - 180
        self.update()
        if emit:
            self.framing_changed.emit(self.offset[0], self.offset[1], self.rot)

    # --- muis: slepen = verschuiven, wiel = draaien, dubbelklik = terug naar het midden
    def mousePressEvent(self, e):
        if self.meta and self.frame and e.button() == Qt.LeftButton:
            self._drag = (e.position(), self.offset)
            self.setCursor(Qt.ClosedHandCursor)

    def mouseMoveEvent(self, e):
        if self._drag and self._geom:
            start, off = self._drag
            k = self._geom[1]
            d = e.position() - start
            self.set_framing((off[0] - d.x() / k, off[1] - d.y() / k), self.rot)

    def mouseReleaseEvent(self, e):
        if self._drag:
            self._drag = None
            self.setCursor(Qt.OpenHandCursor)

    def mouseDoubleClickEvent(self, e):
        if self.meta and self.frame:
            self.set_framing((0.0, 0.0), 0.0)

    def wheelEvent(self, e):
        if not (self.meta and self.frame):
            return
        step = 5 if e.modifiers() & Qt.ShiftModifier else 1
        notches = e.angleDelta().y() / 120
        self.set_framing(self.offset, self.rot + notches * step)

    def paintEvent(self, _):
        p = QPainter(self)
        p.setRenderHint(QPainter.Antialiasing)
        p.setRenderHint(QPainter.SmoothPixmapTransform)
        r = QRectF(self.rect())
        clip = QPainterPath()
        clip.addRoundedRect(r, 10, 10)
        p.setClipPath(clip)
        p.fillRect(r, theme.q("night"))
        pm = self.img.pixmap()
        if pm is None:
            _message(p, r, self.text or "Kies een doel")
            return
        s = min(r.width() / pm.width(), r.height() / pm.height())
        w, h = pm.width() * s, pm.height() * s
        dst = QRectF(r.center().x() - w / 2, r.center().y() - h / 2, w, h)
        p.drawPixmap(dst, pm, QRectF(pm.rect()))
        if not (self.meta and self.frame):
            return
        k = s * self.meta.px_per_deg  # schermpixels per graad
        self._geom = (dst, k)
        fw, fh = self.frame[0] * k, self.frame[1] * k
        c0 = dst.center()
        # het object zelf: klein kruisje als ijkpunt
        p.setPen(QPen(theme.q("ink", 120), 1))
        for dx, dy in ((-6, 0), (6, 0), (0, -6), (0, 6)):
            p.drawLine(c0 + QPointF(dx * 0.4, dy * 0.4), c0 + QPointF(dx, dy))
        c = c0 + QPointF(-self.offset[0] * k, -self.offset[1] * k)
        accent = theme.q("accent")
        p.save()
        p.translate(c)
        p.rotate(-self.rot)
        p.setPen(QPen(accent, 1.6))
        p.setBrush(Qt.NoBrush)
        p.drawRect(QRectF(-fw / 2, -fh / 2, fw, fh))
        p.drawLine(QPointF(0, -fh / 2), QPointF(0, -fh / 2 - 8))  # 'boven' van de sensor
        p.setPen(QPen(accent, 1, Qt.DotLine))
        p.drawLine(QPointF(-8, 0), QPointF(8, 0))
        p.drawLine(QPointF(0, -8), QPointF(0, 8))
        f = QFont()
        f.setPointSizeF(8.5)
        f.setBold(True)
        p.setFont(f)
        p.setPen(accent)
        p.drawText(QRectF(-fw / 2 + 6, -fh / 2 + 4, fw, 16), Qt.AlignLeft,
                   f"6D · {self.frame[0]:.2f}° × {self.frame[1]:.2f}°"
                   + (f" · {self.rot:+.0f}°" if abs(self.rot) >= 0.5 else ""))
        p.restore()
        # noord/oost-pijltjes
        p.setPen(QPen(theme.q("ink", 180), 1.2))
        o = QPointF(dst.right() - 18, dst.bottom() - 18)
        p.drawLine(o, o + QPointF(0, -26))
        p.drawLine(o, o + QPointF(-26, 0))
        f = QFont()
        f.setPointSizeF(8.5)
        p.setFont(f)
        p.drawText(QRectF(o.x() - 6, o.y() - 42, 12, 14), Qt.AlignCenter, "N")
        p.drawText(QRectF(o.x() - 42, o.y() - 7, 14, 14), Qt.AlignCenter, "O")


def orientation(meta: sky.SkyImage, pole, clock: float):
    (px, py), rot, sep = sky.orientation(meta, pole, clock)
    return QPointF(px, py), rot, sep


class PoleFinder(QWidget):
    """Zoekkaart voor het blote oog: kijk naar het noorden, zenit boven."""

    def __init__(self):
        super().__init__()
        self.setMinimumSize(300, 300)
        self.img = _Cached()
        self.meta = sky.SkyImage(b"", *sky.POLARIS, fov=110, width=900, height=900,
                                 credit=sky.SURVEYS["mellinger"][2])
        self.clock: float | None = None
        self.pole = sky.POLARIS

    def set_image(self, meta: sky.SkyImage | None):
        if meta:
            self.meta = meta
            self.img.set(to_qimage(meta.data))
        self.update()

    def set_clock(self, clock: float, pole):
        self.clock, self.pole = clock, pole
        self.update()

    def paintEvent(self, _):
        p = QPainter(self)
        p.setRenderHint(QPainter.Antialiasing)
        p.setRenderHint(QPainter.SmoothPixmapTransform)
        r = QRectF(self.rect())
        clip = QPainterPath()
        clip.addRoundedRect(r, 12, 12)
        p.setClipPath(clip)
        p.fillRect(r, theme.q("night"))
        if self.clock is None:
            return
        c = r.center()
        R = min(r.width(), r.height()) / 2 - 8
        meta = self.meta
        pole_px, rot, _ = orientation(meta, self.pole, self.clock)
        k = R / (meta.width * 0.5)  # hele beeld (±41°) in de cirkel
        circle = QPainterPath()
        circle.addEllipse(c, R, R)
        p.setClipPath(circle)

        p.save()
        p.translate(c)
        p.rotate(rot)
        p.scale(k, k)
        p.translate(-pole_px)
        pm = self.img.pixmap()
        if pm is not None:
            p.setOpacity(0.85)
            p.drawPixmap(QRectF(0, 0, meta.width, meta.height), pm, QRectF(pm.rect()))
            p.setOpacity(1)
        # sterrenbeelden
        pos = {n: QPointF(*meta.project(ra, dec)) for n, (ra, dec, _m) in sky.STARS.items()}
        line = QPen(theme.q("series1", 170), 1.6 / k)
        p.setPen(line)
        for a, b in sky.LINES:
            p.drawLine(pos[a], pos[b])
        # wijzers: Merak → Dubhe → Polaris
        a, b = pos[sky.POINTERS[0]], pos[sky.POINTERS[1]]
        dash = QPen(theme.q("accent", 200), 1.4 / k, Qt.DashLine)
        p.setPen(dash)
        p.drawLine(b, pos["Polaris"])
        for n, (ra, dec, mag) in sky.STARS.items():
            rad = max(1.5, 5.5 - mag * 1.2) / k
            col = theme.q("accent") if n == "Polaris" else theme.q("ink")
            p.setPen(Qt.NoPen)
            p.setBrush(col)
            p.drawEllipse(pos[n], rad, rad)
        p.restore()

        # labels rechtop (na de draaiing berekend)
        def screen(pt: QPointF) -> QPointF:
            d = (pt - pole_px) * k
            a = math.radians(rot)
            return QPointF(c.x() + d.x() * math.cos(a) - d.y() * math.sin(a),
                           c.y() + d.x() * math.sin(a) + d.y() * math.cos(a))

        f = QFont()
        f.setPointSizeF(8.5)
        p.setFont(f)
        p.setPen(theme.q("muted"))
        for name in ("Dubhe", "Merak", "Kochab", "Schedar", "Capella", "Vega", "Deneb"):
            q = screen(pos[name])
            p.drawText(QRectF(q.x() + 6, q.y() - 8, 80, 16), Qt.AlignLeft, name)
        f.setBold(True)
        f.setPointSizeF(9.5)
        p.setFont(f)
        p.setPen(theme.q("series1"))
        for title, star in sky.CONSTELLATIONS.items():
            q = screen(pos[star])
            p.drawText(QRectF(q.x() - 60, q.y() + 10, 120, 18), Qt.AlignCenter, title)
        q = screen(pos["Polaris"])
        p.setPen(theme.q("accent"))
        p.drawText(QRectF(q.x() + 8, q.y() - 9, 80, 18), Qt.AlignLeft, "Polaris")

        p.setClipping(False)
        p.setBrush(Qt.NoBrush)
        p.setPen(QPen(theme.q("border"), 1.5))
        p.drawEllipse(c, R, R)
        f.setPointSizeF(8.5)
        p.setFont(f)
        p.setPen(theme.q("faint"))
        p.drawText(QRectF(c.x() - 60, r.top() + 2, 120, 16), Qt.AlignCenter, "zenit ↑")
        p.drawText(QRectF(c.x() - 80, r.bottom() - 18, 160, 16), Qt.AlignCenter, "horizon (noorden) ↓")


def draw_polar_sky(p: QPainter, cached: _Cached, meta: sky.SkyImage | None, pole, clock: float,
                   centre: QPointF, ring_px: float, radius: float):
    """Tekent de echte sterren in de poolzoeker: pool in het midden, Polaris op de ring."""
    pm = cached.pixmap()
    if pm is None or meta is None:
        return
    pole_px, rot, sep = orientation(meta, pole, clock)
    k = ring_px / sep
    path = QPainterPath()
    path.addEllipse(centre, radius, radius)
    p.save()
    p.setClipPath(path, Qt.IntersectClip)
    p.translate(centre)
    p.rotate(rot)
    p.scale(k, k)
    p.translate(-pole_px)
    p.drawPixmap(QRectF(0, 0, meta.width, meta.height), pm, QRectF(pm.rect()))
    p.restore()
