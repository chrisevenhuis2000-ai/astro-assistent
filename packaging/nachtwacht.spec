# PyInstaller-bestand: bouwt de launcher met alle bibliotheken en de app als losse map "payload".
# Bouwen:  pyinstaller packaging/nachtwacht.spec
from pathlib import Path
from PyInstaller.utils.hooks import collect_submodules

ROOT = Path(SPECPATH).parent

# Standaardmodules die de app (ook in toekomstige updates) mag gebruiken.
STDLIB = ["json", "zipfile", "hashlib", "shutil", "subprocess", "dataclasses", "math", "re", "datetime",
          "pathlib", "typing", "copy", "threading", "queue", "webbrowser", "glob", "time", "base64", "io",
          "logging", "csv", "traceback", "tempfile", "urllib.request", "xml.etree.ElementTree", "uuid",
          "statistics", "struct", "socket", "platform", "zoneinfo", "concurrent.futures", "sqlite3"]

hidden = collect_submodules("astroassist") + STDLIB + [
    "PySide6.QtSvg", "PySide6.QtNetwork", "numpy", "ephem", "requests"]

a = Analysis(
    [str(ROOT / "launcher.py")],
    pathex=[str(ROOT)],
    hiddenimports=hidden,
    datas=[(str(ROOT / "astroassist"), "payload/astroassist")],
    excludes=["tkinter", "matplotlib", "PySide6.QtWebEngineCore", "PySide6.Qt3DCore"],
)
pyz = PYZ(a.pure)
exe = EXE(pyz, a.scripts, [], exclude_binaries=True, name="Nachtwacht", console=False,
          icon=str(ROOT / "packaging" / "nachtwacht.ico"))
coll = COLLECT(exe, a.binaries, a.datas, name="Nachtwacht")
