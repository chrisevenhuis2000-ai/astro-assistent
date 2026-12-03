"""Weersverwachting per uur van Open-Meteo (gratis, geen account nodig)."""

from __future__ import annotations

from dataclasses import dataclass
from datetime import datetime, timezone

import requests

URL = "https://api.open-meteo.com/v1/forecast"
HOURLY = [
    "cloud_cover", "cloud_cover_low", "cloud_cover_mid", "cloud_cover_high",
    "temperature_2m", "dew_point_2m", "relative_humidity_2m",
    "wind_speed_10m", "wind_gusts_10m", "precipitation_probability",
]


@dataclass
class Hour:
    time: datetime
    cloud: float
    low: float
    mid: float
    high: float
    temp: float
    dew: float
    rh: float
    wind: float
    gust: float
    rain: float

    @property
    def dew_margin(self) -> float:
        return self.temp - self.dew

    def score(self) -> int:
        """0 (vergeet het) tot 100 (perfect). Lage/middelbare bewolking telt zwaarder."""
        s = 100.0
        s -= 0.9 * max(self.low, self.mid)
        s -= 0.4 * self.high
        if self.wind > 25:  # km/u: op een balkon op 3-4 m hoogte merkbaar in de guiding
            s -= (self.wind - 25) * 1.5
        if self.gust > 40:
            s -= 10
        if self.rh > 90:
            s -= 10
        s -= 0.3 * self.rain
        return int(max(0, min(100, s)))


def fetch(lat: float, lon: float, days: int = 3, timeout: float = 15) -> list[Hour]:
    params = {
        "latitude": lat, "longitude": lon, "hourly": ",".join(HOURLY),
        "forecast_days": days, "timezone": "UTC", "wind_speed_unit": "kmh",
    }
    r = requests.get(URL, params=params, timeout=timeout)
    r.raise_for_status()
    return parse(r.json())


def parse(data: dict) -> list[Hour]:
    h = data["hourly"]
    out = []
    for i, t in enumerate(h["time"]):
        def g(k, default=0.0):
            v = h.get(k, [None] * (i + 1))[i]
            return default if v is None else float(v)
        out.append(Hour(
            time=datetime.fromisoformat(t).replace(tzinfo=timezone.utc),
            cloud=g("cloud_cover"), low=g("cloud_cover_low"), mid=g("cloud_cover_mid"),
            high=g("cloud_cover_high"), temp=g("temperature_2m"), dew=g("dew_point_2m"),
            rh=g("relative_humidity_2m"), wind=g("wind_speed_10m"), gust=g("wind_gusts_10m"),
            rain=g("precipitation_probability"),
        ))
    return out


def verdict(hours: list[Hour]) -> tuple[str, str]:
    """Samenvatting voor de donkere uren: (kort oordeel, uitleg)."""
    if not hours:
        return "Onbekend", "Geen weerdata voor de donkere uren."
    good = [x for x in hours if x.score() >= 70]
    avg = sum(x.score() for x in hours) / len(hours)
    min_margin = min(x.dew_margin for x in hours)
    dew = " Let op dauw: zet de dauwverwarming aan." if min_margin < 3 else ""
    if len(good) >= 4:
        return "GO", f"{len(good)} heldere uren (gemiddelde score {avg:.0f}).{dew}"
    if len(good) >= 2:
        return "Misschien", f"Maar {len(good)} goede uren, wisselvallig.{dew}"
    return "Nee", f"Te veel bewolking (gemiddelde score {avg:.0f}).{dew}"
