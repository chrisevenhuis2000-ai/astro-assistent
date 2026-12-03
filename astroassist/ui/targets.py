"""Scherm 'Doelen': wat staat er vannacht goed, wanneer is de meridian flip, past het in beeld."""

from __future__ import annotations

from datetime import datetime, timedelta

from PySide6.QtCore import QPointF, QRectF, Qt
from PySide6.QtGui import QFont, QPainter, QPainterPath, QPen
from PySide6.QtWidgets import (QButtonGroup, QComboBox, QHBoxLayout, QHeaderView, QMessageBox, QPushButton,
                               QSplitter, QTableWidget, QTableWidgetItem, QToolTip, QVBoxLayout, QWidget)

from .. import astro
from .. import skyimages as sky
from ..catalog import TARGETS
from ..nina import NinaClient
from . import theme
from .common import Kpi, card, label, local, page, page_header, run_bg
from .skyview import ImagePanel


class AltitudeChart(QWidget):
    """Hoogte van het doel door de nacht, met balkonhorizon, maan en meridian flip."""

    def __init__(self):
        super().__init__()
        self.setMinimumHeight(220)
        self.setMouseTracking(True)
        self.plan: astro.TargetPlan | None = None
        self.night: astro.Night | None = None
        self.horizon = []
        self._r = QRectF()

    def set_data(self, plan, night, horizon):
        self.plan, self.night, self.horizon = plan, night, horizon
        self.update()

    def _x(self, t: datetime) -> float:
        r = self._r
        t0, t1 = self.night.sunset.timestamp(), self.night.sunrise.timestamp()
        return r.left() + (t.timestamp() - t0) / (t1 - t0) * r.width()

    def _y(self, alt: float) -> float:
        r = self._r
        return r.bottom() - max(0, min(90, alt)) / 90 * r.height()

    def _line(self, p, pts, pen):
        path = QPainterPath()
        for i, pt in enumerate(pts):
            path.moveTo(pt) if i == 0 else path.lineTo(pt)
        p.setPen(pen)
        p.setBrush(Qt.NoBrush)
        p.drawPath(path)

    def paintEvent(self, _):
        p = QPainter(self)
        p.setRenderHint(QPainter.Antialiasing)
        f = QFont(self.font())
        f.setPointSizeF(8)
        p.setFont(f)
        if not self.plan or not self.night:
            p.setPen(theme.q("muted"))
            p.drawText(self.rect(), Qt.AlignCenter, "Kies een doel")
            return
        n = self.night
        left, top, bottom = 40, 8, 44
        self._r = r = QRectF(left, top, self.width() - left - 8, self.height() - top - bottom)

        p.setPen(Qt.NoPen)
        p.setBrush(theme.q("twilight"))
        p.drawRoundedRect(r, 8, 8)
        if n.dark_start:
            p.setBrush(theme.q("night"))
            p.drawRect(QRectF(self._x(n.dark_start), r.top(), self._x(n.dark_end) - self._x(n.dark_start), r.height()))

        for a in (0, 30, 60, 90):
            y = self._y(a)
            p.setPen(QPen(theme.q("grid"), 1))
            p.drawLine(QPointF(r.left(), y), QPointF(r.right(), y))
            p.setPen(theme.q("muted"))
            p.drawText(QRectF(0, y - 8, left - 8, 16), Qt.AlignRight | Qt.AlignVCenter, f"{a}°")

        t = n.sunset.replace(minute=0, second=0, microsecond=0) + timedelta(hours=1)
        while t < n.sunrise:
            if t.astimezone().hour % 2 == 0:
                p.setPen(theme.q("muted"))
                p.drawText(QRectF(self._x(t) - 20, r.bottom() + 4, 40, 14), Qt.AlignCenter, local(t, "%H:%M"))
            t += timedelta(hours=1)

        # balkonhorizon als gearceerd vlak onderin
        hz = [QPointF(self._x(tt), self._y(astro.horizon_alt(self.horizon, az))) for (tt, _, az) in self.plan.curve]
        if hz:
            area = QPainterPath()
            area.moveTo(QPointF(hz[0].x(), r.bottom()))
            for pt in hz:
                area.lineTo(pt)
            area.lineTo(QPointF(hz[-1].x(), r.bottom()))
            area.closeSubpath()
            p.fillPath(area, theme.q("horizon", 40))
            self._line(p, hz, QPen(theme.q("horizon"), 1.5, Qt.DashLine))

        self._line(p, [QPointF(self._x(tt), self._y(a)) for (tt, a) in n.moon_alt if a > -1],
                   QPen(theme.q("moon"), 1.5, Qt.DotLine))
        self._line(p, [QPointF(self._x(tt), self._y(a)) for (tt, a, _) in self.plan.curve],
                   QPen(theme.q("series1"), 2.5, Qt.SolidLine, Qt.RoundCap))

        if self.plan.transit and n.sunset <= self.plan.transit <= n.sunrise:
            x = self._x(self.plan.transit)
            p.setPen(QPen(theme.q("flip"), 1.2, Qt.DashLine))
            p.drawLine(QPointF(x, r.top()), QPointF(x, r.bottom()))
            y = self._y(self.plan.transit_alt)
            p.setPen(QPen(theme.q("surface"), 2))
            p.setBrush(theme.q("flip"))
            p.drawEllipse(QPointF(x, y), 5, 5)
            txt = f"flip {local(self.plan.transit)}"
            w = p.fontMetrics().horizontalAdvance(txt) + 12
            bx = min(x + 8, r.right() - w)
            p.setPen(Qt.NoPen)
            p.setBrush(theme.q("surface3"))
            p.drawRoundedRect(QRectF(bx, r.top() + 6, w, 18), 6, 6)
            p.setPen(theme.q("ink"))
            p.drawText(QRectF(bx, r.top() + 6, w, 18), Qt.AlignCenter, txt)

        # legenda
        lx, ly = r.left(), self.height() - 12
        for tok, word, style in (("series1", self.plan.target.name, Qt.SolidLine),
                                 ("horizon", "Balkonhorizon", Qt.DashLine), ("moon", "Maan", Qt.DotLine),
                                 ("flip", "Meridian flip", Qt.DashLine)):
            p.setPen(QPen(theme.q(tok), 2, style))
            p.drawLine(QPointF(lx, ly), QPointF(lx + 16, ly))
            p.setPen(theme.q("muted"))
            w = p.fontMetrics().horizontalAdvance(word)
            p.drawText(QRectF(lx + 22, ly - 8, w + 4, 16), Qt.AlignLeft | Qt.AlignVCenter, word)
            lx += w + 46

    def mouseMoveEvent(self, e):
        if not self.plan or self._r.isEmpty():
            return
        x = e.position().x()
        best = min(self.plan.curve, key=lambda c: abs(self._x(c[0]) - x), default=None)
        if best and self._r.contains(e.position()):
            tt, alt, az = best
            QToolTip.showText(e.globalPosition().toPoint(),
                              f"<b>{local(tt)}</b> · hoogte {alt:.0f}° · azimut {az:.0f}°<br>"
                              f"balkonhorizon daar: {astro.horizon_alt(self.horizon, az):.0f}°", self)
        else:
            QToolTip.hideText()


