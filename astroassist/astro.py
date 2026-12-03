"""Astronomische berekeningen: duisternis, maan, hoogte van doelen, meridian flip en Polaris."""

from __future__ import annotations

import math
from dataclasses import dataclass, field
from datetime import datetime, timedelta, timezone

import ephem

from .catalog import Target

UTC = timezone.utc


def _to_dt(d) -> datetime:
    return ephem.Date(d).datetime().replace(tzinfo=UTC)


def _to_ephem(dt: datetime) -> ephem.Date:
    return ephem.Date(dt.astimezone(UTC).replace(tzinfo=None))


def observer(lat: float, lon: float, elevation: float = 0, when: datetime | None = None,
             horizon_deg: float = 0.0) -> ephem.Observer:
    o = ephem.Observer()
    o.lat = str(lat)
    o.lon = str(lon)
    o.elevation = elevation
    o.pressure = 0  # geen refractie: voorspelbare resultaten
    o.horizon = str(horizon_deg)
    o.date = _to_ephem(when or datetime.now(UTC))
    return o


def horizon_alt(horizon: list, az_deg: float) -> float:
    """Minimale hoogte op deze azimut volgens het horizonprofiel (lineair, rondlopend)."""
    if not horizon:
        return 0.0
    pts = sorted((float(a) % 360, float(h)) for a, h in horizon)
    if len(pts) == 1:
        return pts[0][1]
    az = az_deg % 360
    ext = [(pts[-1][0] - 360, pts[-1][1])] + pts + [(pts[0][0] + 360, pts[0][1])]
    for (a0, h0), (a1, h1) in zip(ext, ext[1:]):
        if a0 <= az <= a1:
            if a1 == a0:
                return h0
            return h0 + (h1 - h0) * (az - a0) / (a1 - a0)
    return pts[0][1]


@dataclass
class Night:
    """Eén nacht: van zonsondergang tot zonsopkomst."""
    sunset: datetime
    sunrise: datetime
    dark_start: datetime | None  # einde astronomische schemering (zon -18°)
    dark_end: datetime | None
    moon_illum: float  # 0..100 %
    moonrise: datetime | None
    moonset: datetime | None
    moon_alt: list = field(default_factory=list)  # [(tijd, hoogte)]
    dark_hours: float = 0.0
    moonless_dark_hours: float = 0.0
    moon_waxing: bool = True


def _next_event(o: ephem.Observer, body, horizon: str, rising: bool, start: datetime,
                use_center: bool = False) -> datetime | None:
    o = o.copy() if hasattr(o, "copy") else o
    o.horizon = horizon
    o.date = _to_ephem(start)
    try:
        fn = o.next_rising if rising else o.next_setting
        return _to_dt(fn(body, use_center=use_center))
    except (ephem.AlwaysUpError, ephem.NeverUpError):
        return None


def night_for(lat: float, lon: float, elevation: float, day: datetime) -> Night:
    """Nacht die begint op de (lokale) avond van `day`."""
    noon = day.replace(hour=12, minute=0, second=0, microsecond=0)
    noon_utc = noon.astimezone(UTC) if noon.tzinfo else noon.replace(tzinfo=UTC)
    o = observer(lat, lon, elevation, noon_utc)
    sun = ephem.Sun()
    sunset = _next_event(o, sun, "-0:34", False, noon_utc) or noon_utc + timedelta(hours=6)
    sunrise = _next_event(o, sun, "-0:34", True, sunset) or sunset + timedelta(hours=12)
    dark_start = _next_event(o, sun, "-18", False, noon_utc, use_center=True)
    dark_end = _next_event(o, sun, "-18", True, dark_start, use_center=True) if dark_start else None
    if dark_start and dark_start > sunrise:
        dark_start = dark_end = None  # zomer: geen echte duisternis

    moon = ephem.Moon()
    o.date = _to_ephem(sunset + (sunrise - sunset) / 2)
    moon.compute(o)
    illum = float(moon.phase)
    mid = sunset + (sunrise - sunset) / 2
    waxing = _to_dt(ephem.next_full_moon(_to_ephem(mid))) < _to_dt(ephem.next_new_moon(_to_ephem(mid)))
    moonrise = _next_event(o, moon, "0", True, sunset)
    moonset = _next_event(o, moon, "0", False, sunset)

    samples = []
    t = sunset
    while t <= sunrise:
        o.date = _to_ephem(t)
        moon.compute(o)
        samples.append((t, math.degrees(moon.alt)))
        t += timedelta(minutes=10)

    dark_h = moonless = 0.0
    if dark_start and dark_end:
        dark_h = (dark_end - dark_start).total_seconds() / 3600
        for (t0, alt) in samples:
            if dark_start <= t0 < dark_end and alt < -0.5:
                moonless += 10 / 60
    return Night(sunset, sunrise, dark_start, dark_end, illum, moonrise, moonset, samples,
                 dark_h, moonless, waxing)


