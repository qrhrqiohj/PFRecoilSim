/* The WebAssembly build against numpy's own numbers (crates/recoilsim-core/tests/data/numpy_rng.json):
   same check as the Rust tests, but through the compiled .wasm and its JS bindings.
     node crates/recoilsim-wasm/check_node.js <dir with the wasm-bindgen --target nodejs output> */
"use strict";
const path = require("path");
const fs = require("fs");
const dir = path.resolve(process.argv[2] || "pkg-node");
const w = require(path.join(dir, "recoilsim_wasm.js"));
const golden = JSON.parse(fs.readFileSync(path.join(__dirname, "..", "recoilsim-core", "tests", "data", "numpy_rng.json"), "utf8"));

// a seed of any size -> its 32-bit words, least significant first
const words = (s) => { let n = BigInt(s); const out = []; do { out.push(Number(n & 0xffffffffn)); n >>= 32n; } while (n > 0n); return Uint32Array.from(out); };
const bits = (x) => { const b = new DataView(new ArrayBuffer(8)); b.setFloat64(0, x, true); return b.getBigUint64(0, true).toString(); };

let bad = 0, checked = 0;
for (const c of golden.cases) {
  const ws = words(c.seed);
  const r = w.numpy_random(ws, c.random.length);
  r.forEach((x, i) => { checked++; if (bits(x) !== c.random[i]) { bad++; console.log(`seed ${c.seed} random[${i}]: ${bits(x)} != ${c.random[i]}`); } });
  for (const [key, high] of [["integers_100000", 100000], ["integers_3000", 3000]]) {
    const got = Array.from(w.numpy_integers(ws, 0n, BigInt(high), c[key].length), Number);
    got.forEach((x, i) => { checked++; if (x !== c[key][i]) { bad++; console.log(`seed ${c.seed} ${key}[${i}]: ${x} != ${c[key][i]}`); } });
  }
}
console.log(`engine ${w.engine_version()}: ${checked} numbers checked, ${bad} different`);
process.exit(bad ? 1 : 0);
