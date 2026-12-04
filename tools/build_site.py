"""Build the hosted RecoilSim (a static site: no server, everything runs in the
visitor's browser) into dist/.

Usage: python tools/build_site.py [output folder]

Every file the pages load has a hash of its contents in its NAME (f/main.1a2b3c.js). A
"?v=" stamp isn't enough: GitHub Pages ignores it, so a page a browser had cached got the
newest script instead of its own (and broke, or could have mixed old and new data).
Only what the site needs is copied: the page, the Python engine and the two data
sets. Nothing from this computer (paths, names, settings) goes in.
"""
import hashlib
import io
import json
import re
import os
import shutil
import subprocess
import sys
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT))
sys.path.insert(0, str(ROOT / "tools"))
OUT = Path(sys.argv[1]) if len(sys.argv) > 1 else ROOT / "dist"
PYODIDE = "https://cdn.jsdelivr.net/pyodide/v0.28.3/full/"
ENGINE = ("__init__", "analysis", "export", "gamedata", "lua", "models", "modifiers", "optimizer", "recoil_edit",
          "recoil_fit", "simulate", "springs", "stat_edit", "stat_lua", "statdefs", "webapi")


# A page whose files can't be found (cached too long ago, or opened mid-deploy) gets
# itself and its files again past the cache, once: browsers remember a "not found" for
# 10 minutes too. If that doesn't help it says so instead of looping or sitting there.
HEAL_JS = r"""window.heal = window.heal || function () {
  if (window.healing) return true;
  var ok = false, k = "recoilsim.heal";
  try { var t = +sessionStorage.getItem(k) || 0; ok = Date.now() - t > 60000; if (ok) sessionStorage.setItem(k, Date.now()); } catch (e) { ok = false; }
  if (!ok) {
    var say = function () {
      if (document.getElementById("healMsg")) return;
      var d = document.createElement("div"); d.id = "healMsg"; d.textContent = "RecoilSim couldn't load all of its files. It may be updating: wait a minute, then refresh (Ctrl+F5).";
      d.style.cssText = "position:fixed;z-index:9999;left:50%;top:24px;transform:translateX(-50%);max-width:90vw;padding:12px 18px;border:1px solid #ff6b6b;border-radius:10px;background:#1a1214;color:#ffd9d9;font:14px system-ui";
      document.body.appendChild(d);
    };
    if (document.body) say(); else addEventListener("DOMContentLoaded", say);
    return false;
  }
  window.healing = true;
  var again = function (u) { return fetch(u, { cache: "reload" }); };
  again(location.href.split("#")[0]).then(function (r) { return r.text(); }).then(function (h) {
    var fs = h.match(/f\/[\w.-]+\.(?:js|css|zip|bin|json|wasm)/g) || [], seen = {};
    return Promise.all(fs.filter(function (f) { return !seen[f] && (seen[f] = 1); }).map(function (f) { return again(new URL(f, document.baseURI)).catch(function () {}); }));
  }).catch(function () {}).then(function () { location.reload(); });
  return true;
};
"""
HEAL = f"<script>{HEAL_JS}</script>\n"


def ver(data: bytes) -> str:
    return hashlib.sha1(data).hexdigest()[:10]


def main():
    from recoilsim.gamedata import SOURCES, source_info, source_paths
    if OUT.exists():
        shutil.rmtree(OUT)
    (OUT / "f").mkdir(parents=True)

    def put(name, data: bytes) -> str:
        """Save under a name that contains its hash -> the address to load it from."""
        stem, dot, ext = name.partition(".")
        f = f"f/{stem}.{ver(data)}{dot}{ext}"
        (OUT / f).write_bytes(data)
        return f

    buf = io.BytesIO()
    with zipfile.ZipFile(buf, "w", zipfile.ZIP_DEFLATED) as z:
        for m in ENGINE:  # fixed timestamps: the same code always gives the same file
            z.writestr(zipfile.ZipInfo(f"recoilsim/{m}.py", (2026, 1, 1, 0, 0, 0)),
                       (ROOT / "recoilsim" / f"{m}.py").read_text(encoding="utf-8"), zipfile.ZIP_DEFLATED)
    cfg = {"pyodide": PYODIDE, "engine": put("engine.zip", buf.getvalue()), "data": {}, "sources": {}, "kill": {}}

    for src in SOURCES:
        info = source_info(src)
        info.pop("source", None)  # the place file's name on the exporting computer
        cfg["sources"][src] = info
        if not info["available"]:
            continue
        g, m = source_paths(src)
        files = {"game": ("game_data.bin", g), "models": ("models.bin", m)}
        cfg["data"][src] = {}
        for k, (name, p) in files.items():
            raw = p.read_bytes()
            if k == "game":
                raw = without_place(raw)
            cfg["data"][src][k] = put(f"{src}-{name}", raw)  # .bin: servers must not unpack the gzip on the way
        try:
            from recoilsim.killprofiles import ensure
            cfg["kill"][src] = put(f"{src}-kill.bin", ensure(src))
        except ImportError:
            pass

    # the changelog between the two data sets never depends on the visitor: made once, here
    if len(cfg["data"]) == len(SOURCES):
        from recoilsim.diff import changelog_for_sources
        cfg["diff"] = put("diff.json", json.dumps(changelog_for_sources(), ensure_ascii=False, separators=(",", ":")).encode())
    from recoilsim.version import version
    cfg["version"] = version()

    rust = rust_engine()
    if rust:
        cfg["rust"] = {"js": put("recoilsim_wasm.js", rust["js"]), "wasm": put("recoilsim_wasm_bg.wasm", rust["wasm"])}
        # with the Rust engine the page starts without Python: the two answers it can't give are
        # the same for every visitor, so they're worked out here
        cfg["start"] = {}
        for src in cfg["data"]:
            ans = start_answers(src, cfg["sources"])
            cfg["start"][src] = {k: put(f"{src}-{k}.json", v) for k, v in ans.items()}

    js = {}
    for f in sorted((ROOT / "web").glob("*.js")) + sorted((ROOT / "web").glob("*.css")) + sorted((ROOT / "web" / "hosted").glob("*.js")):
        js[f.name] = put(f.name, f.read_bytes())
    cfg["worker"] = js["engine-worker.js"]
    if "kill-worker.js" in js:
        cfg["killWorker"] = js["kill-worker.js"]
    boot = HEAL + f"<script>window.HOSTED_CFG={json.dumps(cfg, separators=(',', ':'))}</script>\n"
    for page in sorted((ROOT / "web").glob("*.html")):
        h = page.read_text(encoding="utf-8")
        h = re.sub(r'(src|href)="([\w-]+\.(?:js|css))"', lambda m: f'{m[1]}="{js[m[2]]}" onerror="heal()"' if m[2] in js else m[0], h)
        tag = boot + (f'<script src="{js["hosted.js"]}" onerror="heal()"></script>\n'
                      f'<script src="{js["visitors.js"]}" defer></script>\n' if page.name == "index.html" else "")
        h = h.replace('<meta charset="utf-8">', '<meta charset="utf-8">\n' + HEAL.rstrip(), 1)
        i = h.index('<script src="')
        (OUT / page.name).write_text(h[:i] + tag.replace(HEAL, "") + h[i:], encoding="utf-8", newline="\n")
    # pages cached from before the hashed names still ask for these: send them to the new page
    for f in sorted((ROOT / "web").glob("*.js")) + [ROOT / "web" / "hosted" / "hosted.js"]:
        rel = f.relative_to(ROOT / "web")
        if f.name != "kill-worker.js":
            (OUT / rel).parent.mkdir(exist_ok=True)
            (OUT / rel).write_text("/* an old cached page asked for this: fetch the current one */\n" + HEAL_JS + "heal();\n", encoding="utf-8")
    (OUT / ".nojekyll").write_text("")
    total = sum(f.stat().st_size for f in OUT.rglob("*") if f.is_file())
    print(f"built {OUT} ({total / 1e6:.1f} MB): " + ", ".join(f"{s} data {cfg['sources'][s].get('exportedAt', '-')[:10]}" for s in cfg["data"]))


