"""Maak de zoekcatalogus van Nightgazer uit OpenNGC (via het pakket pyongc).

    pip download pyongc --no-deps -d /tmp/ongc   # wheel uitpakken, daarin pyongc/ongc.db
    python tools/make_search_catalog.py /pad/naar/ongc.db

OpenNGC (c) 2017 Mattia Verga, CC-BY-SA 4.0: https://github.com/mattiaverga/OpenNGC
Het resultaat (rust/crates/nachtwacht-core/data/zoekcatalogus.json) valt onder dezelfde licentie.
Alleen feiten (namen, posities, maten, helderheid) worden overgenomen; stersoorten en
dubbelingen vallen af, net als objecten die vanuit Nederland nooit opkomen.
"""
import json, math, sqlite3, sys, pathlib

KIND = {
    "G": "Sterrenstelsel", "GPair": "Sterrenstelsels", "GTrpl": "Sterrenstelsels",
    "GGroup": "Sterrenstelsels", "OCl": "Open sterrenhoop", "GCl": "Bolhoop",
    "PN": "Planetaire nevel", "HII": "Emissienevel", "EmN": "Emissienevel", "Neb": "Nevel",
    "Cl+N": "Emissienevel", "RfN": "Reflectienevel", "SNR": "Supernovarest",
    "DrkN": "Donkere nevel",
}

def short(name):
    for p in ("NGC", "IC"):
        if name.startswith(p) and name[len(p):len(p) + 1].isdigit():
            return f"{p} {name[len(p):].lstrip('0')}"
    if name.startswith("Mel") and name[3:].isdigit():
        return f"Mel {int(name[3:])}"
    if name.startswith("C") and name[1:].isdigit():
        return f"C{int(name[1:])}"
    if name.startswith("M") and name[1:].isdigit():
        return f"M{int(name[1:])}"
    return name

def main(db, out):
    c = sqlite3.connect(db)
    rows = c.execute(
        "select name,type,ra,dec,majax,minax,vmag,bmag,messier,identifiers,commonnames from objects")
    res = []
    for name, typ, ra, dec, maj, mi, v, b, mess, ids, common in rows:
        if typ not in KIND or ra is None or dec is None:
            continue
        dec_d = math.degrees(dec)
        mag = v if v is not None else b
        ids = [i.strip().replace("SH 2-", "Sh2-") for i in (ids or "").split(",") if i.strip()]
        cald = [i for i in ids if i.startswith("C ") and i[2:].isdigit()]
        alias = []
        if mess:
            alias.append(f"M{int(mess)}")
        alias += [f"C{int(i[2:])}" for i in cald]
        alias += [i for i in ids if i.startswith(("Sh2", "LBN", "LDN", "Abell", "UGC", "PGC", "Mel", "Cr", "B "))][:4]
        commons = [x.strip() for x in (common or "").split(",") if x.strip()]
        alias += commons[1:]
        if dec_d < -50:
            continue
        if not (alias[:1] and (mess or cald)) and not ((maj or 0) >= 1.5 or (mag is not None and mag <= 13)):
            continue
        res.append([
            short(name),
            ";".join(alias),
            commons[0] if commons else "",
            KIND[typ],
            round(math.degrees(ra) / 15, 5),
            round(dec_d, 4),
            round(maj or 0, 1),
            round(mi or maj or 0, 1),
            round(mag, 1) if mag is not None else None,
        ])
    res.sort(key=lambda r: (r[0].split()[0], int(''.join(ch for ch in r[0].split()[-1] if ch.isdigit()) or 0), r[0]))
    pathlib.Path(out).write_text(json.dumps({
        "source": "OpenNGC (c) 2017 Mattia Verga, CC-BY-SA 4.0, https://github.com/mattiaverga/OpenNGC",
        "fields": ["name", "alias", "common", "kind", "ra_h", "dec_d", "size_w", "size_h", "mag"],
        "objects": res}, ensure_ascii=False, separators=(",", ":")))
    print(len(res), "objecten naar", out)

if __name__ == "__main__":
    here = pathlib.Path(__file__).resolve().parent.parent
    main(sys.argv[1], sys.argv[2] if len(sys.argv) > 2 else
         here / "rust/crates/nachtwacht-core/data/zoekcatalogus.json")
