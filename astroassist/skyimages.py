"""Online hemelbeelden: survey-opnames (CDS hips2fits) en foto's van Wikipedia, met een cache.

Alles wordt één keer gedownload en daarna uit de cache gelezen, zodat het op het balkon ook
zonder internet werkt. De beelden zijn J2000 (ICRS), noord boven en oost links, in een
gnomonische (TAN) projectie; `project()` rekent een hemelpositie om naar een pixel.
"""

from __future__ import annotations

import hashlib
import math
import os
import threading
from dataclasses import dataclass
from pathlib import Path
from urllib.parse import quote, urlencode

import requests

from . import __version__
from .settings import data_dir

UA = f"Nachtwacht/{__version__} (https://github.com/chrisevenhuis2000-ai/astro-assistent)"
HIPS_HOSTS = ("https://alasky.cds.unistra.fr", "https://alaskybis.cds.unistra.fr")

SURVEYS = {
    "dss": ("CDS/P/DSS2/color", "DSS2 kleur",
            "Beeld: Digitized Sky Survey (STScI/NASA, Caltech/Palomar, AAO) via CDS hips2fits"),
    "panstarrs": ("CDS/P/PanSTARRS/DR1/color-z-zg-g", "Pan-STARRS",
                  "Beeld: Pan-STARRS1 (STScI/IfA Hawaii) via CDS hips2fits"),
    "mellinger": ("CDS/P/Mellinger/color", "Mellinger",
                  "Beeld: Axel Mellinger, Milky Way Panorama, via CDS hips2fits"),
}

# Polaris, J2000 (Hipparcos)
POLARIS = (37.9546, 89.2641)


@dataclass
class SkyImage:
    data: bytes
    ra: float          # beeldmidden, graden J2000
    dec: float
    fov: float         # graden langs de breedte
    width: int
    height: int
    credit: str

    @property
    def px_per_deg(self) -> float:
        return self.width / self.fov

    def project(self, ra: float, dec: float) -> tuple[float, float]:
        """Pixel (x, y) van een hemelpositie (graden J2000) in dit beeld."""
        xi, eta = gnomonic(self.ra, self.dec, ra, dec)
        s = self.px_per_deg
        return self.width / 2 - xi * s, self.height / 2 - eta * s


def gnomonic(ra0: float, dec0: float, ra: float, dec: float) -> tuple[float, float]:
    """TAN-projectie rond (ra0, dec0): (xi oost, eta noord) in 'graden' van het vlak."""
    a0, d0, a, d = map(math.radians, (ra0, dec0, ra, dec))
    cosc = math.sin(d0) * math.sin(d) + math.cos(d0) * math.cos(d) * math.cos(a - a0)
    xi = math.cos(d) * math.sin(a - a0) / cosc
    eta = (math.cos(d0) * math.sin(d) - math.sin(d0) * math.cos(d) * math.cos(a - a0)) / cosc
    return math.degrees(xi), math.degrees(eta)


def deproject(ra0: float, dec0: float, xi: float, eta: float) -> tuple[float, float]:
    """Omgekeerde TAN-projectie: vlakcoördinaten (graden, xi oost, eta noord) → ra, dec in graden."""
    a0, d0 = math.radians(ra0), math.radians(dec0)
    x, y = math.radians(xi), math.radians(eta)
    rho = math.hypot(x, y)
    if rho == 0:
        return ra0, dec0
    c = math.atan(rho)
    dec = math.asin(math.cos(c) * math.sin(d0) + y * math.sin(c) * math.cos(d0) / rho)
    ra = a0 + math.atan2(x * math.sin(c), rho * math.cos(d0) * math.cos(c) - y * math.sin(d0) * math.sin(c))
    return math.degrees(ra) % 360, math.degrees(dec)


def cache_dir() -> Path:
    p = data_dir() / "cache" / "sky"
    p.mkdir(parents=True, exist_ok=True)
    return p


