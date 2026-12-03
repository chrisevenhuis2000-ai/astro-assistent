"""Hoofdvenster van Astro-assistent."""

from __future__ import annotations

import os
import sys

from PySide6.QtCore import QTimer
from PySide6.QtGui import QAction, QKeySequence
from PySide6.QtWidgets import QApplication, QLabel, QMainWindow, QTabWidget

from . import APP_NAME, __version__, updater
from .settings import Settings
from .ui.checklist import ChecklistTab
from .ui.collimation import CollimationTab
from .ui.common import DARK_QSS, RED_QSS
from .ui.nina_tab import NinaTab
from .ui.pipeline_tab import PipelineTab
from .ui.polar import PolarTab
from .ui.settings_tab import SettingsTab
from .ui.targets import TargetsTab
from .ui.tonight import TonightTab


class MainWindow(QMainWindow):
    def __init__(self, settings: Settings):
        super().__init__()
        self.settings = settings
        self.setWindowTitle(f"{APP_NAME} {__version__}")
        self.resize(1200, 800)

        self.tabs = QTabWidget()
        self.tonight = TonightTab(settings)
        self.targets = TargetsTab(settings)
        self.coll = CollimationTab(settings)
        self.polar = PolarTab(settings)
        self.nina = NinaTab(settings)
        self.pipeline = PipelineTab(settings)
        self.checklist = ChecklistTab(settings)
        self.settings_tab = SettingsTab(settings)
        for w, name in [(self.tonight, "Vannacht"), (self.targets, "Doelen"), (self.checklist, "Checklist"),
                        (self.polar, "Pooluitlijning"), (self.coll, "Collimatie"), (self.nina, "NINA"),
                        (self.pipeline, "Pipeline"), (self.settings_tab, "Instellingen && updates")]:
            self.tabs.addTab(w, name)
        self.setCentralWidget(self.tabs)

        self.tonight.night_changed.connect(self.targets.set_night)
        self.settings_tab.changed.connect(self.tonight.refresh)
        self.settings_tab.update_available.connect(self._update_badge)

        self.status = QLabel(f"Versie {__version__}")
        self.statusBar().addPermanentWidget(self.status)

        red = QAction("Nachtmodus (rood)", self, checkable=True)
        red.setShortcut(QKeySequence("Ctrl+R"))
        red.toggled.connect(lambda on: QApplication.instance().setStyleSheet(RED_QSS if on else DARK_QSS))
        self.addAction(red)
        self.statusBar().showMessage("Tip: Ctrl+R schakelt de rode nachtmodus in", 8000)

        QTimer.singleShot(50, self.tonight.refresh)
        if settings["update"]["check_on_start"]:
            QTimer.singleShot(1500, lambda: self.settings_tab.check(silent=True))
        # De launcher valt terug op de vorige versie als deze versie niet goed start.
        QTimer.singleShot(5000, updater.mark_boot_ok)

    def _update_badge(self, version):
        i = self.tabs.indexOf(self.settings_tab)
        self.tabs.setTabText(i, "Instellingen && updates ●")
        self.status.setText(f"Versie {__version__} · update {version} beschikbaar")
        self.statusBar().showMessage(f"Nieuwe versie {version} beschikbaar: zie Instellingen & updates", 15000)


def run(argv=None) -> int:
    app = QApplication(argv or sys.argv)
    app.setApplicationName(APP_NAME)
    app.setStyleSheet(DARK_QSS)
    win = MainWindow(Settings())
    win.show()
    if os.environ.get("ASTROASSIST_SCREENSHOT"):
        def shoot():
            out = os.environ["ASTROASSIST_SCREENSHOT"]
            for i in range(win.tabs.count()):
                win.tabs.setCurrentIndex(i)
                app.processEvents()
                QTimer.singleShot(0, lambda: None)
                win.grab().save(f"{out}_{i}.png")
            app.quit()
        QTimer.singleShot(int(os.environ.get("ASTROASSIST_SCREENSHOT_DELAY", "4000")), shoot)
    return app.exec()


if __name__ == "__main__":
    sys.exit(run())
