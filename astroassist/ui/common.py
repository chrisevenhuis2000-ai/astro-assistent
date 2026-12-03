"""Gedeelde hulpmiddelen voor de schermen: achtergrondtaken, tijden, stijl."""

from __future__ import annotations

import traceback
from datetime import datetime

from PySide6.QtCore import QObject, QRunnable, QThreadPool, QTimer, Signal
from PySide6.QtGui import QColor
from PySide6.QtWidgets import QFrame, QHBoxLayout, QLabel, QVBoxLayout

from . import theme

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
    return theme.q(theme.status(score)[0])


def heading(text: str) -> QLabel:
    lab = QLabel(text)
    lab.setObjectName("heading")
    return lab


def label(text: str, name: str, wrap: bool = False) -> QLabel:
    lab = QLabel(text)
    lab.setObjectName(name)
    lab.setWordWrap(wrap)
    return lab


def card(padding: int = 16) -> QFrame:
    f = QFrame()
    f.setObjectName("card")
    f.setContentsMargins(0, 0, 0, 0)
    f.setProperty("pad", padding)
    return f


def page_header(title: str, subtitle: str = "") -> tuple[QHBoxLayout, QLabel]:
    """Paginakop: grote titel, grijze ondertitel; rechts ruimte voor knoppen."""
    row = QHBoxLayout()
    col = QVBoxLayout()
    col.setSpacing(2)
    col.addWidget(label(title, "title"))
    sub = label(subtitle, "subtitle")
    col.addWidget(sub)
    row.addLayout(col)
    row.addStretch()
    return row, sub


class Kpi(QFrame):
    """Kaartje met een kerncijfer: LABEL / waarde / toelichting, plus een gekleurde stip."""

    def __init__(self, title: str):
        super().__init__()
        self.setObjectName("card")
        lay = QVBoxLayout(self)
        lay.setContentsMargins(16, 14, 16, 14)
        lay.setSpacing(4)
        top = QHBoxLayout()
        self.dot = QLabel("●")
        self.dot.setVisible(False)
        top.addWidget(label(title.upper(), "kpilabel"))
        top.addStretch()
        top.addWidget(self.dot)
        lay.addLayout(top)
        self.value = label("–", "kpi")
        self.sub = label("", "kpisub", wrap=True)
        lay.addWidget(self.value)
        lay.addWidget(self.sub)
        lay.addStretch()

    def set(self, value: str, sub: str = "", status_token: str | None = None):
        self.value.setText(value)
        self.sub.setText(sub)
        self.dot.setVisible(bool(status_token))
        if status_token:
            self.dot.setStyleSheet(f"color: {theme.C[status_token]}; font-size: 12pt;")


def page(margins: int = 24) -> QVBoxLayout:
    lay = QVBoxLayout()
    lay.setContentsMargins(margins, margins - 4, margins, margins - 8)
    lay.setSpacing(14)
    return lay
