"""Build the hosted RecoilSim (a static site: no server, everything runs in the
visitor's browser) into dist/.

Usage: python tools/build_site.py [output folder]

Every file the pages load has a hash of its contents in its NAME (f/main.1a2b3c.js). A
"?v=" stamp isn't enough: GitHub Pages ignores it, so a page a browser had cached got the
newest script instead of its own (and broke, or could have mixed old and new data).
Only what the site needs is copied: the page, the Rust engine (WebAssembly, built and checked
here: tools/build_wasm.py) and the two data sets. Nothing from this computer (paths, names,
settings) goes in.
"""
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT))
sys.path.insert(0, str(ROOT / "tools"))
OUT = Path(sys.argv[1]) if len(sys.argv) > 1 else ROOT / "dist"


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

# What a first visit asks the engine for before it can show the default gun (the AK-47, nothing
# edited, the page's default settings): answered when the site is built, so the page shows the gun
# while the engine is still downloading (web/hosted/hosted.js matches each request exactly; any
# other request, or these with anything changed, waits for the engine as usual).
FIRST_GUN = "AK47"
FIRST = [
    ["POST", "/api/weapon", {"name": FIRST_GUN, "settings": {}}],
    ["POST", "/api/recoil", {"weapon": FIRST_GUN}],
    ["POST", "/api/stats", {"weapon": FIRST_GUN, "attachments": {}, "distance": 50, "health": 100, "aiming": False, "settings": {}}],
    ["POST", "/api/model", {"weapon": FIRST_GUN, "attachments": {}, "settings": {}}],
]


def ver(data: bytes) -> str:
    return hashlib.sha1(data).hexdigest()[:10]


