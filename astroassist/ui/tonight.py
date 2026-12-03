"""Scherm 'Vannacht': score, kerncijfers, de nacht in één grafiek en het weer per uur."""

from __future__ import annotations

from datetime import datetime, timedelta

from PySide6.QtCore import Qt, Signal
from PySide6.QtWidgets import (QComboBox, QGridLayout, QHBoxLayout, QHeaderView, QPushButton, QTableWidget,
                               QTableWidgetItem, QVBoxLayout, QWidget)

from .. import astro, weather
from . import theme
from .charts import MoonIcon, NightChart, ScoreRing
from .common import Kpi, card, label, local, page, page_header, run_bg


def night_start_day(offset_days: int = 0) -> datetime:
    now = datetime.now().astimezone()
    day = now if now.hour >= 12 else now - timedelta(days=1)
    return day + timedelta(days=offset_days)


def best_window(hours: list[weather.Hour]) -> tuple[datetime, datetime] | None:
    """Langste aaneengesloten reeks uren met score >= 70."""
    best, cur = None, []
    for h in hours + [None]:
        if h is not None and h.score() >= 70:
            cur.append(h)
            continue
        if cur and (best is None or len(cur) > len(best)):
            best = cur
        cur = []
    if not best:
        return None
    return best[0].time, best[-1].time + timedelta(hours=1)


