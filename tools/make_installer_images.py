"""Maakt de afbeeldingen voor de Nightgazer-installatiewizard (Inno Setup, 24-bit BMP).

Bron: het logo en het icoon in rust/crates/nachtwacht-app/assets (van nightgazer.space).
Draai opnieuw als het logo verandert: python tools/make_installer_images.py
"""
from pathlib import Path

from PIL import Image, ImageDraw

ROOT = Path(__file__).resolve().parent.parent
ASSETS = ROOT / "rust" / "crates" / "nachtwacht-app" / "assets"
OUT = ROOT / "packaging" / "wizard"
GROUND = (14, 16, 34)  # #0e1022
RULE = (39, 44, 80)  # #272c50


def paste(base, img, xy):
    base.paste(img, xy, img)


def large(scale):
    w, h = 164 * scale, 314 * scale
    im = Image.new("RGB", (w, h), GROUND)
    logo = Image.open(ASSETS / "nightgazer-logo.png").convert("RGBA")
    lw = 144 * scale
    lh = lw * logo.height // logo.width
    paste(im, logo.resize((lw, lh), Image.LANCZOS), ((w - lw) // 2, (h - lh) // 2 - 12 * scale))
    d = ImageDraw.Draw(im)
    d.line([(w - scale, 0), (w - scale, h)], fill=RULE, width=scale)
    return im


def small(scale):
    s = 55 * scale
    im = Image.new("RGB", (s, s), GROUND)
    icon = Image.open(ASSETS / "icon-256.png").convert("RGBA")
    paste(im, icon.resize((s, s), Image.LANCZOS), (0, 0))
    return im


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    for scale in (1, 2):
        suffix = "" if scale == 1 else f"-{scale * 100}"
        large(scale).save(OUT / f"groot{suffix}.bmp")
        small(scale).save(OUT / f"klein{suffix}.bmp")
    print("klaar:", sorted(p.name for p in OUT.iterdir()))


if __name__ == "__main__":
    main()
