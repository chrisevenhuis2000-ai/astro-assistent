"""Scherm 'Instellingen & updates'."""

from __future__ import annotations

import os
import sys

from PySide6.QtCore import Qt, QUrl, Signal
from PySide6.QtGui import QDesktopServices
from PySide6.QtWidgets import (QDoubleSpinBox, QFormLayout, QGroupBox, QHBoxLayout, QLabel, QLineEdit,
                               QMessageBox, QPlainTextEdit, QProgressBar, QPushButton, QSpinBox,
                               QTextBrowser, QVBoxLayout, QWidget, QCheckBox, QScrollArea)

from .. import __version__, updater
from .common import page, page_header, run_bg


def _dspin(lo, hi, val, dec=4, suffix=""):
    s = QDoubleSpinBox()
    s.setRange(lo, hi)
    s.setDecimals(dec)
    s.setValue(val)
    s.setSuffix(suffix)
    return s


class SettingsTab(QWidget):
    changed = Signal()
    update_available = Signal(str)

    def __init__(self, settings):
        super().__init__()
        self.settings = settings
        self.release: updater.ReleaseInfo | None = None
        s = settings.data

        # --- locatie & optiek
        loc = QGroupBox("Locatie")
        lf = QFormLayout(loc)
        self.name = QLineEdit(s["location"]["name"])
        self.lat = _dspin(-90, 90, s["location"]["lat"], suffix="° N")
        self.lon = _dspin(-180, 180, s["location"]["lon"], suffix="° O")
        self.elev = QSpinBox()
        self.elev.setRange(-100, 5000)
        self.elev.setValue(int(s["location"]["elevation"]))
        self.elev.setSuffix(" m")
        lf.addRow("Naam", self.name)
        lf.addRow("Breedtegraad", self.lat)
        lf.addRow("Lengtegraad", self.lon)
        lf.addRow("Hoogte", self.elev)

        hz = QGroupBox("Balkonhorizon")
        hl = QVBoxLayout(hz)
        hz_help = QLabel("Per regel: azimut (0 = noord, 90 = oost) en minimale hoogte in graden. "
                         "Bijvoorbeeld '200 35' als het dak van de buren in het zuidwesten tot 35° komt.")
        hz_help.setWordWrap(True)
        hz_help.setObjectName("muted")
        hl.addWidget(hz_help)
        self.horizon = QPlainTextEdit("\n".join(f"{a:g} {h:g}" for a, h in s["horizon"]))
        self.horizon.setMaximumHeight(120)
        hl.addWidget(self.horizon)

        opt = QGroupBox("Telescoop en camera")
        of = QFormLayout(opt)
        o = s["optics"]
        self.fl = _dspin(50, 5000, o["focal_length_mm"], 0, " mm")
        self.ap = _dspin(20, 1000, o["aperture_mm"], 0, " mm")
        self.sw = _dspin(1, 100, o["sensor_w_mm"], 1, " mm")
        self.sh = _dspin(1, 100, o["sensor_h_mm"], 1, " mm")
        self.px = _dspin(0.5, 20, o["pixel_um"], 2, " µm")
        of.addRow("Brandpuntsafstand", self.fl)
        of.addRow("Opening", self.ap)
        of.addRow("Sensor breedte", self.sw)
        of.addRow("Sensor hoogte", self.sh)
        of.addRow("Pixelgrootte", self.px)

        nina = QGroupBox("NINA (Advanced API)")
        nf = QFormLayout(nina)
        self.host = QLineEdit(s["nina"]["host"])
        self.port = QSpinBox()
        self.port.setRange(1, 65535)
        self.port.setValue(int(s["nina"]["port"]))
        nf.addRow("Computer", self.host)
        nf.addRow("Poort", self.port)

        b_save = QPushButton("Opslaan")
        b_save.setObjectName("primary")
        b_save.clicked.connect(self.save)

        left = QVBoxLayout()
        left.addWidget(loc)
        left.addWidget(hz)
        left.addWidget(opt)
        left.addWidget(nina)
        left.addWidget(b_save, 0, Qt.AlignLeft)
        left.addStretch()

        # --- updates
        up = QGroupBox("Updates")
        ul = QVBoxLayout(up)
        lv = os.environ.get("ASTROASSIST_LAUNCHER_VERSION", "–")
        src = "update" if "versions" in os.environ.get("ASTROASSIST_PAYLOAD", "") else "installer"
        self.ver = QLabel(f"Je gebruikt versie <b>{__version__}</b> (uit {src}, launcher {lv}).")
        self.repo = QLineEdit(s["update"]["repo"])
        self.auto = QCheckBox("Bij het opstarten controleren")
        self.auto.setChecked(s["update"]["check_on_start"])
        self.b_check = QPushButton("Zoek naar update")
        self.b_check.clicked.connect(lambda: self.check(silent=False))
        self.b_install = QPushButton("Installeren")
        self.b_install.setObjectName("primary")
        self.b_install.setEnabled(False)
        self.b_install.clicked.connect(self.install)
        self.b_restart = QPushButton("Nu herstarten")
        self.b_restart.setVisible(False)
        self.b_restart.clicked.connect(restart_app)
        self.b_back = QPushButton("Vorige versie")
        self.b_back.clicked.connect(self.rollback)
        self.bar = QProgressBar()
        self.bar.setVisible(False)
        self.state = QLabel("")
        self.state.setWordWrap(True)
        self.notes = QTextBrowser()
        self.notes.setOpenExternalLinks(True)

        rr = QHBoxLayout()
        rr.addWidget(QLabel("GitHub-repo:"))
        rr.addWidget(self.repo, 1)
        br = QHBoxLayout()
        for b in (self.b_check, self.b_install, self.b_restart):
            br.addWidget(b)
        br.addStretch()
        br.addWidget(self.b_back)
        ul.addWidget(self.ver)
        ul.addLayout(rr)
        ul.addWidget(self.auto)
        ul.addLayout(br)
        ul.addWidget(self.bar)
        ul.addWidget(self.state)
        ul.addWidget(QLabel("Wat is er nieuw:"))
        ul.addWidget(self.notes, 1)

        left_w = QWidget()
        left_w.setLayout(left)
        left.setContentsMargins(0, 0, 8, 0)
        scroll = QScrollArea()
        scroll.setWidgetResizable(True)
        scroll.setFrameShape(QScrollArea.NoFrame)
        scroll.setWidget(left_w)
        cols = QHBoxLayout()
        cols.setSpacing(18)
        cols.addWidget(scroll, 1)
        cols.addWidget(up, 1)
        lay = page()
        self.setLayout(lay)
        head, _sub = page_header("Instellingen & updates", "Locatie, balkonhorizon, apparatuur en nieuwe versies")
        lay.addLayout(head)
        lay.addLayout(cols, 1)

    # --- instellingen -------------------------------------------------------------------
    def save(self):
        s = self.settings.data
        s["location"].update(name=self.name.text(), lat=self.lat.value(), lon=self.lon.value(),
                             elevation=self.elev.value())
        pts = []
        for line in self.horizon.toPlainText().splitlines():
            parts = line.replace(",", " ").split()
            if len(parts) >= 2:
                try:
                    pts.append([float(parts[0]) % 360, max(0.0, min(90.0, float(parts[1])))])
                except ValueError:
                    pass
        s["horizon"] = pts or [[0, 0]]
        s["optics"].update(focal_length_mm=self.fl.value(), aperture_mm=self.ap.value(),
                           sensor_w_mm=self.sw.value(), sensor_h_mm=self.sh.value(), pixel_um=self.px.value())
        s["nina"].update(host=self.host.text().strip() or "localhost", port=self.port.value())
        s["update"].update(repo=self.repo.text().strip(), check_on_start=self.auto.isChecked())
        self.settings.save()
        self.changed.emit()
        self.state.setText("Instellingen opgeslagen.")

    # --- updates ------------------------------------------------------------------------
    def check(self, silent=True):
        repo = self.repo.text().strip()
        if not repo:
            return
        self.b_check.setEnabled(False)
        self.state.setText("Zoeken naar een nieuwe versie…")
        run_bg(updater.check, repo, on_done=lambda r: self._checked(r, silent),
               on_fail=lambda m: self._check_fail(m, silent))

    def _checked(self, rel, silent):
        self.b_check.setEnabled(True)
        if not rel:
            self.state.setText("Nog geen app-update gepubliceerd.")
            return
        self.notes.setMarkdown(f"## Versie {rel.version}\n\n{rel.notes}\n\n[Releasepagina]({rel.page_url})")
        if updater.is_newer(rel.version, __version__):
            self.release = rel
            self.b_install.setEnabled(True)
            self.state.setText(f"Versie {rel.version} is beschikbaar ({rel.size / 1024:.0f} kB).")
            self.update_available.emit(rel.version)
        else:
            self.state.setText(f"Je hebt de nieuwste versie ({__version__}).")

    def _check_fail(self, msg, silent):
        self.b_check.setEnabled(True)
        self.state.setText(("" if silent else "⚠ ") + msg)

    def install(self):
        if not self.release:
            return
        self.b_install.setEnabled(False)
        self.bar.setVisible(True)
        self.bar.setValue(0)
        rel = self.release

        def job(progress):
            path = updater.download(rel, progress)
            return updater.install(path, rel.version)

        run_bg(job, on_progress=self._progress, on_done=self._installed, on_fail=self._install_fail)

    def _progress(self, done, total):
        self.bar.setMaximum(max(total, 1))
        self.bar.setValue(done)

    def _installed(self, version):
        self.bar.setVisible(False)
        self.state.setText(f"Versie {version} staat klaar. Herstart de app om hem te gebruiken.")
        self.b_restart.setVisible(True)
        if QMessageBox.question(self, "Update geïnstalleerd",
                                f"Versie {version} is geïnstalleerd. Nu herstarten?") == QMessageBox.Yes:
            restart_app()

    def _install_fail(self, msg):
        self.bar.setVisible(False)
        self.b_install.setEnabled(True)
        self.state.setText(f"⚠ Update mislukt: {msg}")

    def rollback(self):
        if QMessageBox.question(self, "Terug", "Terug naar de vorige versie en herstarten?") != QMessageBox.Yes:
            return
        updater.rollback()
        restart_app()


def restart_app():
    from PySide6.QtCore import QProcess
    from PySide6.QtWidgets import QApplication
    if getattr(sys, "frozen", False):
        QProcess.startDetached(sys.executable, sys.argv[1:])
    else:
        launcher = os.environ.get("ASTROASSIST_LAUNCHER_SCRIPT") or sys.argv[0]
        QProcess.startDetached(sys.executable, [launcher] + sys.argv[1:])
    QApplication.quit()
