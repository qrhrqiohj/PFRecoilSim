/* Kill ranges: how far any mix of head / torso / limb hits still kills, for every
   setup in a data set's kill profiles (the engine's killprofiles.rs). Runs in a worker;
   the page (killrange.js) sends a spec and gets one row per setup back. */
"use strict";
const MAX = 2000, LIFE = 2, GAP = 0.01, R2 = 0.1 * 0.1 + 1e-12, EPS = 1e-9;
const AIM = { h: -1.6, t: 0, l: 2 };  // target height for each aim part (simulate.py ONESHOT_TARGETS)
// hitboxes relative to the torso centre, drawn lowest precedence first: cx, cy, half w, half h, group (0 head 1 torso 2 limb)
const BOXES = [[-0.5, -2, 0.5, 1, 2], [0.5, -2, 0.5, 1, 2], [-1.5, 0, 0.5, 1, 2], [1.5, 0, 0.5, 1, 2], [0, 0, 1, 1, 1], [0, 1.6, 0.5, 0.5, 0]];
const SUP = 1, JOKE = 2, ADMIN = 4, VARIATION = 8;
let D = null, gen = 0;

const interp = (xs, ys, d) => {
  if (d <= xs[0]) return ys[0];
  const n = xs.length;
  for (let i = 1; i < n; i++) if (d <= xs[i]) { const w = xs[i] - xs[i - 1]; return w > 0 ? ys[i - 1] + (ys[i] - ys[i - 1]) * (d - xs[i - 1]) / w : ys[i]; }
  return ys[n - 1];
};

/* where damage(d) * mult >= health: exact, the damage curve is straight lines */
function singleBands(g, mult, health, speed) {
  const [xs, ys] = g;
  if (!xs.length || mult <= 0) return [];
  const thr = (health - EPS) / mult, end = Math.min(MAX, speed * LIFE), segs = [];
  let a = null;
  const start = (d) => { if (a === null) a = d; }, stop = (d) => { if (a !== null) { segs.push([a, d]); a = null; } };
  if (ys[0] >= thr) start(0);
  for (let i = 1; i < xs.length; i++) {
    const y0 = ys[i - 1], y1 = ys[i];
    if ((y0 >= thr) !== (y1 >= thr)) {
      const x = y1 === y0 ? xs[i] : xs[i - 1] + (xs[i] - xs[i - 1]) * (thr - y0) / (y1 - y0);
      if (y1 >= thr) start(x); else stop(x);
    }
  }
  if (a !== null) segs.push([a, Infinity]);
  // past `end` the bullet has despawned: a range that runs that far is open-ended
  return segs.filter((s) => s[0] < end).map(([p, q]) => [p, q >= end - 0.05 ? null : q]);
}