def main():
    from recoilsim.sources import SOURCES, source_info, source_paths
    if OUT.exists():
        shutil.rmtree(OUT)
    (OUT / "f").mkdir(parents=True)

    def put(name, data: bytes) -> str:
        """Save under a name that contains its hash -> the address to load it from."""
        stem, dot, ext = name.partition(".")
        f = f"f/{stem}.{ver(data)}{dot}{ext}"
        (OUT / f).write_bytes(data)
        return f

    rust = rust_engine()
    cfg = {"rust": {"js": put("recoilsim_wasm.js", rust["js"]), "wasm": put("recoilsim_wasm_bg.wasm", rust["wasm"])},
           "data": {}, "sources": {}, "kill": {}}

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

    from recoilsim.version import version
    cfg["version"] = version()

    # the gun list, the every-attachment list and the Kill ranges page's tables are the same for
    # every visitor: worked out here by the engine, so the page shows them before its engine is up
    cfg["start"] = {}
    for src in cfg["data"]:
        ans = start_answers(src, cfg["sources"], rust["node"])
        cfg["kill"][src] = put(f"{src}-kill.bin", ans.pop("kill"))
        cfg["start"][src] = {k: put(f"{src}-{k}.json", v) for k, v in ans.items()}

    # the changelog between the two data sets never depends on the visitor: made once, here
    if len(cfg["data"]) == len(SOURCES):
        cfg["diff"] = put("diff.json", changelog(rust["node"]))

    js = {}
    for f in sorted((ROOT / "web").glob("*.js")) + sorted((ROOT / "web").glob("*.css")) + sorted((ROOT / "web" / "hosted").glob("*.js")):
        if f.name not in ("hosted.js", "engine-worker.js"):  # both go in other files (below)
            js[f.name] = put(f.name, f.read_bytes())
    # the engine's worker with the engine's JavaScript side in the same file (one download fewer
    # before the engine can start; the worker only loads rust.js itself when it isn't there)
    worker = (ROOT / "web" / "hosted" / "engine-worker.js").read_bytes()
    cfg["worker"] = put("engine-worker.js", b'"use strict";\n' + rust["js"] + b"\n" + worker)
    if "kill-worker.js" in js:
        cfg["killWorker"] = js["kill-worker.js"]
    cfg_js = f"window.HOSTED_CFG={json.dumps(cfg, separators=(',', ':'))};"
    hosted_js = (ROOT / "web" / "hosted" / "hosted.js").read_text(encoding="utf-8")
    assert "</script" not in hosted_js.lower() and "<!--" not in hosted_js
    for page in sorted((ROOT / "web").glob("*.html")):
        h = page.read_text(encoding="utf-8")
        if page.name == "index.html":
            # the page's scripts as one file where the first one was (one download instead of a
            # dozen; as separate scripts they share one global scope too, and every one is strict)
            tags = re.findall(r'<script src="([\w-]+\.js)"></script>', h)
            assert tags and all(t in js for t in tags), tags
            bundle = b"\n;\n".join((ROOT / "web" / t).read_bytes() for t in tags)
            first = h.index(f'<script src="{tags[0]}"></script>')
            for t in tags:
                h = re.sub(rf'<script src="{re.escape(t)}"></script>\r?\n?', "", h, count=1)
            h = (h[:first] + f'<script src="{put("page.js", bundle)}" onerror="heal()"></script>\n'
                 + f'<script src="{js["visitors.js"]}" defer></script>\n' + h[first:])
            # hosted.js in the page itself, first thing: the engine starts downloading at once
            head = f"<script>{cfg_js}\n{hosted_js}</script>"
        else:
            head = f"<script>{cfg_js}</script>"
        h = re.sub(r'(src|href)="([\w-]+\.(?:js|css))"', lambda m: f'{m[1]}="{js[m[2]]}" onerror="heal()"' if m[2] in js else m[0], h)
        h = h.replace('<meta charset="utf-8">', '<meta charset="utf-8">\n' + HEAL + head, 1)
        (OUT / page.name).write_text(h, encoding="utf-8", newline="\n")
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
    """The engine for the site's workers (WebAssembly, tools/build_wasm.py), built now and checked
    against the golden answers (crates/golden/). Needs the Rust toolchain (docs/RUST_PLAN.md)."""
    cargo = Path.home() / ".cargo" / "bin"
    if not (shutil.which("cargo") or (cargo / "cargo.exe").exists() or (cargo / "cargo").exists()):
        sys.exit("The site needs the Rust toolchain to build its engine: see docs/RUST_PLAN.md (phase 0).")
    if os.environ.get("RECOILSIM_SKIP_CHECKS") != "1":  # set for a data-only update in a hurry (build_wasm.py reads it too)
        golden_files()
    pkg = ROOT / "target" / "wasm-pkg"
    r = subprocess.run([sys.executable, str(ROOT / "tools" / "build_wasm.py"), str(pkg)], cwd=ROOT)
    if r.returncode:
        sys.exit("The Rust engine didn't build or doesn't give the golden answers (above).")
    d = pkg / "worker"
    return {"js": (d / "recoilsim_wasm.js").read_bytes(), "wasm": (d / "recoilsim_wasm_bg.wasm").read_bytes(), "node": pkg / "node"}


def fnv(files) -> str:
    """FNV-1a over files (text with CRLF read as LF), as crates/recoilsim-core/examples/golden.rs
    works it out: which engine code and data made the golden files."""
    h = 0xcbf29ce484222325
    for f in files:
        b = f.read_bytes() if f.exists() else b""
        if f.suffix != ".gz":
            b = b.replace(b"\r\n", b"\n")
        for x in f.name.encode() + b"\0" + b + b"\0":
            h = ((h ^ x) * 0x100000001b3) & 0xFFFFFFFFFFFFFFFF
    return f"{h:016x}"