def _cached(key: str, fetch) -> bytes:
    f = cache_dir() / (hashlib.sha1(key.encode()).hexdigest() + ".bin")
    if f.exists() and f.stat().st_size > 0:
        return f.read_bytes()
    data = fetch()
    tmp = f.with_suffix(f".{os.getpid()}.{threading.get_ident()}.tmp")
    tmp.write_bytes(data)
    tmp.replace(f)
    return data


def is_cached(key: str) -> bool:
    return (cache_dir() / (hashlib.sha1(key.encode()).hexdigest() + ".bin")).exists()


def hips_url(survey: str, ra: float, dec: float, fov: float, width: int, height: int,
             host: str = HIPS_HOSTS[0]) -> str:
    q = {"hips": SURVEYS[survey][0], "width": width, "height": height, "fov": f"{fov:.4f}",
         "ra": f"{ra:.5f}", "dec": f"{dec:.5f}", "projection": "TAN", "format": "jpg"}
    return f"{host}/hips-image-services/hips2fits?{urlencode(q)}"


def survey_image(survey: str, ra: float, dec: float, fov: float, width: int = 900,
                 height: int = 600, timeout: float = 40) -> SkyImage:
    """Survey-opname rond ra/dec (graden). Valt terug op de tweede CDS-server."""
    key = hips_url(survey, ra, dec, fov, width, height, host="")

    def fetch():
        last = None
        for host in HIPS_HOSTS:
            try:
                r = requests.get(hips_url(survey, ra, dec, fov, width, height, host),
                                 timeout=timeout, headers={"User-Agent": UA})
                if r.ok and r.headers.get("Content-Type", "").startswith("image"):
                    return r.content
                last = f"{r.status_code} {r.text[:200]}"
            except requests.RequestException as exc:
                last = str(exc)
        raise RuntimeError(f"Hemelbeeld ophalen lukte niet ({last}). Is er internet?")

    return SkyImage(_cached(key, fetch), ra, dec, fov, width, height, SURVEYS[survey][2])


# --- Wikipedia ---------------------------------------------------------------------------

WIKI_TITLES = {
    "M65/M66": "Leo Triplet", "NGC 869/884": "Double Cluster", "Sh2-155": "Cave Nebula",
    "NGC 6960": "Veil Nebula", "NGC 6992": "Veil Nebula", "NGC 2264": "Cone Nebula",
    "IC 434": "Horsehead Nebula",
}


def wiki_title(name: str) -> str:
    if name in WIKI_TITLES:
        return WIKI_TITLES[name]
    if name.startswith("M") and name[1:].isdigit():
        return f"Messier {name[1:]}"
    return name


@dataclass
class WikiPhoto:
    data: bytes
    title: str
    file: str
    page_url: str

    @property
    def credit(self) -> str:
        return f"Foto: Wikimedia Commons, {self.file} (zie de bestandspagina voor maker en licentie)"

    @property
    def file_url(self) -> str:
        return f"https://commons.wikimedia.org/wiki/File:{quote(self.file.replace(' ', '_'))}"


def wiki_photo(name: str, size: int = 900, timeout: float = 30) -> WikiPhoto:
    """De hoofdafbeelding van het Wikipedia-artikel over dit object (Engelstalig)."""
    title = wiki_title(name)
    meta_key = f"wiki-meta:{title}:{size}"

    def fetch_meta():
        r = requests.get("https://en.wikipedia.org/w/api.php", timeout=timeout, headers={"User-Agent": UA},
                         params={"action": "query", "titles": title, "prop": "pageimages|info",
                                 "piprop": "thumbnail|name", "pithumbsize": size, "inprop": "url",
                                 "redirects": 1, "format": "json", "formatversion": 2})
        r.raise_for_status()
        page = r.json()["query"]["pages"][0]
        if "thumbnail" not in page:
            raise RuntimeError(f"Geen foto gevonden op Wikipedia voor {title}.")
        return "\n".join([page["thumbnail"]["source"], page.get("pageimage", ""),
                          page.get("fullurl", ""), page.get("title", title)]).encode()

    src, file, url, real_title = _cached(meta_key, fetch_meta).decode().split("\n")

    def fetch_img():
        r = requests.get(src, timeout=timeout, headers={"User-Agent": UA})
        r.raise_for_status()
        return r.content

    return WikiPhoto(_cached(src, fetch_img), real_title, file, url)