@dataclass
class TargetPlan:
    target: Target
    curve: list  # [(tijd, hoogte, azimut)]
    transit: datetime | None  # = moment van meridian flip
    transit_alt: float
    max_alt: float
    usable_hours: float  # in donker en boven de balkonhorizon
    usable_from: datetime | None
    usable_to: datetime | None
    moon_sep: float
    fov_fill: float  # grootste afmeting / beeldveld (1.0 = vult het beeld)


def fov_deg(optics: dict) -> tuple[float, float]:
    f = optics["focal_length_mm"]
    w = 2 * math.degrees(math.atan(optics["sensor_w_mm"] / (2 * f)))
    h = 2 * math.degrees(math.atan(optics["sensor_h_mm"] / (2 * f)))
    return w, h


def pixel_scale(optics: dict) -> float:
    return 206.265 * optics["pixel_um"] / optics["focal_length_mm"]


def plan_target(t: Target, lat: float, lon: float, elevation: float, night: Night,
                horizon: list, optics: dict) -> TargetPlan:
    o = observer(lat, lon, elevation)
    star = ephem.FixedBody()
    star._ra = math.radians(t.ra_h * 15)
    star._dec = math.radians(t.dec_d)
    star._epoch = ephem.J2000
    moon = ephem.Moon()

    curve = []
    usable = []
    t0 = night.sunset
    while t0 <= night.sunrise:
        o.date = _to_ephem(t0)
        star.compute(o)
        alt, az = math.degrees(star.alt), math.degrees(star.az)
        curve.append((t0, alt, az))
        dark = (night.dark_start is None) or (night.dark_start <= t0 <= night.dark_end)
        if night.dark_start is None:
            dark = False
        if dark and alt >= horizon_alt(horizon, az):
            usable.append(t0)
        t0 += timedelta(minutes=10)

    o.date = _to_ephem(night.sunset - timedelta(hours=2))
    try:
        transit = _to_dt(o.next_transit(star))
    except Exception:
        transit = None
    if transit and transit > night.sunrise + timedelta(hours=2):
        transit = None
    transit_alt = 90 - abs(lat - t.dec_d)

    o.date = _to_ephem(night.sunset + (night.sunrise - night.sunset) / 2)
    star.compute(o)
    moon.compute(o)
    sep = math.degrees(ephem.separation(star, moon))

    fw, fh = fov_deg(optics)
    fill = max(t.size_w / 60 / fw, t.size_h / 60 / fh)

    return TargetPlan(
        target=t, curve=curve, transit=transit, transit_alt=transit_alt,
        max_alt=max((a for _, a, _ in curve), default=-90),
        usable_hours=len(usable) * 10 / 60,
        usable_from=usable[0] if usable else None,
        usable_to=usable[-1] + timedelta(minutes=10) if usable else None,
        moon_sep=sep, fov_fill=fill,
    )


# --- Polaris voor de poolzoeker -------------------------------------------------------

@dataclass
class PolarisPosition:
    hour_angle_h: float  # uurhoek van Polaris (0..24)
    clock_sky: float  # klokstand zoals met het blote oog richting noorden (12 = boven)
    clock_scope: float  # klokstand in een omkerende poolzoeker
    distance_deg: float  # afstand Polaris tot de pool
    lst_h: float


def polaris_position(lat: float, lon: float, when: datetime | None = None) -> PolarisPosition:
    o = observer(lat, lon, 0, when)
    polaris = ephem.star("Polaris")
    polaris.compute(o)  # schijnbare plaats van nu (precessie + nutatie)
    lst_h = math.degrees(o.sidereal_time()) / 15
    ra_h = math.degrees(polaris.ra) / 15
    ha = (lst_h - ra_h) % 24
    # Aan de hemel draait Polaris tegen de klok in om de pool; bij uurhoek 0 staat hij
    # recht boven de pool (12 uur). Elke 2 uur uurhoek is 1 uur op de klok.
    clock_sky = (12 - ha / 2) % 12
    clock_scope = (clock_sky + 6) % 12
    dist = 90 - math.degrees(polaris.dec)
    return PolarisPosition(ha, clock_sky, clock_scope, dist, lst_h)


def clock_str(c: float) -> str:
    h = int(c) % 12 or 12
    m = int(round((c - int(c)) * 60))
    if m == 60:
        h, m = (h % 12) + 1, 0
    return f"{h}:{m:02d}"