def golden_files():
    """The golden files (the native engine's answers, crates/golden/) for the engine and data as
    they are now, so the WebAssembly build can be checked against them (tools/build_wasm.py):
    - none yet, or only the game data changed: made now (about a minute);
    - only the engine changed: the engine's tests must give the same answers as before;
    - both changed: stop. Make them with the engine as it was first (the data update's answers),
      then build again to check the engine against them."""
    core = ROOT / "crates" / "recoilsim-core"
    engine = fnv(sorted(core.glob("src/*.rs")) + [core / "Cargo.toml", ROOT / "Cargo.lock"])
    data = fnv([ROOT / f for f in ("data/game_data.json.gz", "data/models.json.gz", "data/test/game_data.json.gz", "data/test/models.json.gz")])
    meta_file = ROOT / "crates" / "golden" / "meta.json"
    meta = json.loads(meta_file.read_text(encoding="utf-8")) if meta_file.exists() else None
    cargo = ["cargo", "--quiet"] if shutil.which("cargo") else [str(Path.home() / ".cargo" / "bin" / "cargo"), "--quiet"]
    if meta and meta["engine"] == engine and meta["data"] == data:
        return
    if meta and meta["engine"] != engine and meta["data"] != data:
        sys.exit("Both the engine and the game data changed since the golden files were made. Make them with the engine as "
                 "it was (git stash the engine change; cargo run --release -p recoilsim-core --example golden), put the "
                 "change back, then build again: the engine's tests then check it still gives the same answers.")
    if meta and meta["data"] == data:
        print("The engine changed: checking it still gives the golden answers (cargo test)...", flush=True)
        r = subprocess.run(cargo[:1] + ["test", "--release", "-p", "recoilsim-core"], cwd=ROOT)
        if r.returncode:
            sys.exit("The engine's answers changed (above). If that's meant, make the golden files again "
                     "(cargo run --release -p recoilsim-core --example golden) and build again.")
        meta["engine"] = engine
        meta_file.write_text(json.dumps(meta, indent=2) + "\n", encoding="utf-8")
        return
    print("Making the golden files for this game data (cargo run --example golden)...", flush=True)
    r = subprocess.run(cargo[:1] + ["run", "--release", "-p", "recoilsim-core", "--example", "golden"], cwd=ROOT)
    if r.returncode:
        sys.exit("Couldn't make the golden files (above).")


def start_answers(src, infos, node_pkg):
    """/api/catalog and /api/attachments_all as the site's engine answers them (its data without
    the place name, its game-version list, no version number), and the default gun's answers a
    first visit asks for (FIRST): {name: JSON bytes}."""
    import tempfile
    from recoilsim.sources import source_paths
    g, m = source_paths(src)
    host = {"source": src, "sources": infos, "source_locked": False, "version": None}
    with tempfile.TemporaryDirectory() as tmp:
        game = Path(tmp) / "game_data.json.gz"
        game.write_bytes(without_place(g.read_bytes()))
        first = Path(tmp) / "first-requests.json"
        first.write_text(json.dumps(FIRST), encoding="utf-8")
        r = subprocess.run(["node", str(ROOT / "crates" / "recoilsim-wasm" / "answer_node.js"), str(node_pkg), str(game), str(m),
                            json.dumps(host), tmp, src, str(first)], cwd=ROOT)
        if r.returncode:
            sys.exit(f"couldn't work out the start answers for {src} (above)")
        out = {name: (Path(tmp) / f"{name}.json").read_bytes() for name in ("catalog", "attachments_all", "first")}
        out["kill"] = (Path(tmp) / "kill.bin").read_bytes()
        return out


def changelog(node_pkg) -> bytes:
    """The changelog live -> test place, as the engine words it (JSON)."""
    import tempfile
    from recoilsim.sources import source_paths
    with tempfile.TemporaryDirectory() as tmp:
        out = Path(tmp) / "diff.json"
        r = subprocess.run(["node", str(ROOT / "crates" / "recoilsim-wasm" / "answer_node.js"), "--diff", str(node_pkg),
                            str(source_paths("prod")[0]), str(source_paths("test")[0]), str(out)], cwd=ROOT)
        if r.returncode:
            sys.exit("couldn't work out the changelog (above)")
        return out.read_bytes()


def without_place(raw: bytes) -> bytes:
    """game_data.json.gz without the exporting computer's place file name."""
    import gzip
    d = json.loads(gzip.decompress(raw))
    d["source"] = {"prod": "live game", "test": "test place"}.get(d.get("channel"), "game")
    return gzip.compress(json.dumps(d, separators=(",", ":")).encode(), 9, mtime=0)


if __name__ == "__main__":
    main()