def orientation(meta: SkyImage, pole: tuple[float, float], clock: float):
    """((pool-x, pool-y), draaiing in graden met de klok mee, afstand pool–Polaris in beeldpixels)

    Draait het beeld zo dat Polaris vanaf de pool op de gegeven klokstand staat.
    """
    px, py = meta.project(*pole)
    sx, sy = meta.project(*POLARIS)
    ang_img = math.degrees(math.atan2(-(sy - py), sx - px))
    return (px, py), ang_img - (90 - clock * 30), math.hypot(sx - px, sy - py)


# --- Poolgebied ---------------------------------------------------------------------------

def pole_of_date_j2000(when=None) -> tuple[float, float]:
    """Waar de hemelpool van nu ligt in J2000-coördinaten (precessie)."""
    import ephem
    eq = ephem.Equatorial(0, "90", epoch=ephem.Date(when) if when else ephem.now())
    j = ephem.Equatorial(eq, epoch=ephem.J2000)
    return math.degrees(j.ra), math.degrees(j.dec)


def polar_scope_image(timeout: float = 40) -> SkyImage:
    """DSS-opname rond Polaris, groot genoeg voor het hele poolzoekerbeeld."""
    return survey_image("dss", *POLARIS, fov=4.4, width=900, height=900, timeout=timeout)


def pole_finder_image(timeout: float = 40) -> SkyImage:
    """Brede opname rond Polaris met Grote Beer en Cassiopeia erin."""
    return survey_image("mellinger", *POLARIS, fov=110, width=900, height=900, timeout=timeout)


# Heldere sterren rond de pool (J2000, graden) voor de zoekkaart, ook zonder internet.
STARS = {
    "Polaris": (37.95, 89.26, 2.0), "Kochab": (222.68, 74.16, 2.1), "Pherkad": (230.18, 71.83, 3.0),
    "ζ UMi": (236.01, 77.79, 4.3), "ε UMi": (251.49, 82.04, 4.2), "δ UMi": (263.05, 86.59, 4.4),
    "η UMi": (244.38, 75.76, 5.0),
    "Dubhe": (165.93, 61.75, 1.8), "Merak": (165.46, 56.38, 2.4), "Phecda": (178.46, 53.69, 2.4),
    "Megrez": (183.86, 57.03, 3.3), "Alioth": (193.51, 55.96, 1.8), "Mizar": (200.98, 54.93, 2.2),
    "Alkaid": (206.89, 49.31, 1.9),
    "Caph": (2.29, 59.15, 2.3), "Schedar": (10.13, 56.54, 2.2), "γ Cas": (14.18, 60.72, 2.2),
    "Ruchbah": (21.45, 60.24, 2.7), "Segin": (28.60, 63.67, 3.4),
    "Alderamin": (319.64, 62.59, 2.5), "Errai": (354.84, 77.63, 3.2),
    "Capella": (79.17, 45.99, 0.1), "Vega": (279.23, 38.78, 0.0), "Deneb": (310.36, 45.28, 1.3),
}
LINES = [
    ("Polaris", "δ UMi"), ("δ UMi", "ε UMi"), ("ε UMi", "ζ UMi"), ("ζ UMi", "η UMi"),
    ("η UMi", "Pherkad"), ("Pherkad", "Kochab"), ("Kochab", "ζ UMi"),
    ("Dubhe", "Merak"), ("Merak", "Phecda"), ("Phecda", "Megrez"), ("Megrez", "Dubhe"),
    ("Megrez", "Alioth"), ("Alioth", "Mizar"), ("Mizar", "Alkaid"),
    ("Caph", "Schedar"), ("Schedar", "γ Cas"), ("γ Cas", "Ruchbah"), ("Ruchbah", "Segin"),
]
POINTERS = ("Merak", "Dubhe")  # verleng Merak → Dubhe ongeveer 5× naar Polaris
CONSTELLATIONS = {"Grote Beer": "Megrez", "Cassiopeia": "γ Cas", "Kleine Beer": "Pherkad", "Cepheus": "Alderamin"}
