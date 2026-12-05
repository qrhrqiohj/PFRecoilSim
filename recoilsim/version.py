"""Which RecoilSim this is (shown at the bottom of the ? help): the release date in
recoilsim/__init__.py, set by tools/publish_site.py, and a short hash of the code and
the game data, so a data-only update shows a new build too. The local app and the site
show the same hash when they're the same code and data."""
import hashlib
from pathlib import Path

from . import __version__

ROOT = Path(__file__).resolve().parent.parent


def build():
    h = hashlib.sha1()
    files = [p for p in (ROOT / "recoilsim").glob("*.py") if p.name != "__init__.py"]
    files += [p for p in (ROOT / "web").rglob("*") if p.suffix in (".js", ".css", ".html")]
    files += [p for p in (ROOT / "crates").glob("*/src/*.rs")]  # the engine
    files += [p for d in (ROOT / "data", ROOT / "data" / "test") for p in d.glob("*.json.gz") if not p.name.startswith("kill_")]
    for p in sorted(files, key=lambda p: p.relative_to(ROOT).as_posix()):
        h.update(p.relative_to(ROOT).as_posix().encode() + b"\0" + p.read_bytes().replace(b"\r\n", b"\n") + b"\0")
    return h.hexdigest()[:7]


def version():
    return {"version": __version__, "build": build()}