class TonightTab(QWidget):
    night_changed = Signal(object)  # astro.Night

    def __init__(self, settings):
        super().__init__()
        self.settings = settings
        self.night: astro.Night | None = None
        self.hours: list[weather.Hour] = []

        head, self.sub = page_header("Vannacht")
        self.day_pick = QComboBox()
        self.day_pick.addItems(["Vannacht", "Morgennacht", "Overmorgen"])
        self.day_pick.currentIndexChanged.connect(self.refresh)
        self.btn = QPushButton("Vernieuwen")
        self.btn.clicked.connect(self.refresh)
        head.addWidget(self.day_pick)
        head.addWidget(self.btn)

        # --- hero: score + oordeel
        hero = card()
        hl = QHBoxLayout(hero)
        hl.setContentsMargins(20, 18, 24, 18)
        hl.setSpacing(22)
        self.ring = ScoreRing(140)
        hl.addWidget(self.ring)
        txt = QVBoxLayout()
        txt.setSpacing(6)
        txt.addStretch()
        txt.addWidget(label("OORDEEL", "kpilabel"))
        self.verdict = label("…", "big")
        txt.addWidget(self.verdict)
        self.verdict_text = label("", "muted", wrap=True)
        txt.addWidget(self.verdict_text)
        self.window = label("", "kpisub", wrap=True)
        txt.addWidget(self.window)
        txt.addStretch()
        hl.addLayout(txt, 1)

        # --- kerncijfers
        self.k_dark = Kpi("Echt donker")
        self.k_moon = Kpi("Maan")
        self.moon_icon = MoonIcon(30)
        self.k_moon.layout().itemAt(0).layout().insertWidget(2, self.moon_icon)
        self.k_dew = Kpi("Dauw")
        self.k_wind = Kpi("Wind")
        kpis = QGridLayout()
        kpis.setSpacing(14)
        for i, k in enumerate((self.k_dark, self.k_moon, self.k_dew, self.k_wind)):
            kpis.addWidget(k, i // 2, i % 2)

        top = QHBoxLayout()
        top.setSpacing(14)
        top.addWidget(hero, 5)
        kw = QWidget()
        kw.setLayout(kpis)
        kpis.setContentsMargins(0, 0, 0, 0)
        top.addWidget(kw, 6)

        # --- grafiek van de nacht
        chart_card = card()
        cl = QVBoxLayout(chart_card)
        cl.setContentsMargins(18, 14, 18, 10)
        cl.addWidget(label("DE NACHT IN ÉÉN OOGOPSLAG", "section"))
        self.chart = NightChart()
        cl.addWidget(self.chart, 1)

        # --- details per uur
        self.table = QTableWidget(0, 7)
        self.table.setHorizontalHeaderLabels(["Tijd", "Lucht", "Bewolking", "Laag · midden · hoog",
                                              "Temp / dauwpunt", "Wind", "Neerslag"])
        self.table.verticalHeader().setVisible(False)
        self.table.horizontalHeader().setSectionResizeMode(QHeaderView.Stretch)
        self.table.setEditTriggers(QTableWidget.NoEditTriggers)
        self.table.setSelectionMode(QTableWidget.NoSelection)
        self.table.setShowGrid(False)
        self.table.setAlternatingRowColors(True)

        lay = page()
        self.setLayout(lay)
        lay.addLayout(head)
        lay.addLayout(top)
        lay.addWidget(chart_card, 3)
        lay.addWidget(label("WEER PER UUR · OPEN-METEO", "section"))
        lay.addWidget(self.table, 2)

    def refresh(self):
        loc = self.settings["location"]
        day = night_start_day(self.day_pick.currentIndex())
        self.night = astro.night_for(loc["lat"], loc["lon"], loc["elevation"], day)
        self.sub.setText(f"{local(self.night.sunset, '%a %d-%m')} · {loc['name']} · "
                         f"{loc['lat']:.2f}° N {loc['lon']:.2f}° O")
        self._show_night()
        self.night_changed.emit(self.night)
        self.btn.setEnabled(False)
        self.verdict.setText("Weer ophalen…")
        run_bg(weather.fetch, loc["lat"], loc["lon"], on_done=self._weather_ok, on_fail=self._weather_fail)

    def _show_night(self):
        n = self.night
        if n.dark_start:
            self.k_dark.set(f"{local(n.dark_start)} – {local(n.dark_end)}",
                            f"{n.dark_hours:.1f} uur, waarvan {n.moonless_dark_hours:.1f} zonder maan")
        else:
            self.k_dark.set("Geen", "Het wordt niet helemaal donker", "warning")
        up_at_sunset = n.moon_alt and n.moon_alt[0][1] > 0
        rise = "al op" if up_at_sunset else f"op {local(n.moonrise)}"
        phase = "wassend" if n.moon_waxing else "afnemend"
        self.k_moon.set(f"{n.moon_illum:.0f}%", f"{phase} · {rise} · onder {local(n.moonset)}")
        self.moon_icon.set_phase(n.moon_illum, n.moon_waxing)
        self.chart.set_data(n, [])

    def _weather_ok(self, hours):
        self.btn.setEnabled(True)
        n = self.night
        self.hours = [h for h in hours if n.sunset - timedelta(minutes=30) <= h.time <= n.sunrise]
        dark = [h for h in self.hours if n.dark_start and n.dark_start <= h.time <= n.dark_end] or self.hours
        word, text = weather.verdict(dark)
        avg = sum(h.score() for h in dark) / len(dark) if dark else None
        self.ring.set_score(avg)
        tok = {"GO": "good_text", "Misschien": "warning", "Nee": "critical"}.get(word, "muted")
        self.verdict.setText({"GO": "Go!", "Misschien": "Misschien", "Nee": "Geen goede nacht"}.get(word, word))
        self.verdict.setStyleSheet(f"color: {theme.C[tok]}")
        self.verdict_text.setText(text)
        bw = best_window(dark)
        self.window.setText(f"Beste venster: {local(bw[0])} – {local(bw[1])}" if bw else "")

        if dark:
            margin = min(h.dew_margin for h in dark)
            if margin <= 0:
                self.k_dew.set("Hoog risico", "Temperatuur zakt tot het dauwpunt: dauwband aan", "critical")
            elif margin < 2:
                self.k_dew.set("Hoog risico", f"Tot {margin:.1f}° boven het dauwpunt: dauwband aan", "critical")
            elif margin < 4:
                self.k_dew.set("Let op", f"Tot {margin:.1f}° boven het dauwpunt", "warning")
            else:
                self.k_dew.set("Laag", f"Minstens {margin:.1f}° boven het dauwpunt", "good")
            wind = max(h.wind for h in dark)
            gust = max(h.gust for h in dark)
            wtok = "good" if wind <= 20 and gust <= 35 else ("warning" if wind <= 30 else "critical")
            self.k_wind.set(f"{wind:.0f} km/u", f"Vlagen tot {gust:.0f} km/u"
                            + (" · let op op het balkon" if wtok != "good" else ""), wtok)
        self.chart.set_data(n, self.hours)
        self._fill_table()

    def _fill_table(self):
        self.table.setRowCount(len(self.hours))
        for r, h in enumerate(self.hours):
            tok, word = theme.status(h.score())
            vals = [local(h.time, "%a %H:%M"), f"●  {word}", f"{h.cloud:.0f}%",
                    f"{h.low:.0f} · {h.mid:.0f} · {h.high:.0f}", f"{h.temp:.0f}° / {h.dew:.0f}°",
                    f"{h.wind:.0f} km/u (vlagen {h.gust:.0f})", f"{h.rain:.0f}%"]
            for c, v in enumerate(vals):
                it = QTableWidgetItem(v)
                it.setTextAlignment(Qt.AlignCenter)
                if c == 1:
                    it.setForeground(theme.q(tok if tok != "good" else "good_text"))
                if c == 4 and h.dew_margin < 3:
                    it.setToolTip("Minder dan 3° boven het dauwpunt: kans op beslagen optiek")
                    it.setForeground(theme.q("warning"))
                self.table.setItem(r, c, it)

    def _weather_fail(self, msg):
        self.btn.setEnabled(True)
        self.ring.set_score(None)
        self.verdict.setText("Geen weerdata")
        self.verdict.setStyleSheet("")
        self.verdict_text.setText(f"Weer ophalen mislukt: {msg}")
