"""Scherm 'Checklist': opbouw en afbouw, afvinken per avond."""

from __future__ import annotations

from datetime import datetime, timedelta

from PySide6.QtCore import Qt
from PySide6.QtWidgets import (QHBoxLayout, QLabel, QPushButton, QTreeWidget, QTreeWidgetItem,
                               QVBoxLayout, QWidget)

from .common import label, page, page_header

ITEMS = {
    "Overdag": [
        "Accu's van de 6D geladen (of dummy-accu op netstroom)",
        "Laptop geladen, NINA en PHD2 bijgewerkt",
        "Genoeg vrije schijfruimte (> 30 GB)",
        "Weer en doel gekozen in de app",
    ],
    "Opbouw": [
        "Statief op de vaste punten, waterpas",
        "Montering op en contragewicht erop",
        "Telescoop erop en in balans (RA en Dec)",
        "Telescoop buiten laten uitkoelen (minstens 1 uur)",
        "Dauwband om de corrector, aangesloten",
        "Kabels vastgezet, ruimte voor de meridian flip",
        "Camera: RAW, handmatig, beeldstabilisatie en lange-sluitertijd-ruisonderdrukking UIT",
    ],
    "Uitlijnen": [
        "Pooluitlijning grof (poolzoeker) en fijn (TPPA < 2′)",
        "Collimatie gecontroleerd met een onscherpe ster",
        "Scherpgesteld (Bahtinov-masker of NINA-autofocus)",
        "PHD2 gekalibreerd en guiding loopt (RMS < 1\")",
    ],
    "Sequence": [
        "Doel ingevuld in NINA (via het tabblad Doelen)",
        "ISO en belichting goed, dithering aan",
        "Meridian flip aan in NINA",
        "Einde: montering parkeren + run_pipeline.bat",
        "Proefopname bekeken (histogram niet tegen links)",
    ],
    "Afbouw / ochtend": [
        "Flats gemaakt met dezelfde focus en camerastand",
        "Darks bij dezelfde temperatuur (eventueel overdag in de koelkast niet nodig: bibliotheek)",
        "Telescoop afgedekt binnen laten opwarmen (voorkomt condens)",
        "Resultaat in de mail gecontroleerd",
    ],
}


def night_key() -> str:
    now = datetime.now()
    d = now if now.hour >= 12 else now - timedelta(days=1)
    return d.strftime("%Y-%m-%d")


class ChecklistTab(QWidget):
    def __init__(self, settings):
        super().__init__()
        self.settings = settings
        self.key = night_key()
        self.tree = QTreeWidget()
        self.tree.setHeaderHidden(True)
        self.progress = QLabel()
        b_reset = QPushButton("Alles uitvinken")
        b_reset.clicked.connect(self.reset)
        top, _sub = page_header("Checklist", f"Voor de nacht van {self.key} · wordt per nacht bewaard")
        self.progress.setObjectName("pill")
        top.addWidget(self.progress)
        top.addWidget(b_reset)
        lay = page()
        self.setLayout(lay)
        lay.addLayout(top)
        lay.addWidget(self.tree, 1)
        self._build()
        self.tree.itemChanged.connect(self._changed)

    def _state(self) -> dict:
        store = self.settings["checklist"]
        # alleen de laatste 10 nachten bewaren
        for k in sorted(store)[:-10]:
            store.pop(k, None)
        return store.setdefault(self.key, {})

    def _build(self):
        st = self._state()
        self.tree.blockSignals(True)
        self.tree.clear()
        for group, items in ITEMS.items():
            g = QTreeWidgetItem([group])
            f = g.font(0)
            f.setBold(True)
            g.setFont(0, f)
            for text in items:
                it = QTreeWidgetItem([text])
                it.setFlags(it.flags() | Qt.ItemIsUserCheckable)
                it.setCheckState(0, Qt.Checked if st.get(text) else Qt.Unchecked)
                g.addChild(it)
            self.tree.addTopLevelItem(g)
            g.setExpanded(True)
        self.tree.blockSignals(False)
        self._count()

    def _changed(self, item, _col):
        if item.parent() is None:
            return
        self._state()[item.text(0)] = item.checkState(0) == Qt.Checked
        self.settings.save()
        self._count()

    def _count(self):
        st = self._state()
        total = sum(len(v) for v in ITEMS.values())
        done = sum(1 for items in ITEMS.values() for t in items if st.get(t))
        self.progress.setText(f"{done} van {total} klaar")

    def reset(self):
        self.settings["checklist"][self.key] = {}
        self.settings.save()
        self._build()
