"""Refresh RecoilSim's game data from Roblox Studio.

    python tools/update.py prod     (UpdateProd.bat)  -> data/game_data.json.gz, data/models.json.gz
    python tools/update.py test     (UpdateTest.bat)  -> data/test/game_data.json.gz, data/test/models.json.gz

It fills in tools/StudioExporter.lua for the chosen target and a free port,
copies it to the clipboard (and saves it as tools/_export_<target>.lua), then
waits for Studio to send the export. Paste the script into Studio's Command
Bar with the right place open: the live game's place for prod, the test place
for test. When the data arrives it is compacted into the data folder; a
running RecoilSim picks the new files up on its own.

Options: --port N (first port to try, default 8790), --raw FILE (compact an
export saved earlier instead of waiting for Studio), --no-clipboard.
"""
from __future__ import annotations

import argparse
import json
import subprocess
import sys
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.parse import parse_qs, urlparse

ROOT = Path(__file__).resolve().parent.parent
TOOLS = ROOT / "tools"
sys.path.insert(0, str(TOOLS))

import compact_export  # noqa: E402

TARGETS = {"prod": ROOT / "data", "test": ROOT / "data" / "test"}
PLACE_IDS = {"prod": "292439477", "test": "299659045"}  # in the place's file name
PLACE = {"prod": "the live game's place (Phantom Forces)", "test": "the TEST place"}


def build_script(target: str, port: int) -> str:
    src = (TOOLS / "StudioExporter.lua").read_text(encoding="utf-8")
    lines = []
    for line in src.splitlines():
        if line.startswith("local TARGET = "):
            line = f'local TARGET = "{target}" -- filled in by update.py'
        elif line.startswith("local PORT = "):
            line = f"local PORT = {port} -- filled in by update.py"
        lines.append(line)
    return "\n".join(lines) + "\n"


def copy_to_clipboard(text: str) -> bool:
    try:
        if sys.platform == "win32":
            # clip.exe reads UTF-16 LE with a BOM correctly
            subprocess.run(["clip"], input=("﻿" + text).encode("utf-16-le"), check=True)
            return True
        for cmd in (["pbcopy"], ["xclip", "-selection", "clipboard"], ["wl-copy"]):
            try:
                subprocess.run(cmd, input=text.encode("utf-8"), check=True)
                return True
            except (OSError, subprocess.CalledProcessError):
                continue
    except (OSError, subprocess.CalledProcessError):
        pass
    return False


def install(raw: dict, target: str) -> None:
    """Compact a raw export into the target's data folder."""
    got = raw.get("target")
    if got and got != target:
        raise SystemExit(f"This export was made for '{got}', not '{target}'. Run Update{got.capitalize()}.bat instead.")
    for other, pid in PLACE_IDS.items():
        if other != target and pid in str(raw.get("source") or ""):
            raise SystemExit(f"That export came from {PLACE[other]} ({raw.get('source')}), not {PLACE[target]}. Nothing was saved.")
    out = TARGETS[target]
    # an export that lost most of the guns means the place couldn't be read properly:
    # keep the data there is rather than replace it with a fraction of it
    have = out / "game_data.json.gz"
    if have.exists():
        import gzip
        try:
            before = len(json.load(gzip.open(have, "rt", encoding="utf-8"))["weapons"])
        except (OSError, ValueError, KeyError):
            before = 0
        got_n = len(raw.get("weapons") or {})
        if before and got_n < before * 0.9:
            raise SystemExit(f"The export has only {got_n} guns, the current {target} data has {before}. The place's gun "
                             f"modules couldn't be read (see Studio's Output window). Nothing was saved.")
    compact_export.write(raw, out, channel=target)
    try:  # the Kill ranges page's data (it's built when first needed otherwise)
        sys.path.insert(0, str(ROOT))
        from recoilsim.killprofiles import ensure
        ensure(target)
    except Exception as e:  # noqa: BLE001
        print(f"  (kill profiles not built yet: {type(e).__name__}: {e}; RecoilSim builds them when you open Kill ranges)")


class OneOwnerServer(ThreadingHTTPServer):
    # On Windows the default (SO_REUSEADDR) lets two windows listen on the SAME port:
    # UpdateProd and UpdateTest run together then swallow each other's uploads.
    allow_reuse_address = False


