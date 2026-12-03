"""Scherm 'Doelen': wat staat er vannacht goed, wanneer is de meridian flip, past het in beeld."""

from __future__ import annotations

from datetime import datetime

from PySide6.QtCore import QPointF, QRectF, Qt
from PySide6.QtGui import QColor, QPainter, QPainterPath, QPen
from PySide6.QtWidgets import (QHBoxLayout, QHeaderView, QLabel, QMessageBox, QPushButton, QSplitter,
                               QTableWidget, QTableWidgetItem, QVBoxLayout, QWidget)

from .. import astro
from ..catalog import TARGETS
from ..nina import NinaClient
from .common import heading, local, run_bg


class AltitudeChart(QWidget):
    def __init__(self):
        super().__init__()
        self.setMinimumHeight(220)
        self.plan: astro.TargetPlan | None = None
        self.night: astro.Night | None = None
        self.horizon = []

    def set_data(self, plan, night, horizon):
        self.plan, self.night, self.horizon = plan, night, horizon
        self.update()

    def paintEvent(self, _):
        p = QPainter(self)
        p.setRenderHint(QPainter.Antialiasing)
        p.fillRect(self.rect(), QColor("#101216"))
        if not self.plan or not self.night:
            p.setPen(QColor("#888"))
            p.drawText(self.rect(), Qt.AlignCenter, "Kies een doel")
            return
        n = self.night
        m = 40
        r = QRectF(m, 10, self.width() - m - 10, self.height() - 40)
        t0, t1 = n.sunset.timestamp(), n.sunrise.timestamp()

        def x(t: datetime):
            return r.left() + (t.timestamp() - t0) / (t1 - t0) * r.width()

        def y(alt):
            return r.bottom() - max(0, min(90, alt)) / 90 * r.height()

        # schemering grijs, donker zwart
        p.fillRect(r, QColor("#2a2d33"))
        if n.dark_start:
            p.fillRect(QRectF(x(n.dark_start), r.top(), x(n.dark_end) - x(n.dark_start), r.height()),
                       QColor("#0b0c0f"))
        # rasterlijnen
        p.setPen(QPen(QColor("#33363d"), 1))
        for a in (15, 30, 45, 60, 75):
            p.drawLine(QPointF(r.left(), y(a)), QPointF(r.right(), y(a)))
            p.setPen(QColor("#777"))
            p.drawText(QRectF(0, y(a) - 8, m - 4, 16), Qt.AlignRight | Qt.AlignVCenter, f"{a}°")
            p.setPen(QPen(QColor("#33363d"), 1))
        # uren
        start = n.sunset.replace(minute=0, second=0, microsecond=0)
        t = start
        from datetime import timedelta
        while t <= n.sunrise:
            if t >= n.sunset:
                xx = x(t)
                p.setPen(QPen(QColor("#33363d"), 1))
                p.drawLine(QPointF(xx, r.top()), QPointF(xx, r.bottom()))
                p.setPen(QColor("#999"))
                p.drawText(QRectF(xx - 20, r.bottom() + 4, 40, 16), Qt.AlignCenter, local(t, "%H"))
            t += timedelta(hours=1)
        # balkonhorizon onder het doel
        path = QPainterPath()
        first = True
        for (tt, alt, az) in self.plan.curve:
            pt = QPointF(x(tt), y(astro.horizon_alt(self.horizon, az)))
            path.moveTo(pt) if first else path.lineTo(pt)
            first = False
        p.setPen(QPen(QColor("#8d6e63"), 2, Qt.DashLine))
        p.drawPath(path)
        # maan
        path = QPainterPath()
        first = True
        for (tt, alt) in n.moon_alt:
            pt = QPointF(x(tt), y(alt))
            path.moveTo(pt) if first else path.lineTo(pt)
            first = False
        p.setPen(QPen(QColor("#9e9e9e"), 1, Qt.DotLine))
        p.drawPath(path)
        # doel
        path = QPainterPath()
        first = True
        for (tt, alt, az) in self.plan.curve:
            pt = QPointF(x(tt), y(alt))
            path.moveTo(pt) if first else path.lineTo(pt)
            first = False
        p.setPen(QPen(QColor("#ef5350"), 2.5))
        p.drawPath(path)
        # meridian flip
        if self.plan.transit and n.sunset <= self.plan.transit <= n.sunrise:
            xx = x(self.plan.transit)
            p.setPen(QPen(QColor("#ffca28"), 1.5, Qt.DashLine))
            p.drawLine(QPointF(xx, r.top()), QPointF(xx, r.bottom()))
            p.drawText(QRectF(xx + 4, r.top() + 20, 160, 16), Qt.AlignLeft,
                       f"meridian flip {local(self.plan.transit)}")
        p.setPen(QColor("#bbb"))
        p.drawText(QRectF(r.left() + 6, r.top() + 2, 400, 16), Qt.AlignLeft,
                   "rood = doel, bruin = balkonhorizon, stippel = maan")


