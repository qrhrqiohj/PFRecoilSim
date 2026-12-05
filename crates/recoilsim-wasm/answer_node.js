// The answers tools/build_site.py puts on the site ready-made (the same for every visitor), from the
// built engine:
//   node answer_node.js <node pkg dir> <game_data.json.gz> <models.json.gz> <host JSON> <out dir> <source> [first.json]
//     writes <out>/catalog.json, <out>/attachments_all.json and <out>/kill.bin (the Kill ranges
//     page's tables, gzipped); with [first.json] (a list of [method, path, body]: what a first visit
//     asks for before the engine is up) also <out>/first.json: {canon(method, path, body): answer}
//   node answer_node.js --diff <node pkg dir> <live game_data.json.gz> <test game_data.json.gz> <out file>
//     writes the changelog live -> test place
"use strict";
const fs = require("fs");
const path = require("path");
const zlib = require("zlib");

const read = (f) => zlib.gunzipSync(fs.readFileSync(f));
const args = process.argv.slice(2);
if (args[0] === "--diff") {
  const [, pkg, oldGame, newGame, out] = args;
  const w = require(path.resolve(pkg, "recoilsim_wasm.js"));
  fs.writeFileSync(out, w.changelog(read(oldGame), read(newGame)));
  process.exit(0);
}
const [pkg, game, models, host, out, source, first] = args;
// a request's key: method, path and the body with its keys sorted (web/hosted/hosted.js: the same)
const canon = (v) => Array.isArray(v) ? `[${v.map(canon).join(",")}]`
  : v && typeof v === "object" ? `{${Object.keys(v).sort().map((k) => `${JSON.stringify(k)}:${canon(v[k])}`).join(",")}}` : JSON.stringify(v);
const w = require(path.resolve(pkg, "recoilsim_wasm.js"));
const eng = new w.RustEngine(read(game), read(models));
eng.set_host(host);
for (const name of ["catalog", "attachments_all"]) {
  const body = eng.request("GET", `/api/${name}`, "{}", new Uint8Array());
  if (eng.code !== 200) {
    console.error(`/api/${name}: ${eng.code} ${Buffer.from(body).toString()}`);
    process.exit(1);
  }
  fs.writeFileSync(path.join(out, `${name}.json`), Buffer.from(body));
}
fs.writeFileSync(path.join(out, "kill.bin"), zlib.gzipSync(eng.kill_profiles(source), { level: 9 }));
if (first) {
  const ans = {};
  for (const [method, p, body] of JSON.parse(fs.readFileSync(first, "utf-8"))) {
    const r = eng.request(method, p, "{}", new TextEncoder().encode(JSON.stringify(body)));
    if (eng.code !== 200) {
      console.error(`${p}: ${eng.code} ${Buffer.from(r).toString()}`);
      process.exit(1);
    }
    ans[`${method} ${p} ${canon(body)}`] = Buffer.from(r).toString();
  }
  fs.writeFileSync(path.join(out, "first.json"), JSON.stringify(ans));
}
