"""Scherm 'Collimatie': stappenplan voor de Mak-Newton plus meting van een onscherpe ster."""

from __future__ import annotations

from datetime import datetime
from pathlib import Path

import numpy as np
from PySide6.QtCore import QPointF, QRectF, Qt, QTimer
from PySide6.QtGui import QColor, QImage, QPainter, QPainterPath, QPen, QPixmap
from PySide6.QtWidgets import (QComboBox, QDoubleSpinBox, QFileDialog, QHBoxLayout, QHeaderView, QLabel,
                               QPushButton, QSplitter, QTableWidget, QTableWidgetItem, QTextBrowser,
                               QVBoxLayout, QWidget)

from .. import collimation as col
from ..nina import NinaClient
from . import theme
from .common import Kpi, card, label, page, page_header, run_bg

GUIDE = """
<h3>Collimatie van de Explore Scientific 152 Mak-Newton</h3>
<p>Een Mak-Newton houdt zijn collimatie meestal goed, omdat de vangspiegel vast aan de
correctorlens zit. Bijstellen doe je dus bijna altijd alleen met de <b>hoofdspiegel</b>
(de schroeven achterop). Raak de vangspiegel alleen aan als stap 2 laat zien dat die echt scheef staat.</p>
<ol>
<li><b>Uitkoelen.</b> Zet de telescoop minstens een uur buiten. De dikke corrector koelt traag;
een warme buis geeft onrustige donuts en dan meet je onzin.</li>
<li><b>Grove controle met laser of Cheshire</b> (binnen of in de schemering, telescoop horizontaal).
De laserpunt moet op de middenmarkering van de hoofdspiegel vallen; dat regel je met de vangspiegel.
De teruggekaatste punt moet terug in het gat van de laser vallen; dat regel je met de hoofdspiegel.
Draai telkens een klein stukje en draai de borgschroeven daarna licht vast.</li>
<li><b>Sterrentest</b> (dit scherm). Kies een heldere ster (magnitude 2–3) hoog aan de hemel,
zet hem precies in het <b>midden</b> van het beeld en draai de focus uit tot je een duidelijke
ring met een donker gat ziet, ongeveer een tiende van de beeldhoogte.</li>
<li>Klik <b>Opname via NINA</b> (of <b>Live</b>). De app tekent de buitenrand (groen) en het gat (rood)
en zegt hoe ver het gat uit het midden zit.</li>
<li>Draai <b>een kwartslag aan één schroef</b> van de hoofdspiegel, zet de ster terug in het midden
en meet opnieuw. Noteer in de tabel welke schroef je draaide; de app zegt of het beter of slechter werd.
Slechter? Draai dezelfde schroef de andere kant op.</li>
<li>Klaar als de afwijking onder de 2–3% zit. Controleer daarna een keer scherp gesteld op een ster:
die moet overal in het midden rond zijn.</li>
</ol>
<p><i>Let op:</i> de richting in het beeld hangt af van hoe de camera gedraaid zit. Daarom werkt de app
met meten en vergelijken in plaats van vaste schroefnamen.</p>
"""


