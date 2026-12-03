"""Kleine catalogus van mooie doelen voor een 731 mm-telescoop met een full-frame camera.

RA in uren (J2000), Dec in graden, grootte in boogminuten (lange x korte as).
"""

from __future__ import annotations

from dataclasses import dataclass


@dataclass(frozen=True)
class Target:
    name: str
    common: str
    kind: str
    ra_h: float
    dec_d: float
    size_w: float
    size_h: float
    mag: float

    @property
    def label(self) -> str:
        return f"{self.name} – {self.common}" if self.common else self.name


def _hms(h, m, s=0.0):
    return h + m / 60 + s / 3600


def _dms(d, m, s=0.0):
    sign = -1 if d < 0 or str(d).startswith("-") else 1
    return sign * (abs(d) + m / 60 + s / 3600)


TARGETS: list[Target] = [
    Target("M31", "Andromedanevel", "Sterrenstelsel", _hms(0, 42, 44), _dms(41, 16, 9), 190, 60, 3.4),
    Target("M33", "Driehoeknevel", "Sterrenstelsel", _hms(1, 33, 51), _dms(30, 39, 37), 70, 40, 5.7),
    Target("M42", "Orionnevel", "Emissienevel", _hms(5, 35, 17), _dms(-5, 23, 28), 85, 60, 4.0),
    Target("M45", "Plejaden", "Open sterrenhoop", _hms(3, 47, 24), _dms(24, 7, 0), 110, 110, 1.6),
    Target("M1", "Krabnevel", "Supernovarest", _hms(5, 34, 32), _dms(22, 0, 52), 7, 5, 8.4),
    Target("M8", "Lagunenevel", "Emissienevel", _hms(18, 3, 37), _dms(-24, 23, 12), 90, 40, 6.0),
    Target("M13", "Herculescluster", "Bolhoop", _hms(16, 41, 41), _dms(36, 27, 36), 20, 20, 5.8),
    Target("M16", "Adelaarsnevel", "Emissienevel", _hms(18, 18, 48), _dms(-13, 49, 0), 35, 28, 6.0),
    Target("M17", "Omeganevel", "Emissienevel", _hms(18, 20, 26), _dms(-16, 10, 36), 11, 11, 6.0),
    Target("M20", "Trifidnevel", "Emissienevel", _hms(18, 2, 23), _dms(-23, 1, 48), 28, 28, 6.3),
    Target("M27", "Halternevel", "Planetaire nevel", _hms(19, 59, 36), _dms(22, 43, 16), 8, 6, 7.5),
    Target("M51", "Draaikolkstelsel", "Sterrenstelsel", _hms(13, 29, 53), _dms(47, 11, 43), 11, 7, 8.4),
    Target("M57", "Ringnevel", "Planetaire nevel", _hms(18, 53, 35), _dms(33, 1, 45), 1.4, 1, 8.8),
    Target("M63", "Zonnebloemstelsel", "Sterrenstelsel", _hms(13, 15, 49), _dms(42, 1, 45), 12, 7, 8.6),
    Target("M64", "Black Eye", "Sterrenstelsel", _hms(12, 56, 44), _dms(21, 40, 58), 10, 5, 8.5),
    Target("M81", "Bodes stelsel", "Sterrenstelsel", _hms(9, 55, 33), _dms(69, 3, 55), 27, 14, 6.9),
    Target("M82", "Sigaarstelsel", "Sterrenstelsel", _hms(9, 55, 52), _dms(69, 40, 47), 11, 4, 8.4),
    Target("M97", "Uilnevel", "Planetaire nevel", _hms(11, 14, 48), _dms(55, 1, 9), 3.4, 3.3, 9.9),
    Target("M101", "Windmolenstelsel", "Sterrenstelsel", _hms(14, 3, 13), _dms(54, 20, 57), 29, 27, 7.9),
    Target("M104", "Sombrerostelsel", "Sterrenstelsel", _hms(12, 39, 59), _dms(-11, 37, 23), 9, 4, 8.0),
    Target("M106", "", "Sterrenstelsel", _hms(12, 18, 58), _dms(47, 18, 14), 19, 8, 8.4),
    Target("NGC 891", "", "Sterrenstelsel", _hms(2, 22, 33), _dms(42, 20, 57), 13, 3, 10.0),
    Target("NGC 2244", "Rozetnevel", "Emissienevel", _hms(6, 32, 24), _dms(4, 52, 0), 80, 80, 4.8),
    Target("NGC 7000", "Noord-Amerikanevel", "Emissienevel", _hms(20, 59, 17), _dms(44, 31, 44), 120, 100, 4.0),
    Target("IC 5070", "Pelikaannevel", "Emissienevel", _hms(20, 50, 48), _dms(44, 21, 0), 60, 50, 8.0),
    Target("NGC 6960", "Sluiernevel West", "Supernovarest", _hms(20, 45, 38), _dms(30, 42, 30), 70, 6, 7.0),
    Target("NGC 6992", "Sluiernevel Oost", "Supernovarest", _hms(20, 56, 24), _dms(31, 43, 0), 60, 8, 7.0),
    Target("NGC 7635", "Bellennevel", "Emissienevel", _hms(23, 20, 48), _dms(61, 12, 6), 15, 8, 10.0),
    Target("IC 1805", "Hartnevel", "Emissienevel", _hms(2, 33, 22), _dms(61, 26, 36), 150, 150, 6.5),
    Target("IC 1848", "Zielnevel", "Emissienevel", _hms(2, 51, 36), _dms(60, 26, 0), 150, 75, 6.5),
    Target("IC 434", "Paardenkopnevel", "Donkere nevel", _hms(5, 40, 59), _dms(-2, 27, 30), 60, 10, 7.3),
    Target("NGC 2024", "Vlamnevel", "Emissienevel", _hms(5, 41, 43), _dms(-1, 51, 0), 30, 30, 10.0),
    Target("NGC 1499", "Californianevel", "Emissienevel", _hms(4, 3, 18), _dms(36, 25, 18), 145, 40, 6.0),
    Target("NGC 2264", "Kegelnevel/Kerstboom", "Emissienevel", _hms(6, 41, 6), _dms(9, 53, 0), 20, 20, 3.9),
    Target("NGC 7293", "Helixnevel", "Planetaire nevel", _hms(22, 29, 39), _dms(-20, 50, 14), 16, 12, 7.6),
    Target("NGC 869/884", "Dubbele sterrenhoop", "Open sterrenhoop", _hms(2, 20, 0), _dms(57, 8, 0), 60, 30, 3.7),
    Target("NGC 4565", "Naaldstelsel", "Sterrenstelsel", _hms(12, 36, 21), _dms(25, 59, 16), 16, 3, 9.6),
    Target("NGC 2392", "Eskimonevel", "Planetaire nevel", _hms(7, 29, 11), _dms(20, 54, 42), 0.8, 0.8, 9.1),
    Target("Sh2-155", "Grotnevel", "Emissienevel", _hms(22, 56, 48), _dms(62, 37, 0), 50, 30, 7.7),
    Target("M78", "", "Reflectienevel", _hms(5, 46, 46), _dms(0, 4, 45), 8, 6, 8.3),
    Target("M35", "", "Open sterrenhoop", _hms(6, 8, 54), _dms(24, 20, 0), 28, 28, 5.3),
    Target("M3", "", "Bolhoop", _hms(13, 42, 11), _dms(28, 22, 38), 18, 18, 6.2),
    Target("M92", "", "Bolhoop", _hms(17, 17, 7), _dms(43, 8, 9), 14, 14, 6.4),
    Target("M74", "Fantoomstelsel", "Sterrenstelsel", _hms(1, 36, 42), _dms(15, 47, 1), 10, 9, 9.4),
    Target("M77", "", "Sterrenstelsel", _hms(2, 42, 41), _dms(0, 0, 48), 7, 6, 8.9),
    Target("NGC 2903", "", "Sterrenstelsel", _hms(9, 32, 10), _dms(21, 30, 3), 12, 6, 9.0),
    Target("M65/M66", "Leo-triplet", "Sterrenstelsels", _hms(11, 19, 0), _dms(13, 15, 0), 50, 30, 9.0),
]


def by_name(name: str) -> Target | None:
    for t in TARGETS:
        if t.name == name:
            return t
    return None
