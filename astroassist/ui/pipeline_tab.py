"""Scherm 'Pipeline': de bestaande astro-pipeline starten, volgen en het resultaat bekijken."""

from __future__ import annotations

import re
import sys
from pathlib import Path

from PySide6.QtCore import QProcess, QProcessEnvironment, Qt, QUrl
from PySide6.QtGui import QDesktopServices, QPixmap
from PySide6.QtWidgets import (QCheckBox, QFileDialog, QHBoxLayout, QLabel, QLineEdit, QPlainTextEdit,
                               QPushButton, QSplitter, QVBoxLayout, QWidget)

from .common import card, page, page_header


def read_work_dir(pipeline_folder: Path) -> Path | None:
    """work_dir uit config.yaml halen zonder YAML-bibliotheek."""
    cfg = pipeline_folder / "config.yaml"
    try:
        for line in cfg.read_text(encoding="utf-8").splitlines():
            m = re.match(r'\s*work_dir\s*:\s*["\']?([^"\'#]+)', line)
            if m:
                return Path(m.group(1).strip())
    except OSError:
        return None
    return None


def latest_result(work_dir: Path) -> Path | None:
    if not work_dir or not work_dir.exists():
        return None
    jpgs = [p for p in work_dir.rglob("*.jpg") if "logs" not in p.parts]
    return max(jpgs, key=lambda p: p.stat().st_mtime, default=None)


class PipelineTab(QWidget):
    def __init__(self, settings):
        super().__init__()
        self.settings = settings
        self.proc: QProcess | None = None
        cfg = settings["pipeline"]

        self.folder = QLineEdit(cfg.get("folder", ""))
        self.folder.setPlaceholderText("Map van astro-pipeline (waar config.yaml staat)")
        b_pick = QPushButton("Kies…")
        b_pick.clicked.connect(self._pick)
        row1 = QHBoxLayout()
        row1.addWidget(QLabel("Pipeline-map:"))
        row1.addWidget(self.folder, 1)
        row1.addWidget(b_pick)

        self.no_mail = QCheckBox("Geen e-mail sturen")
        self.b_run = QPushButton("Pipeline nu draaien")
        self.b_run.setObjectName("primary")
        self.b_run.clicked.connect(lambda: self._start("run"))
        b_sort = QPushButton("Alleen sorteren")
        b_sort.clicked.connect(lambda: self._start("sort"))
        b_mail = QPushButton("Testmail")
        b_mail.clicked.connect(lambda: self._start("test-email"))
        self.b_stop = QPushButton("Stoppen")
        self.b_stop.setEnabled(False)
        self.b_stop.clicked.connect(self._stop)
        b_open = QPushButton("Resultatenmap openen")
        b_open.clicked.connect(self._open_results)
        row2 = QHBoxLayout()
        for w in (self.b_run, b_sort, b_mail, self.b_stop, self.no_mail):
            row2.addWidget(w)
        row2.addStretch()
        row2.addWidget(b_open)

        self.out = QPlainTextEdit()
        self.out.setReadOnly(True)
        self.out.setMaximumBlockCount(5000)
        self.out.setObjectName("log")
        self.preview = QLabel("Nog geen resultaat gevonden")
        self.preview.setAlignment(Qt.AlignCenter)
        self.preview.setMinimumWidth(260)
        self.preview_caption = QLabel()
        self.preview_caption.setAlignment(Qt.AlignCenter)
        pv = QWidget()
        pl = QVBoxLayout(pv)
        pl.addWidget(self.preview, 1)
        pl.addWidget(self.preview_caption)

        split = QSplitter()
        split.addWidget(self.out)
        split.addWidget(pv)
        split.setSizes([600, 340])

        lay = page()
        self.setLayout(lay)
        head, _sub = page_header("Pipeline", "Sorteren, kalibreren, stacken en mailen met Siril")
        lay.addLayout(head)
        lay.addLayout(row1)
        lay.addLayout(row2)
        lay.addWidget(split, 1)

    def showEvent(self, e):
        super().showEvent(e)
        self._show_latest()

    def _save_folder(self):
        self.settings["pipeline"]["folder"] = self.folder.text().strip()
        self.settings.save()

    def _pick(self):
        d = QFileDialog.getExistingDirectory(self, "Map van astro-pipeline", self.folder.text())
        if d:
            self.folder.setText(d)
            self._save_folder()
            self._show_latest()

    def _python(self) -> str:
        p = self.settings["pipeline"].get("python")
        if p:
            return p
        if getattr(sys, "frozen", False):
            return "python" if sys.platform == "win32" else "python3"
        return sys.executable

    def _start(self, cmd: str):
        folder = Path(self.folder.text().strip())
        if not (folder / "astro_pipeline").exists():
            self.out.appendPlainText("⚠ In deze map staat geen astro_pipeline. Kies de juiste map.")
            return
        self._save_folder()
        args = ["-m", "astro_pipeline", cmd, "--config", "config.yaml"]
        if cmd == "run" and self.no_mail.isChecked():
            args.append("--geen-email")
        self.proc = QProcess(self)
        self.proc.setWorkingDirectory(str(folder))
        env = QProcessEnvironment.systemEnvironment()
        env.insert("PYTHONUNBUFFERED", "1")
        env.insert("PYTHONIOENCODING", "utf-8")
        self.proc.setProcessEnvironment(env)
        self.proc.setProcessChannelMode(QProcess.MergedChannels)
        self.proc.readyReadStandardOutput.connect(self._read)
        self.proc.finished.connect(self._done)
        self.proc.errorOccurred.connect(lambda e: self.out.appendPlainText(f"⚠ Starten mislukt: {e}"))
        self.out.appendPlainText(f"▶ {self._python()} {' '.join(args)}")
        self.proc.start(self._python(), args)
        self.b_run.setEnabled(False)
        self.b_stop.setEnabled(True)

    def _read(self):
        data = bytes(self.proc.readAllStandardOutput()).decode("utf-8", "replace")
        self.out.insertPlainText(data)
        self.out.ensureCursorVisible()

    def _done(self, code, _status):
        self.out.appendPlainText(f"■ Klaar (code {code})")
        self.b_run.setEnabled(True)
        self.b_stop.setEnabled(False)
        self._show_latest()

    def _stop(self):
        if self.proc:
            self.proc.kill()

    def _work_dir(self):
        wd = self.settings["pipeline"].get("work_dir")
        if wd:
            return Path(wd)
        return read_work_dir(Path(self.folder.text().strip())) if self.folder.text().strip() else None

    def _open_results(self):
        wd = self._work_dir()
        if wd and wd.exists():
            QDesktopServices.openUrl(QUrl.fromLocalFile(str(wd)))

    def _show_latest(self):
        res = latest_result(self._work_dir())
        if not res:
            return
        pix = QPixmap(str(res))
        if pix.isNull():
            return
        self.preview.setPixmap(pix.scaled(420, 420, Qt.KeepAspectRatio, Qt.SmoothTransformation))
        self.preview_caption.setText(res.name)
