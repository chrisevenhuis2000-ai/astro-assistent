"""Ontwerp-tokens: alle kleuren op één plek, voor de gewone donkere stijl en de rode nachtmodus.

Schermen en grafieken lezen hun kleuren uit `C` (nooit hard gecodeerd), zodat de rode
nachtmodus alles in één keer omzet.
"""

from __future__ import annotations

from PySide6.QtGui import QColor, QFont, QFontDatabase

# Donker "deep space": rustig, weinig licht, hoog contrast voor tekst.
DARK = {
    "page": "#080b16",
    "sidebar": "#0b1020",
    "surface": "#10172b",
    "surface2": "#161f38",
    "surface3": "#1e2846",
    "border": "#212b4a",
    "ink": "#e8ecf4",
    "muted": "#8b93a7",
    "faint": "#5b6377",
    "accent": "#ffc46b",  # amber (ogen van de uil)
    "accent2": "#f29a3a",
    "accent_soft": "#2e2817",
    "grid": "#20283a",
    "axis": "#3a4357",
    # status (vast; altijd met tekst/icoon erbij)
    "good": "#0aac23",
    "good_text": "#53c556",
    "warning": "#fbb315",
    "serious": "#f18a59",
    "critical": "#dc3c3d",
    # grafieken
    "series1": "#338ced",  # doel / bewolking laag
    "series2": "#9887ef",  # bewolking midden
    "series3": "#00a888",  # bewolking hoog
    "horizon": "#e76624",
    "moon": "#c9cfdb",
    "night": "#070a10",
    "twilight": "#1a2236",
    "flip": "#fbb315",
}

# Rode nachtmodus: alles in rood/zwart, zodat je ogen donker-geadapteerd blijven.
RED = {k: v for k, v in DARK.items()}
RED.update({
    "page": "#000000", "sidebar": "#040000", "surface": "#0a0000", "surface2": "#120202",
    "surface3": "#1a0404", "border": "#2a0808", "ink": "#ff4a4a", "muted": "#b02a2a",
    "faint": "#6e1a1a", "accent": "#ff3b3b", "accent2": "#d62a2a", "accent_soft": "#2a0606",
    "grid": "#1e0505", "axis": "#3a0b0b", "good": "#c01f1f", "good_text": "#ff5c5c",
    "warning": "#e03a2a", "serious": "#c82a2a", "critical": "#ff2020", "series1": "#ff4040",
    "series2": "#b02020", "series3": "#701010", "horizon": "#ff7a5a", "moon": "#a03030",
    "night": "#000000", "twilight": "#0c0000", "flip": "#ff6040",
})

C: dict = dict(DARK)
mode = "dark"


def set_mode(m: str) -> None:
    global mode
    mode = m
    C.clear()
    C.update(RED if m == "red" else DARK)


def q(name: str, alpha: int | None = None) -> QColor:
    c = QColor(C[name])
    if alpha is not None:
        c.setAlpha(alpha)
    return c


def status(score: float) -> tuple[str, str]:
    """(kleurtoken, woord) voor een score 0..100."""
    if score >= 70:
        return "good", "Helder"
    if score >= 40:
        return "warning", "Matig"
    return "critical", "Bewolkt"


def app_font() -> QFont:
    families = set(QFontDatabase.families())
    for fam in ("Segoe UI Variable Text", "Segoe UI", "Inter", "Noto Sans", "Cantarell", "DejaVu Sans"):
        if fam in families:
            f = QFont(fam)
            f.setPointSizeF(10)
            return f
    return QFont()


