/* RecoilSim front-end — sharing a session (Settings → Session): everything you've set up
   as a file or a code someone else can import. Display, sound and interface settings stay
   yours. What's imported comes from someone else, so it's cleaned before it's used. */
"use strict";

const IMPORT_KEY = "recoilsim.imported";
const SHARED_PREFS = ["tiebreak", "defExcl", "defExclSeen", "skipRestricted"];
const SES_MAX = 40e6;

/* ------------------------------------------------------------------ out */
function sessionData(withResults) {
  saveSettings();
  if (withResults) storeResults();
  const p = {};
  for (const k of SHARED_PREFS) if (prefs[k] !== undefined) p[k] = prefs[k];
  return { app: "pfrecoilsim", kind: "session", v: 1, source: (state.catalog || {}).source || "prod", saved: state.saved, prefs: p,
    ...(withResults ? { results: loadResults() } : {}) };
}
async function pump(bytes, stream, max) {
  const r = new Blob([bytes]).stream().pipeThrough(stream).getReader(), out = [];
  let n = 0;
  for (;;) {
    const { done, value } = await r.read();
    if (done) break;
    n += value.length;
    if (n > max) { r.cancel(); throw new Error("it's too big"); }
    out.push(value);
  }
  return new Uint8Array(await new Blob(out).arrayBuffer());
}
async function sessionCode(data) {
  const b = await pump(new TextEncoder().encode(JSON.stringify(data)), new CompressionStream("deflate-raw"), SES_MAX);
  let s = "";
  for (let i = 0; i < b.length; i += 32768) s += String.fromCharCode(...b.subarray(i, i + 32768));
  return `PFRS1:${btoa(s).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "")}`;
}

