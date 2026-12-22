"""Maak heldere-sterren.csv en sterrenbeelden.csv voor de hemelkoepel en de lege schermen.

Bron: d3-celestial van Olaf Frohn (BSD-3-Clause, zie data/LEESMIJ.md):
    npm pack d3-celestial && tar xf d3-celestial-*.tgz
    python tools/make_bright_stars.py package/data rust/crates/nachtwacht-core/data

Sterren tot magnitude 5,0: rechte klimming en declinatie (J2000, graden), magnitude, B-V.
Sterrenbeelden: per lijnstuk de afkorting, de Latijnse naam en de punten.
"""
import json
import sys
from pathlib import Path

MAX_MAG = 5.0


def main(src: Path, dst: Path) -> None:
    stars = []
    for f in json.loads((src / "stars.6.json").read_text())["features"]:
        ra, dec = f["geometry"]["coordinates"]
        mag = float(f["properties"]["mag"])
        try:
            bv = float(f["properties"]["bv"])
        except ValueError:
            bv = 0.5
        if mag <= MAX_MAG:
            stars.append((mag, ra % 360, dec, bv))
    stars.sort()
    head = "# d3-celestial, (c) 2015 Olaf Frohn, BSD-3-Clause; zie LEESMIJ.md\n"
    with open(dst / "heldere-sterren.csv", "w", newline="\n") as o:
        o.write(head + "# ra,dec (graden, J2000),mag,b-v\n")
        for mag, ra, dec, bv in stars:
            o.write(f"{ra:.2f},{dec:.2f},{mag:.2f},{bv:.2f}\n")
    names = {
        f["id"]: f["properties"].get("la") or f["properties"]["name"]
        for f in json.loads((src / "constellations.json").read_text())["features"]
    }
    n = 0
    with open(dst / "sterrenbeelden.csv", "w", newline="\n") as o:
        o.write(head + "# afkorting;naam;ra dec,ra dec,...\n")
        for f in json.loads((src / "constellations.lines.json").read_text())["features"]:
            for line in f["geometry"]["coordinates"]:
                pts = ",".join(f"{ra % 360:.2f} {dec:.2f}" for ra, dec in line)
                o.write(f"{f['id']};{names[f['id']]};{pts}\n")
                n += 1
    print(len(stars), "sterren,", n, "lijnen")


if __name__ == "__main__":
    main(Path(sys.argv[1]), Path(sys.argv[2]))
