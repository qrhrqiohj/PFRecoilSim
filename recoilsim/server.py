"""Local web server. The simulator itself runs in the browser: the Rust engine (WebAssembly,
web/engine/, built by tools/build_wasm.py) in web workers, exactly as on the site (web/hosted/).
This server only does what's about this computer: the page and the engine's files, the game data
files, which game version (and switching it), whether RecoilSim was updated while it ran, new data
from the Studio exporter, and keeping what the page's engine works out once per data update (the
Kill ranges page's tables and the changelog) so it isn't worked out again. Python's standard
library is all it needs."""
from __future__ import annotations

import gzip
import hashlib
import json
import mimetypes
import re
import threading
import time
import traceback
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.parse import parse_qs, urlparse

from .gamedata import SOURCES, read_source, source_info, source_paths, write_source

ROOT = Path(__file__).resolve().parent.parent
WEB_DIR = ROOT / "web"
ENGINE = {"js": "engine/recoilsim_wasm.js", "wasm": "engine/recoilsim_wasm_bg.wasm"}
GZIP = bytes([0x1F, 0x8B])


class LocalApp:
    """Which game data this RecoilSim uses (data/source.json, or a file given with --data)."""

    def __init__(self, data_path=None):
        self.fixed_path = Path(data_path) if data_path else None
        self.source = "prod" if data_path else read_source()
        if not self.fixed_path and not source_paths(self.source)[0].exists():
            self.source = "prod"
        self.import_parts = {}
        self.lock = threading.Lock()
        self._stamps = {}

    def paths(self, source):
        if self.fixed_path:
            return self.fixed_path, source_paths("prod")[1]
        return source_paths(source)

    def infos(self):
        if self.fixed_path:
            return {"prod": {"available": True, "source": self.fixed_path.name}, "test": {"available": False}}
        return {k: source_info(k) for k in SOURCES}

    def switch(self, source):
        if source not in SOURCES:
            raise ValueError(f"unknown game version {source!r}")
        if self.fixed_path:
            raise ValueError("RecoilSim was started with --data, so the game version can't be changed")
        if not source_paths(source)[0].exists():
            raise ValueError(f"There's no {'test place' if source == 'test' else 'live'} data yet. "
                             f"Run Update{'Test' if source == 'test' else 'Prod'}.bat first.")
        with self.lock:
            self.source = source
            write_source(source)
        print(f"[RecoilSim] Game version: {source}")

    def data_file(self, source, kind):
        """A data file as the page's engine loads it: gzipped JSON."""
        game, models = self.paths(source)
        p = game if kind == "game" else models
        raw = p.read_bytes()
        return raw if raw[:2] == b"\x1f\x8b" else gzip.compress(raw, 5)

    # ---------------------------------------------------------------- what the page works out
    def stamp(self, files):
        """Which data and engine a kept answer was worked out from (its inputs' hash)."""
        files = [*files, WEB_DIR / ENGINE["wasm"]]
        key = tuple((str(f), f.stat().st_mtime_ns, f.stat().st_size) for f in files)
        if key not in self._stamps:
            h = hashlib.sha1(b"recoilsim-kept-1")
            for f in files:
                h.update(f.read_bytes())
            self._stamps[key] = h.hexdigest()
        return self._stamps[key]

    def kept(self, what, source=None):
        """(file, stamp file, input files) of the kill tables of a data set / the changelog."""
        if what == "kill":
            game, models = self.paths(source)
            return game.with_name("kill_profiles.json.gz"), game.with_name("kill_profiles.stamp"), [game, models]
        games = [source_paths(s)[0] for s in SOURCES]
        return ROOT / "data" / "changelog.json", ROOT / "data" / "changelog.stamp", games

    def get_kept(self, what, source=None):
        """(bytes or None, stamp): the kept answer if it's still the one for this data."""
        f, st, inputs = self.kept(what, source)
        stamp = self.stamp(inputs)
        if f.exists() and st.exists() and st.read_text(encoding="utf-8").strip() == stamp:
            return f.read_bytes(), stamp
        return None, stamp

    def put_kept(self, what, source, data, stamp):
        f, st, inputs = self.kept(what, source)
        if stamp != self.stamp(inputs):
            raise ValueError("the game data changed while it was worked out: reload the page")
        with self.lock:
            tmp = f.with_suffix(".tmp")
            tmp.write_bytes(data)
            tmp.replace(f)
            st.write_text(stamp, encoding="utf-8")

    def diff_ready(self):
        """None, or why there's no changelog."""
        if self.fixed_path:
            return "RecoilSim was started with --data: there's only one game version."
        for s, what, bat in (("prod", "live", "UpdateProd.bat"), ("test", "test place", "UpdateTest.bat")):
            if not source_paths(s)[0].exists():
                return f"There's no {what} data yet. Run {bat} first."
        return None

    def page_cfg(self):
        """HOSTED_CFG for the page (web/hosted/hosted.js): the local app's engine and data."""
        from .version import version
        infos = self.infos()
        avail = [k for k, v in infos.items() if v.get("available")]
        return {"local": True, "source": self.source, "sources": infos, "source_locked": bool(self.fixed_path),
                "version": version(), "rust": ENGINE, "worker": "hosted/engine-worker.js",
                "data": {k: {"game": f"data/{k}/game", "models": f"data/{k}/models"} for k in avail},
                "kill": {k: f"kill/{k}.bin" for k in avail}, "killWorker": "kill-worker.js",
                "diff": len(avail) == len(SOURCES) and not self.fixed_path}