def rust_engine():
    """The Rust engine for the site's workers (WebAssembly, tools/build_wasm.py), built now and
    checked against the Python engine's own answers. None (Python does everything) when the Rust
    toolchain isn't on this computer or RECOILSIM_NO_RUST=1; an error when it doesn't agree."""
    if os.environ.get("RECOILSIM_NO_RUST") == "1":
        print("RECOILSIM_NO_RUST=1: the site's Python engine does everything")
        return None
    cargo = Path.home() / ".cargo" / "bin"
    if not (shutil.which("cargo") or (cargo / "cargo.exe").exists() or (cargo / "cargo").exists()):
        print("warning: no Rust toolchain (docs/RUST_PLAN.md): the site's Python engine does everything")
        return None
    import golden
    have = (ROOT / "crates" / "golden" / "engine_hash.txt")
    if not have.exists() or have.read_text(encoding="utf-8").strip() != golden.engine_hash():
        sys.exit("The Python engine changed since the golden files were made: run `python tools/golden.py sim`, "
                 "`cargo test --release -p recoilsim-core` (fix the Rust engine until they pass), then build again.\n"
                 "(RECOILSIM_NO_RUST=1 builds the site without the Rust engine.)")
    pkg = ROOT / "target" / "wasm-pkg"
    r = subprocess.run([sys.executable, str(ROOT / "tools" / "build_wasm.py"), str(pkg)], cwd=ROOT)
    if r.returncode:
        sys.exit("The Rust engine didn't build or doesn't give the Python engine's answers (above).")
    d = pkg / "worker"
    return {"js": (d / "recoilsim_wasm.js").read_bytes(), "wasm": (d / "recoilsim_wasm_bg.wasm").read_bytes()}


def start_answers(src, infos):
    """/api/catalog and /api/attachments_all as the site's Python engine answers them (its data
    without the place name, its game-version list, no version number): {name: JSON bytes}."""
    import tempfile
    from recoilsim import webapi
    from recoilsim.gamedata import source_paths
    g, m = source_paths(src)
    saved = webapi.source_paths, webapi.read_source, webapi.source_info
    with tempfile.TemporaryDirectory() as tmp:
        game = Path(tmp) / "game_data.json.gz"
        game.write_bytes(without_place(g.read_bytes()))
        webapi.source_paths = lambda s: (game, m)
        webapi.read_source = lambda: src
        webapi.source_info = lambda k: infos.get(k) or {"available": False}
        try:
            app = webapi.App()
            app.version = None
            out = {}
            for name in ("catalog", "attachments_all"):
                code, payload = webapi.handle(app, "GET", f"/api/{name}", {}, b"")[:2]
                if code != 200 or app.source != src:
                    sys.exit(f"couldn't work out /api/{name} for {src}: {payload}")
                out[name] = json.dumps(payload, separators=(",", ":")).encode()
            return out
        finally:
            webapi.source_paths, webapi.read_source, webapi.source_info = saved


def without_place(raw: bytes) -> bytes:
    """game_data.json.gz without the exporting computer's place file name."""
    import gzip
    d = json.loads(gzip.decompress(raw))
    d["source"] = {"prod": "live game", "test": "test place"}.get(d.get("channel"), "game")
    return gzip.compress(json.dumps(d, separators=(",", ":")).encode(), 9, mtime=0)


if __name__ == "__main__":
    main()
