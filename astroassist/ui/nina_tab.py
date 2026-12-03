"""Scherm 'NINA': live status van de apparatuur en de belangrijkste knoppen."""

from __future__ import annotations

from datetime import datetime

from PySide6.QtCore import QTimer
from PySide6.QtGui import QColor
from PySide6.QtWidgets import (QCheckBox, QGridLayout, QHBoxLayout, QLabel, QMessageBox, QPushButton,
                               QVBoxLayout, QWidget)

from ..nina import NinaClient, describe
from .common import card, label as mklabel, page, page_header, run_bg
from . import theme

HELP = ("Open NINA &gt; Plugins &gt; Available, installeer <b>Advanced API</b>, "
        "herstart NINA en zet in Plugins &gt; Installed &gt; Advanced API de schakelaar <i>API enabled</i> aan "
        "(poort 1888). Draait de app op een andere computer dan NINA, vul dan in Instellingen het IP-adres "
        "van de laptop in.")


class NinaTab(QWidget):
    def __init__(self, settings):
        super().__init__()
        self.settings = settings
        self.busy = False

        self.conn = QLabel("Nog niet verbonden")
        self.auto = QCheckBox("Elke 5 s verversen")
        self.auto.setChecked(True)
        self.auto.toggled.connect(lambda on: self.timer.start(5000) if on else self.timer.stop())
        b_ref = QPushButton("Nu verversen")
        b_ref.clicked.connect(self.refresh)
        top, self.sub = page_header("NINA", "Live status via de Advanced API-plugin")
        top.addWidget(self.auto)
        top.addWidget(b_ref)

        self.status_card = card()
        self.grid = QGridLayout(self.status_card)

        actions = card()
        al = QGridLayout(actions)
        buttons = [
            ("Sequence starten", "sequence_start", True), ("Sequence stoppen", "sequence_stop", True),
            ("Guiding starten", "guider_start", False), ("Guiding stoppen", "guider_stop", False),
            ("Montering unparken", "mount_unpark", False), ("Montering parkeren", "mount_park", True),
        ]
        for i, (label, method, confirm) in enumerate(buttons):
            b = QPushButton(label)
            if method == "sequence_start":
                b.setObjectName("primary")
            b.clicked.connect(lambda _=False, m=method, l=label, c=confirm: self._act(m, l, c))
            al.addWidget(b, i // 2, i % 2)

        help_lbl = QLabel(HELP)
        help_lbl.setWordWrap(True)
        self.log = QLabel("")
        self.log.setWordWrap(True)

        lay = page()
        self.setLayout(lay)
        lay.addLayout(top)
        lay.addWidget(self.conn)
        lay.addWidget(self.status_card)
        lay.addWidget(actions)
        lay.addWidget(self.log)
        lay.addStretch()
        help_card = card()
        hl = QVBoxLayout(help_card)
        hl.setContentsMargins(16, 14, 16, 14)
        hl.addWidget(mklabel("EENMALIG INSTELLEN", "section"))
        hl.addWidget(help_lbl)
        lay.addWidget(help_card)

        self.timer = QTimer(self)
        self.timer.timeout.connect(self.refresh)

    def showEvent(self, e):
        super().showEvent(e)
        self.refresh()
        if self.auto.isChecked():
            self.timer.start(5000)

    def hideEvent(self, e):
        super().hideEvent(e)
        self.timer.stop()

    def client(self):
        n = self.settings["nina"]
        return NinaClient(n["host"], n["port"])

    def refresh(self):
        if self.busy:
            return
        self.busy = True
        run_bg(self.client().status, on_done=self._ok, on_fail=self._fail)

    def _clear(self):
        while self.grid.count():
            w = self.grid.takeAt(0).widget()
            if w:
                w.deleteLater()

    def _ok(self, st):
        self.busy = False
        self.conn.setText(f"Verbonden met NINA · bijgewerkt {datetime.now():%H:%M:%S}")
        self.conn.setStyleSheet(f"color: {theme.C['good_text']}")
        self._clear()
        for r, (name, text, ok) in enumerate(describe(st)):
            dot = QLabel("●")
            dot.setStyleSheet(f"color: {theme.C['good'] if ok else theme.C['critical']}")
            self.grid.addWidget(dot, r, 0)
            self.grid.addWidget(QLabel(f"<b>{name}</b>"), r, 1)
            t = QLabel(text)
            t.setWordWrap(True)
            self.grid.addWidget(t, r, 2)
        self.grid.setColumnStretch(2, 1)

    def _fail(self, msg):
        self.busy = False
        self.conn.setText(msg)
        self.conn.setStyleSheet(f"color: {theme.C['warning']}")

    def _act(self, method, label, confirm):
        if confirm and QMessageBox.question(self, "NINA", f"{label}?") != QMessageBox.Yes:
            return
        cli = self.client()
        run_bg(getattr(cli, method),
               on_done=lambda r: (self.log.setText(f"{label}: {r}"), self.refresh()),
               on_fail=lambda m: self.log.setText(f"{label} mislukt: {m}"))
