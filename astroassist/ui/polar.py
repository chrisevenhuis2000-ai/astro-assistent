"""Scherm 'Pooluitlijning': Polaris-positie voor de poolzoeker van de CEM25P + stappenplan."""

from __future__ import annotations

import math

from PySide6.QtCore import QPointF, QRectF, Qt, QTimer
from PySide6.QtGui import QColor, QFont, QPainter, QPainterPath, QPen
from PySide6.QtWidgets import QCheckBox, QHBoxLayout, QLabel, QSplitter, QTextBrowser, QVBoxLayout, QWidget

from .. import astro
from . import theme
from .common import Kpi, card, page, page_header

GUIDE = """
<h3>Pooluitlijning met de iOptron CEM25P</h3>
<p><b>Vooraf:</b> statief waterpas (libel op de montering), poolhoogteschaal grof op je breedtegraad,
montering ongeveer op het noorden. Op een balkon: zet de pootjes op vaste punten (stickers),
dan hoef je de volgende keer alleen fijn bij te stellen.</p>
<h4>Stap 1 – Grof met de poolzoeker</h4>
<ol>
<li>Zet de montering in de nul-positie (contragewicht omlaag, telescoop naar de pool).</li>
<li>Kijk door de poolzoeker en zet Polaris met de azimut- en poolhoogteknoppen op de plek die
hiernaast getekend staat (op de cirkel, op de aangegeven klokstand).</li>
<li>Controleer de klokstand één keer met je handcontroller (die toont ook de Polaris-positie).
Klopt hij gespiegeld, zet dan het vinkje "omkerend beeld" om; de app onthoudt dat.</li>
</ol>
<h4>Stap 2 – Fijn met NINA (TPPA)</h4>
<ol>
<li>Installeer in NINA de plugin <b>Three Point Polar Alignment</b> (Plugins &gt; Available).</li>
<li>Verbind camera en montering, open het tabblad <i>Imaging</i> &gt; <i>Three Point Polar Alignment</i>.</li>
<li>Belichting 2–4 s, ISO 1600, start. NINA draait drie keer een stukje en meet de fout.</li>
<li>Draai aan de azimut- en hoogteknoppen tot de totale fout onder de <b>1′</b> zit
(op 731 mm met guiding is &lt; 2′ ook prima). Draai de knoppen daarna licht tegen elkaar vast.</li>
</ol>
<h4>Stap 3 – Controleren</h4>
<p>Start PHD2 en kijk naar de Dec-correcties: als die vooral één kant op gaan, is de uitlijning
nog niet goed. Een <i>Guiding Assistant</i>-run in PHD2 geeft de restfout in boogminuten.</p>
"""


class Reticle(QWidget):
    def __init__(self):
        super().__init__()
        self.setMinimumSize(300, 300)
        self.pos: astro.PolarisPosition | None = None
        self.inverted = True

    def set_pos(self, pos, inverted):
        self.pos, self.inverted = pos, inverted
        self.update()

    def paintEvent(self, _):
        p = QPainter(self)
        p.setRenderHint(QPainter.Antialiasing)
        clip = QPainterPath()
        clip.addRoundedRect(QRectF(self.rect()), 12, 12)
        p.setClipPath(clip)
        p.fillRect(self.rect(), theme.q("night"))
        side = min(self.width(), self.height()) - 20
        c = QPointF(self.width() / 2, self.height() / 2)
        R = side / 2
        ring = R * 0.62
        red = theme.q("critical")
        p.setPen(QPen(red, 1.5))
        p.drawEllipse(c, R, R)
        p.drawEllipse(c, ring, ring)
        p.drawLine(QPointF(c.x() - R, c.y()), QPointF(c.x() + R, c.y()))
        p.drawLine(QPointF(c.x(), c.y() - R), QPointF(c.x(), c.y() + R))
        f = QFont()
        f.setPointSize(9)
        p.setFont(f)
        for h in range(1, 13):
            a = math.radians(90 - h * 30)
            q = QPointF(c.x() + math.cos(a) * (ring - 16), c.y() - math.sin(a) * (ring - 16))
            p.drawText(QRectF(q.x() - 10, q.y() - 8, 20, 16), Qt.AlignCenter, str(h))
        if not self.pos:
            return
        clock = self.pos.clock_scope if self.inverted else self.pos.clock_sky
        a = math.radians(90 - clock * 30)
        star = QPointF(c.x() + math.cos(a) * ring, c.y() - math.sin(a) * ring)
        p.setPen(QPen(theme.q("warning"), 2))
        p.setBrush(theme.q("warning"))
        p.drawEllipse(star, 6, 6)
        p.setBrush(Qt.NoBrush)
        p.drawEllipse(star, 12, 12)
        p.setPen(theme.q("warning"))
        p.drawText(QRectF(star.x() + 14, star.y() - 8, 80, 16), Qt.AlignLeft, "Polaris")


class PolarTab(QWidget):
    def __init__(self, settings):
        super().__init__()
        self.settings = settings
        guide = QTextBrowser()
        guide.setHtml(GUIDE)

        self.reticle = Reticle()
        self.inv = QCheckBox("Omkerend beeld (zoals door de poolzoeker)")
        self.inv.setChecked(settings["polar"].get("inverted_view", True))
        self.inv.toggled.connect(self._inv)

        head, _sub = page_header("Pooluitlijning", "iOptron CEM25P · grof met de poolzoeker, fijn met TPPA in NINA")
        head.addWidget(self.inv)

        self.k_clock = Kpi("Polaris in de poolzoeker")
        self.k_ha = Kpi("Uurhoek Polaris")
        self.k_dist = Kpi("Afstand tot de pool")
        kp = QHBoxLayout()
        kp.setSpacing(14)
        for k in (self.k_clock, self.k_ha, self.k_dist):
            kp.addWidget(k)

        ret_card = card()
        rcl = QVBoxLayout(ret_card)
        rcl.setContentsMargins(12, 12, 12, 12)
        rcl.addWidget(self.reticle)

        right = QWidget()
        rl = QVBoxLayout(right)
        rl.setContentsMargins(0, 0, 0, 0)
        rl.setSpacing(14)
        rl.addLayout(kp)
        rl.addWidget(ret_card, 1)

        split = QSplitter()
        split.setHandleWidth(14)
        split.addWidget(guide)
        split.addWidget(right)
        split.setSizes([480, 680])
        lay = page()
        self.setLayout(lay)
        lay.addLayout(head)
        lay.addWidget(split, 1)

        self.timer = QTimer(self)
        self.timer.timeout.connect(self.tick)
        self.timer.start(1000)
        self.tick()

    def _inv(self, on):
        self.settings["polar"]["inverted_view"] = on
        self.settings.save()
        self.tick()

    def tick(self):
        loc = self.settings["location"]
        pos = astro.polaris_position(loc["lat"], loc["lon"])
        inv = self.inv.isChecked()
        clock = pos.clock_scope if inv else pos.clock_sky
        self.reticle.set_pos(pos, inv)
        h = int(pos.hour_angle_h)
        m = int((pos.hour_angle_h - h) * 60)
        self.k_clock.set(f"{astro.clock_str(clock)} uur", "omkerend beeld" if inv else "zoals met het blote oog")
        self.k_ha.set(f"{h:02d}:{m:02d}", f"locatie {loc['lat']:.2f}° N {loc['lon']:.2f}° O")
        self.k_dist.set(f"{pos.distance_deg * 60:.1f}′", "Polaris staat op deze cirkel om de pool")