class TargetsTab(QWidget):
    COLS = ["Doel", "Soort", "Bruikbaar", "Venster", "Meridian flip", "Max hoogte", "Maan-afstand",
            "Vult beeld"]

    def __init__(self, settings):
        super().__init__()
        self.settings = settings
        self.night = None
        self.plans: list[astro.TargetPlan] = []

        self.info = QLabel()
        self.table = QTableWidget(0, len(self.COLS))
        self.table.setHorizontalHeaderLabels(self.COLS)
        self.table.verticalHeader().setVisible(False)
        self.table.horizontalHeader().setSectionResizeMode(QHeaderView.ResizeToContents)
        self.table.horizontalHeader().setStretchLastSection(True)
        self.table.setSelectionBehavior(QTableWidget.SelectRows)
        self.table.setEditTriggers(QTableWidget.NoEditTriggers)
        self.table.setSortingEnabled(True)
        self.table.itemSelectionChanged.connect(self._select)
        self.chart = AltitudeChart()

        self.to_nina = QPushButton("Zet als doel in NINA-sequence")
        self.to_nina.setToolTip("Vult naam en coördinaten in van de eerste target-container in de "
                                "geladen Advanced Sequence")
        self.to_nina.clicked.connect(self._send_to_nina)
        self.detail = QLabel()
        self.detail.setWordWrap(True)

        split = QSplitter(Qt.Vertical)
        split.addWidget(self.table)
        bottom = QWidget()
        bl = QVBoxLayout(bottom)
        bl.setContentsMargins(0, 0, 0, 0)
        bl.addWidget(self.chart, 1)
        row = QHBoxLayout()
        row.addWidget(self.detail, 1)
        row.addWidget(self.to_nina)
        bl.addLayout(row)
        split.addWidget(bottom)
        split.setSizes([300, 260])

        lay = QVBoxLayout(self)
        lay.addWidget(heading("Doelen"))
        lay.addWidget(self.info)
        lay.addWidget(split, 1)

    def set_night(self, night):
        self.night = night
        loc, opt = self.settings["location"], self.settings["optics"]
        fw, fh = astro.fov_deg(opt)
        self.info.setText(f"Beeldveld {fw:.2f}° × {fh:.2f}° ({astro.pixel_scale(opt):.2f}\"/pixel). "
                          "Bruikbaar = in het donker en boven je balkonhorizon.")
        self.plans = [astro.plan_target(t, loc["lat"], loc["lon"], loc["elevation"], night,
                                        self.settings["horizon"], opt) for t in TARGETS]
        self.plans.sort(key=lambda p: -p.usable_hours)
        self.table.setSortingEnabled(False)
        self.table.setRowCount(len(self.plans))
        for r, pl in enumerate(self.plans):
            fill = pl.fov_fill
            fill_txt = "te groot (mozaïek)" if fill > 1 else ("klein" if fill < 0.15 else f"{fill * 100:.0f}%")
            vals = [
                (pl.target.label, None), (pl.target.kind, None),
                (f"{pl.usable_hours:.1f} u", pl.usable_hours),
                (f"{local(pl.usable_from)} – {local(pl.usable_to)}" if pl.usable_from else "–", None),
                (local(pl.transit) if pl.transit and night.sunset <= pl.transit <= night.sunrise else "–", None),
                (f"{pl.max_alt:.0f}°", pl.max_alt), (f"{pl.moon_sep:.0f}°", pl.moon_sep), (fill_txt, fill),
            ]
            for c, (txt, num) in enumerate(vals):
                it = _SortItem(txt, num)
                it.setData(Qt.UserRole, r)
                if c == 2:
                    it.setForeground(QColor("#4caf50") if pl.usable_hours >= 3 else
                                     QColor("#f9a825") if pl.usable_hours >= 1 else QColor("#777"))
                self.table.setItem(r, c, it)
        self.table.setSortingEnabled(True)
        self.table.sortItems(2, Qt.DescendingOrder)
        if self.plans:
            self.table.selectRow(0)

    def _current(self):
        items = self.table.selectedItems()
        if not items:
            return None
        return self.plans[items[0].data(Qt.UserRole)]

    def _select(self):
        pl = self._current()
        if not pl:
            return
        self.chart.set_data(pl, self.night, self.settings["horizon"])
        t = pl.target
        tips = []
        if pl.fov_fill > 1:
            tips.append("Groter dan je beeldveld: maak een mozaïek of kies een uitsnede.")
        elif pl.fov_fill < 0.15:
            tips.append("Klein op 731 mm: uitsnijden achteraf, korte belichtingen helpen tegen seeing.")
        if pl.moon_sep < 40 and self.night.moon_illum > 40:
            tips.append("Dicht bij een heldere maan: meer gradiënt, liefst een andere nacht.")
        if pl.transit and self.night.sunset <= pl.transit <= self.night.sunrise:
            tips.append(f"NINA flipt rond {local(pl.transit)}; houd daar rekening mee met kabels.")
        self.detail.setText(f"<b>{t.label}</b> · mag. {t.mag} · {t.size_w:g}′ × {t.size_h:g}′ · "
                            f"RA {t.ra_h:.2f} u, Dec {t.dec_d:+.1f}°<br>" + " ".join(tips))

    def _send_to_nina(self):
        pl = self._current()
        if not pl:
            return
        n = self.settings["nina"]
        cli = NinaClient(n["host"], n["port"])
        t = pl.target
        run_bg(cli.set_sequence_target, t.name, t.ra_h * 15, t.dec_d,
               on_done=lambda r: QMessageBox.information(self, "NINA", f"{t.name} staat in de sequence."),
               on_fail=lambda m: QMessageBox.warning(self, "NINA", m))


class _SortItem(QTableWidgetItem):
    def __init__(self, text, num):
        super().__init__(text)
        self.num = num

    def __lt__(self, other):
        if self.num is not None and getattr(other, "num", None) is not None:
            return self.num < other.num
        return self.text().lower() < other.text().lower()
