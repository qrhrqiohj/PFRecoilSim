"""Which RecoilSim this is (shown at the bottom of the ? help): the release date in
recoilsim/__init__.py, set by tools/publish_site.py, and a short hash of the code
itself. The local app and the site show the same hash when they're the same code."""
import hashlib
from pathlib import Path

from . import __version__

ROOT = Path(__file__).resolve().parent.parent


def build():
    h = hashlib.sha1()
    files = [p for p in (ROOT / "recoilsim").glob("*.py") if p.name != "__init__.py"]
    files += [p for p in (ROOT / "web").rglob("*") if p.suffix in (".js", ".css", ".html")]
    for p in sorted(files, key=lambda p: p.relative_to(ROOT).as_posix()):
        h.update(p.relative_to(ROOT).as_posix().encode() + b"\0" + p.read_bytes().replace(b"\r\n", b"\n") + b"\0")
    return h.hexdigest()[:7]


def version():
    return {"version": __version__, "build": build()}