def page(name: str, cfg: dict) -> bytes:
    """A page with the engine's settings and loader in front of its own scripts (as
    tools/build_site.py does for the site)."""
    h = (WEB_DIR / name).read_text(encoding="utf-8")
    tag = f"<script>window.HOSTED_CFG={json.dumps(cfg, separators=(',', ':'))}</script>\n"
    if name == "index.html":
        tag += '<script src="hosted/hosted.js"></script>\n'
    i = h.index('<script src="')
    return (h[:i] + tag + h[i:]).encode("utf-8")


def make_handler(app: LocalApp):
    class Handler(BaseHTTPRequestHandler):
        server_version = "RecoilSim/2.0"

        def log_message(self, fmt, *args):
            pass  # keep the console quiet

        def _send(self, code, payload, ctype="application/json", extra=None):
            data = json.dumps(payload, separators=(",", ":")).encode() if ctype == "application/json" else payload
            accept = self.headers.get("Accept-Encoding", "")
            gz = "gzip" in accept and len(data) > 2048 and not ctype.startswith("application/octet-stream") and "wasm" not in ctype
            if gz:
                data = gzip.compress(data, 5)
            self.send_response(code)
            self.send_header("Content-Type", ctype)
            self.send_header("Content-Length", str(len(data)))
            self.send_header("Cache-Control", "no-store")
            for k, v in (extra or {}).items():
                self.send_header(k, v)
            if gz:
                self.send_header("Content-Encoding", "gzip")
            try:
                self.end_headers()
                self.wfile.write(data)
            except (ConnectionError, OSError):
                # the page went away (closed / reloaded / request replaced): nothing to do
                self.close_connection = True

        def do_GET(self):
            try:
                u = urlparse(self.path)
                if u.path == "/api/stale":
                    return self._send(200, {"stale": _code_changed()})
                if u.path == "/api/diff":
                    why = app.diff_ready()
                    if why:
                        return self._send(400, {"error": why})
                    data, stamp = app.get_kept("diff")
                    # 202 when it isn't kept: the page works it out (hosted.js) and sends it back
                    # (not a 404, which the browser's console shows as an error)
                    if data is None:
                        return self._send(202, {"error": "not worked out yet", "stamp": stamp})
                    return self._send(200, data, "application/json; charset=utf-8")
                m = re.fullmatch(r"/kill/(\w+)\.bin", u.path)
                if m and m[1] in SOURCES:
                    data, stamp = app.get_kept("kill", m[1])
                    if data is None:  # the kill page works them out (killrange.js) and sends them back
                        return self._send(202, {"error": "not worked out yet", "stamp": stamp})
                    return self._send(200, data, "application/octet-stream")
                m = re.fullmatch(r"/data/(\w+)/(game|models)", u.path)
                if m and m[1] in SOURCES:
                    return self._send(200, app.data_file(m[1], m[2]), "application/octet-stream")
                if u.path.startswith("/api/"):
                    return self._send(404, {"error": "unknown endpoint (the simulator runs in the page)"})
                rel = u.path.lstrip("/") or "index.html"
                if rel in ("index.html", "kill.html"):
                    return self._send(200, page(rel, app.page_cfg()), "text/html; charset=utf-8")
                f = (WEB_DIR / rel).resolve()
                if WEB_DIR not in f.parents or not f.is_file():
                    return self._send(404, b"not found", "text/plain")
                ctype = "application/wasm" if f.suffix == ".wasm" else mimetypes.guess_type(str(f))[0] or "application/octet-stream"
                if ctype.startswith("text/") or ctype == "application/javascript":
                    ctype += "; charset=utf-8"
                return self._send(200, f.read_bytes(), ctype)
            except (ConnectionError, BrokenPipeError):
                return None
            except Exception as e:
                traceback.print_exc()
                return self._send(500, {"error": f"{type(e).__name__}: {e}"})

        def do_POST(self):
            try:
                u = urlparse(self.path)
                q = {k: v[0] for k, v in parse_qs(u.query).items()}
                if u.path == "/api/import":
                    return self._import(q)
                n = int(self.headers.get("Content-Length") or 0)
                raw = self.rfile.read(n) if n else b""
                m = re.fullmatch(r"/kill/(\w+)\.bin", u.path)
                if (m and m[1] in SOURCES) or u.path == "/api/diff":
                    kind, src = ("kill", m[1]) if m else ("diff", None)
                    ok = raw[:2] == GZIP if kind == "kill" else raw[:1] == b"{"
                    if not ok:
                        return self._send(400, {"error": "that isn't what was asked for"})
                    try:
                        app.put_kept(kind, src, raw, q.get("stamp", ""))
                    except ValueError as e:
                        return self._send(409, {"error": str(e)})
                    return self._send(200, {"ok": True})
                if u.path == "/api/source":
                    try:
                        app.switch((json.loads(raw or b"{}") or {}).get("source"))
                    except ValueError as e:
                        return self._send(400, {"error": str(e)})
                    return self._send(200, {"ok": True, "source": app.source})
                return self._send(404, {"error": "unknown endpoint (the simulator runs in the page)"})
            except (ConnectionError, BrokenPipeError):
                return None
            except Exception as e:
                traceback.print_exc()
                return self._send(500, {"error": f"{type(e).__name__}: {e}"})

        def _import(self, q):
            """Receives a raw export from tools/StudioExporter.lua (possibly in
            parts) when it's pointed at RecoilSim itself instead of an Update
            .bat window. ?target=prod|test picks the data folder. The page picks
            the new data up when it's reloaded."""
            n = int(self.headers.get("Content-Length") or 0)
            chunk = self.rfile.read(n).decode("utf-8")
            part, total = int(q.get("part", 1)), int(q.get("total", 1))
            key = q.get("id", "default")
            target = q.get("target", "prod")
            if target not in SOURCES:
                return self._send(400, {"error": f"unknown target {target!r}"})
            with app.lock:
                parts = app.import_parts.setdefault(key, {})
                parts[part] = chunk
                if len(parts) < total:
                    return self._send(200, {"ok": True, "received": len(parts), "total": total})
                raw = "".join(parts[i] for i in range(1, total + 1))
                app.import_parts.pop(key, None)
            import sys
            tools = str(ROOT / "tools")
            if tools not in sys.path:
                sys.path.insert(0, tools)
            import compact_export
            compact_export.write(json.loads(raw), source_paths(target)[0].parent, channel=target)
            print(f"[RecoilSim] Imported new {target} game data (reload the page to use it)")
            return self._send(200, {"ok": True, "target": target})

    return Handler