class Receiver:
    def __init__(self, target):
        self.target = target
        self.parts = {}
        self.done = threading.Event()
        self.error = None
        self.script = None
        self.lock = threading.Lock()

    def handler(self):
        rec = self

        class H(BaseHTTPRequestHandler):
            def log_message(self, *a):
                pass

            def _reply(self, code, payload):
                body = json.dumps(payload).encode()
                self.send_response(code)
                self.send_header("Content-Type", "application/json")
                self.send_header("Content-Length", str(len(body)))
                self.end_headers()
                self.wfile.write(body)

            def do_GET(self):
                if urlparse(self.path).path == "/exporter.lua" and rec.script:
                    body = rec.script.encode("utf-8")
                    self.send_response(200)
                    self.send_header("Content-Type", "text/plain; charset=utf-8")
                    self.send_header("Content-Length", str(len(body)))
                    self.end_headers()
                    self.wfile.write(body)
                    return
                self._reply(200, {"recoilsim_update": rec.target})

            def do_POST(self):
                u = urlparse(self.path)
                if u.path != "/api/import":
                    return self._reply(404, {"error": "not found"})
                q = {k: v[0] for k, v in parse_qs(u.query).items()}
                n = int(self.headers.get("Content-Length") or 0)
                chunk = self.rfile.read(n).decode("utf-8")
                part, total = int(q.get("part", 1)), int(q.get("total", 1))
                tgt = q.get("target", rec.target)
                if tgt != rec.target:
                    print(f"\n  ! Studio sent '{tgt}' data but this window is waiting for '{rec.target}'.")
                    return self._reply(409, {"error": f"expected {rec.target}"})
                with rec.lock:
                    parts = rec.parts.setdefault(q.get("id", "x"), {})
                    parts[part] = chunk
                    print(f"  received part {len(parts)}/{total}", flush=True)
                    if len(parts) < total:
                        return self._reply(200, {"ok": True})
                    raw_text = "".join(parts[i] for i in range(1, total + 1))
                try:
                    install(json.loads(raw_text), rec.target)
                except SystemExit as e:
                    rec.error = str(e)
                    self._reply(409, {"error": rec.error})
                    rec.done.set()
                    return None
                except Exception as e:  # noqa: BLE001
                    rec.error = f"{type(e).__name__}: {e}"
                    self._reply(500, {"error": rec.error})
                    rec.done.set()
                    return None
                self._reply(200, {"ok": True})
                rec.done.set()
                return None

        return H


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("target", choices=sorted(TARGETS))
    ap.add_argument("--port", type=int, default=8790)
    ap.add_argument("--raw", help="compact this raw export JSON instead of waiting for Studio")
    ap.add_argument("--no-clipboard", action="store_true")
    args = ap.parse_args()
    target = args.target

    if args.raw:
        install(json.loads(Path(args.raw).read_text(encoding="utf-8")), target)
        return

    httpd, rec = None, Receiver(target)
    for p in range(args.port, args.port + 30):
        try:
            httpd = OneOwnerServer(("127.0.0.1", p), rec.handler())
            break
        except OSError:
            continue
    if httpd is None:
        raise SystemExit("Could not find a free port")
    port = httpd.server_address[1]
    threading.Thread(target=httpd.serve_forever, daemon=True).start()

    script = build_script(target, port)
    rec.script = script
    saved = TOOLS / f"_export_{target}.lua"
    saved.write_text(script, encoding="utf-8")
    copied = not args.no_clipboard and copy_to_clipboard(script)

    bar = "=" * 70
    print(bar)
    print(f" RecoilSim update: {target.upper()}  (waiting on port {port})")
    print(bar)
    print(f" 1. Open {PLACE[target]} in Roblox Studio (Edit mode is fine).")
    print(" 2. View > Command Bar.")
    if copied:
        print("    (Run one Update window at a time: each one replaces what's on the clipboard.)")
        print(" 3. Click the Command Bar, press Ctrl+V (the exporter is on your clipboard)")
        print("    and press Enter.")
    else:
        print(f" 3. Open {saved.relative_to(ROOT)} , copy all of it into the Command Bar")
        print("    and press Enter.")
    print(" 4. Leave this window open until it says Done. (Ctrl+C cancels.)")
    print(f"    The script is also saved at {saved.relative_to(ROOT)}")
    print(bar, flush=True)

    try:
        while not rec.done.wait(0.5):
            pass
    except KeyboardInterrupt:
        print("\nCancelled - nothing was changed.")
        httpd.shutdown()
        sys.exit(1)
    httpd.shutdown()
    if rec.error:
        print(f"\nFAILED: {rec.error}")
        sys.exit(1)
    print(f"\nDone. {target} data is updated. A running RecoilSim reloads it on its own")
    print("(refresh the browser tab if it's open).")


if __name__ == "__main__":
    main()