/* ------------------------------------------------------------------ pellets */
function rng(seed) { let s = seed >>> 0; return () => { s = (s + 0x6d2b79f5) >>> 0; let t = s; t = Math.imul(t ^ (t >>> 15), t | 1); t ^= t + Math.imul(t ^ (t >>> 7), t | 61); return ((t ^ (t >>> 14)) >>> 0) / 4294967296; }; }
const PHI = (() => { let p = 1; for (let i = 0; i < 6; i++) { const v = p ** 3; p -= p * (v - p - 1) / (2 * v + 1); } return p; })();
const C0 = 1 / PHI, C1 = 1 / PHI ** 2;
/* directions (x/−z, y/−z in camera space) of every projectile of `runs` first shots */
const patterns = new Map();
function pattern(pel, sx, sy, sc, pose, runs) {
  const key = `${pel}|${sx}|${sy}|${sc}|${pose}|${runs}`;
  let p = patterns.get(key);
  if (p) return p;
  const P = D.poses[pose], r = rng(90210), u = new Float64Array(runs * pel), v = new Float64Array(runs * pel), w = new Float64Array(runs * pel);
  for (let k = 0; k < runs; k++) {
    let idx = Math.floor(r() * 100000);
    let cx = 0, cy = 0;
    if (sc > 0) { const ang = r() * 2 * Math.PI, rad = Math.sqrt(r()) * sc; cx = rad * Math.cos(ang); cy = rad * Math.sin(ang); }
    for (let j = 0; j < pel; j++) {
      let x = cx, y = cy;
      if (sx || sy) {
        let a, b, q;
        do { idx++; a = 2 * ((C0 * idx) % 1) - 1; b = 2 * ((C1 * idx) % 1) - 1; q = a * a + b * b; } while (!(q > 0 && q < 1));
        const m = Math.sqrt(-Math.log(1 - q) / q);
        x += sx * m * a; y += sy * m * b;
      }
      const n = Math.hypot(x, y, 1), lx = x / n, ly = y / n, lz = -1 / n, i = k * pel + j;
      u[i] = P[3] * lx + P[4] * ly + P[5] * lz; v[i] = P[6] * lx + P[7] * ly + P[8] * lz; w[i] = P[9] * lx + P[10] * ly + P[11] * lz;
    }
  }
  p = { pel, runs, u, v, w, o: P, hits: new Map() };
  if (patterns.size > 24) patterns.delete(patterns.keys().next().value);
  patterns.set(key, p);
  return p;
}
/* per run: how many projectiles hit head / torso / limbs, aimed at `part`, at distance d */
function hits(p, d, part) {
  const key = part + d;
  let c = p.hits.get(key);
  if (c) return c;
  c = new Uint8Array(p.runs * 3);
  const oz = p.o[2], plane = Math.min(-d, oz - GAP), ty = AIM[part];
  for (let k = 0, i = 0; k < p.runs; k++) for (let j = 0; j < p.pel; j++, i++) {
    const s = (plane - oz) / p.w[i];             // distance along the ray to the target's plane
    if (!(s > 0)) continue;
    const x = p.o[0] + p.u[i] * s, y = p.o[1] + p.v[i] * s;
    let g = -1;
    for (let b = 5; b >= 0; b--) {
      const B = BOXES[b], dx = Math.max(Math.abs(x - B[0]) - B[2], 0), dy = Math.max(Math.abs(y - (B[1] + ty)) - B[3], 0);
      if (dx * dx + dy * dy < R2) { g = B[4]; break; }
    }
    if (g >= 0) c[k * 3 + g]++;
  }
  if (p.hits.size > 900) p.hits.clear();
  p.hits.set(key, c);
  return c;
}
/* chance that the column's shots kill: every shot is a fresh pattern aimed at its part */
function chanceAt(p, d, col, g, m, health, speed) {
  const dmg = interp(g[0], g[1], d), R = p.runs;
  // too far to arrive before despawning, or too weak even if every projectile hit the best part
  if (d / speed > LIFE || dmg * Math.max(m[0], m[1], m[2]) * p.pel * (col.h + col.t + col.l) < health - EPS) return 0;
  const tot = new Float64Array(R);
  let shot = 0;
  for (const [part, n] of [["h", col.h], ["t", col.t], ["l", col.l]]) {
    if (!n) continue;
    const c = hits(p, d, part);
    for (let k = 0; k < n; k++, shot++) {
      const off = (shot * 131) % R;              // another run's pattern for each shot
      for (let r = 0; r < R; r++) { const i = ((r + off) % R) * 3; tot[r] += dmg * (c[i] * m[0] + c[i + 1] * m[1] + c[i + 2] * m[2]); }
    }
  }
  let k = 0;
  for (let r = 0; r < R; r++) if (tot[r] >= health - EPS) k++;
  return k / R;
}
function pelletBands(p, col, g, m, health, chance, speed) {
  const best = Math.max(...m) * p.pel * (col.h + col.t + col.l) * Math.max(...g[1]);
  if (best < health - EPS) return [];            // can't kill even if everything hits the best part
  const ok = (d) => chanceAt(p, d, col, g, m, health, speed) >= chance - 1e-12;
  const Ds = [], on = [], last = g[0][g[0].length - 1];
  for (let d = 0.5; d < last + 3; d += 3) { Ds.push(d); on.push(ok(d)); }
  let d = Ds[Ds.length - 1];
  while (on[on.length - 1] && d < MAX) { d = Math.min(MAX, d + 10); Ds.push(d); on.push(ok(d)); }
  const edge = (lo, hi, rising) => { for (let i = 0; i < 9; i++) { const mid = (lo + hi) / 2; if (ok(mid) === rising) hi = mid; else lo = mid; } return (lo + hi) / 2; };
  const out = [];
  for (let i = 0; i < Ds.length; i++) {
    if (!on[i]) continue;
    let j = i;
    while (j + 1 < Ds.length && on[j + 1]) j++;
    out.push([i === 0 ? 0 : edge(Ds[i - 1], Ds[i], true), j === Ds.length - 1 ? (Ds[j] >= MAX - EPS ? null : Ds[j]) : edge(Ds[j], Ds[j + 1], false)]);
    i = j;
  }
  return out;
}