class QuietServer(ThreadingHTTPServer):
    daemon_threads = True
    allow_reuse_address = False  # on Windows, True lets two RecoilSims share one port

    def handle_error(self, request, client_address):
        import sys
        if isinstance(sys.exc_info()[1], (ConnectionError, OSError)):
            return  # browser closed the connection; harmless
        super().handle_error(request, client_address)


_CODE_DIR = Path(__file__).resolve().parent
_STARTED = time.time()


def _code_changed() -> bool:
    """True when RecoilSim's Python files were replaced after this server
    started (an update was copied in): it is still running the old code."""
    try:
        return any(p.stat().st_mtime > _STARTED + 1 for p in _CODE_DIR.glob("*.py"))
    except OSError:
        return False


def serve(port=8765, open_browser=True, data_path=None):
    missing = [f for f in ENGINE.values() if not (WEB_DIR / f).is_file()]
    if missing:
        raise SystemExit(f"The simulator engine isn't built (web/{missing[0]} is missing): run  python tools/build_wasm.py")
    app = LocalApp(data_path)
    httpd = None
    for p in range(port, port + 20):
        try:
            httpd = QuietServer(("127.0.0.1", p), make_handler(app))
            port = p
            break
        except OSError:
            continue
    if httpd is None:
        raise SystemExit("Could not find a free port")
    url = f"http://127.0.0.1:{port}/"
    when = (app.infos().get(app.source) or {}).get("exportedAt", "")[:10]
    print(f"[RecoilSim] {'Test place' if app.source == 'test' else 'Live game'} data{f' from {when}' if when else ''}")
    print(f"[RecoilSim] Range is open at {url}  (Ctrl+C to quit)")
    if open_browser:
        import webbrowser
        threading.Timer(0.6, lambda: webbrowser.open(url)).start()
    try:
        httpd.serve_forever()
    except KeyboardInterrupt:
        print("\n[RecoilSim] Bye")
    finally:
        httpd.server_close()
