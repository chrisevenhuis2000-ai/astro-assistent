"""Collimatie meten met een onscherpe ster ("donut").

Bij een goed gecollimeerde telescoop zit de schaduw van de vangspiegel precies in het
midden van de lichte schijf. We meten het midden van de buitenrand en van het gat en
geven de verschuiving terug, als fractie van de straal en als klokrichting in het beeld.
"""

from __future__ import annotations

import math
from dataclasses import dataclass
from pathlib import Path

import numpy as np


# --- Beelden inlezen --------------------------------------------------------------------

def read_fits(path: str | Path) -> np.ndarray:
    """Eenvoudige FITS-lezer (eerste HDU, 2D of 3D). Genoeg voor NINA-bestanden."""
    with open(path, "rb") as f:
        header = {}
        while True:
            block = f.read(2880)
            if len(block) < 2880:
                raise ValueError("Geen geldig FITS-bestand")
            end = False
            for i in range(0, 2880, 80):
                card = block[i:i + 80].decode("ascii", "replace")
                key = card[:8].strip()
                if key == "END":
                    end = True
                    break
                if card[8:10] == "= ":
                    val = card[10:].split("/")[0].strip().strip("'").strip()
                    header[key] = val
            if end:
                break
        bitpix = int(header["BITPIX"])
        naxis = int(header["NAXIS"])
        dims = [int(header[f"NAXIS{i}"]) for i in range(1, naxis + 1)]
        dtype = {8: ">u1", 16: ">i2", 32: ">i4", -32: ">f4", -64: ">f8"}[bitpix]
        count = int(np.prod(dims))
        data = np.frombuffer(f.read(count * abs(bitpix) // 8), dtype=dtype, count=count)
    data = data.astype(np.float32) * float(header.get("BSCALE", 1)) + float(header.get("BZERO", 0))
    data = data.reshape(list(reversed(dims)))
    if data.ndim == 3:  # kleurkanalen: optellen
        data = data.sum(axis=0)
    bayer = header.get("BAYERPAT", "").strip()
    if bayer and data.ndim == 2:
        data = bin2(data)  # Bayer-mozaïek wegmiddelen
    return data


def bin2(a: np.ndarray) -> np.ndarray:
    h, w = a.shape[0] // 2 * 2, a.shape[1] // 2 * 2
    a = a[:h, :w]
    return a.reshape(h // 2, 2, w // 2, 2).sum(axis=(1, 3))


def rgb_to_gray(arr: np.ndarray) -> np.ndarray:
    if arr.ndim == 3:
        return arr[..., :3].astype(np.float32).mean(axis=2)
    return arr.astype(np.float32)


# --- Analyse ----------------------------------------------------------------------------

@dataclass
class DonutResult:
    ok: bool
    message: str
    outer_xy: tuple[float, float] = (0, 0)
    outer_r: float = 0
    inner_xy: tuple[float, float] = (0, 0)
    inner_r: float = 0
    offset_px: float = 0
    offset_frac: float = 0  # verschuiving gedeeld door buitenstraal
    angle_deg: float = 0  # richting van de schaduw in het beeld, 0 = rechts, 90 = omhoog
    scale: float = 1.0  # factor van analysebeeld terug naar origineel

    @property
    def clock(self) -> float:
        return ((90 - self.angle_deg) / 30) % 12

    @property
    def quality(self) -> str:
        if self.offset_frac < 0.02:
            return "Uitstekend"
        if self.offset_frac < 0.05:
            return "Goed"
        if self.offset_frac < 0.10:
            return "Matig"
        return "Slecht"


def _box_blur(a: np.ndarray, r: int) -> np.ndarray:
    if r < 1:
        return a
    k = 2 * r + 1
    p = np.pad(a, r, mode="edge")
    c = p.cumsum(0)
    c = np.vstack([np.zeros((1, c.shape[1])), c])
    a = (c[k:] - c[:-k]) / k
    c = a.cumsum(1)
    c = np.hstack([np.zeros((c.shape[0], 1)), c])
    return (c[:, k:] - c[:, :-k]) / k


def _fill_from_border(free: np.ndarray) -> np.ndarray:
    """Pixels in `free` die via andere vrije pixels de rand raken (simpele flood fill)."""
    reach = np.zeros_like(free)
    reach[0, :] = free[0, :]
    reach[-1, :] = free[-1, :]
    reach[:, 0] = free[:, 0]
    reach[:, -1] = free[:, -1]
    for _ in range(max(free.shape) * 2):
        grown = reach.copy()
        grown[1:, :] |= reach[:-1, :]
        grown[:-1, :] |= reach[1:, :]
        grown[:, 1:] |= reach[:, :-1]
        grown[:, :-1] |= reach[:, 1:]
        grown &= free
        if np.array_equal(grown, reach):
            break
        reach = grown
    return reach


def _largest_component(mask: np.ndarray, seed: tuple[int, int]) -> np.ndarray:
    """Het aaneengesloten deel van `mask` dat `seed` bevat (of het dichtstbij)."""
    if not mask[seed]:
        ys, xs = np.nonzero(mask)
        if len(ys) == 0:
            return mask
        i = np.argmin((ys - seed[0]) ** 2 + (xs - seed[1]) ** 2)
        seed = (ys[i], xs[i])
    comp = np.zeros_like(mask)
    comp[seed] = True
    for _ in range(max(mask.shape) * 2):
        grown = comp.copy()
        grown[1:, :] |= comp[:-1, :]
        grown[:-1, :] |= comp[1:, :]
        grown[:, 1:] |= comp[:, :-1]
        grown[:, :-1] |= comp[:, 1:]
        grown &= mask
        if np.array_equal(grown, comp):
            break
        comp = grown
    return comp


def analyse(img: np.ndarray, max_size: int = 900) -> DonutResult:
    a = rgb_to_gray(img)
    scale = 1.0
    while max(a.shape) > max_size:
        a = bin2(a)
        scale *= 2
    if a.size == 0:
        return DonutResult(False, "Leeg beeld")

    bg = float(np.median(a))
    noise = float(np.median(np.abs(a - bg))) * 1.4826 + 1e-6
    sm = _box_blur(a, 2)
    peak = float(sm.max())
    if (peak - bg) < 8 * noise:
        return DonutResult(False, "Geen duidelijke ster gevonden. Kies een heldere ster en belicht langer.")

    # Ruwe positie: helderste gebied na stevig vervagen (vult het gat in de donut op).
    big = _box_blur(a, max(4, min(a.shape) // 40))
    cy, cx = np.unravel_index(int(np.argmax(big)), big.shape)

    thr = bg + 0.25 * (peak - bg)
    mask = sm > thr
    ring = _largest_component(mask, (cy, cx))
    ys, xs = np.nonzero(ring)
    if len(ys) < 50:
        return DonutResult(False, "Ster te klein. Draai de focus verder uit tot je een duidelijke ring ziet.")

    y0, y1, x0, x1 = ys.min(), ys.max(), xs.min(), xs.max()
    pad = 3
    y0, x0 = max(0, y0 - pad), max(0, x0 - pad)
    y1, x1 = min(a.shape[0] - 1, y1 + pad), min(a.shape[1] - 1, x1 + pad)
    if y0 == 0 or x0 == 0 or y1 == a.shape[0] - 1 or x1 == a.shape[1] - 1:
        return DonutResult(False, "De ster raakt de rand van het beeld. Zet hem in het midden.")

    r = ring[y0:y1 + 1, x0:x1 + 1]
    outside = _fill_from_border(~r)
    hole = (~r) & (~outside)
    filled = r | hole

    def centroid(m):
        yy, xx = np.nonzero(m)
        return float(xx.mean()) + x0, float(yy.mean()) + y0, len(yy)

    ox, oy, oa = centroid(filled)
    outer_r = math.sqrt(oa / math.pi)
    if hole.sum() < 10:
        return DonutResult(False, "Geen schaduw van de vangspiegel te zien. Draai de focus verder uit.",
                           outer_xy=(ox * scale, oy * scale), outer_r=outer_r * scale, scale=scale)
    ix, iy, ia = centroid(hole)
    inner_r = math.sqrt(ia / math.pi)
    dx, dy = ix - ox, iy - oy
    off = math.hypot(dx, dy)
    angle = math.degrees(math.atan2(-dy, dx))  # y-as omlaag in beelden
    frac = off / outer_r
    res = DonutResult(True, "", (ox * scale, oy * scale), outer_r * scale, (ix * scale, iy * scale),
                      inner_r * scale, off * scale, frac, angle, scale)
    res.message = advice(res)
    return res


def direction_word(angle_deg: float) -> str:
    names = ["rechts", "rechtsboven", "boven", "linksboven", "links", "linksonder", "onder", "rechtsonder"]
    return names[int(((angle_deg % 360) + 22.5) // 45) % 8]


def advice(r: DonutResult) -> str:
    if r.offset_frac < 0.02:
        return "De schaduw zit in het midden. Niets aan doen."
    return (f"De schaduw zit {r.offset_frac * 100:.1f}% van de straal naar {direction_word(r.angle_deg)} "
            f"verschoven (klokstand {int(round(r.clock)) or 12} uur in het beeld). "
            "Draai een kwartslag aan één collimatieschroef van de hoofdspiegel, centreer de ster en meet "
            "opnieuw. De app onthoudt welke schroef het beter maakte.")


def make_test_donut(w=600, h=400, cx=300, cy=200, r_out=60, r_in=22, dx=6, dy=-3, noise=3.0,
                    seed=1) -> np.ndarray:
    """Synthetische onscherpe ster om de analyse te testen."""
    yy, xx = np.mgrid[0:h, 0:w]
    rng = np.random.default_rng(seed)
    outer = (xx - cx) ** 2 + (yy - cy) ** 2 <= r_out ** 2
    inner = (xx - cx - dx) ** 2 + (yy - cy - dy) ** 2 <= r_in ** 2
    img = 100 + 800.0 * (outer & ~inner) + rng.normal(0, noise, (h, w))
    return img.astype(np.float32)
