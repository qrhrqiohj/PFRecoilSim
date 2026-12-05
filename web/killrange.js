/* Kill ranges page: the user's spec (columns, rules, filters) -> kill-worker.js -> table.
   The whole spec lives in the address bar, so any table can be linked to. Works the
   same in the local app and on the hosted site (HOSTED_CFG, written by build_site.py). */
(function () {
  "use strict";
  const $ = (id) => document.getElementById(id), H = window.HOSTED_CFG || null;
  const esc = (s) => String(s).replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" }[c]));
  const CLASSES = ["ASSAULT RIFLE", "BATTLE RIFLE", "CARBINE", "SHOTGUN", "PDW", "DMR", "LMG", "SNIPER RIFLE", "PISTOLS", "MACHINE PISTOLS", "REVOLVERS", "OTHER"];
  const NAME = { "ASSAULT RIFLE": "Assault rifles", "BATTLE RIFLE": "Battle rifles", CARBINE: "Carbines", SHOTGUN: "Shotguns", PDW: "PDWs", DMR: "DMRs", LMG: "LMGs", "SNIPER RIFLE": "Sniper rifles", PISTOLS: "Pistols", "MACHINE PISTOLS": "Machine pistols", REVOLVERS: "Revolvers", OTHER: "Other" };
  const PRIMARY = new Set(CLASSES.slice(0, 8)), SLOTS = ["Optics", "Barrel", "Underbarrel", "Other", "Ammo"], MAX = 2000, BAR = 250, PAGE = 400;
  const num = (n, one, many) => `${n} ${n === 1 ? one : many}`;
  const auto = (c) => [c.h && num(c.h, "Head", "Head"), c.t && num(c.t, "Torso", "Torso"), c.l && num(c.l, "Limb", "Limb")].filter(Boolean).join(" + ") || "Empty";
  const col = (h, t, l) => ({ h, t, l, on: true, name: "" });
  // n shots: every torso / limb mix, then all to the head
  const preset = (n) => [...Array.from({ length: n + 1 }, (_, i) => col(0, n - i, i)), col(n, 0, 0)];
  const SHORT = { pel: ["Skip shotguns and pellet ammo"], semi: ["Skip rifles without auto or burst"], gyro: ["Skip Gyrojets"], joke: ["Skip blanks, darts and rubber"], best: ["Only each gun's best, default and conversions"] };
  const INC = { sup: ["Suppressors"], joke: ["Joke attachments"], admin: ["Admin, golden and test-only guns"], rest: ["Restricted attachment pairs"] };
  const MODES = { auto: ["Full auto"], burst: ["Burst"], other: ["Semi and everything else"] };
  const SHOW = { atts: ["Attachments"], rank: ["Unlock rank"], modes: ["Fire modes"], rate: ["Fire rate"], bars: ["Range bars"] };
  const DEF = () => ({ src: "prod", cols: preset(2), short: true, sl: { pel: 1, semi: 1, gyro: 1, joke: 1, best: 1 }, inc: { sup: 0, joke: 0, admin: 0, rest: 0 }, health: 100, aim: "aim", spread: "pellets", chance: 0.8, runs: 1200, reach: "best", need: "any", minR: "", minF: "", modes: { auto: 1, burst: 1, other: 1 }, show: { atts: 1, rank: 1, modes: 1, rate: 1, bars: 1 }, group: "all", q: "", sort: null, dir: 1 });
  let S = DEF(), rows = [], shown = PAGE, sources = {}, kill = {}, run = 0, table = [];

  /* ---------------------------------------------------------------- the address bar */
  const bits = (o) => Object.values(o).map((v) => (v ? 1 : 0)).join("");
  const unbits = (o, s) => { Object.keys(o).forEach((k, i) => { if (s[i] === "0" || s[i] === "1") o[k] = +s[i]; }); };
  function hash() {
    const d = DEF(), h = new URLSearchParams(), put = (k, v, dv) => { if (String(v) !== String(dv)) h.set(k, v); };
    h.set("data", S.src);
    const cs = (x) => x.map((c) => `${c.h}.${c.t}.${c.l}${c.on ? "" : "!"}${c.name ? `~${encodeURIComponent(c.name)}` : ""}`).join(",");
    put("cols", cs(S.cols), cs(d.cols)); put("short", +S.short, 1);
    for (const k of ["sl", "inc", "modes", "show"]) put(k, bits(S[k]), bits(d[k]));
    for (const k of ["health", "aim", "spread", "chance", "runs", "reach", "need", "minR", "minF", "group", "q"]) put(k, S[k], d[k]);
    if (S.sort !== null) h.set("sort", `${S.sort}${S.dir < 0 ? "-" : ""}`);
    return `#${h.toString().replace(/%2C/g, ",")}`;
  }
  function readHash() {
    const h = new URLSearchParams(location.hash.slice(1)), d = DEF(), n = (k, lo, hi) => { const v = parseFloat(h.get(k)); return Number.isFinite(v) ? Math.min(hi, Math.max(lo, v)) : null; };
    S = d;
    if (["prod", "test"].includes(h.get("data"))) S.src = h.get("data");
    if (h.get("cols")) {
      const cs = h.get("cols").split(",").slice(0, 24).map((t) => { const m = /^(\d{1,2})\.(\d{1,2})\.(\d{1,2})(!?)(?:~(.*))?$/.exec(t); if (!m) return null; let name = ""; try { name = m[5] ? decodeURIComponent(m[5]).slice(0, 40) : ""; } catch (e) { /* bad escape */ } return { h: Math.min(20, +m[1]), t: Math.min(20, +m[2]), l: Math.min(20, +m[3]), on: !m[4], name }; }).filter(Boolean);
      if (cs.length) S.cols = cs;
    }
    if (h.has("short")) S.short = h.get("short") !== "0";
    for (const k of ["sl", "inc", "modes", "show"]) if (h.has(k)) unbits(S[k], h.get(k));
    if (n("health", 1, 1000) !== null) S.health = n("health", 1, 1000);
    if (n("chance", 0.01, 1) !== null) S.chance = n("chance", 0.01, 1);
    for (const [k, ok] of [["aim", ["aim", "hip"]], ["spread", ["pellets", "all", "none"]], ["runs", ["600", "1200", "3000"]], ["reach", ["best", "none"]], ["need", ["any", "all"]], ["group", ["all", "p", "s", ...CLASSES]]]) if (ok.includes(h.get(k))) S[k] = h.get(k);
    for (const k of ["minR", "minF"]) if (n(k, 0, 5000) !== null) S[k] = n(k, 0, 5000);
    S.q = (h.get("q") || "").slice(0, 80);
    const so = /^(gun|rate|rank|\d{1,2})(-?)$/.exec(h.get("sort") || "");
    if (so) { S.sort = /^\d/.test(so[1]) ? +so[1] : so[1]; S.dir = so[2] ? -1 : 1; }
  }
  const writeHash = () => history.replaceState(null, "", hash());

  /* ---------------------------------------------------------------- working it out */
  const active = () => S.cols.filter((c) => c.on && c.h + c.t + c.l > 0);
  const N = Math.max(1, Math.min(6, (navigator.hardwareConcurrency || 4) - 1));
  let pool = [];
  const worker = () => new Worker(new URL(H ? H.killWorker : "kill-worker.js", document.baseURI));
  function msg(t, err) { const m = $("msg"); m.textContent = t || ""; m.classList.toggle("hidden", !t); m.classList.toggle("err", !!err); }
  // the local app works a data set's tables out with the engine, once per game update, and keeps
  // them (the site has them ready-made)
  const ready = {};
  function ensure(src) {
    if (!(H && H.local)) return Promise.resolve();
    const abs = (p) => new URL(p, document.baseURI).href, url = abs(kill[src]);
    return ready[src] || (ready[src] = (async () => {
      const r = await fetch(url);
      if (r.status === 200) return;
      if (r.status !== 202) throw new Error(`couldn't load the gun data (${r.status})`);
      const { stamp } = await r.json();
      msg("Working out every gun setup for this game update (once, a few seconds)…");
      const data = await new Promise((ok, bad) => {
        const w = new Worker(abs(H.worker));
        const done = (f, v) => { w.terminate(); f(v); };
        w.onmessage = ({ data: m }) => { if (m.t === "kill") done(ok, m.data); else if (m.t === "fail") done(bad, new Error(m.error)); };
        w.onerror = (e) => done(bad, new Error(e.message || "the engine couldn't start"));
        w.postMessage({ t: "boot", cfg: { role: "kill", source: src, host: {}, data: { game: abs(H.data[src].game), models: abs(H.data[src].models) }, rust: { js: abs(H.rust.js), wasm: abs(H.rust.wasm) } } });
      });
      const p = await fetch(`${url}?stamp=${encodeURIComponent(stamp)}`, { method: "POST", body: data });
      if (!p.ok) throw new Error(((await p.json().catch(() => ({}))).error) || `couldn't keep the tables (${p.status})`);
    })().catch((e) => { delete ready[src]; throw e; }));
  }
  let calcKey = "", timer = null;
  function calc() {
    clearTimeout(timer);
    const cols = active().map(({ h, t, l }) => ({ h, t, l })), spec = { cols, health: +S.health, chance: +S.chance, aim: S.aim, spread: S.spread, runs: +S.runs, reach: S.reach, sup: !!S.inc.sup, joke: !!S.inc.joke, admin: !!S.inc.admin, rest: !!S.inc.rest, nopel: !!(S.short && S.sl.pel) };
    const key = JSON.stringify([S.src, spec]);
    if (key === calcKey) return render();
    calcKey = key;
    const id = ++run;
    if (!cols.length) { rows = []; $("prog").classList.add("hidden"); msg("Turn on at least one kill with at least one hit."); return render(); }
    if (!kill[S.src]) { rows = []; msg("That game data isn't available.", true); return render(); }
    if (H && H.local && !ready[S.src + "!"]) {
      ensure(S.src).then(() => { ready[S.src + "!"] = true; if (id === run) { calcKey = ""; calc(); } }, (e) => { if (id === run) fail(e.message); });
      $("tbl").parentElement.classList.add("stale");
      return;
    }
    // pellets take real work: share the guns out over several workers. Everything else is instant.
    const parts = spec.nopel && spec.spread !== "all" ? 1 : N;
    while (pool.length < parts) pool.push(worker());
    $("tbl").parentElement.classList.add("stale"); msg(rows.length ? "" : "Working out every setup…");
    const got = [], prog = new Array(parts).fill(0); let left = parts;
    const url = new URL(kill[S.src], document.baseURI).href;
    for (let i = 0; i < parts; i++) {
      pool[i].onerror = (e) => { if (id === run) fail(e.message || "the calculation couldn't start"); };
      pool[i].onmessage = ({ data: m }) => {
        if (m.id !== run) return;
        if (m.t === "progress") { prog[i] = m.done / Math.max(1, m.total); $("prog").classList.remove("hidden"); $("prog").firstElementChild.style.width = `${(prog.reduce((a, b) => a + b) / parts * 100).toFixed(1)}%`; }
        else if (m.t === "fail") fail(m.error);
        else if (m.t === "rows") { got.push(...m.rows); prog[i] = 1; if (!--left) { rows = got; $("prog").classList.add("hidden"); $("tbl").parentElement.classList.remove("stale"); render(); } }
      };
      pool[i].postMessage({ t: "run", id, url, spec: { ...spec, part: i, parts } });
    }
  }
  function fail(e) { if (H && /\(404\)|couldn't start/.test(e) && window.heal && window.heal()) return; calcKey = ""; rows = []; $("prog").classList.add("hidden"); $("tbl").parentElement.classList.remove("stale"); msg(`Couldn't work out the table: ${e}`, true); render(); }
  const soon = () => { writeHash(); clearTimeout(timer); timer = setTimeout(calc, 120); };

  /* ---------------------------------------------------------------- short list, filters, order */
  const isAuto = (r) => r.m.includes("AUTO"), isBurst = (r) => r.m.some((m) => m.startsWith("BURST"));
  const NOVEL = /blank|dart|rubber/i, GYRO = /gyrojet/i;
  const conv = (r) => [r.w, r.g, ...r.a.map((a, i) => (a && a.v && a.c === "Conversions" ? `${i}:${a.n}` : "")).filter(Boolean)].join("|");
  function eligible(r) {
    const sl = S.sl, other = r.c === "OTHER";
    if (sl.gyro && (GYRO.test(r.w) || GYRO.test(r.g))) return false;
    if (sl.pel && (r.c === "SHOTGUN" || r.pel > 1 || (other && r.t === "SHOTGUN"))) return false;
    if (sl.joke && r.a.some((a) => a && (NOVEL.test(a.d) || NOVEL.test(a.n)))) return false;
    if (sl.semi && (PRIMARY.has(r.c) || (other && (r.t === "SNIPER" || r.t === "DMR"))) && !isAuto(r) && !isBurst(r)) return false;
    return true;
  }
  const cmpK = (a, b) => { for (let i = 0; i < a.length; i++) if (Math.abs(a[i] - b[i]) > 1e-9) return b[i] - a[i]; return 0; };
  const tier = (a, b) => cmpK(a.k, b.k) || a.g.localeCompare(b.g) || a.vk.localeCompare(b.vk);
  function dropRepeats(list) {   // a simpler setup of the same gun already has the same ranges and fire modes
    const by = new Map();
    for (const r of list) { const k = `${r.w}|${r.m}|${r.b.map(text)}`; if (!by.has(k)) by.set(k, []); by.get(k).push(r); }
    const set = (r) => r.a.map((a, i) => (a && a.v ? `${i}:${a.n}` : "")).filter(Boolean), out = [];
    for (const g of by.values()) { const s = g.map((r) => new Set(set(r))); g.forEach((r, i) => { if (!s.some((o, j) => j !== i && o.size < s[i].size && [...o].every((x) => s[i].has(x)))) out.push(r); }); }
    return out;
  }
  function listed() {
    let l = dropRepeats(rows).sort(tier);
    if (S.short) {
      l = l.filter(eligible);
      if (S.sl.best) { const seen = new Set(); l = l.filter((r) => { const k = conv(r); if (!seen.has(k)) { seen.add(k); return true; } return r.plain; }); }
    }
    return l;
  }
  const reach = (b) => (b.length ? Math.max(...b.map(([, q]) => (q === null ? MAX : q))) : -1);
  const bkey = (b) => (b.length ? [reach(b), -Math.min(...b.map(([p]) => p)), b.reduce((s, [p, q]) => s + (q === null ? MAX : q) - p, 0)] : [-1, 0, 0]);
  function filtered(base) {
    const q = S.q.trim().toLowerCase().split(/\s+/).filter(Boolean), f = (x) => x !== "" && x !== null;
    const out = base.filter((r) => {
      if (S.group === "p" ? !PRIMARY.has(r.c) : S.group === "s" ? PRIMARY.has(r.c) : S.group !== "all" && r.c !== S.group) return false;
      if (S.need === "all" && r.b.some((b) => !b.length)) return false;
      if (f(S.minR) && reach(r.b[0]) < +S.minR) return false;
      if (f(S.minF) && r.fm < +S.minF) return false;
      const a = isAuto(r), b = isBurst(r), o = r.m.some((m) => m !== "AUTO" && !m.startsWith("BURST"));
      if (!((S.modes.auto && a) || (S.modes.burst && b) || (S.modes.other && o))) return false;
      if (!q.length) return true;
      const t = [r.g, r.w, NAME[r.c] || r.c, ...r.m, ...r.a.flatMap((x) => (x ? [x.d, ...x.also] : []))].join(" ").toLowerCase();
      return q.every((w) => t.includes(w));
    });
    if (S.sort !== null) {
      const s = S.sort, d = S.dir;
      out.sort((a, b) => (s === "gun" ? a.g.localeCompare(b.g) : s === "rate" ? b.fm - a.fm : s === "rank" ? (a.r ?? 1e9) - (b.r ?? 1e9) : typeof s === "number" && a.b[s] ? cmpK(bkey(a.b[s]), bkey(b.b[s])) : 0) * d || tier(a, b));
    }
    return out;
  }

  /* ---------------------------------------------------------------- drawing */
  function text(b) {
    if (!b.length) return "–";
    return b.map(([p, q]) => (q === null ? (p > 0 ? `${p.toFixed(1)}+` : "inf") : p > 0 ? `${p.toFixed(1)}–${q.toFixed(1)}` : b.length > 1 ? `0–${q.toFixed(1)}` : q.toFixed(1))).join(", ");
  }
  function cell(b) {
    const t = text(b);
    if (!b.length) return '<td><span class="v no">–</span></td>';
    const bar = S.show.bars ? `<div class="bb">${b.map(([p, q]) => { const x = Math.min(p, BAR) / BAR * 100, y = q === null ? 100 : Math.min(q, BAR) / BAR * 100; return `<i class="${q === null ? "inf" : ""}" style="left:${x.toFixed(1)}%;width:${Math.max(1.5, y - x).toFixed(1)}%"></i>`; }).join("")}</div>` : "";
    return `<td><span class="v ${t === "inf" ? "inf" : ""}">${t}</span>${bar}</td>`;
  }
  const label = (c) => c.name || auto(c);
  function heads() {
    const h = [["n", "#", "n"], ["gun", "Gun & setup"], ...active().map((c, i) => [i, label(c)])];
    if (S.show.modes) h.push(["", "Fire modes", "s"]);
    if (S.show.rate) h.push(["rate", "Fire rate", "s"]);
    return h;
  }
  function render() {
    const base = listed();
    const has = new Set(base.map((r) => r.c));
    if (S.group !== "all" && S.group !== "p" && S.group !== "s" && rows.length && !has.has(S.group)) S.group = "all";
    $("groups").innerHTML = [["all", "All guns"], ["p", "Primaries"], ["s", "Secondaries"], ...CLASSES.filter((c) => has.has(c)).map((c) => [c, NAME[c]])].map(([k, n]) => `<button type="button" data-g="${esc(k)}" aria-pressed="${S.group === k}" class="${S.group === k ? "on" : ""}">${n}</button>`).join("");
    table = filtered(base);
    $("tbl").tHead.innerHTML = `<tr>${heads().map(([k, n, c]) => { const on = k !== "" && k !== "n" && S.sort === k; return `<th class="${c || ""} ${on ? "on" : ""}" ${k === "" || k === "n" ? "" : `data-s="${k}" tabindex="0"`}>${esc(n)}${on ? (S.dir > 0 ? " ▼" : " ▲") : ""}</th>`; }).join("")}</tr>`;
    $("tbl").tBodies[0].innerHTML = table.slice(0, shown).map((r, i) => {
      const at = r.a.map((a, j) => (a ? `<span class="${a.v ? "" : "rg"}" ${a.also.length ? `title="${esc(`Same effect: ${a.also.join(", ")}`)}"` : ""}><i>${SLOTS[j]}</i>${esc(a.d)}</span>` : "")).join("");
      return `<tr><td class="n">${i + 1}</td><td class="g"><button class="btn try" data-i="${i}" title="Open this setup on the shooting range">Try</button><b>${esc(r.g)}</b><span class="m">${esc((NAME[r.c] || r.c).replace(/s$/, ""))}${S.show.rank && r.r !== null ? ` · rank ${r.r}` : ""}</span>${S.show.atts ? `<div class="at">${at || "<span>No attachments</span>"}</div>` : ""}</td>${r.b.map(cell).join("")}${S.show.modes ? `<td class="s">${esc(r.m.join(" / "))}</td>` : ""}${S.show.rate ? `<td class="s">${r.f ? esc(/ \(/.test(r.f) ? r.f.replace(/ \(/, " rpm (") : `${r.f} rpm`) : "–"}</td>` : ""}</tr>`;
    }).join("") + (table.length > shown ? `<tr><td colspan="20" class="more"><button class="btn" id="more">Show ${Math.min(PAGE, table.length - shown)} more</button></td></tr>` : "") || (active().length && rows.length ? '<tr><td colspan="20" class="more dim">Nothing matches these filters.</td></tr>' : "");
    $("count").textContent = num(table.length, "setup", "setups");
    if (rows.length) msg("");
  }
  const redraw = () => { shown = PAGE; writeHash(); render(); };

  /* ---------------------------------------------------------------- options panel */
  function drawCols() {
    const same = (a, b) => a.length === b.length && a.every((c, i) => c.h === b[i].h && c.t === b[i].t && c.l === b[i].l);
    $("presets").innerHTML = [1, 2, 3, 4, 5].map((n) => `<button type="button" class="btn ${same(S.cols, preset(n)) ? "on" : ""}" data-p="${n}">${n} ${n === 1 ? "shot" : "shots"}</button>`).join("");
    $("cols").innerHTML = S.cols.map((c, i) => `<div class="col ${c.on ? "" : "off"}" data-i="${i}"><div class="ct"><label class="sw" title="Show this column"><input type="checkbox" data-a="on" ${c.on ? "checked" : ""} aria-label="Show ${esc(label(c))}"><span></span></label><input type="text" maxlength="40" value="${esc(c.name)}" placeholder="${esc(auto(c))}" aria-label="Column name"><button class="ib" data-a="up" ${i ? "" : "disabled"} title="Move up">▲</button><button class="ib" data-a="down" ${i < S.cols.length - 1 ? "" : "disabled"} title="Move down">▼</button><button class="ib" data-a="del" title="Remove">✕</button></div><div class="parts">${[["h", "Head"], ["t", "Torso"], ["l", "Limbs"]].map(([k, n]) => `<div class="part">${n}<div class="step"><button data-a="dec" data-k="${k}" aria-label="One ${n} hit fewer">−</button><b class="${c[k] ? "nz" : ""}">${c[k]}</b><button data-a="inc" data-k="${k}" aria-label="One ${n} hit more">+</button></div></div>`).join("")}</div></div>`).join("");
  }
  const sws = (id, defs, obj, after) => { $(id).innerHTML = Object.entries(defs).map(([k, [n]]) => `<label class="sw"><input type="checkbox" data-k="${k}" ${obj()[k] ? "checked" : ""}><span></span>${n}</label>`).join(""); $(id).onchange = (e) => { obj()[e.target.dataset.k] = +e.target.checked; after(); }; };
  function drawAll() {
    drawCols();
    sws("shortSub", SHORT, () => S.sl, () => { shown = PAGE; soon(); }); sws("incSub", INC, () => S.inc, soon); sws("modeSub", MODES, () => S.modes, redraw); sws("showSub", SHOW, () => S.show, redraw);
    $("short").checked = S.short; $("shortSub").classList.toggle("off", !S.short);
    for (const k of ["health", "aim", "spread", "runs", "reach", "need", "minR", "minF", "q"]) $(k).value = S[k];
    $("chance").value = String(S.chance);
    if ($("chance").value !== String(S.chance)) { $("chance").add(new Option(`${Math.round(S.chance * 100)}% of tries`, String(S.chance))); $("chance").value = String(S.chance); }
    $("srcSeg").innerHTML = [["prod", "Prod"], ["test", "Test place"]].map(([k, n]) => `<button type="button" data-s="${k}" class="${S.src === k ? "on" : ""}" aria-pressed="${S.src === k}" ${kill[k] ? "" : "disabled"}>${n}</button>`).join("");
    const d = (sources[S.src] || {}).exportedAt;
    $("srcDate").textContent = d ? `data from ${new Date(d).toLocaleDateString(undefined, { day: "numeric", month: "short", year: "numeric" })}` : "";
    document.title = `Kill ranges${S.src === "test" ? " (test place)" : ""} · RecoilSim`;
  }
  const changed = (redrawCols) => { if (redrawCols) { const keep = document.activeElement && document.activeElement.closest(".col") ? [document.activeElement.closest(".col").dataset.i, document.activeElement.dataset.a, document.activeElement.dataset.k] : null; drawCols(); if (keep) { const el = $("cols").querySelector(`.col[data-i="${keep[0]}"] [data-a="${keep[1]}"]${keep[2] ? `[data-k="${keep[2]}"]` : ""}`); if (el) el.focus(); } } if (typeof S.sort === "number" && S.sort >= active().length) S.sort = null; shown = PAGE; soon(); };
  $("cols").addEventListener("click", (e) => {
    const b = e.target.closest("button[data-a]"); if (!b) return;
    const i = +b.closest(".col").dataset.i, c = S.cols[i], k = b.dataset.k;
    if (b.dataset.a === "inc") c[k] = Math.min(20, c[k] + 1); else if (b.dataset.a === "dec") c[k] = Math.max(0, c[k] - 1);
    else if (b.dataset.a === "del") { S.cols.splice(i, 1); S.sort = null; } else { const j = i + (b.dataset.a === "up" ? -1 : 1); [S.cols[i], S.cols[j]] = [S.cols[j], S.cols[i]]; S.sort = null; }
    changed(true);
  });
  $("cols").addEventListener("change", (e) => { const i = +e.target.closest(".col").dataset.i; if (e.target.dataset.a === "on") { S.cols[i].on = e.target.checked; S.sort = null; changed(true); } else if (e.target.type === "text") { S.cols[i].name = e.target.value.trim(); redraw(); } });
  $("presets").addEventListener("click", (e) => { const b = e.target.closest("button"); if (!b) return; S.cols = preset(+b.dataset.p); S.sort = null; changed(true); });
  $("addCol").addEventListener("click", () => { if (S.cols.length >= 24) return toast("24 columns is the most a table can have."); S.cols.push(col(0, 1, 0)); changed(true); });
  $("reset").addEventListener("click", () => { const src = S.src; S = DEF(); S.src = src; shown = PAGE; drawAll(); soon(); });
  $("short").addEventListener("change", (e) => { S.short = e.target.checked; $("shortSub").classList.toggle("off", !S.short); shown = PAGE; soon(); });
  for (const k of ["aim", "spread", "chance", "runs", "reach"]) $(k).addEventListener("change", (e) => { S[k] = e.target.value; soon(); });
  $("health").addEventListener("change", (e) => { S.health = Math.min(1000, Math.max(1, +e.target.value || 100)); e.target.value = S.health; soon(); });
  $("need").addEventListener("change", (e) => { S.need = e.target.value; redraw(); });
  for (const k of ["minR", "minF"]) $(k).addEventListener("input", (e) => { S[k] = e.target.value === "" ? "" : Math.max(0, +e.target.value || 0); redraw(); });
  $("q").addEventListener("input", (e) => { S.q = e.target.value; redraw(); });
  $("groups").addEventListener("click", (e) => { const b = e.target.closest("button"); if (b) { S.group = b.dataset.g; redraw(); } });
  const sortBy = (th) => { const k = /^\d+$/.test(th.dataset.s) ? +th.dataset.s : th.dataset.s; if (S.sort !== k) { S.sort = k; S.dir = 1; } else if (S.dir === 1) S.dir = -1; else { S.sort = null; S.dir = 1; } redraw(); };
  $("tbl").tHead.addEventListener("click", (e) => { const th = e.target.closest("th[data-s]"); if (th) sortBy(th); });
  $("tbl").tHead.addEventListener("keydown", (e) => { const th = e.target.closest("th[data-s]"); if (th && (e.key === "Enter" || e.key === " ")) { e.preventDefault(); sortBy(th); } });
  $("srcSeg").addEventListener("click", (e) => { const b = e.target.closest("button"); if (b && !b.disabled && b.dataset.s !== S.src) { S.src = b.dataset.s; drawAll(); soon(); } });
  $("toggleSide").addEventListener("click", () => { $("toggleSide").textContent = $("side").classList.toggle("open") ? "Table" : "Options"; document.documentElement.style.setProperty("--toph", `${document.querySelector(".top").offsetHeight}px`); });
  $("tbl").tBodies[0].addEventListener("click", (e) => {
    if (e.target.id === "more") { shown += PAGE; return render(); }
    const b = e.target.closest(".try"); if (!b) return;
    const r = table[+b.dataset.i], p = { weapon: r.w, src: S.src, atts: Object.fromEntries(r.a.map((a, i) => [SLOTS[i], a && a.n]).filter(([, n]) => n)) };
    if (window.parent !== window) return window.parent.postMessage({ recoilsim: "try", setup: p }, location.origin);
    try { sessionStorage.setItem("recoilsim.try", JSON.stringify(p)); } catch (err) { /* storage unavailable */ }
    location.href = "./";
  });

  /* ---------------------------------------------------------------- out of the page */
  function toast(t) { document.querySelectorAll(".toast").forEach((x) => x.remove()); const d = document.createElement("div"); d.className = "toast"; d.textContent = t; document.body.append(d); setTimeout(() => d.remove(), 2400); }
  function sheet() {
    const cs = active();
    const head = ["#", "Class", "Unlock rank", "Gun", ...SLOTS, ...cs.map((c) => `${label(c)} (st)`), "Fire modes", "Fire rate (rpm)"];
    return [head, ...table.map((r, i) => [i + 1, NAME[r.c] || r.c, r.r ?? "", r.g, ...r.a.map((a) => (a ? a.d : "")), ...r.b.map((b) => (b.length ? text(b) : "")), r.m.join(" / "), r.f])];
  }
  // a cell starting with = + - @ would run as a formula in a spreadsheet
  const safe = (v) => { const s = String(v); return /^[=+\-@\t\r]/.test(s) ? `'${s}` : s; };
  const clip = async (t, ok) => { try { await navigator.clipboard.writeText(t); toast(ok); } catch (e) { toast("The browser didn't allow copying."); } };
  $("copy").addEventListener("click", () => clip(sheet().map((r) => r.map((v) => safe(v).replace(/[\t\r\n]+/g, " ")).join("\t")).join("\n"), `Copied ${num(table.length, "row", "rows")}.`));
  $("share").addEventListener("click", () => clip(new URL(`kill.html${hash()}`, document.baseURI).href, "Link copied."));
  $("csv").addEventListener("click", () => { const a = document.createElement("a"); a.href = URL.createObjectURL(new Blob(["﻿", sheet().map((r) => r.map((v) => `"${safe(v).replace(/"/g, '""')}"`).join(",")).join("\r\n")], { type: "text/csv" })); a.download = `kill-ranges-${S.src === "test" ? "test" : "live"}.csv`; a.click(); setTimeout(() => URL.revokeObjectURL(a.href), 4000); });

  document.addEventListener("keydown", (e) => {
    if (window.parent === window) return;   // keys of the window it's shown in
    if (e.key === "Escape" && !e.target.matches("select")) window.parent.postMessage({ recoilsim: "close" }, location.origin);
    else if (e.key.toLowerCase() === "f" && !e.ctrlKey && !e.metaKey && !e.altKey && !e.target.matches("select, textarea, input:not([type=checkbox])")) window.parent.postMessage({ recoilsim: "full" }, location.origin);
  });
  (async function init() {
    if (window.parent !== window) document.body.classList.add("embed");
    try {
      sources = H.sources; kill = H.kill;  // the local app and the site both write HOSTED_CFG
    } catch (e) { msg("Couldn't reach RecoilSim. Is its window still open?", true); }
    readHash();
    if (!kill[S.src]) S.src = kill.prod ? "prod" : "test";
    drawAll(); writeHash(); calc();
    window.addEventListener("hashchange", () => { readHash(); if (!kill[S.src]) S.src = "prod"; shown = PAGE; drawAll(); writeHash(); calc(); });
  })();
})();
