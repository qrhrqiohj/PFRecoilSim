/* RecoilSim front-end — the Gun stats tab's list of every stat the gun has, each one
   editable. Edits are the gun's own stats (attachments still apply on top, as in game),
   kept in state.statEdits: gun -> {stat: value}, and sent with every simulation. */
"use strict";

const gs = { table: null, seq: 0, timer: null, filter: "", open: {} };
const GS_DEFAULTS = { spread: 0.005, centerspread: 0.005, heatfireratekick: -0.1, heatfireratespeed: 2, heatfireratedamping: 1,
  pelletcount: 8, bulletaccel: 100, pingsize0: 10, pingsize1: 40 };
const GS_KIND_DEFAULTS = { num: 1, mult: 1, rpm: 600, sec: 0.1, bool: true, text: "", list: [1] };
const GS_UNITS = { rpm: "rpm", rates: "rpm", sec: "s", mult: "×" };

/* edited recoil and stats, as every request's settings carry them */
function edits() {
  const any = (o) => Object.keys(o || {}).length > 0;
  return { ...(any(state.recoilEdits) ? { recoil_overrides: state.recoilEdits } : {}), ...(any(state.statEdits) ? { stat_overrides: state.statEdits } : {}) };
}
function statEdited(weapon) { return Object.keys((state.statEdits || {})[weapon] || {}).length; }

/* ------------------------------------------------------------------ values <-> text */
const gsNum = (v) => (typeof v === "number" ? String(+v.toFixed(6)) : String(v));
const gsMode = (m) => (m === true ? "AUTO" : m === 1 ? "SEMI" : typeof m === "number" ? `BURST ${m}` : String(m));
const gsList = (v) => (Array.isArray(v) ? v : v && v.__empty ? [] : v == null ? [] : [v]);
function gsText(row, v) {
  if (v == null) return "";
  if (row.kind === "modes") return gsList(v).map(gsMode).join(", ");
  if (row.kind === "rates" || row.kind === "list") return gsList(v).map((x) => (typeof x === "boolean" ? (x ? "yes" : "no") : gsNum(x))).join(", ");
  if (row.kind === "json") return typeof v === "string" ? v : JSON.stringify(v);
  if (typeof v === "number") return gsNum(row.key.startsWith("@") ? +v.toFixed(4) : v);
  return typeof v === "string" ? v : JSON.stringify(v);
}
function gsParse(row, text) {
  const t = text.trim();
  if (t === "" && row.kind !== "text") return null;
  const parts = t.split(",").map((x) => x.trim()).filter(Boolean);
  const scalar = (x) => (/^(yes|true|on)$/i.test(x) ? true : /^(no|false|off)$/i.test(x) ? false : x !== "" && Number.isFinite(Number(x)) ? Number(x) : x);
  if (row.kind === "modes") {
    return parts.map((p) => (/^auto$/i.test(p) ? true : /^semi$/i.test(p) ? 1 : /^burst\s*\d+$/i.test(p) ? +p.match(/\d+/)[0] : /^\d+$/.test(p) ? +p : p.toUpperCase()));
  }
  if (row.kind === "rates") { const v = parts.map(Number); return v.length === 1 && !Array.isArray(row.game) ? v[0] : v; }
  if (row.kind === "list") { const v = parts.map(scalar); return v.length === 1 && !Array.isArray(row.game) ? v[0] : v; }
  if (row.kind === "text") return text;
  if (row.kind === "json") {
    if (typeof row.game === "string") return text;
    try { return JSON.parse(t); } catch (e) { throw new Error("that isn't valid JSON"); }
  }
  const v = scalar(t);
  return v;
}
function gsPoints(v) { return gsList(v).map((p) => ({ damage: +p.damage, distance: +(p.distance || 0) })); }
function gsFinal(row) {
  if (!row.changed) return "";
  const v = row.final;
  if (v == null) return "none";
  if (row.kind === "graph") { const p = gsPoints(v); return `${p.map((x) => +x.damage.toFixed(1)).join("-")} @ ${p.map((x) => +x.distance.toFixed(1)).join("-")}`; }
  if (row.kind === "bool") return v ? "on" : "off";
  if (row.kind === "json") return "changed";
  if (row.kind === "rates" || (row.kind === "list" && Array.isArray(v))) return gsList(v).map((x) => (typeof x === "number" ? +x.toFixed(2) : String(x))).join(", ");
  return row.kind === "modes" ? gsList(v).map(gsMode).join(", ") : typeof v === "number" ? String(+v.toFixed(4)) : String(v);
}

