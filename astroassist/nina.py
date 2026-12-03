"""Koppeling met NINA via de plugin "Advanced API" (v2).

Installeer in NINA: Plugins > Available > "Advanced API", zet de API aan (poort 1888).
Documentatie: https://github.com/christian-photo/ninaAPI
"""

from __future__ import annotations

from dataclasses import dataclass

import requests


class NinaError(Exception):
    pass


@dataclass
class NinaStatus:
    version: str = ""
    camera: dict | None = None
    mount: dict | None = None
    guider: dict | None = None
    focuser: dict | None = None


class NinaClient:
    def __init__(self, host: str = "localhost", port: int = 1888, timeout: float = 5):
        self.base = f"http://{host}:{port}/v2/api"
        self.timeout = timeout
        self.session = requests.Session()

    def _get(self, path: str, **params):
        try:
            r = self.session.get(self.base + path, params=params or None, timeout=self.timeout)
        except requests.RequestException as exc:
            raise NinaError(f"NINA niet bereikbaar op {self.base} ({exc.__class__.__name__}). "
                            "Draait NINA met de Advanced API-plugin aan?") from exc
        try:
            data = r.json()
        except ValueError:
            raise NinaError(f"Onverwacht antwoord van NINA ({r.status_code})")
        if not data.get("Success", False):
            raise NinaError(data.get("Error") or f"NINA gaf fout {r.status_code}")
        return data.get("Response")

    def version(self) -> str:
        return str(self._get("/version"))

    def info(self, device: str) -> dict:
        return self._get(f"/equipment/{device}/info") or {}

    def status(self) -> NinaStatus:
        st = NinaStatus(version=self.version())
        for dev in ("camera", "mount", "guider", "focuser"):
            try:
                setattr(st, dev, self.info(dev))
            except NinaError:
                setattr(st, dev, None)
        return st

    # --- bediening ----------------------------------------------------------------------
    def sequence_start(self) -> str:
        return str(self._get("/sequence/start"))

    def sequence_stop(self) -> str:
        return str(self._get("/sequence/stop"))

    def set_sequence_target(self, name: str, ra_deg: float, dec_deg: float, index: int = 0,
                            rotation: float = 0) -> str:
        """Zet het doel in de (eerste) target-container van de geladen sequence.

        rotation = positiehoek van het beeld in graden (tegen de klok in vanaf noord, zoals NINA)."""
        return str(self._get("/sequence/set-target", name=name, ra=ra_deg, dec=dec_deg,
                             rotation=round(rotation % 360, 1), index=index))

    def framing_set(self, ra_deg: float, dec_deg: float) -> str:
        return str(self._get("/framing/set-coordinates", RAangle=ra_deg, DecAngle=dec_deg))

    def mount_park(self) -> str:
        return str(self._get("/equipment/mount/park"))

    def mount_unpark(self) -> str:
        return str(self._get("/equipment/mount/unpark"))

    def guider_start(self) -> str:
        return str(self._get("/equipment/guider/start"))

    def guider_stop(self) -> str:
        return str(self._get("/equipment/guider/stop"))

    def capture_jpg(self, seconds: float, gain: int | None = None, quality: int = 90) -> bytes:
        """Maak een opname (niet opslaan) en geef het beeld direct terug als JPG."""
        params = {"duration": seconds, "save": "false", "waitForResult": "true", "stream": "true",
                  "quality": quality, "imageType": "snapshot"}
        if gain is not None:
            params["gain"] = gain
        return self._image("/equipment/camera/capture", params, timeout=seconds + 60)

    def _image(self, path: str, params: dict, timeout: float) -> bytes:
        try:
            r = self.session.get(self.base + path, params=params, timeout=timeout)
        except requests.RequestException as exc:
            raise NinaError(f"NINA niet bereikbaar: {exc.__class__.__name__}") from exc
        ctype = r.headers.get("Content-Type", "")
        if r.status_code != 200 or not ctype.startswith("image/"):
            try:
                err = r.json().get("Error")
            except ValueError:
                err = None
            raise NinaError(err or "Geen beeld ontvangen van NINA")
        return r.content

    def latest_image_jpg(self, quality: int = 90) -> bytes:
        """Het laatste beeld zoals NINA het toont, als JPG."""
        return self._image("/prepared-image", {"stream": "true", "quality": quality},
                           timeout=self.timeout * 4)


def describe(st: NinaStatus) -> list[tuple[str, str, bool]]:
    """Regels voor in de statuslijst: (onderdeel, tekst, ok)."""
    rows = [("NINA", f"versie API {st.version}", True)]

    cam = st.camera or {}
    if cam.get("Connected"):
        state = cam.get("CameraState", "")
        bat = cam.get("Battery")
        extra = f", accu {bat}%" if isinstance(bat, (int, float)) and bat >= 0 else ""
        rows.append(("Camera", f"{cam.get('Name', '')} – {state}, ISO {cam.get('Gain', '?')}{extra}", True))
    else:
        rows.append(("Camera", "niet verbonden", False))

    m = st.mount or {}
    if m.get("Connected"):
        txt = (f"{m.get('Name', '')} – RA {m.get('RightAscensionString', '?')}, "
               f"Dec {m.get('DeclinationString', '?')}, hoogte {m.get('AltitudeString', '?')}")
        if m.get("AtPark"):
            txt += " (geparkeerd)"
        elif m.get("TrackingEnabled"):
            txt += ", volgt"
        flip = m.get("TimeToMeridianFlipString")
        if flip:
            txt += f", meridian flip over {flip}"
        rows.append(("Montering", txt, True))
    else:
        rows.append(("Montering", "niet verbonden", False))

    g = st.guider or {}
    if g.get("Connected"):
        rms = (g.get("RMSError") or {}).get("Total") or {}
        arcsec = rms.get("Arcseconds")
        txt = g.get("Name", "PHD2")
        if arcsec is not None:
            txt += f" – RMS {arcsec:.2f}\"" if isinstance(arcsec, float) else f" – RMS {arcsec}\""
        rows.append(("Guiding", txt, True))
    else:
        rows.append(("Guiding", "niet verbonden", False))

    f = st.focuser or {}
    if f.get("Connected"):
        rows.append(("Focuser", f"{f.get('Name', '')} – positie {f.get('Position', '?')}", True))
    return rows
