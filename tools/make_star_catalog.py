"""Maak de sterrencatalogus voor de plate solver van Nightgazer (nachtwacht-solve).

Bron: de Big Sky Catalog van Steve Berardi, versie 0.4.1 (MIT-licentie),
    https://github.com/steveberardi/bigsky/releases/download/v0.4.1/bigsky.0.4.1.stars.csv.gz
    SHA-256 1bb1b7bdff5ccb4c9e2e77191933a0917ae2852239c5592eaec64c62ac5860b0
2 557 501 sterren uit Hipparcos, Tycho-1 en Tycho-2 (ESA 1997; Høg e.a. 2000), posities J2000
(ICRS) op epoche J2000.0, eigenbeweging in mas/jaar (μα·cos δ, μδ), V-magnitude.

Gebruik:

    curl -L -o /tmp/bigsky/bigsky.0.4.1.stars.csv.gz <URL hierboven>
    python3 tools/make_star_catalog.py /tmp/bigsky/bigsky.0.4.1.stars.csv.gz sterren.ngsc
    # klein uittreksel als testbestand (een paar velden, grove cellen):
    python3 tools/make_star_catalog.py BRON.csv.gz uittreksel.ngsc --bands 60 \\
        --cones "83.8,-5.4,2.5;192.9,27.1,2.5;0,89.9,2.5" --max-mag 11.5

Het resultaat is deterministisch: dezelfde bron en opties geven bit voor bit hetzelfde bestand.

Bestandsformaat (little endian), zie ook rust/crates/nachtwacht-solve/src/catfile.rs:

    kop, 64 bytes:
        8  magic b"NGSTARS1"
        u32 versie (1)
        u32 aantal declinatiebanden B (even hoog: 180/B graden)
        u32 aantal cellen C
        u32 aantal sterren N
        f32 epoche van de posities (2000.0)
        i16 helderste, i16 zwakste magnitude (honderdsten)
        rest nullen
    u32 × (B + 1)  eerste cel van elke band (band b heeft cellen first[b] .. first[b+1])
    u32 × (C + 1)  eerste ster van elke cel
    N × 10 bytes, per cel van helder naar zwak:
        u16 RA binnen de cel (deel van de celbreedte × 65536)
        u16 Dec binnen de band (deel van de bandhoogte × 65536)
        i16 magnitude (honderdsten)
        i16 μα·cos δ, i16 μδ (mas/jaar, afgekapt op ±32767)

Band b loopt van −90 + b·h tot −90 + (b+1)·h graden (h = 180/B) en heeft
max(1, ceil(360·cos(midden)/h)) cellen, elk 360/n graden breed vanaf RA 0.
"""
import argparse, csv, gzip, hashlib, math, struct, sys

SOURCE_SHA256 = "1bb1b7bdff5ccb4c9e2e77191933a0917ae2852239c5592eaec64c62ac5860b0"
MAGIC = b"NGSTARS1"


def cells_in_band(b, bands):
    h = 180.0 / bands
    mid = -90.0 + (b + 0.5) * h
    return max(1, math.ceil(360.0 * math.cos(math.radians(mid)) / h - 1e-9))


def in_cones(ra, dec, cones):
    if not cones:
        return True
    a, d = math.radians(ra), math.radians(dec)
    for (ra0, dec0, r) in cones:
        a0, d0 = math.radians(ra0), math.radians(dec0)
        c = math.sin(d) * math.sin(d0) + math.cos(d) * math.cos(d0) * math.cos(a - a0)
        if c >= math.cos(math.radians(r)):
            return True
    return False


def clamp16(v):
    return max(-32767, min(32767, int(round(v))))


def main():
    p = argparse.ArgumentParser()
    p.add_argument("source")
    p.add_argument("out")
    p.add_argument("--bands", type=int, default=180)
    p.add_argument("--max-mag", type=float, default=99.0)
    p.add_argument("--cones", default="", help="ra,dec,straal;... (graden): alleen deze velden")
    p.add_argument("--no-check", action="store_true", help="checksum van de bron niet eisen")
    a = p.parse_args()

    h = hashlib.sha256()
    with open(a.source, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    if h.hexdigest() != SOURCE_SHA256 and not a.no_check:
        sys.exit(f"onverwachte SHA-256 van de bron: {h.hexdigest()}")

    cones = []
    for c in filter(None, a.cones.split(";")):
        ra, dec, r = (float(x) for x in c.split(","))
        cones.append((ra, dec, r))

    bands = a.bands
    bh = 180.0 / bands
    first = [0]
    for b in range(bands):
        first.append(first[-1] + cells_in_band(b, bands))
    ncell = first[-1]
    per_cell = [[] for _ in range(ncell)]

    def num(s):
        return float(s) if s not in ("", None) else 0.0

    with gzip.open(a.source, "rt", encoding="utf-8", newline="") as f:
        r = csv.DictReader(f)
        for row in r:
            mag = float(row["magnitude"])
            if mag > a.max_mag:
                continue
            ra = float(row["ra_degrees_j2000"]) % 360.0
            dec = max(-90.0, min(90.0, float(row["dec_degrees_j2000"])))
            if not in_cones(ra, dec, cones):
                continue
            b = min(bands - 1, int((dec + 90.0) / bh))
            n = first[b + 1] - first[b]
            w = 360.0 / n
            c = min(n - 1, int(ra / w))
            fra = min(65535, int(round((ra - c * w) / w * 65536.0)))
            fdec = min(65535, int(round((dec - (-90.0 + b * bh)) / bh * 65536.0)))
            per_cell[first[b] + c].append(
                (clamp16(mag * 100.0), fra, fdec,
                 clamp16(num(row["ra_mas_per_year"])), clamp16(num(row["dec_mas_per_year"]))))

    start = [0]
    body = bytearray()
    lo, hi = 32767, -32767
    for cell in per_cell:
        cell.sort()
        for (m, fra, fdec, pa, pd) in cell:
            body += struct.pack("<HHhhh", fra, fdec, m, pa, pd)
            lo, hi = min(lo, m), max(hi, m)
        start.append(start[-1] + len(cell))
    nstar = start[-1]
    if nstar == 0:
        lo = hi = 0
    head = MAGIC + struct.pack("<IIIIfhh", 1, bands, ncell, nstar, 2000.0, lo, hi)
    head += b"\0" * (64 - len(head))
    with open(a.out, "wb") as f:
        f.write(head)
        f.write(b"".join(struct.pack("<I", v) for v in first))
        f.write(b"".join(struct.pack("<I", v) for v in start))
        f.write(body)
    out = hashlib.sha256(open(a.out, "rb").read()).hexdigest()
    print(f"{a.out}: {nstar} sterren, {ncell} cellen, magnitude {lo/100:.2f}..{hi/100:.2f}, "
          f"SHA-256 {out}")


if __name__ == "__main__":
    main()
