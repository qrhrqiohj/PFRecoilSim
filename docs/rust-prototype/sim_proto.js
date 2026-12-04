/* Prototype: RecoilSim's simulate() hot loop as plain scalar code (what a Rust port would be),
   on the exact inputs the Python engine uses for one setup (export_case.py). Aimed fire, drop held
   over (the search's defaults). Measures speed and checks climb / spread against Python's. */
"use strict";
const fs = require("fs");
const C = JSON.parse(fs.readFileSync(process.argv[2], "utf8"));

// ---------------------------------------------------------------- random numbers (mulberry32)
function rng(seed) {
  let a = (seed * 2654435761) >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

// ---------------------------------------------------------------- springs (springs.py spring_coeffs)
function coeffs(d, s, dt, out, o) {
  if (s === 0) { out[o] = 1; out[o + 1] = dt; out[o + 2] = 0; out[o + 3] = 1; return; }
  const x = s * dt, d2 = d * d;
  let w, co, si;
  if (d2 < 1) { w = Math.sqrt(1 - d2); const e = Math.exp(-d * x) / w; co = e * Math.cos(w * x); si = e * Math.sin(w * x); }
  else if (d2 === 1) { co = Math.exp(-d * x); w = 1; si = co * x; }
  else { w = Math.sqrt(d2 - 1); const A = Math.exp((-d + w) * x) / (2 * w), B = Math.exp((-d - w) * x) / (2 * w); co = A + B; si = A - B; }
  out[o] = w * co + d * si; out[o + 1] = si / s; out[o + 2] = -s * si; out[o + 3] = w * co - d * si;  // pp pv vp vv (target 0)
}

class Group {
  constructor(g, R) {
    this.n = g.n; this.R = R; this.g = g;
    const L = g.n * 3;
    this.p = new Float64Array(R * L); this.v = new Float64Array(R * L);
    this.d = Float64Array.from(g.d.flat()); this.s = Float64Array.from(g.s.flat());
    this.fd = this.d.slice(); this.fs = this.s.slice();
    this.mean = Float64Array.from(g.mean.flat()); this.vr = Float64Array.from(g.var.flat()); this.has = Float64Array.from(g.has.flat());
    this.c = new Float64Array(L * 4); this.time = 0; this.last = -1e9; this.inRec = [false, false, false];
    this.pos = new Float64Array(R * 3);
  }
  advance(t) {
    const dt = t - this.time;
    if (dt <= 0) return;
    const L = this.n * 3, c = this.c, p = this.p, v = this.v;
    for (let k = 0; k < L; k++) coeffs(this.d[k], this.s[k], Math.round(dt * 1e12) / 1e12, c, k * 4);
    for (let r = 0; r < this.R; r++) {
      const b = r * L;
      for (let k = 0; k < L; k++) {
        const P = p[b + k], V = v[b + k], q = k * 4;
        p[b + k] = c[q] * P + c[q + 1] * V;
        v[b + k] = c[q + 2] * P + c[q + 3] * V;
      }
    }
    this.time = t;
  }
  impulse(t, mult, rnd) {
    this.advance(t);
    this.d.set(this.fd); this.s.set(this.fs); this.inRec[0] = this.inRec[1] = this.inRec[2] = false;
    const L = this.n * 3, v = this.v, m = this.mean, vr = this.vr, h = this.has;
    for (let r = 0; r < this.R; r++) {
      const b = r * L;
      for (let k = 0; k < L; k++) v[b + k] += (vr[k] * 2 * rnd() - vr[k] + m[k]) * h[k] * mult;
    }
    this.last = t;
  }
  checkRecovery(t, forceUntil) {
    for (let j = 0; j < 3; j++) {
      const rc = this.g.rec[j];
      if (this.inRec[j] || !rc) continue;
      const due = this.last + rc.delay;
      if (due < t + 1e-9 || (forceUntil !== undefined && due <= forceUntil + 1e-9)) {
        this.advance(t);
        rc.rows.forEach((row, i) => { if (i < this.n) { this.d[i * 3 + j] = row[0]; this.s[i * 3 + j] = row[1]; } });
        this.inRec[j] = true;
      }
    }
  }
  nextRecovery() {
    let m = Infinity;
    for (let j = 0; j < 3; j++) { const rc = this.g.rec[j]; if (rc && !this.inRec[j]) m = Math.min(m, this.last + rc.delay); }
    return m;
  }
  position(t) {  // sum over layers -> pos[R*3]
    this.advance(t);
    const L = this.n * 3, p = this.p, out = this.pos;
    for (let r = 0; r < this.R; r++) {
      let x = 0, y = 0, z = 0;
      for (let i = 0; i < this.n; i++) { const b = r * L + i * 3; x += p[b]; y += p[b + 1]; z += p[b + 2]; }
      out[r * 3] = x; out[r * 3 + 1] = y; out[r * 3 + 2] = z;
    }
    return out;
  }
}

// axis-angle -> 3x3 (row-major) into m at o
function aaMat(x, y, z, m) {
  const th = Math.sqrt(x * x + y * y + z * z);
  if (th <= 1e-12) { m[0] = 1; m[1] = 0; m[2] = 0; m[3] = 0; m[4] = 1; m[5] = 0; m[6] = 0; m[7] = 0; m[8] = 1; return; }
  const kx = x / th, ky = y / th, kz = z / th, c = Math.cos(th), s = Math.sin(th), C1 = 1 - c;
  m[0] = c + kx * kx * C1; m[1] = kx * ky * C1 - kz * s; m[2] = kx * kz * C1 + ky * s;
  m[3] = ky * kx * C1 + kz * s; m[4] = c + ky * ky * C1; m[5] = ky * kz * C1 - kx * s;
  m[6] = kz * kx * C1 - ky * s; m[7] = kz * ky * C1 + kx * s; m[8] = c + kz * kz * C1;
}
const mul = (a, b, o) => { for (let i = 0; i < 3; i++) for (let j = 0; j < 3; j++) o[i * 3 + j] = a[i * 3] * b[j] + a[i * 3 + 1] * b[3 + j] + a[i * 3 + 2] * b[6 + j]; };
const mv = (a, x, y, z, o) => { o[0] = a[0] * x + a[1] * y + a[2] * z; o[1] = a[3] * x + a[4] * y + a[5] * z; o[2] = a[6] * x + a[7] * y + a[8] * z; };

const PHI0 = 0.7548776662466927, PHI1 = 0.5698402909980532;
const PHI = (() => { let phi = 1; for (let i = 0; i < 6; i++) { const v = phi ** 3; phi -= phi * (v - phi - 1) / (2 * v + 1); } return [1 / phi, 1 / phi ** 2]; })();

function simulate(R, seed) {
  const rnd = rng(seed);
  const groups = C.groups.map((g) => new Group(g, R)), [cam, rot, trans] = groups;
  const n = C.sample_times.length, P = C.pellets, D = C.distance, fps = C.fps;
  const impacts = new Float64Array(R * n * P * 2);
  const ev = [];
  for (let i = 0; i < n; i++) { ev.push([C.sample_times[i], 0, i]); ev.push([C.impulse_times[i], 2, i]); }
  ev.sort((a, b) => (Math.round(a[0] * 1e9) - Math.round(b[0] * 1e9)) || a[1] - b[1]);
  const pose = C.pose, SPREAD = C.spread, CSPREAD = C.centerspread, SPEED = C.speed, BACC = C.baccel, MULT = C.mult;
  const F = (x) => Float64Array.from(x);
  const fP = F(pose ? pose.P : [0, 0, 0]), fRa = F(pose ? pose.Ra.flat() : [1, 0, 0, 0, 1, 0, 0, 0, 1]);
  const fw = F(pose ? pose.w : [0, 0, 0]), fRf = F(pose ? pose.Rf.flat() : [1, 0, 0, 0, 1, 0, 0, 0, 1]);
  const fwx = fw[0], fwy = fw[1], fwz = fw[2], fPx = fP[0], fPy = fP[1], fPz = fP[2];
  const sidx = new Float64Array(R).map(() => Math.floor(rnd() * 100000));
  const Mc = new Float64Array(9), Rr = new Float64Array(9), T1 = new Float64Array(9), T2 = new Float64Array(9), M = new Float64Array(9);
  const lp = new Float64Array(3), q = new Float64Array(3), o = new Float64Array(3), dk = new Float64Array(3);
  const recUntil = (t) => {
    for (const gp of groups) {
      for (;;) {
        const tr = gp.nextRecovery();
        if (tr === Infinity) break;
        const ft = (Math.floor(tr * fps + 1e-9) + 1) / fps;
        if (ft > t + 1e-9) break;
        const before = gp.nextRecovery();
        gp.checkRecovery(ft);
        if (gp.nextRecovery() === before) gp.checkRecovery(ft, before);
      }
    }
  };
  const evT = Float64Array.from(ev, (e) => e[0]), evK = Int32Array.from(ev, (e) => e[1]), evI = Int32Array.from(ev, (e) => e[2]);
  for (let e = 0; e < evT.length; e++) {
    const t = evT[e], kind = evK[e], i = evI[e];
    if (kind === 0) {
      recUntil(t - 1e-6);
      const cp = cam.position(t), rp = rot.position(t), tp = trans.position(t);
      for (let r = 0; r < R; r++) {
        aaMat(cp[r * 3], cp[r * 3 + 1], cp[r * 3 + 2], Mc);
        aaMat(rp[r * 3], rp[r * 3 + 1], rp[r * 3 + 2], Rr);
        mv(Rr, fwx, fwy, fwz, lp);
        lp[0] += tp[r * 3]; lp[1] += tp[r * 3 + 1]; lp[2] += tp[r * 3 + 2];
        mv(fRa, lp[0], lp[1], lp[2], q);
        mv(Mc, fPx + q[0], fPy + q[1], fPz + q[2], o);
        mul(Mc, fRa, T1); mul(T1, Rr, T2); mul(T2, fRf, M);
        let cx = 0, cy = 0;
        if (CSPREAD > 0) { const a = rnd() * 2 * Math.PI, rad = Math.sqrt(rnd()) * CSPREAD; cx = rad * Math.cos(a); cy = rad * Math.sin(a); }
        for (let k = 0; k < P; k++) {
          let lx = cx, ly = cy;
          if (SPREAD) {
            let idx = sidx[r], x, y, rr;
            for (;;) { idx++; let a = PHI0 * idx, b = PHI1 * idx; a -= Math.floor(a); b -= Math.floor(b); x = 2 * a - 1; y = 2 * b - 1; rr = x * x + y * y; if (rr > 0 && rr < 1) break; }
            sidx[r] = idx;
            const m = Math.sqrt(-Math.log(1 - rr) / rr);
            lx += SPREAD * m * x; ly += SPREAD * m * y;
          }
          if (SPREAD || CSPREAD > 0) { const nn = Math.sqrt(lx * lx + ly * ly + 1); mv(M, lx / nn, ly / nn, -1 / nn, dk); }
          else { dk[0] = -M[2]; dk[1] = -M[5]; dk[2] = -M[8]; }
          const vx = SPEED * dk[0], vy = SPEED * dk[1], vz = SPEED * dk[2];
          const ax = BACC * dk[0], ay = BACC * dk[1], az = BACC * dk[2];
          const target = Math.min(-D, o[2] - 0.01);
          let tt;
          if (Math.abs(az) < 1e-9) tt = (target - o[2]) / vz;
          else {
            const A = 0.5 * az, B = vz, Cc = o[2] - target, disc = B * B - 4 * A * Cc;
            if (disc < 0) tt = Infinity;
            else { const sq = Math.sqrt(disc), t1 = (-B - sq) / (2 * A), t2 = (-B + sq) / (2 * A); tt = (t1 > 0 && (t1 < t2 || t2 <= 0)) ? t1 : t2; }
          }
          if (!(tt > 0)) tt = Infinity;
          const b = ((r * n + i) * P + k) * 2;
          impacts[b] = o[0] + vx * tt + 0.5 * ax * tt * tt;
          impacts[b + 1] = o[1] + vy * tt + 0.5 * ay * tt * tt;
        }
      }
    } else {
      recUntil(t);
      for (const gp of groups) gp.impulse(t, MULT, rnd);
    }
  }
  return { impacts, n, P };
}

// optimizer.pattern_parts: climb = mean |average landing point per shot|, spread = RMS from it
function parts({ impacts, n, P }, R) {
  let climb = 0, s2 = 0, cnt = 0;
  for (let i = 0; i < n; i++) {
    let mx = 0, my = 0, c = 0;
    for (let r = 0; r < R; r++) for (let k = 0; k < P; k++) { const b = ((r * n + i) * P + k) * 2; if (Number.isFinite(impacts[b]) && Number.isFinite(impacts[b + 1])) { mx += impacts[b]; my += impacts[b + 1]; c++; } }
    mx /= c; my /= c; climb += Math.hypot(mx, my);
    for (let r = 0; r < R; r++) for (let k = 0; k < P; k++) { const b = ((r * n + i) * P + k) * 2; if (Number.isFinite(impacts[b])) { s2 += (impacts[b] - mx) ** 2 + (impacts[b + 1] - my) ** 2; cnt++; } }
  }
  return { climb: climb / n, spread: Math.sqrt(s2 / cnt) };
}

for (let i = 0; i < 3; i++) simulate(200, i);  // warm up the JIT
for (const R of [200, 3000]) {
  const N = R === 200 ? 50 : 5;
  const t = process.hrtime.bigint();
  let res;
  for (let i = 0; i < N; i++) res = simulate(R, i + 1);
  const ms = Number(process.hrtime.bigint() - t) / 1e6 / N;
  const p = parts(res, R);
  console.log(`js     ${C.weapon} runs=${R}: ${ms.toFixed(2)} ms/setup  climb=${p.climb.toFixed(4)} spread=${p.spread.toFixed(4)}`);
}
