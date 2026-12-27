"""Build the Rust engine for the browser and check it against numpy.

    python tools/build_wasm.py [out dir]      (default: target/wasm-pkg)

Needs the Rust toolchain (rustup, the wasm32-unknown-unknown target) and wasm-bindgen-cli at the
exact version crates/recoilsim-wasm pins (cargo install wasm-bindgen-cli --version <it>).
Writes <out>/web (for pages: ES module + .wasm), <out>/worker (a classic script for web
workers: tools/build_site.py puts it on the site; web/engine/ gets a copy for the local app) and
<out>/node (for checks), then runs
crates/recoilsim-wasm/check_node.js on the build: numpy's random numbers, and the page's
requests, search evaluations, searches, exports, kill tables and changelog against the native
engine's (crates/golden/, examples/golden.rs).
"""
from __future__ import annotations

import os
import re
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
CARGO_BIN = Path.home() / ".cargo" / "bin"


def tool(name):
    found = shutil.which(name) or (str(CARGO_BIN / f"{name}.exe") if (CARGO_BIN / f"{name}.exe").exists() else None)
    if not found:
        sys.exit(f"{name} isn't installed: see docs/RUST_PLAN.md (phase 0)")
    return found


def run(*cmd):
    print("+", " ".join(str(c) for c in cmd))
    subprocess.run([str(c) for c in cmd], cwd=ROOT, check=True)


def main():
    out = Path(sys.argv[1]) if len(sys.argv) > 1 else ROOT / "target" / "wasm-pkg"
    pinned = re.search(r'wasm-bindgen = "=([\d.]+)"', (ROOT / "crates/recoilsim-wasm/Cargo.toml").read_text(encoding="utf-8"))[1]
    wb = tool("wasm-bindgen")
    have = subprocess.run([wb, "--version"], capture_output=True, text=True).stdout.split()[-1]
    if have != pinned:
        sys.exit(f"wasm-bindgen-cli is {have}, the crate needs {pinned}: cargo install wasm-bindgen-cli --version {pinned}")
    os.environ["PATH"] = f"{CARGO_BIN}{os.pathsep}{os.environ.get('PATH', '')}"
    # the .wasm keeps source paths for its error messages: this computer's folders (and so the
    # user's name) must not go on the site
    cargo_home = Path(os.environ.get("CARGO_HOME") or Path.home() / ".cargo")
    rustup_home = Path(os.environ.get("RUSTUP_HOME") or Path.home() / ".rustup")
    os.environ["RUSTFLAGS"] = " ".join(f"--remap-path-prefix={p}={to}" for p, to in (
        (cargo_home, "/cargo"), (rustup_home, "/rustup"), (ROOT, "/recoilsim"), (Path.home(), "/home")))
    run(tool("cargo"), "build", "-p", "recoilsim-wasm", "--target", "wasm32-unknown-unknown", "--release")
    wasm = ROOT / "target" / "wasm32-unknown-unknown" / "release" / "recoilsim_wasm.wasm"
    leaks = [s for s in {str(Path.home()), Path.home().name, str(ROOT)} if s.encode() in wasm.read_bytes()]
    if leaks:
        sys.exit(f"the built .wasm still contains {leaks}: it mustn't go on the site")
    # web: ES module for pages; worker: a classic script for importScripts() (the site's workers);
    # node: for the checks
    for target, flag in (("web", "web"), ("worker", "no-modules"), ("node", "nodejs")):
        d = out / target
        shutil.rmtree(d, ignore_errors=True)
        run(wb, wasm, "--target", flag, "--out-dir", d)
    if os.environ.get("RECOILSIM_SKIP_CHECKS") == "1":
        print("RECOILSIM_SKIP_CHECKS=1: the build was not checked against the golden files")
    else:
        run("node", ROOT / "crates" / "recoilsim-wasm" / "check_node.js", out / "node")
    # the local app's copy (python run.py loads it; kept in the repository so the app runs without
    # the Rust toolchain)
    eng = ROOT / "web" / "engine"
    eng.mkdir(exist_ok=True)
    for f in ("recoilsim_wasm.js", "recoilsim_wasm_bg.wasm"):
        shutil.copyfile(out / "worker" / f, eng / f)
    size = (out / "web" / "recoilsim_wasm_bg.wasm").stat().st_size
    print(f"built {out / 'web'} and web/engine ({size / 1024:.0f} KB of wasm)")


if __name__ == "__main__":
    main()