def qss() -> str:
    c = C
    return f"""
* {{ outline: none; }}
QWidget {{ background: {c['page']}; color: {c['ink']}; font-size: 10pt; }}
QLabel {{ background: transparent; }}
QToolTip {{ background: {c['surface3']}; color: {c['ink']}; border: 1px solid {c['border']}; padding: 6px; }}

/* zijbalk */
QFrame#sidebar {{ background: {c['sidebar']}; border-right: 1px solid {c['border']}; }}
QFrame#sidebar QWidget {{ background: transparent; }}
QLabel#brand {{ font-size: 14pt; font-weight: 600; font-family: Georgia, 'Young Serif', serif; color: {c['ink']}; padding: 2px 4px; }}
QLabel#brandsub {{ color: {c['muted']}; font-size: 8.5pt; padding: 0 4px; }}
QListWidget#nav {{ border: none; background: transparent; font-size: 10.5pt; }}
QListWidget#nav::item {{ padding: 9px 12px; margin: 2px 0; border-radius: 8px; color: {c['muted']}; }}
QListWidget#nav::item:hover {{ background: {c['surface']}; color: {c['ink']}; }}
QListWidget#nav::item:selected {{ background: {c['accent_soft']}; color: {c['ink']}; }}
QLabel#pill {{ background: {c['accent_soft']}; color: {c['accent']}; border-radius: 10px; padding: 3px 10px;
  font-size: 8.5pt; font-weight: 600; }}
QLabel#version {{ color: {c['faint']}; font-size: 8.5pt; }}

/* paginakop */
QLabel#title {{ font-size: 18pt; font-weight: 600; color: {c['ink']}; }}
QLabel#subtitle {{ color: {c['muted']}; font-size: 9.5pt; }}
QLabel#heading {{ font-size: 12pt; font-weight: 600; padding: 2px 0; }}
QLabel#section {{ color: {c['muted']}; font-size: 8.5pt; font-weight: 600; letter-spacing: 1px; }}
QLabel#big {{ font-size: 24pt; font-weight: 600; }}
QLabel#kpi {{ font-size: 16pt; font-weight: 600; color: {c['ink']}; }}
QLabel#kpilabel {{ color: {c['muted']}; font-size: 8.5pt; font-weight: 600; letter-spacing: 1px; }}
QLabel#kpisub {{ color: {c['muted']}; font-size: 9pt; }}
QLabel#muted {{ color: {c['muted']}; }}

/* kaarten */
QFrame#card {{ background: {c['surface']}; border: 1px solid {c['border']}; border-radius: 14px; }}
QFrame#card QWidget {{ background: transparent; }}
QGroupBox {{ background: {c['surface']}; border: 1px solid {c['border']}; border-radius: 14px;
  margin-top: 26px; padding: 14px 12px 10px 12px; }}
QGroupBox::title {{ subcontrol-origin: margin; left: 4px; top: 4px; color: {c['muted']};
  font-weight: 600; font-size: 9pt; }}
QGroupBox QWidget {{ background: transparent; }}
QSplitter::handle {{ background: transparent; }}
QScrollArea {{ background: transparent; border: none; }}
QScrollArea > QWidget > QWidget {{ background: transparent; }}

/* knoppen */
QPushButton {{ background: {c['surface2']}; color: {c['ink']}; border: 1px solid {c['border']};
  padding: 7px 14px; border-radius: 9px; font-weight: 500; }}
QPushButton:hover {{ background: {c['surface3']}; }}
QPushButton:pressed {{ background: {c['border']}; }}
QPushButton:disabled {{ color: {c['faint']}; background: {c['surface']}; }}
QPushButton:checked {{ background: {c['accent_soft']}; border-color: {c['accent']}; color: {c['ink']}; }}
QPushButton#primary {{ background: {c['accent']}; border: 1px solid {c['accent']}; color: #0b0b14; font-weight: 600; }}
QPushButton#primary:hover {{ background: {c['accent2']}; border-color: {c['accent2']}; }}
QPushButton#primary:disabled {{ background: {c['surface2']}; border-color: {c['border']}; color: {c['faint']}; }}
QPushButton#ghost {{ background: transparent; border: none; color: {c['muted']}; text-align: left; padding: 6px 8px; }}
QPushButton#ghost:hover {{ color: {c['ink']}; }}

/* invoer */
QLineEdit, QSpinBox, QDoubleSpinBox, QComboBox, QPlainTextEdit {{ background: {c['surface2']};
  border: 1px solid {c['border']}; border-radius: 8px; padding: 5px 8px; selection-background-color: {c['accent_soft']}; }}
QLineEdit:focus, QSpinBox:focus, QDoubleSpinBox:focus, QComboBox:focus, QPlainTextEdit:focus {{ border-color: {c['accent']}; }}
QComboBox::drop-down {{ border: none; width: 22px; }}
QComboBox QAbstractItemView {{ background: {c['surface2']}; border: 1px solid {c['border']}; selection-background-color: {c['accent_soft']}; }}
QSpinBox::up-button, QSpinBox::down-button, QDoubleSpinBox::up-button, QDoubleSpinBox::down-button {{ width: 0; border: none; }}
QCheckBox {{ spacing: 8px; background: transparent; }}
QCheckBox::indicator {{ width: 16px; height: 16px; border-radius: 5px; border: 1px solid {c['axis']}; background: {c['surface2']}; }}
QCheckBox::indicator:checked {{ background: {c['accent']}; border-color: {c['accent']}; }}

/* tabellen en lijsten */
QTableWidget, QTreeWidget, QTextBrowser {{ background: {c['surface']}; border: 1px solid {c['border']};
  border-radius: 12px; gridline-color: transparent; alternate-background-color: {c['surface2']};
  selection-background-color: {c['accent_soft']}; selection-color: {c['ink']}; }}
QTableWidget::item, QTreeWidget::item {{ padding: 5px 6px; border: none; }}
QTreeWidget::indicator {{ width: 16px; height: 16px; border-radius: 5px; border: 1px solid {c['axis']}; background: {c['surface2']}; }}
QTreeWidget::indicator:checked {{ background: {c['good']}; border-color: {c['good']}; }}
QHeaderView {{ background: transparent; }}
QHeaderView::section {{ background: {c['surface']}; color: {c['muted']}; border: none;
  border-bottom: 1px solid {c['border']}; padding: 8px 6px; font-weight: 600; font-size: 8.5pt; }}
QTableCornerButton::section {{ background: {c['surface']}; border: none; }}
QTextBrowser {{ padding: 10px; }}
QPlainTextEdit#log {{ font-family: Consolas, "DejaVu Sans Mono", monospace; font-size: 9pt; background: {c['surface']}; border-radius: 12px; }}

QScrollBar:vertical {{ background: transparent; width: 10px; margin: 4px 2px; }}
QScrollBar::handle:vertical {{ background: {c['surface3']}; border-radius: 3px; min-height: 30px; }}
QScrollBar:horizontal {{ background: transparent; height: 10px; margin: 2px 4px; }}
QScrollBar::handle:horizontal {{ background: {c['surface3']}; border-radius: 3px; min-width: 30px; }}
QScrollBar::add-line, QScrollBar::sub-line {{ width: 0; height: 0; }}
QScrollBar::add-page, QScrollBar::sub-page {{ background: transparent; }}

QProgressBar {{ background: {c['surface2']}; border: none; border-radius: 4px; height: 8px; text-align: center; color: transparent; }}
QProgressBar::chunk {{ background: {c['accent']}; border-radius: 4px; }}
QStatusBar {{ background: {c['sidebar']}; color: {c['muted']}; border-top: 1px solid {c['border']}; }}
QStatusBar QLabel {{ color: {c['muted']}; }}
QMessageBox {{ background: {c['surface']}; }}
"""


def apply(app) -> None:
    """Stijl, lettertype en paletkleuren (o.a. links) op de hele app zetten."""
    from PySide6.QtGui import QPalette
    app.setStyleSheet(qss())
    pal = app.palette()
    pal.setColor(QPalette.Link, q("accent"))
    pal.setColor(QPalette.LinkVisited, q("accent"))
    pal.setColor(QPalette.Window, q("page"))
    pal.setColor(QPalette.Base, q("surface"))
    pal.setColor(QPalette.Text, q("ink"))
    pal.setColor(QPalette.WindowText, q("ink"))
    pal.setColor(QPalette.Highlight, q("accent_soft"))
    pal.setColor(QPalette.HighlightedText, q("ink"))
    app.setPalette(pal)
