"""Scherm 'Vannacht': weer, duisternis, maan en een go/no-go."""

from __future__ import annotations

from datetime import datetime, timedelta

from PySide6.QtCore import Qt, Signal
from PySide6.QtGui import QBrush
from PySide6.QtWidgets import (QComboBox, QGridLayout, QHBoxLayout, QHeaderView, QLabel, QPushButton,
                               QTableWidget, QTableWidgetItem, QVBoxLayout, QWidget)

from .. import astro, weather
from .common import card, heading, local, run_bg, score_color


def night_start_day(offset_days: int = 0) -> datetime:
    now = datetime.now().astimezone()
    day = now if now.hour >= 12 else now - timedelta(days=1)
    return day + timedelta(days=offset_days)


class TonightTab(QWidget):
    night_changed = Signal(object)  # astro.Night

    def __init__(self, settings):
        super().__init__()
        self.settings = settings
        self.night: astro.Night | None = None
        self.hours: list[weather.Hour] = []

        top = QHBoxLayout()
        top.addWidget(heading("Vannacht"))
        self.day_pick = QComboBox()
        self.day_pick.addItems(["Vannacht", "Morgennacht", "Overmorgen"])
        self.day_pick.currentIndexChanged.connect(self.refresh)
        top.addWidget(self.day_pick)
        top.addStretch()
        self.btn = QPushButton("Vernieuwen")
        self.btn.clicked.connect(self.refresh)
        top.addWidget(self.btn)

        self.verdict = QLabel("…")
        self.verdict.setObjectName("big")
        self.verdict_text = QLabel("")
        self.verdict_text.setWordWrap(True)

        c1 = card()
        g = QGridLayout(c1)
        self.fields = {}
        for i, (key, label) in enumerate([
            ("sunset", "Zonsondergang"), ("dark", "Echt donker (zon −18°)"), ("sunrise", "Zonsopkomst"),
            ("moon", "Maan"), ("moontimes", "Maan op / onder"), ("darkhours", "Donkere uren zonder maan"),
        ]):
            g.addWidget(QLabel(label + ":"), i // 2, (i % 2) * 2)
            v = QLabel("–")
            v.setTextInteractionFlags(Qt.TextSelectableByMouse)
            g.addWidget(v, i // 2, (i % 2) * 2 + 1)
            self.fields[key] = v

        vcard = card()
        vl = QVBoxLayout(vcard)
        vl.addWidget(self.verdict)
        vl.addWidget(self.verdict_text)

        row = QHBoxLayout()
        row.addWidget(vcard, 1)
        row.addWidget(c1, 3)

        self.table = QTableWidget(0, 9)
        self.table.setHorizontalHeaderLabels(["Tijd", "Score", "Bewolking", "Laag", "Midden", "Hoog",
                                              "Temp / dauwpunt", "Wind (km/u)", "Neerslagkans"])
        self.table.verticalHeader().setVisible(False)
        self.table.horizontalHeader().setSectionResizeMode(QHeaderView.Stretch)
        self.table.setEditTriggers(QTableWidget.NoEditTriggers)

        lay = QVBoxLayout(self)
        lay.addLayout(top)
        lay.addLayout(row)
        lay.addWidget(QLabel("Weer per uur tussen zonsondergang en zonsopkomst (Open-Meteo):"))
        lay.addWidget(self.table, 1)

    def refresh(self):
        loc = self.settings["location"]
        day = night_start_day(self.day_pick.currentIndex())
        self.night = astro.night_for(loc["lat"], loc["lon"], loc["elevation"], day)
        self._show_night()
        self.night_changed.emit(self.night)
        self.btn.setEnabled(False)
        self.verdict.setText("…")
        run_bg(weather.fetch, loc["lat"], loc["lon"], on_done=self._weather_ok, on_fail=self._weather_fail)

    def _show_night(self):
        n = self.night
        f = self.fields
        f["sunset"].setText(local(n.sunset, "%a %H:%M"))
        f["sunrise"].setText(local(n.sunrise, "%a %H:%M"))
        f["dark"].setText(f"{local(n.dark_start)} – {local(n.dark_end)}" if n.dark_start else "geen (te licht)")
        f["moon"].setText(f"{n.moon_illum:.0f}% verlicht")
        up_at_sunset = n.moon_alt and n.moon_alt[0][1] > 0
        rise = "al op" if up_at_sunset else local(n.moonrise, "%a %H:%M")
        f["moontimes"].setText(f"{rise} / {local(n.moonset, '%a %H:%M')}")
        f["darkhours"].setText(f"{n.moonless_dark_hours:.1f} van {n.dark_hours:.1f} uur")

    def _weather_ok(self, hours):
        self.btn.setEnabled(True)
        n = self.night
        self.hours = [h for h in hours if n.sunset - timedelta(minutes=30) <= h.time <= n.sunrise]
        dark = [h for h in self.hours if n.dark_start and n.dark_start <= h.time <= n.dark_end] or self.hours
        word, text = weather.verdict(dark)
        self.verdict.setText(word)
        color = {"GO": "#4caf50", "Misschien": "#f9a825", "Nee": "#e53935"}.get(word, "#aaa")
        self.verdict.setStyleSheet(f"color: {color}")
        self.verdict_text.setText(text)

        self.table.setRowCount(len(self.hours))
        for r, h in enumerate(self.hours):
            vals = [local(h.time, "%a %H:%M"), str(h.score()), f"{h.cloud:.0f}%", f"{h.low:.0f}%",
                    f"{h.mid:.0f}%", f"{h.high:.0f}%", f"{h.temp:.0f}° / {h.dew:.0f}°",
                    f"{h.wind:.0f} (vlagen {h.gust:.0f})", f"{h.rain:.0f}%"]
            for c, v in enumerate(vals):
                it = QTableWidgetItem(v)
                it.setTextAlignment(Qt.AlignCenter)
                if c == 1:
                    it.setBackground(QBrush(score_color(h.score())))
                if c == 6 and h.dew_margin < 3:
                    it.setToolTip("Minder dan 3° boven het dauwpunt: kans op beslagen optiek")
                    it.setForeground(QBrush(score_color(30)))
                it.setFlags(it.flags() & ~Qt.ItemIsEditable)
                self.table.setItem(r, c, it)

    def _weather_fail(self, msg):
        self.btn.setEnabled(True)
        self.verdict.setText("?")
        self.verdict.setStyleSheet("")
        self.verdict_text.setText(f"Weer ophalen mislukt: {msg}")