/* ------------------------------------------------------------------ the list */
async function renderGunStats() {
  if (!state.weapon || !document.querySelector('[data-pane="stats"]').classList.contains("on")) return;
  const seq = ++gs.seq, w = state.weapon;
  let t;
  try { t = await api("/api/gunstats", { weapon: w, attachments: state.attachments, settings: edits() }); } catch (e) {
    if (seq === gs.seq) $("gsTable").innerHTML = `<p class="error">${esc(e.message)}</p>`;
    return;
  }
  if (seq !== gs.seq || w !== state.weapon) return;
  gs.table = t;
  gsDraw();
}
function gsRow(r) {
  const unit = GS_UNITS[r.kind] ? `<i>${GS_UNITS[r.kind]}</i>` : "";
  const game = r.kind === "graph" ? "" : r.game == null ? "the game doesn't set this on the gun" : `game: ${r.kind === "bool" ? (r.game ? "on" : "off") : gsText(r, r.game)}`;
  const title = esc(`${r.key.startsWith("@") ? `${r.key.slice(1)} animation` : r.key}${game ? `\n${game}` : ""}`);
  const fin = gsFinal(r);
  const final = fin ? `<span class="gs-final" title="With the attachments on">→ ${esc(fin)}</span>` : "";
  const undo = r.edited ? `<button class="iconbtn tiny gs-undo" data-gsundo="${esc(r.key)}" title="Back to the game's value">↺</button>` : "";
  if (r.kind === "graph") {
    const rows = gsPoints(r.value).map((p, i) => `<tr><td class="rc-n">${i + 1}</td><td><input type="number" step="any" min="0" data-gsp="${i}|damage" aria-label="Damage ${i + 1}" value="${gsNum(p.damage)}"></td><td><input type="number" step="any" min="0" data-gsp="${i}|distance" aria-label="Range ${i + 1}" value="${gsNum(p.distance)}"></td><td><button class="iconbtn tiny" data-gspdel="${i}" title="Remove this point">×</button></td></tr>`).join("");
    return `<div class="gs-graph ${r.edited ? "edited" : ""}"><div class="gs-ghead"><span class="gs-k" title="${title}">Damage by range</span>${undo}<button class="link" data-gspadd="1">+ point</button></div>
      <table class="rc-grid"><thead><tr><th></th><th>Damage</th><th>Range (st)</th><th></th></tr></thead><tbody>${rows}</tbody></table>${final}</div>`;
  }
  const label = esc(r.label.charAt(0).toUpperCase() + r.label.slice(1));
  const bool = r.kind === "bool" && (r.value == null || typeof r.value === "boolean");
  const ctl = bool
    ? `<label class="switch"><input type="checkbox" data-gs="${esc(r.key)}" aria-label="${label}" ${r.value ? "checked" : ""}><span></span></label>`
    : ["num", "mult", "rpm", "sec"].includes(r.kind) && (r.value == null || typeof r.value === "number")
      ? `<span class="gs-in"><input type="number" step="any" data-gs="${esc(r.key)}" aria-label="${label}" value="${esc(gsText(r, r.value))}">${unit}</span>`
      : `<span class="gs-in"><input type="text" spellcheck="false" data-gs="${esc(r.key)}" aria-label="${label}" value="${esc(gsText(r, r.value))}">${unit}</span>`;
  const wide = r.kind === "json" || r.kind === "modes" || r.kind === "text" || r.kind === "list" || (r.kind === "rates" && gsList(r.value).length > 1);
  return `<div class="gs-row ${wide ? "wide" : ""} ${r.edited ? "edited" : ""}"><span class="gs-k" title="${title}">${label}${undo}</span>${final}${ctl}</div>`;
}
function gsDraw() {
  const t = gs.table;
  if (!t) return;
  // keep the keyboard focus where it was (a change redraws the list)
  const el = document.activeElement;
  // someone's halfway through typing a value: redraw once they're done
  if (el && $("gsTable").contains(el) && el.defaultValue !== undefined && el.type !== "checkbox" && el.value !== el.defaultValue) { gs.late = true; return; }
  gs.late = false;
  const at = el && $("gsTable").contains(el) ? (el.dataset.gs ? `[data-gs="${CSS.escape(el.dataset.gs)}"]` : el.dataset.gsp ? `[data-gsp="${el.dataset.gsp}"]` : null) : null;
  const n = statEdited(state.weapon);
  $("gsGun").textContent = state.weaponInfo ? state.weaponInfo.displayname : state.weapon;
  $("gsState").textContent = n ? `${n} edited` : "game values";
  $("gsState").classList.toggle("edited", !!n);
  const f = norm(gs.filter);
  const groups = t.groups.map((g) => ({ ...g, rows: g.rows.filter((r) => !f || norm(r.label).includes(f) || norm(r.key).includes(f)) })).filter((g) => g.rows.length);
  $("gsTable").innerHTML = groups.map((g) => {
    const open = f ? true : gs.open[g.name] !== undefined ? gs.open[g.name] : g.name !== "Everything else";
    return `<details class="gs-group" data-g="${esc(g.name)}" ${open ? "open" : ""}><summary>${esc(g.name)}<span class="hint">${g.rows.length}</span></summary>${g.name === "Everything else" ? `<p class="hint">Looks, positions and animations, as the game stores them.</p>` : ""}${g.rows.map(gsRow).join("")}</details>`;
  }).join("") || `<p class="hint">No stat matches “${esc(gs.filter)}”.</p>`;
  const by = {};
  for (const u of t.unset) (by[u.group] = by[u.group] || []).push(u);
  $("gsAdd").innerHTML = `<option value="">+ Add a stat this gun doesn't have…</option>` + Object.entries(by).map(([g, l]) => `<optgroup label="${esc(g)}">${l.map((u) => `<option value="${esc(u.key)}">${esc(u.label)}</option>`).join("")}</optgroup>`).join("");
  if (at) { const again = $("gsTable").querySelector(at); if (again) { again.focus({ preventScroll: true }); if (again.type !== "checkbox") again.select(); } }
}
function gsRedraw() {
  const el = document.activeElement;
  if (el && $("gsTable").contains(el) && el.type !== "checkbox") el.value = el.defaultValue;
  gsDraw();
}
const gsFind = (key) => { for (const g of (gs.table || { groups: [] }).groups) for (const r of g.rows) if (r.key === key) return r; return null; };

