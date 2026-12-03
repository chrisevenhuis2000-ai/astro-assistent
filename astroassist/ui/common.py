"""Gedeelde hulpmiddelen voor de schermen: achtergrondtaken, tijden, stijl."""

from __future__ import annotations

import traceback
from datetime import datetime

from PySide6.QtCore import QObject, QRunnable, QThreadPool, QTimer, Signal
from PySide6.QtGui import QColor
from PySide6.QtWidgets import QFrame, QLabel

_alive: set = set()


class _Signals(QObject):
    done = Signal(object)
    failed = Signal(str)
    progress = Signal(int, int)


class _Task(QRunnable):
    def __init__(self, fn, args, kwargs, with_progress):
        super().__init__()
        self.fn, self.args, self.kwargs = fn, args, kwargs
        self.sig = _Signals()
        self.with_progress = with_progress
        self.setAutoDelete(False)  # Python beheert de levensduur

    def run(self):
        try:
            if self.with_progress:
                self.kwargs["progress"] = lambda a, b: self.sig.progress.emit(a, b)
            res = self.fn(*self.args, **self.kwargs)
        except Exception as exc:  # noqa: BLE001 - foutmelding naar het scherm
            msg = str(exc) or exc.__class__.__name__
            if not isinstance(exc, (OSError, ValueError)) and "Error" not in type(exc).__name__[-5:]:
                traceback.print_exc()
            self.sig.failed.emit(msg)
        else:
            self.sig.done.emit(res)


def run_bg(fn, *args, on_done=None, on_fail=None, on_progress=None, **kwargs):
    """Draai fn(*args) in de achtergrond; callbacks komen terug op de UI-thread."""
    t = _Task(fn, args, kwargs, on_progress is not None)
    if on_done:
        t.sig.done.connect(on_done)
    if on_fail:
        t.sig.failed.connect(on_fail)
    if on_progress:
        t.sig.progress.connect(on_progress)
    # pas loslaten nadat het resultaat op de UI-thread is afgeleverd
    # (met vertraging, zodat de werkthread zijn run() eerst helemaal afmaakt)
    t.sig.done.connect(lambda *_: QTimer.singleShot(2000, lambda: _alive.discard(t)))
    t.sig.failed.connect(lambda *_: QTimer.singleShot(2000, lambda: _alive.discard(t)))
    _alive.add(t)
    QThreadPool.globalInstance().start(t)
    return t


def local(dt: datetime | None, fmt: str = "%H:%M") -> str:
    if dt is None:
        return "–"
    d = dt.astimezone()
    if "%a" in fmt:
        fmt = fmt.replace("%a", ["ma", "di", "wo", "do", "vr", "za", "zo"][d.weekday()])
    return d.strftime(fmt)


def score_color(score: float) -> QColor:
    if score >= 70:
        return QColor("#2e7d32")
    if score >= 40:
        return QColor("#f9a825")
    return QColor("#c62828")


def heading(text: str) -> QLabel:
    lab = QLabel(text)
    lab.setObjectName("heading")
    return lab


def card() -> QFrame:
    f = QFrame()
    f.setObjectName("card")
    return f


# Rood-vriendelijk donker thema: houdt je ogen donker-geadapteerd buiten.
DARK_QSS = """
QWidget { background: #14161a; color: #e6e6e6; font-size: 10.5pt; }
QTabWidget::pane { border: 1px solid #2a2e35; }
QTabBar::tab { background: #1c1f24; padding: 8px 14px; border: 1px solid #2a2e35; }
QTabBar::tab:selected { background: #2a2e35; color: #ffffff; }
QPushButton { background: #2a2e35; border: 1px solid #3a3f47; padding: 6px 12px; border-radius: 4px; }
QPushButton:hover { background: #343943; }
QPushButton:disabled { color: #777; }
QPushButton#primary { background: #8e2b2b; border-color: #a33; }
QLineEdit, QSpinBox, QDoubleSpinBox, QComboBox, QPlainTextEdit, QTextBrowser, QTableWidget, QListWidget {
  background: #1c1f24; border: 1px solid #2a2e35; selection-background-color: #5a2a2a; }
QHeaderView::section { background: #22252b; padding: 4px; border: none; }
QLabel#heading { font-size: 14pt; font-weight: bold; padding: 4px 0; }
QLabel#big { font-size: 22pt; font-weight: bold; }
QFrame#card { background: #1a1d22; border: 1px solid #2a2e35; border-radius: 6px; }
QProgressBar { border: 1px solid #3a3f47; text-align: center; }
QProgressBar::chunk { background: #8e2b2b; }
"""

RED_QSS = DARK_QSS.replace("#e6e6e6", "#ff5555").replace("#ffffff", "#ff7777").replace("#2e7d32", "#aa2222")