/* ------------------------------------------------------------------ in */
async function readSession(text) {
  let t = text.trim(), d;
  try {
    if (t.startsWith("PFRS1:")) {
      const s = atob(t.slice(6).replace(/\s+/g, "").replace(/-/g, "+").replace(/_/g, "/"));
      t = new TextDecoder().decode(await pump(Uint8Array.from(s, (c) => c.charCodeAt(0)), new DecompressionStream("deflate-raw"), SES_MAX));
    }
    d = JSON.parse(t);
  } catch (e) { throw new Error("That isn't a RecoilSim session, or part of it is missing."); }
  if (!d || d.app !== "pfrecoilsim" || d.kind !== "session" || typeof d.saved !== "object" || !d.saved) throw new Error("That isn't a RecoilSim session.");
  if (d.v !== 1) throw new Error("That session is from a newer RecoilSim: refresh or update yours first.");
  d = cleanShared(d);
  const obj = (v) => (v && typeof v === "object" && !Array.isArray(v) ? v : {});
  const s = d.saved;
  s.snapshots = (Array.isArray(s.snapshots) ? s.snapshots : []).filter((x) => x && typeof x === "object" && x.summary && typeof x.summary === "object").slice(-6)
    .map((x, i) => ({ ...x, id: Number(x.id) || Date.now() + i, name: String(x.name || "Pattern"), color: /^#[0-9a-f]{3,8}$/i.test(x.color) ? x.color : SNAP_COLORS[i % SNAP_COLORS.length],
      distance: Number(x.distance) || 50, cloud: Array.isArray(x.cloud) ? x.cloud.filter((p) => Array.isArray(p) && p.every(Number.isFinite)) : [] }));
  for (const k of ["attachments", "excludes", "recoilEdits", "statEdits", "statExtras", "settings", "ui"]) if (s[k] !== undefined) s[k] = obj(s[k]);
  d.prefs = obj(d.prefs);
  return d;
}
/* nothing from someone else's file may end up as markup: no tags, no quotes that end an attribute */
function cleanShared(v, depth = 0) {
  if (depth > 40) return null;
  if (typeof v === "string") return v.slice(0, 200000).replace(/</g, "‹").replace(/>/g, "›").replace(/"/g, "″").replace(/`/g, "′");
  if (Array.isArray(v)) return v.map((x) => cleanShared(x, depth + 1));
  if (v && typeof v === "object") {
    const o = {};
    for (const [k, x] of Object.entries(v)) if (!["__proto__", "constructor", "prototype"].includes(k)) o[cleanShared(k)] = cleanShared(x, depth + 1);
    return o;
  }
  return v;
}
function sessionSummary(d) {
  const s = d.saved, n = (o) => Object.keys(o || {}).length, many = (k, one) => `${k} ${one}${k === 1 ? "" : "s"}`;
  const w = findWeapon(s.weapon), bits = [];
  bits.push(w ? `the <b>${esc(w.displayname)}</b>` : s.weapon ? `<b>${esc(String(s.weapon))}</b>` : "the range's settings");
  if (n(s.recoilEdits)) bits.push(`edited recoil for ${many(n(s.recoilEdits), "gun")}`);
  if (n(s.statEdits)) bits.push(`edited stats for ${many(n(s.statEdits), "gun")}`);
  if (s.snapshots.length) bits.push(many(s.snapshots.length, "saved pattern"));
  const r = d.results || {};
  if (n(r.optResults)) bits.push(`Best setup results for ${many(n(r.optResults), "gun")}`);
  if (n(r.jobs)) bits.push("export tables");
  return `${bits.join(", ")} (${d.source === "test" ? "test place" : "live game"} data)`;
}
async function applySession(d) {
  const cat = state.catalog || {};
  // nothing may save over it between here and the reload
  state.awaitingLoadChoice = true;
  try {
    localStorage.setItem(STORE_KEY, JSON.stringify(d.saved));
    localStorage.removeItem(RESULTS_KEY);
    if (d.results && typeof d.results === "object") { try { localStorage.setItem(RESULTS_KEY, JSON.stringify(d.results)); } catch (e) { /* too big for this browser: the rest still loads */ } }
    sessionStorage.setItem(IMPORT_KEY, "1");
  } catch (e) { state.awaitingLoadChoice = false; throw new Error("This browser's storage is full or turned off."); }
  const p = d.prefs;
  if (p.tiebreak && typeof p.tiebreak === "object") prefs.tiebreak = p.tiebreak; else delete prefs.tiebreak;
  const names = (x) => (Array.isArray(x) && x.every((t) => typeof t === "string") ? x : null);
  prefs.defExcl = names(p.defExcl);
  if (names(p.defExclSeen)) prefs.defExclSeen = p.defExclSeen;
  prefs.skipRestricted = p.skipRestricted !== false;
  savePrefs();
  const src = d.source === "test" ? "test" : "prod";
  if (src !== cat.source && !cat.source_locked && ((cat.sources || {})[src] || {}).available) await api("/api/source", { source: src });
  location.reload();
}

/* ------------------------------------------------------------------ the window */
const ses = { mode: "export", code: "", data: null, seq: 0 };
async function drawSession() {
  const out = ses.mode === "export", seq = ++ses.seq;
  $("sesTitle").textContent = out ? "Export session" : "Import session";
  for (const id of ["sesCopy", "sesSave", "sesResRow"]) $(id).hidden = !out;
  for (const id of ["sesFileBtn", "sesApply"]) $(id).hidden = out;
  $("sesText").readOnly = out;
  $("sesErr").textContent = "";
  if (out) {
    $("sesHint").textContent = "Send someone the file or the code. They get your gun and attachments, range settings, edited recoil and stats, saved patterns, exclusions and tie-breakers. Display and sound settings aren't included.";
    $("sesText").value = "Making the code…";
    try {
      ses.data = sessionData($("sesResults").checked);
      const code = await sessionCode(ses.data);
      if (seq !== ses.seq) return;
      ses.code = code;
      $("sesText").value = code;
    } catch (e) { $("sesText").value = ""; $("sesErr").textContent = e.message; }
  } else {
    $("sesHint").textContent = "Paste a session code, or choose or drop a session file. It replaces your current session: gun, settings, edits, saved patterns and results.";
    $("sesText").value = "";
    $("sesText").placeholder = "PFRS1:…";
    ses.data = null;
    $("sesApply").disabled = true;
    $("sesText").focus();
  }
}
function openSession(mode) { ses.mode = mode; openModal("sesModal"); drawSession(); }
async function checkSession(text) {
  const seq = ++ses.seq;
  ses.data = null;
  $("sesApply").disabled = true;
  $("sesErr").textContent = "";
  if (!text.trim()) return;
  try {
    const d = await readSession(text);
    if (seq !== ses.seq) return;
    ses.data = d;
    $("sesApply").disabled = false;
    $("sesHint").innerHTML = `This session has ${sessionSummary(d)}. Importing it replaces your current one.`;
  } catch (e) { if (seq === ses.seq) $("sesErr").textContent = e.message; }
}
async function sessionFile(f) {
  if (!f) return;
  if (f.size > SES_MAX) { $("sesErr").textContent = "That file is too big to be a session."; return; }
  const text = await f.text();
  $("sesText").value = text.length < 200000 ? text : `(${f.name})`;
  checkSession(text);
}
function wireSession() {
  $("sesExport").addEventListener("click", () => openSession("export"));
  $("sesImport").addEventListener("click", () => openSession("import"));
  $("sesClose").addEventListener("click", () => closeModal("sesModal"));
  $("sesModal").addEventListener("mousedown", (e) => { if (e.target === $("sesModal")) closeModal("sesModal"); });
  $("sesResults").addEventListener("change", drawSession);
  $("sesCopy").addEventListener("click", async () => {
    try { await navigator.clipboard.writeText(ses.code); } catch (e) { $("sesText").select(); document.execCommand("copy"); }
    toast("Session code copied.");
  });
  $("sesSave").addEventListener("click", () => {
    const a = document.createElement("a"), name = (state.weaponInfo && state.weaponInfo.displayname) || "session";
    a.href = URL.createObjectURL(new Blob([JSON.stringify(ses.data)], { type: "application/json" }));
    a.download = `${name.replace(/[^\w .-]+/g, "")} session.pfrecoilsim`;
    document.body.appendChild(a); a.click(); a.remove();
  });
  $("sesText").addEventListener("input", () => { if (ses.mode === "import") checkSession($("sesText").value); });
  $("sesFileBtn").addEventListener("click", () => $("sesFile").click());
  $("sesFile").addEventListener("change", () => { sessionFile($("sesFile").files[0]); $("sesFile").value = ""; });
  $("sesModal").addEventListener("dragover", (e) => { if (ses.mode === "import") e.preventDefault(); });
  $("sesModal").addEventListener("drop", (e) => { if (ses.mode !== "import" || !e.dataTransfer.files.length) return; e.preventDefault(); sessionFile(e.dataTransfer.files[0]); });
  $("sesApply").addEventListener("click", async () => {
    if (!ses.data) return;
    $("sesApply").disabled = true;
    try { await applySession(ses.data); } catch (e) { $("sesErr").textContent = e.message; $("sesApply").disabled = false; }
  });
}