/* ------------------------------------------------------------------ editing */
async function gsSet(row, value) {
  const w = state.weapon;
  const same = stableJSON(value) === stableJSON(row.game) || (row.key.startsWith("@") && Math.abs(value - row.game) < 1e-4);
  if (!same) {
    try { value = (await api("/api/gunstats/check", { weapon: w, key: row.key, value })).value; } catch (e) {
      toast(`${row.label.charAt(0).toUpperCase() + row.label.slice(1)}: ${e.message}.`, 3500);
      gsRedraw();
      return;
    }
  }
  const e = { ...(state.statEdits[w] || {}) };
  if (same) delete e[row.key]; else e[row.key] = value;
  if (Object.keys(e).length) state.statEdits[w] = e; else delete state.statEdits[w];
  gsChanged(w);
}
function gsChanged(w) {
  store();
  // the box that was just changed isn't "being typed in" any more
  const el = document.activeElement;
  if (el && $("gsTable").contains(el) && el.type !== "checkbox" && el.defaultValue !== undefined && el.dataset.gsdone) el.defaultValue = el.value;
  clearTimeout(gs.timer);
  gs.timer = setTimeout(async () => {
    if (w === state.weapon) {
      // what the finder knows about the gun (one-shot damage, pellets) follows the edits
      try {
        const info = await api("/api/weapon", { name: w, settings: edits() });
        if (w === state.weapon) state.weaponInfo = info;
      } catch (e) { /* refreshStats says what's wrong */ }
    }
    onLoadoutChanged();
  }, 250);
}
function gsEditPoints(fn) {
  const row = gsFind("damageGraph");
  if (!row) return;
  const pts = gsPoints(row.value);
  fn(pts);
  row.value = pts;
  gsSet(row, pts);
}
/* the game's own text format: gunData.<stat> = value */
async function gsOpenExport() {
  const name = (state.weaponInfo && state.weaponInfo.displayname) || state.weapon;
  let text, missing;
  try { ({ text, missing } = await api("/api/gunstats/lua", { weapon: state.weapon, settings: edits(), extra: (state.statExtras || {})[state.weapon] })); } catch (e) { toast(e.message, 3500); return; }
  rcText.name = "stats";
  $("rcTextTitle").textContent = `${name} stats`;
  $("rcTextHint").textContent = "The game's own stat format (gunData.… = …), with your edits and before attachments. Recoil exports from the Recoil tab; animation times aren't part of the format.";
  if (missing.length) $("rcTextHint").innerHTML += ` <b>The arm poses, fire sound and sway in it (${missing.length} values) are the FIVE-0's</b>: the game won't import without them and RecoilSim doesn't have this gun's yet. To get this gun's own, export it in the game and paste that into Import here first, or replace those lines.`;
  $("rcText").value = text; $("rcText").readOnly = true; $("rcTextErr").textContent = "";
  $("rcTextApply").hidden = true; $("rcTextCopy").hidden = false; $("rcTextSave").hidden = false;
  openModal("rcTextModal");
}
function gsOpenImport() {
  rcText.name = "stats"; rcText.apply = gsImportText;
  $("rcTextTitle").textContent = `Import stats for ${(state.weaponInfo && state.weaponInfo.displayname) || state.weapon}`;
  $("rcTextHint").textContent = "Paste stats in the game's format (gunData.magsize = 14 and so on), all of them or just some. Stats that aren't in the text stay as they are; press Blank first to start from nothing.";
  $("rcText").value = ""; $("rcText").readOnly = false; $("rcTextErr").textContent = "";
  $("rcTextApply").hidden = false; $("rcTextCopy").hidden = true; $("rcTextSave").hidden = true;
  openModal("rcTextModal");
  $("rcText").focus();
}
async function gsImportText(text) {
  const w = state.weapon, r = await api("/api/gunstats/parse", { weapon: w, text });
  const n = Object.keys(r.set).length + r.same.length;
  if (!n) throw new Error(r.bad.length ? r.bad.slice(0, 4).join(" · ") : "Nothing in there is a stat RecoilSim keeps.");
  const e = { ...(state.statEdits[w] || {}), ...r.set };
  for (const k of r.same) delete e[k];
  if (Object.keys(e).length) state.statEdits[w] = e; else delete state.statEdits[w];
  // what RecoilSim doesn't use is kept, so exporting the gun gives it back
  if (Object.keys(r.extra).length) state.statExtras[w] = { ...(state.statExtras[w] || {}), ...r.extra };
  closeModal("rcTextModal");
  gsChanged(w);
  const also = [r.bad.length ? `not taken: ${r.bad.slice(0, 3).join("; ")}${r.bad.length > 3 ? ` and ${r.bad.length - 3} more` : ""}` : "",
    r.ignored.length ? `${r.ignored.length} not used here, kept for exporting` : "", r.recoil ? "recoil skipped (import it in the Recoil tab)" : ""].filter(Boolean);
  toast(`${n} stat${n === 1 ? "" : "s"} imported${also.length ? ` · ${also.join(" · ")}` : ""}.`, also.length ? 6000 : 2200);
}
function wireGunStats() {
  const box = $("gsTable");
  box.addEventListener("change", (e) => {
    const t = e.target;
    t.dataset.gsdone = "1";
    if (t.dataset.gsp) {
      const [i, k] = t.dataset.gsp.split("|"), v = Number(t.value);
      if (t.value === "" || !Number.isFinite(v)) { gsRedraw(); return; }
      gsEditPoints((p) => { p[+i][k] = v; });
      return;
    }
    const row = t.dataset.gs && gsFind(t.dataset.gs);
    if (!row) return;
    if (t.type === "checkbox") { gsSet(row, t.checked); return; }
    try { gsSet(row, gsParse(row, t.value)); } catch (err) { toast(`${row.label}: ${err.message}.`, 3500); gsRedraw(); }
  });
  box.addEventListener("focusout", () => { if (gs.late) setTimeout(() => { if (gs.late) gsDraw(); }, 0); });
  // Esc: leave the box with the value it had
  box.addEventListener("keydown", (e) => { if (e.key === "Escape" && e.target.matches("input") && e.target.type !== "checkbox") { e.stopPropagation(); e.target.value = e.target.defaultValue; e.target.blur(); } });
  box.addEventListener("click", (e) => {
    const undo = e.target.closest("[data-gsundo]"), del = e.target.closest("[data-gspdel]"), add = e.target.closest("[data-gspadd]");
    if (undo) {
      e.preventDefault();
      const ed = state.statEdits[state.weapon] || {};
      delete ed[undo.dataset.gsundo];
      if (!Object.keys(ed).length) delete state.statEdits[state.weapon];
      gsChanged(state.weapon);
    } else if (del) gsEditPoints((p) => { if (p.length > 1) p.splice(+del.dataset.gspdel, 1); else toast("The gun needs at least one damage point."); });
    else if (add) gsEditPoints((p) => { const l = p[p.length - 1]; p.push({ damage: l.damage, distance: l.distance + 50 }); });
  });
  box.addEventListener("toggle", (e) => { if (e.target.matches("details") && !gs.filter) gs.open[e.target.dataset.g] = e.target.open; }, true);
  $("gsFilter").addEventListener("input", () => { gs.filter = $("gsFilter").value; gsDraw(); });
  $("gsAdd").addEventListener("change", () => {
    const u = ((gs.table || {}).unset || []).find((x) => x.key === $("gsAdd").value);
    $("gsAdd").value = "";
    if (!u) return;
    gs.open[u.group] = true;
    gsSet({ ...u, game: null }, u.key in GS_DEFAULTS ? GS_DEFAULTS[u.key] : GS_KIND_DEFAULTS[u.kind]);
    toast(`${u.label.charAt(0).toUpperCase() + u.label.slice(1)} added under ${u.group}.`);
  });
  $("gsExport").addEventListener("click", gsOpenExport);
  $("gsImport").addEventListener("click", gsOpenImport);
  $("gsBlank").addEventListener("click", async () => {
    const w = state.weapon;
    try {
      state.statEdits[w] = (await api("/api/gunstats/blank", { weapon: w })).edit;
      gsChanged(w);
      toast("Stats blanked: numbers at their lowest, multipliers 1, optional stats off. Reset brings the game's back.", 3500);
    } catch (e) { toast(e.message, 3500); }
  });
  $("gsReset").addEventListener("click", () => {
    if (!statEdited(state.weapon)) { toast("This gun already uses the game's stats."); return; }
    delete state.statEdits[state.weapon];
    gsChanged(state.weapon);
    toast("Gun stats reset to the game's values.");
  });
}
