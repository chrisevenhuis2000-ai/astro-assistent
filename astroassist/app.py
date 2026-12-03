"""Hoofdvenster van Astro-assistent: zijbalk met navigatie, pagina's rechts."""

from __future__ import annotations

import os
import sys

from PySide6.QtCore import QSize, QTimer
from PySide6.QtGui import QAction, QKeySequence
from PySide6.QtWidgets import (QApplication, QFrame, QHBoxLayout, QLabel, QListWidget, QListWidgetItem,
                               QMainWindow, QPushButton, QStackedWidget, QVBoxLayout, QWidget)

from . import APP_NAME, __version__, updater
from .settings import Settings
from .ui import theme
from .ui.checklist import ChecklistTab
from .ui.collimation import CollimationTab
from .ui.nina_tab import NinaTab
from .ui.pipeline_tab import PipelineTab
from .ui.polar import PolarTab
from .ui.settings_tab import SettingsTab
from .ui.targets import TargetsTab
from .ui.tonight import TonightTab

PAGES = [
    ("☾", "Vannacht"), ("✦", "Doelen"), ("✓", "Checklist"), ("✧", "Pooluitlijning"),
    ("◎", "Collimatie"), ("◉", "NINA"), ("▶", "Pipeline"), ("⚙", "Instellingen"),
]


class MainWindow(QMainWindow):
    def __init__(self, settings: Settings):
        super().__init__()
        self.settings = settings
        self.setWindowTitle(f"{APP_NAME} {__version__}")
        self.resize(1320, 860)
        self.setMinimumSize(1000, 680)

        self.tonight = TonightTab(settings)
        self.targets = TargetsTab(settings)
        self.checklist = ChecklistTab(settings)
        self.polar = PolarTab(settings)
        self.coll = CollimationTab(settings)
        self.nina = NinaTab(settings)
        self.pipeline = PipelineTab(settings)
        self.settings_tab = SettingsTab(settings)
        self.pages = [self.tonight, self.targets, self.checklist, self.polar, self.coll, self.nina,
                      self.pipeline, self.settings_tab]

        self.stack = QStackedWidget()
        for w in self.pages:
            self.stack.addWidget(w)

        # --- zijbalk
        side = QFrame()
        side.setObjectName("sidebar")
        side.setFixedWidth(224)
        sl = QVBoxLayout(side)
        sl.setContentsMargins(14, 20, 14, 14)
        sl.setSpacing(4)
        brand = QLabel("✦  Astro-assistent")
        brand.setObjectName("brand")
        sub = QLabel("ES 152 Mak-Newt · 6D · CEM25P")
        sub.setObjectName("brandsub")
        sl.addWidget(brand)
        sl.addWidget(sub)
        sl.addSpacing(18)
        self.nav = QListWidget()
        self.nav.setObjectName("nav")
        self.nav.setIconSize(QSize(18, 18))
        for icon, name in PAGES:
            it = QListWidgetItem(f"{icon}   {name}")
            it.setSizeHint(QSize(180, 40))
            self.nav.addItem(it)
        self.nav.currentRowChanged.connect(self.stack.setCurrentIndex)
        sl.addWidget(self.nav, 1)

        self.update_pill = QLabel("")
        self.update_pill.setObjectName("pill")
        self.update_pill.setVisible(False)
        sl.addWidget(self.update_pill)
        self.red_btn = QPushButton("●  Rode nachtmodus")
        self.red_btn.setObjectName("ghost")
        self.red_btn.setCheckable(True)
        self.red_btn.setToolTip("Ctrl+R · alles in rood, zodat je ogen aan het donker gewend blijven")
        self.red_btn.toggled.connect(self.set_red)
        sl.addWidget(self.red_btn)
        ver = QLabel(f"Versie {__version__}")
        ver.setObjectName("version")
        sl.addWidget(ver)

        root = QWidget()
        rl = QHBoxLayout(root)
        rl.setContentsMargins(0, 0, 0, 0)
        rl.setSpacing(0)
        rl.addWidget(side)
        rl.addWidget(self.stack, 1)
        self.setCentralWidget(root)
        self.statusBar().hide()

        self.tonight.night_changed.connect(self.targets.set_night)
        self.settings_tab.changed.connect(self.tonight.refresh)
        self.settings_tab.update_available.connect(self._update_badge)

        red = QAction(self)
        red.setShortcut(QKeySequence("Ctrl+R"))
        red.triggered.connect(self.red_btn.toggle)
        self.addAction(red)

        self.nav.setCurrentRow(0)
        QTimer.singleShot(50, self.tonight.refresh)
        if settings["update"]["check_on_start"]:
            QTimer.singleShot(1500, lambda: self.settings_tab.check(silent=True))
        # De launcher valt terug op de vorige versie als deze versie niet goed start.
        QTimer.singleShot(5000, updater.mark_boot_ok)

    def set_red(self, on: bool):
        theme.set_mode("red" if on else "dark")
        theme.apply(QApplication.instance())
        # opnieuw tekenen met de nieuwe kleuren (zonder opnieuw weer op te halen)
        if self.tonight.night:
            self.tonight._show_night()
            if self.tonight.hours:
                self.tonight._weather_ok(self.tonight.hours)
            self.targets.set_night(self.tonight.night)
        for w in self.findChildren(QWidget):
            w.update()

    def _update_badge(self, version):
        self.update_pill.setText(f"Update {version} beschikbaar")
        self.update_pill.setVisible(True)
        self.nav.item(len(PAGES) - 1).setText(f"⚙   Instellingen  •")


def run(argv=None) -> int:
    app = QApplication(argv or sys.argv)
    app.setApplicationName(APP_NAME)
    app.setFont(theme.app_font())
    theme.apply(app)
    win = MainWindow(Settings())
    win.show()
    if os.environ.get("ASTROASSIST_SCREENSHOT"):
        def shoot():
            out = os.environ["ASTROASSIST_SCREENSHOT"]
            for i in range(win.stack.count()):
                win.nav.setCurrentRow(i)
                app.processEvents()
                win.grab().save(f"{out}_{i}.png")
            app.quit()
        QTimer.singleShot(int(os.environ.get("ASTROASSIST_SCREENSHOT_DELAY", "4000")), shoot)
    return app.exec()


if __name__ == "__main__":
    sys.exit(run())