class TargetsTab(QWidget):
    COLS = ["Doel", "Soort", "Bruikbaar", "Venster", "Meridian flip", "Max hoogte", "Maan-afstand", "In beeld"]

    def __init__(self, settings):
        super().__init__()
        self.settings = settings
        self.night = None
        self.plans: list[astro.TargetPlan] = []
        self._img_token = None

        head, self.sub = page_header("Doelen")
        self.to_nina = QPushButton("Zet in NINA-sequence")
        self.to_nina.setObjectName("primary")
        self.to_nina.setToolTip("Vult naam en coördinaten in van de eerste target-container in de "
                                "geladen Advanced Sequence")
        self.to_nina.clicked.connect(self._send_to_nina)
        head.addWidget(self.to_nina)

        self.table = QTableWidget(0, len(self.COLS))
        self.table.setHorizontalHeaderLabels(self.COLS)
        self.table.verticalHeader().setVisible(False)
        hh = self.table.horizontalHeader()
        hh.setSectionResizeMode(QHeaderView.Stretch)
        hh.setSectionResizeMode(0, QHeaderView.ResizeToContents)
        self.table.setSelectionBehavior(QTableWidget.SelectRows)
        self.table.setSelectionMode(QTableWidget.SingleSelection)
        self.table.setEditTriggers(QTableWidget.NoEditTriggers)
        self.table.setShowGrid(False)
        self.table.setSortingEnabled(True)
        self.table.itemSelectionChanged.connect(self._select)

        # detail: kerncijfers + grafiek
        self.k_name = Kpi("Doel")
        self.k_win = Kpi("Bruikbaar")
        self.k_flip = Kpi("Meridian flip")
        self.k_fov = Kpi("In beeld")
        kpis = QHBoxLayout()
        kpis.setSpacing(14)
        for k in (self.k_name, self.k_win, self.k_flip, self.k_fov):
            kpis.addWidget(k)
        self.chart = AltitudeChart()
        chart_card = card()
        cl = QVBoxLayout(chart_card)
        cl.setContentsMargins(18, 14, 18, 10)
        cl.addWidget(label("HOOGTE DOOR DE NACHT", "section"))
        cl.addWidget(self.chart, 1)
        self.tips = label("", "muted", wrap=True)
        cl.addWidget(self.tips)

        # beeld: survey-opname met je camerakader, of een foto van Wikipedia
        self.image = ImagePanel()
        self.img_mode = 0
        modes = QHBoxLayout()
        modes.setSpacing(6)
        group = QButtonGroup(self)
        for i, name in enumerate(("In je 6D", "Foto")):
            b = QPushButton(name)
            b.setCheckable(True)
            b.setChecked(i == 0)
            b.setToolTip("Survey-opname met het kader van je camera erop" if i == 0 else
                         "De foto uit het Wikipedia-artikel over dit object")
            group.addButton(b, i)
            modes.addWidget(b)
        group.idClicked.connect(self._img_mode)
        modes.addStretch(1)
        self.survey = QComboBox()
        for key, (_h, name, _c) in sky.SURVEYS.items():
            if key != "mellinger":
                self.survey.addItem(name, key)
        idx = self.survey.findData(settings["sky"]["survey"])
        self.survey.setCurrentIndex(max(0, idx))
        self.survey.setToolTip("DSS2 werkt overal; Pan-STARRS is scherper maar alleen boven declinatie −30°")
        self.survey.currentIndexChanged.connect(self._survey_changed)
        modes.addWidget(self.survey)
        self.credit = label("", "muted", wrap=True)
        self.credit.setStyleSheet("font-size: 8pt;")
        self.credit.setOpenExternalLinks(True)
        img_card = card()
        il = QVBoxLayout(img_card)
        il.setContentsMargins(14, 12, 14, 10)
        il.setSpacing(8)
        il.addLayout(modes)
        il.addWidget(self.image, 1)
        il.addWidget(self.credit)

        row = QHBoxLayout()
        row.setSpacing(14)
        row.addWidget(chart_card, 3)
        row.addWidget(img_card, 2)

        bottom = QWidget()
        bl = QVBoxLayout(bottom)
        bl.setContentsMargins(0, 0, 0, 0)
        bl.setSpacing(14)
        bl.addLayout(kpis)
        bl.addLayout(row, 1)

        split = QSplitter(Qt.Vertical)
        split.setHandleWidth(14)
        split.addWidget(self.table)
        split.addWidget(bottom)
        split.setSizes([300, 420])

        lay = page()
        self.setLayout(lay)
        lay.addLayout(head)
        lay.addWidget(split, 1)

    def set_night(self, night):
        self.night = night
        loc, opt = self.settings["location"], self.settings["optics"]
        fw, fh = astro.fov_deg(opt)
        self.sub.setText(f"Beeldveld {fw:.2f}° × {fh:.2f}° · {astro.pixel_scale(opt):.2f}\"/pixel · "
                         "bruikbaar = in het donker en boven je balkonhorizon")
        current = self._current()
        current_name = current.target.name if current else None
        self.plans = [astro.plan_target(t, loc["lat"], loc["lon"], loc["elevation"], night,
                                        self.settings["horizon"], opt) for t in TARGETS]
        self.table.setSortingEnabled(False)
        self.table.setRowCount(len(self.plans))
        for r, pl in enumerate(self.plans):
            fill = pl.fov_fill
            fill_txt = "te groot" if fill > 1 else ("klein" if fill < 0.15 else f"{fill * 100:.0f}%")
            in_night = pl.transit and night.sunset <= pl.transit <= night.sunrise
            vals = [
                (pl.target.label, None), (pl.target.kind, None),
                (f"{pl.usable_hours:.1f} u", pl.usable_hours),
                (f"{local(pl.usable_from)} – {local(pl.usable_to)}" if pl.usable_from else "–", None),
                (local(pl.transit) if in_night else "–", None),
                (f"{pl.max_alt:.0f}°", pl.max_alt), (f"{pl.moon_sep:.0f}°", pl.moon_sep), (fill_txt, fill),
            ]
            for c, (txt, num) in enumerate(vals):
                it = _SortItem(txt, num)
                it.setData(Qt.UserRole, r)
                if c == 2:
                    tok = "good_text" if pl.usable_hours >= 3 else ("warning" if pl.usable_hours >= 1 else "faint")
                    it.setForeground(theme.q(tok))
                if c != 0:
                    it.setTextAlignment(Qt.AlignCenter)
                self.table.setItem(r, c, it)
        self.table.setSortingEnabled(True)
        self.table.sortItems(2, Qt.DescendingOrder)
        row = 0
        if current_name:
            for i in range(self.table.rowCount()):
                if self.plans[self.table.item(i, 0).data(Qt.UserRole)].target.name == current_name:
                    row = i
        if self.plans:
            self.table.selectRow(row)
        if not getattr(self, "_prefetched", False):
            self._prefetched = True
            self._prefetch()

    # --- beelden
    def _img_mode(self, i):
        self.img_mode = i
        self.survey.setVisible(i == 0)
        self._load_image()

    def _survey_changed(self):
        self.settings["sky"]["survey"] = self.survey.currentData()
        self.settings.save()
        self._load_image()

    def _survey_args(self, t):
        fw, fh = astro.fov_deg(self.settings["optics"])
        fov = max(fw, t.size_w / 60, t.size_h / 60 * 1.5) * 1.25
        survey = self.survey.currentData() or "dss"
        if survey == "panstarrs" and t.dec_d < -29:
            survey = "dss"
        return survey, t.ra_h * 15, t.dec_d, round(fov, 3)

    def _load_image(self):
        pl = self._current()
        if not pl:
            return
        t = pl.target
        token = self._img_token = (t.name, self.img_mode, self.survey.currentData())
        self.image.show_message(f"{t.name} wordt opgehaald…")
        self.credit.setText("")

        def ok(res):
            if token != self._img_token:
                return
            if self.img_mode == 0:
                self.image.show_survey(res, astro.fov_deg(self.settings["optics"]), (t.size_w, t.size_h))
                self.credit.setText(res.credit)
            else:
                self.image.show_photo(res.data)
                self.credit.setText(f'<a href="{res.file_url}" style="color:{theme.C["muted"]}">'
                                    f'Foto: Wikimedia Commons</a> · '
                                    f'<a href="{res.page_url}" style="color:{theme.C["muted"]}">{res.title}</a>'
                                    " · maker en licentie staan op de bestandspagina")

        def fail(msg):
            if token == self._img_token:
                self.image.show_message(f"Geen beeld: {msg}")

        if self.img_mode == 0:
            run_bg(sky.survey_image, *self._survey_args(t), on_done=ok, on_fail=fail)
        else:
            run_bg(sky.wiki_photo, t.name, on_done=ok, on_fail=fail)

    def _prefetch(self):
        """Beelden van de doelen van vannacht alvast binnenhalen, voor als het balkon geen wifi heeft."""
        todo = [self._survey_args(p.target) for p in self.plans if p.usable_hours > 0]

        def work():
            for args in todo:
                try:
                    sky.survey_image(*args)
                except Exception:  # noqa: BLE001 - zonder internet gewoon stoppen
                    return

        run_bg(work)

    def _current(self):
        items = self.table.selectedItems()
        if not items or not self.plans:
            return None
        return self.plans[items[0].data(Qt.UserRole)]

    def _select(self):
        pl = self._current()
        if not pl:
            return
        n = self.night
        self.chart.set_data(pl, n, self.settings["horizon"])
        t = pl.target
        self.k_name.set(t.name, f"{t.common + ' · ' if t.common else ''}{t.kind} · mag. {t.mag}")
        if pl.usable_from:
            tok = "good" if pl.usable_hours >= 3 else "warning"
            self.k_win.set(f"{pl.usable_hours:.1f} uur", f"{local(pl.usable_from)} – {local(pl.usable_to)}", tok)
        else:
            self.k_win.set("Niet", "Komt vannacht niet boven je horizon in het donker", "critical")
        if pl.transit and n.sunset <= pl.transit <= n.sunrise:
            self.k_flip.set(local(pl.transit), f"Hoogste punt {pl.transit_alt:.0f}°")
        else:
            self.k_flip.set("Geen", "Geen meridiaandoorgang in de nacht")
        fw, fh = astro.fov_deg(self.settings["optics"])
        self.k_fov.set(f"{t.size_w:g}′ × {t.size_h:g}′",
                       "Groter dan je beeld: mozaïek" if pl.fov_fill > 1 else
                       "Klein: later uitsnijden" if pl.fov_fill < 0.15 else
                       f"Vult {pl.fov_fill * 100:.0f}% van {fw:.1f}° × {fh:.1f}°")
        tips = []
        if pl.moon_sep < 40 and n.moon_illum > 40:
            tips.append("Dicht bij een heldere maan: meer gradiënt, liefst een andere nacht.")
        if pl.transit and n.sunset <= pl.transit <= n.sunrise and pl.usable_from \
                and pl.usable_from <= pl.transit <= pl.usable_to:
            tips.append(f"NINA flipt rond {local(pl.transit)}: laat de kabels genoeg speling.")
        self.tips.setText(" ".join(tips))
        self.tips.setVisible(bool(tips))
        self._load_image()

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