/* sort key of a range: furthest first, then the closer start, then the longer one */
function key(bands) {
  if (!bands.length) return [-1, 0, 0];
  let reach = 0, start = Infinity, len = 0;
  for (const [a, b] of bands) { const e = b === null ? MAX : b; reach = Math.max(reach, e); start = Math.min(start, a); len += e - a; }
  return [reach, -start, len];
}
const r6 = (x) => Math.round(x * 1e6) / 1e6;
const cmp = (a, b) => { for (let i = 0; i < a.length; i++) if (Math.abs(a[i] - b[i]) > 1e-9) return a[i] < b[i] ? -1 : 1; return 0; };

/* attachments the game doesn't allow together. Attachments that come out the same share one
   entry: where its first isn't allowed, another of them stands in. -> per slot the one to
   use (0 = the entry's first) or null when there's no allowed way to build the setup */
function restrictions(G) {
  if (!G.q) return null;
  const bad = new Set(G.q.flatMap(([a, b]) => [`${a}\n${b}`, `${b}\n${a}`])), named = new Set(G.q.flat());
  const all = (i, a) => [G.a[i][a][0], ...G.a[i][a][5]];
  const fits = (names) => { for (let i = 0; i < names.length; i++) for (let j = i + 1; j < names.length; j++) if (bad.has(`${names[i]}\n${names[j]}`)) return false; return true; };
  const memo = new Map();
  return {
    pick(s) {
      const key = s.slice(0, 5).join();
      if (memo.has(key)) return memo.get(key);
      const on = [0, 1, 2, 3, 4].filter((i) => s[i] >= 0), first = on.map((i) => all(i, s[i])[0]);
      let out = null;
      if (fits(first)) out = [0, 0, 0, 0, 0];
      else {
        const go = (k, names, use) => {
          if (k === on.length) { out = [0, 1, 2, 3, 4].map((i) => (on.includes(i) ? use[on.indexOf(i)] : 0)); return true; }
          const list = all(on[k], s[on[k]]); let free = false;
          for (let m = 0; m < list.length; m++) {
            if (!named.has(list[m])) { if (free) continue; free = true; }   // unrestricted ones are all alike
            if (fits([...names, list[m]]) && go(k + 1, [...names, list[m]], [...use, m])) return true;
          }
          return false;
        };
        go(0, [], []);
      }
      memo.set(key, out);
      return out;
    },
    // which of the entry's attachments can be used in place of the one picked
    also(s, use, i) {
      const others = [0, 1, 2, 3, 4].filter((j) => j !== i && s[j] >= 0).map((j) => all(j, s[j])[use[j]]);
      return all(i, s[i]).map((n, m) => m).filter((m) => m !== use[i] && fits([...others, all(i, s[i])[m]]));
    },
  };
}

/* spec: cols [{h,t,l}], health, chance 0..1, aim "aim"|"hip", spread "pellets"|"all"|"none",
   sup / joke / admin / rest (include), reach "best"|"none" (pick range-only attachments or leave them off) */
