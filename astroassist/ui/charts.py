"""Zelfgetekende grafieken en meters (QPainter), in de kleuren van het thema."""

from __future__ import annotations

import math
from datetime import datetime, timedelta

from PySide6.QtCore import QPointF, QRectF, Qt
from PySide6.QtGui import QFont, QPainter, QPainterPath, QPen
from PySide6.QtWidgets import QToolTip, QWidget

from . import theme
from .common import local


class ScoreRing(QWidget):
    """Ronde meter 0–100 met de score in het midden."""

    def __init__(self, size: int = 150):
        super().__init__()
        self.setFixedSize(size, size)
        self.score: float | None = None

    def set_score(self, s: float | None):
        self.score = s
        self.update()

    def paintEvent(self, _):
        p = QPainter(self)
        p.setRenderHint(QPainter.Antialiasing)
        w = 12
        r = QRectF(w, w, self.width() - 2 * w, self.height() - 2 * w)
        p.setPen(QPen(theme.q("surface3"), w, Qt.SolidLine, Qt.RoundCap))
        p.drawArc(r, 225 * 16, -270 * 16)
        if self.score is not None:
            tok, word = theme.status(self.score)
            p.setPen(QPen(theme.q(tok), w, Qt.SolidLine, Qt.RoundCap))
            p.drawArc(r, 225 * 16, int(-270 * 16 * max(0.02, self.score / 100)))
        f = QFont(self.font())
        f.setPointSizeF(26)
        f.setWeight(QFont.DemiBold)
        p.setFont(f)
        p.setPen(theme.q("ink"))
        txt = "–" if self.score is None else f"{self.score:.0f}"
        p.drawText(QRectF(0, 0, self.width(), self.height() - 10), Qt.AlignCenter, txt)
        f.setPointSizeF(8.5)
        f.setWeight(QFont.Medium)
        p.setFont(f)
        p.setPen(theme.q("muted"))
        p.drawText(QRectF(0, self.height() * 0.58, self.width(), 20), Qt.AlignCenter, "VAN 100")


class MoonIcon(QWidget):
    """Maanfase als icoontje (verlichte fractie, wassend of afnemend)."""

    def __init__(self, size: int = 34):
        super().__init__()
        self.setFixedSize(size, size)
        self.illum = 0.0
        self.waxing = True

    def set_phase(self, illum_pct: float, waxing: bool):
        self.illum, self.waxing = illum_pct / 100, waxing
        self.update()

    def paintEvent(self, _):
        p = QPainter(self)
        p.setRenderHint(QPainter.Antialiasing)
        r = QRectF(2, 2, self.width() - 4, self.height() - 4)
        p.setPen(Qt.NoPen)
        p.setBrush(theme.q("surface3"))
        p.drawEllipse(r)
        # verlichte deel: halve schijf + ellips (terminator)
        k = 1 - 2 * self.illum  # 1 = nieuw, -1 = vol
        cx, rx, ry = r.center().x(), r.width() / 2, r.height() / 2
        path = QPainterPath()
        side = 1 if self.waxing else -1  # wassend: rechts verlicht
        steps = 48
        for i in range(steps + 1):
            a = -math.pi / 2 + math.pi * i / steps
            x = cx + side * rx * math.cos(a)
            y = r.center().y() + ry * math.sin(a)
            path.moveTo(x, y) if i == 0 else path.lineTo(x, y)
        for i in range(steps + 1):
            a = math.pi / 2 - math.pi * i / steps
            x = cx + side * k * rx * math.cos(a)
            y = r.center().y() + ry * math.sin(a)
            path.lineTo(x, y)
        path.closeSubpath()
        p.setBrush(theme.q("moon"))
        p.drawPath(path)