def qimage_to_array(img: QImage) -> np.ndarray:
    img = img.convertToFormat(QImage.Format_Grayscale16)
    w, h = img.width(), img.height()
    ptr = img.constBits()
    arr = np.frombuffer(ptr, dtype=np.uint16, count=img.bytesPerLine() * h // 2)
    arr = arr.reshape(h, img.bytesPerLine() // 2)[:, :w]
    return arr.astype(np.float32)


def array_to_qimage(a: np.ndarray) -> QImage:
    lo, hi = np.percentile(a, 1), np.percentile(a, 99.8)
    v = np.clip((a - lo) / max(hi - lo, 1e-6), 0, 1)
    v = (np.sqrt(v) * 255).astype(np.uint8)
    v = np.ascontiguousarray(v)
    img = QImage(v.data, v.shape[1], v.shape[0], v.strides[0], QImage.Format_Grayscale8)
    return img.copy()


class DonutView(QWidget):
    def __init__(self):
        super().__init__()
        self.setMinimumSize(320, 240)
        self.pix: QPixmap | None = None
        self.res: col.DonutResult | None = None

    def set_image(self, pix: QPixmap, res):
        self.pix, self.res = pix, res
        self.update()

    def paintEvent(self, _):
        p = QPainter(self)
        p.setRenderHint(QPainter.Antialiasing)
        clip = QPainterPath()
        clip.addRoundedRect(QRectF(self.rect()), 12, 12)
        p.setClipPath(clip)
        p.fillRect(self.rect(), theme.q("night"))
        if not self.pix:
            p.setPen(theme.q("muted"))
            p.drawText(self.rect(), Qt.AlignCenter, "Nog geen beeld\n\nZet een heldere ster in het midden, draai de focus uit\nen klik op Opname via NINA")
            return
        r = self.res
        # inzoomen op de ster als die gevonden is
        if r and r.outer_r > 0:
            cx, cy = r.outer_xy
            half = r.outer_r * 1.8
            src = QRectF(cx - half, cy - half, 2 * half, 2 * half)
        else:
            src = QRectF(0, 0, self.pix.width(), self.pix.height())
        side = min(self.width(), self.height())
        if r and r.outer_r > 0:
            dst = QRectF((self.width() - side) / 2, (self.height() - side) / 2, side, side)
        else:
            s = min(self.width() / src.width(), self.height() / src.height())
            dst = QRectF((self.width() - src.width() * s) / 2, (self.height() - src.height() * s) / 2,
                         src.width() * s, src.height() * s)
        p.drawPixmap(dst, self.pix, src)
        if not r or r.outer_r <= 0:
            return
        k = dst.width() / src.width()

        def m(x, y):
            return QPointF(dst.left() + (x - src.left()) * k, dst.top() + (y - src.top()) * k)

        p.setRenderHint(QPainter.Antialiasing)
        p.setPen(QPen(theme.q("good"), 2))
        p.drawEllipse(m(*r.outer_xy), r.outer_r * k, r.outer_r * k)
        p.drawLine(m(r.outer_xy[0] - 6, r.outer_xy[1]), m(r.outer_xy[0] + 6, r.outer_xy[1]))
        p.drawLine(m(r.outer_xy[0], r.outer_xy[1] - 6), m(r.outer_xy[0], r.outer_xy[1] + 6))
        if r.ok:
            p.setPen(QPen(theme.q("critical"), 2))
            p.drawEllipse(m(*r.inner_xy), r.inner_r * k, r.inner_r * k)
            p.setPen(QPen(theme.q("warning"), 2))
            p.drawLine(m(*r.outer_xy), m(*r.inner_xy))


class CollimationTab(QWidget):
    NOTES = ["", "Schroef 1 rechtsom", "Schroef 1 linksom", "Schroef 2 rechtsom", "Schroef 2 linksom",
             "Schroef 3 rechtsom", "Schroef 3 linksom", "Vangspiegel", "Alleen ster gecentreerd"]

    def __init__(self, settings):
        super().__init__()
        self.settings = settings
        self.busy = False
        self.history: list[col.DonutResult] = []

        guide = QTextBrowser()
        guide.setHtml(GUIDE)
        guide.setOpenExternalLinks(True)

        self.view = DonutView()
        self.view.setMinimumHeight(300)
        self.result = label("", "muted", wrap=True)

        self.exp = QDoubleSpinBox()
        self.exp.setRange(0.1, 30)
        self.exp.setValue(2.0)
        self.exp.setSuffix(" s belichting")
        b_cap = QPushButton("Opname via NINA")
        b_cap.setObjectName("primary")
        b_cap.clicked.connect(self.capture)
        b_last = QPushButton("Laatste NINA-beeld")
        b_last.clicked.connect(self.last_image)
        b_file = QPushButton("Bestand…")
        b_file.clicked.connect(self.open_file)
        self.b_live = QPushButton("Live")
        self.b_live.setCheckable(True)
        self.b_live.toggled.connect(self._live_toggled)
        self.timer = QTimer(self)
        self.timer.timeout.connect(self.capture)

        head, _sub = page_header("Collimatie", "Meet een onscherpe ster en zie of elke schroefdraai helpt")
        for w in (self.exp, b_file, b_last, self.b_live, b_cap):
            head.addWidget(w)

        self.k_off = Kpi("Afwijking")
        self.k_dir = Kpi("Richting schaduw")
        self.k_trend = Kpi("Laatste draai")
        kp = QHBoxLayout()
        kp.setSpacing(14)
        for k in (self.k_off, self.k_dir, self.k_trend):
            kp.addWidget(k)

        self.table = QTableWidget(0, 5)
        self.table.setHorizontalHeaderLabels(["Tijd", "Afwijking", "Richting", "Wat deed je ervoor?", "Effect"])
        self.table.verticalHeader().setVisible(False)
        self.table.horizontalHeader().setSectionResizeMode(QHeaderView.Stretch)
        self.table.setShowGrid(False)

        view_card = card()
        vl = QVBoxLayout(view_card)
        vl.setContentsMargins(12, 12, 12, 12)
        vl.addWidget(self.view, 1)
        vl.addWidget(self.result)

        right = QWidget()
        rl = QVBoxLayout(right)
        rl.setContentsMargins(0, 0, 0, 0)
        rl.setSpacing(14)
        rl.addLayout(kp)
        rl.addWidget(view_card, 3)
        rl.addWidget(self.table, 1)

        split = QSplitter()
        split.setHandleWidth(14)
        split.addWidget(guide)
        split.addWidget(right)
        split.setSizes([400, 760])
        lay = page()
        self.setLayout(lay)
        lay.addLayout(head)
        lay.addWidget(split, 1)

    # --- bronnen ------------------------------------------------------------------------
    def _client(self):
        n = self.settings["nina"]
        return NinaClient(n["host"], n["port"])

    def capture(self):
        if self.busy:
            return
        self.busy = True
        self.result.setStyleSheet("")
        self.result.setText("Opname loopt…")
        run_bg(self._client().capture_jpg, self.exp.value(), on_done=self._got_bytes, on_fail=self._fail)

    def last_image(self):
        self.busy = True
        run_bg(self._client().latest_image_jpg, on_done=self._got_bytes, on_fail=self._fail)

    def open_file(self):
        path, _ = QFileDialog.getOpenFileName(self, "Beeld met onscherpe ster", "",
                                              "Beelden (*.fits *.fit *.fts *.jpg *.jpeg *.png *.tif *.tiff)")
        if not path:
            return
        try:
            if Path(path).suffix.lower() in (".fits", ".fit", ".fts"):
                arr = col.read_fits(path)
            else:
                img = QImage(path)
                if img.isNull():
                    raise ValueError("Kan dit beeld niet lezen")
                arr = qimage_to_array(img)
        except Exception as exc:  # noqa: BLE001
            self._fail(str(exc))
            return
        self._analyse(arr)

    def _got_bytes(self, data: bytes):
        img = QImage.fromData(data)
        if img.isNull():
            self._fail("NINA stuurde geen leesbaar beeld")
            return
        self._analyse(qimage_to_array(img))

    def _fail(self, msg):
        self.busy = False
        self.result.setText(msg)
        self.result.setStyleSheet(f"color: {theme.C['warning']}")
        if self.b_live.isChecked():
            self.b_live.setChecked(False)

    def _live_toggled(self, on):
        if on:
            self.timer.start(int((self.exp.value() + 2) * 1000))
            self.capture()
        else:
            self.timer.stop()

    # --- analyse ------------------------------------------------------------------------
    def _analyse(self, arr):
        run_bg(col.analyse, arr, on_done=lambda r: self._show(arr, r), on_fail=self._fail)

    def _show(self, arr, r: col.DonutResult):
        self.busy = False
        self.view.set_image(QPixmap.fromImage(array_to_qimage(arr)), r)
        self.result.setStyleSheet("")
        if not r.ok:
            self.result.setText(r.message)
            self.result.setStyleSheet(f"color: {theme.C['warning']}")
            return
        effect = ""
        if self.history:
            prev = self.history[-1].offset_frac
            if r.offset_frac < prev * 0.85:
                effect = "beter"
            elif r.offset_frac > prev * 1.15:
                effect = "slechter"
            else:
                effect = "gelijk"
        self.history.append(r)
        tok = {"Uitstekend": "good", "Goed": "good", "Matig": "warning"}.get(r.quality, "critical")
        self.k_off.set(f"{r.offset_frac * 100:.1f}%", f"{r.quality} · doel onder 2–3%", tok)
        self.k_dir.set(col.direction_word(r.angle_deg).capitalize(),
                       f"klokstand {int(round(r.clock)) or 12} uur in het beeld")
        if effect:
            etok = {"beter": "good", "slechter": "critical"}.get(effect, "warning")
            self.k_trend.set(effect.capitalize(), "vergeleken met de vorige meting", etok)
        else:
            self.k_trend.set("–", "Draai een schroef en meet opnieuw")
        self.result.setText(r.message)
        row = self.table.rowCount()
        self.table.insertRow(row)
        self.table.setItem(row, 0, QTableWidgetItem(datetime.now().strftime("%H:%M:%S")))
        self.table.setItem(row, 1, QTableWidgetItem(f"{r.offset_frac * 100:.1f}%"))
        self.table.setItem(row, 2, QTableWidgetItem(col.direction_word(r.angle_deg)))
        note = QComboBox()
        note.addItems(self.NOTES)
        note.setEditable(True)
        self.table.setCellWidget(row, 3, note)
        it = QTableWidgetItem(effect)
        if effect:
            it.setForeground(theme.q({"beter": "good_text", "slechter": "critical"}.get(effect, "muted")))
        self.table.setItem(row, 4, it)
        self.table.scrollToBottom()