async function compute(spec, my) {
  const rows = [], runs = spec.runs || 600;
  let done = 0, lastPost = 0;
  const parts = spec.parts || 1;
  for (let gi = spec.part || 0; gi < D.guns.length; gi += parts) {   // several workers share the guns out
    const G = D.guns[gi];
    if (my !== gen) return null;
    done++;
    if (G.x && !spec.admin) continue;
    const allowed = G.a.map((sl) => sl.map((a) => (spec.sup || !(a[3] & SUP)) && (spec.joke || !(a[3] & JOKE)) && (G.x || spec.admin || !(a[3] & ADMIN))));
    const groups = new Map(), R = spec.rest ? null : restrictions(G);
    for (const s of G.s) {
      let ok = true, vk = "", n = 0, extra = 0;
      for (let i = 0; i < 5; i++) {
        const a = s[i];
        if (a < 0) { vk += "-,"; continue; }
        if (!allowed[i][a]) { ok = false; break; }
        n++;
        if (G.a[i][a][3] & VARIATION) vk += `${a},`; else { vk += "-,"; extra++; }
      }
      if (!ok || (extra && spec.reach === "none")) continue;
      if (R && !R.pick(s)) continue;
      const g = D.graphs[s[5]], m = [s[6], s[7], s[8]], spreads = s[14] >= 0;
      if (spec.nopel && s[9] > 1) continue;
      const usePel = spec.spread !== "none" && spreads && (s[9] > 1 || spec.spread === "all");
      const bands = spec.cols.map((c) => {
        if (!(c.h + c.t + c.l)) return [];
        if (!usePel) return singleBands(g, s[9] * (c.h * m[0] + c.t * m[1] + c.l * m[2]), spec.health, s[10]);
        return pelletBands(pattern(s[9], s[11], s[12], s[13], spec.aim === "hip" ? s[15] : s[14], runs), c, g, m, spec.health, spec.chance, s[10]);
      });
      if (!bands.some((b) => b.length)) { if (usePel && performance.now() - lastPost > 60) { lastPost = performance.now(); postMessage({ t: "progress", id: my, done, total: Math.ceil((D.guns.length - (spec.part || 0)) / parts) }); await new Promise((r) => setTimeout(r)); if (my !== gen) return null; } continue; }
      const k = bands.flatMap(key), cur = groups.get(vk), c = cur ? cmp(k, cur.k) : 1;
      if (!cur || c > 0 || (c === 0 && n < cur.n)) groups.set(vk, { s, bands, k, n });
      if (usePel && performance.now() - lastPost > 60) { lastPost = performance.now(); postMessage({ t: "progress", id: my, done, total: Math.ceil((D.guns.length - (spec.part || 0)) / parts) }); await new Promise((r) => setTimeout(r)); if (my !== gen) return null; }
    }
    for (const [vk, { s, bands, k }] of groups) {
      const rate = D.rates[s[18]], use = R ? R.pick(s) : null;
      const att = (i, a) => {
        const A = G.a[i][a], names = [A[0], ...A[5]], shown = [A[1], ...A[4]], m = use ? use[i] : 0;
        return { n: names[m], d: shown[m], c: A[2], also: use ? R.also(s, use, i).map((x) => shown[x]) : A[4], v: !!(A[3] & VARIATION) };
      };
      rows.push({ w: G.w, g: D.names[s[16]], c: G.c, r: G.r, t: G.t, x: G.x, k, vk, plain: vk === "-,-,-,-,-,", pel: s[9],
        a: s.slice(0, 5).map((a, i) => (a < 0 ? null : att(i, a))),
        m: D.modes[s[17]], f: rate[0], fm: rate[1], b: bands.map((x) => x.map(([p, q]) => [r6(p), q === null ? null : r6(q)])) });
    }
    if (performance.now() - lastPost > 120) { lastPost = performance.now(); postMessage({ t: "progress", id: my, done, total: Math.ceil((D.guns.length - (spec.part || 0)) / parts) }); await new Promise((r) => setTimeout(r)); }
  }
  return rows;
}

const loaded = new Map();
self.onmessage = async (e) => {
  const m = e.data;
  if (m.t !== "run") return;
  const my = gen = m.id;
  try {
    if (!loaded.has(m.url)) {
      const r = await fetch(m.url);
      if (r.status !== 200) throw new Error(`couldn't load the gun data (${r.status})`);  // (202: the local app hasn't got them)
      let buf = new Uint8Array(await r.arrayBuffer());
      if (buf[0] === 0x1f && buf[1] === 0x8b) buf = new Uint8Array(await new Response(new Blob([buf]).stream().pipeThrough(new DecompressionStream("gzip"))).arrayBuffer());
      loaded.set(m.url, JSON.parse(new TextDecoder().decode(buf)));
    }
    if (my !== gen) return;
    if (D !== loaded.get(m.url)) { D = loaded.get(m.url); patterns.clear(); }
    const t0 = performance.now(), rows = await compute(m.spec, my);
    if (rows && my === gen) postMessage({ t: "rows", id: my, rows, date: D.date, ms: Math.round(performance.now() - t0) });
  } catch (err) {
    if (my === gen) postMessage({ t: "fail", id: my, error: String((err && err.message) || err) });
  }
};