class NightChart(QWidget):
    """Bewolking per uur over de nacht, met schemering/donker op de achtergrond.

    Eén reeks (totale bewolking) als staafjes; onder elke staaf een statusblokje
    (helder/matig/bewolkt). De maan staat als dunne band bovenin. Hover = details.
    """

    def __init__(self):
        super().__init__()
        self.setMinimumHeight(230)
        self.setMouseTracking(True)
        self.night = None
        self.hours = []
        self._bars: list[tuple[QRectF, object]] = []

    def set_data(self, night, hours):
        self.night, self.hours = night, hours
        self.update()

    def _x(self, t: datetime, r: QRectF) -> float:
        t0, t1 = self.night.sunset.timestamp(), self.night.sunrise.timestamp()
        return r.left() + (t.timestamp() - t0) / (t1 - t0) * r.width()

    def paintEvent(self, _):
        p = QPainter(self)
        p.setRenderHint(QPainter.Antialiasing)
        n = self.night
        if not n:
            return
        left, right, top, bottom = 44, 8, 26, 52
        r = QRectF(left, top, self.width() - left - right, self.height() - top - bottom)

        # achtergrond: schemering en echt donker
        p.setPen(Qt.NoPen)
        p.setBrush(theme.q("twilight"))
        p.drawRoundedRect(r, 8, 8)
        if n.dark_start:
            p.setBrush(theme.q("night"))
            p.drawRect(QRectF(self._x(n.dark_start, r), r.top(), self._x(n.dark_end, r) - self._x(n.dark_start, r),
                              r.height()))

        # rasterlijnen 0/50/100 %
        f = QFont(self.font())
        f.setPointSizeF(8)
        p.setFont(f)
        for v in (0, 50, 100):
            y = r.bottom() - v / 100 * r.height()
            p.setPen(QPen(theme.q("grid"), 1))
            p.drawLine(QPointF(r.left(), y), QPointF(r.right(), y))
            p.setPen(theme.q("muted"))
            p.drawText(QRectF(0, y - 8, left - 8, 16), Qt.AlignRight | Qt.AlignVCenter, f"{v}%")

        # maan boven de horizon: dunne band boven de grafiek
        p.setPen(Qt.NoPen)
        p.setBrush(theme.q("moon", 150))
        run = None
        for (t, alt) in n.moon_alt + [(n.sunrise + timedelta(hours=1), -90)]:
            if alt > 0 and run is None:
                run = t
            elif alt <= 0 and run is not None:
                x0, x1 = self._x(run, r), self._x(min(t, n.sunrise), r)
                p.drawRoundedRect(QRectF(x0, top - 12, max(2, x1 - x0), 4), 2, 2)
                run = None
        p.setPen(theme.q("muted"))
        p.drawText(QRectF(r.left(), 0, 300, 12), Qt.AlignLeft | Qt.AlignVCenter,
                   "maan boven de horizon" if any(a > 0 for _, a in n.moon_alt) else "geen maan vannacht")

        # staafjes: totale bewolking per uur
        self._bars = []
        hours = [h for h in self.hours if n.sunset - timedelta(minutes=30) <= h.time <= n.sunrise]
        if hours:
            slot = r.width() / max(1.0, (n.sunrise - n.sunset).total_seconds() / 3600)
            bw = max(4.0, slot - 4)  # 2px ruimte aan elke kant
            for h in hours:
                cx = self._x(h.time + timedelta(minutes=30), r)
                x0 = max(r.left(), cx - bw / 2)
                x1 = min(r.right(), cx + bw / 2)
                if x1 - x0 < 2:
                    continue
                hgt = max(2.0, h.cloud / 100 * r.height())
                bar = QRectF(x0, r.bottom() - hgt, x1 - x0, hgt)
                path = QPainterPath()
                path.addRoundedRect(bar, 4, 4)
                p.fillPath(path, theme.q("series1", 210))
                tok = theme.status(h.score())[0]
                p.setBrush(theme.q(tok))
                p.setPen(Qt.NoPen)
                p.drawRoundedRect(QRectF(x0, r.bottom() + 6, x1 - x0, 6), 3, 3)
                self._bars.append((QRectF(x0 - 1, r.top(), x1 - x0 + 2, r.height() + 14), h))

        # tijdas
        p.setPen(theme.q("muted"))
        t = n.sunset.replace(minute=0, second=0, microsecond=0) + timedelta(hours=1)
        while t < n.sunrise:
            x = self._x(t, r)
            if t.astimezone().hour % 2 == 0:
                p.drawText(QRectF(x - 20, r.bottom() + 16, 40, 14), Qt.AlignCenter, local(t, "%H:%M"))
            t += timedelta(hours=1)

        # legenda
        lx = r.left()
        ly = self.height() - 14
        for tok, word in (("series1", "Bewolking"), ("good", "Helder"), ("warning", "Matig"),
                          ("critical", "Bewolkt"), ("night", "Echt donker")):
            p.setPen(Qt.NoPen)
            p.setBrush(theme.q(tok))
            if tok == "night":
                p.setPen(QPen(theme.q("axis"), 1))
            p.drawRoundedRect(QRectF(lx, ly - 5, 10, 10), 3, 3)
            p.setPen(theme.q("muted"))
            w = p.fontMetrics().horizontalAdvance(word)
            p.drawText(QRectF(lx + 14, ly - 8, w + 4, 16), Qt.AlignLeft | Qt.AlignVCenter, word)
            lx += w + 34

    def mouseMoveEvent(self, e):
        for rect, h in self._bars:
            if rect.contains(e.position()):
                tok, word = theme.status(h.score())
                QToolTip.showText(
                    e.globalPosition().toPoint(),
                    f"<b>{local(h.time, '%H:%M')}</b> · {word} (score {h.score()})<br>"
                    f"Bewolking {h.cloud:.0f}% (laag {h.low:.0f}, midden {h.mid:.0f}, hoog {h.high:.0f})<br>"
                    f"{h.temp:.0f}° · dauwpunt {h.dew:.0f}° · wind {h.wind:.0f} km/u", self)
                return
        QToolTip.hideText()
