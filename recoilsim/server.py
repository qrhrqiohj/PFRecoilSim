"""Local web server: serves the range UI and a small JSON API."""
from __future__ import annotations

import copy
import gzip
import json
import math
import mimetypes
import threading
import time
import traceback
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.parse import parse_qs, urlparse

from . import webapi
from .gamedata import SOURCES, source_paths
from .webapi import App, Cancelled, _clean  # noqa: F401  (tests and tools import them from here)


WEB_DIR = Path(__file__).resolve().parent.parent / "web"


def make_handler(app: App):
    class Handler(BaseHTTPRequestHandler):
        server_version = "RecoilSim/1.0"

        def log_message(self, fmt, *args):
            pass  # keep the console quiet

        def _send(self, code, payload, ctype="application/json"):
            if ctype == "application/json":
                data = json.dumps(payload, separators=(",", ":")).encode()
            else:
                data = payload
            accept = self.headers.get("Accept-Encoding", "")
            gz = "gzip" in accept and len(data) > 2048
            if gz:
                data = gzip.compress(data, 5)
            self.send_response(code)
            self.send_header("Content-Type", ctype)
            self.send_header("Content-Length", str(len(data)))
            self.send_header("Cache-Control", "no-store")
            if gz:
                self.send_header("Content-Encoding", "gzip")
            try:
                self.end_headers()
                self.wfile.write(data)
            except (ConnectionError, OSError):
                # the page went away (closed / reloaded / request replaced): nothing to do
                self.close_connection = True

        def _reply(self, r):
            """A webapi answer -> HTTP."""
            if len(r) == 2:
                return self._send(r[0], r[1])
            code, data, ctype, extra = r
            self.send_response(code)
            self.send_header("Content-Type", ctype)
            self.send_header("Content-Length", str(len(data)))
            for k, v in extra.items():
                self.send_header(k, v)
            try:
                self.end_headers()
                self.wfile.write(data)
            except (ConnectionError, OSError):
                self.close_connection = True

        def do_GET(self):
            try:
                u = urlparse(self.path)
                q = {k: v[0] for k, v in parse_qs(u.query).items()}
                if u.path == "/api/stale":
                    return self._send(200, {"stale": _code_changed()})
                if u.path == "/api/kill_info":
                    from .gamedata import source_info
                    infos = {k: source_info(k) for k in SOURCES}
                    return self._send(200, {"sources": infos, "kill": {k: f"kill/{k}.bin" for k, v in infos.items() if v["available"]}})
                if u.path.startswith("/kill/") and u.path[6:-4] in SOURCES and u.path.endswith(".bin"):
                    from .killprofiles import ensure
                    return self._reply((200, ensure(u.path[6:-4]), "application/octet-stream", {"Cache-Control": "no-store"}))
                if u.path.startswith("/api/"):
                    return self._reply(webapi.handle(app, "GET", u.path, q))
                # static files
                rel = u.path.lstrip("/") or "index.html"
                f = (WEB_DIR / rel).resolve()
                if WEB_DIR not in f.parents and f != WEB_DIR or not f.is_file():
                    return self._send(404, b"not found", "text/plain")
                ctype = mimetypes.guess_type(str(f))[0] or "application/octet-stream"
                if ctype.startswith("text/") or ctype in ("application/javascript",):
                    ctype += "; charset=utf-8"
                return self._send(200, f.read_bytes(), ctype)
            except Cancelled:
                return self._send(409, {"error": "cancelled"})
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
                return self._reply(webapi.handle(app, "POST", u.path, q, self.rfile.read(n) if n else b""))
            except (ConnectionError, BrokenPipeError):
                return None
            except Exception as e:
                traceback.print_exc()
                return self._send(500, {"error": f"{type(e).__name__}: {e}"})

        def _import(self, q):
            """Receives a raw export from tools/StudioExporter.lua (possibly in
            parts) when it's pointed at RecoilSim itself instead of an Update
            .bat window. ?target=prod|test picks the data folder."""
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
            tools = str(Path(__file__).resolve().parent.parent / "tools")
            if tools not in sys.path:
                sys.path.insert(0, tools)
            import compact_export
            compact_export.write(json.loads(raw), source_paths(target)[0].parent, channel=target)
            if target == app.source and not app.fixed_path:
                with app.lock:
                    app.load()
            print(f"[RecoilSim] Imported new {target} game data")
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


_CODE_DIR = __import__("pathlib").Path(__file__).resolve().parent
_STARTED = time.time()


def _code_changed() -> bool:
    """True when RecoilSim's Python files were replaced after this server
    started (an update was copied in): it is still running the old code."""
    try:
        return any(p.stat().st_mtime > _STARTED + 1 for p in _CODE_DIR.glob("*.py"))
    except OSError:
        return False


def serve(port=8765, open_browser=True, data_path=None):
    app = App(data_path)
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
    print(f"[RecoilSim] {len(app.gd.weapon_names())} weapons loaded ({'test place' if app.source == 'test' else 'live game'} data)")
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
        app.jobs.reset_pool()
