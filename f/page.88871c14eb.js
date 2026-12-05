/* Minimal WebGL2 renderer for the range: lit triangle meshes, an infinite
   grid baseplate and back wall, point sprites (holes, muzzle flash) and
   camera-facing tracer quads. No external libraries. */
"use strict";

const M4 = {
  ident() { const m = new Float32Array(16); m[0] = m[5] = m[10] = m[15] = 1; return m; },
  mul(a, b) {
    const o = new Float32Array(16);
    for (let c = 0; c < 4; c++) for (let r = 0; r < 4; r++) {
      o[c * 4 + r] = a[r] * b[c * 4] + a[4 + r] * b[c * 4 + 1] + a[8 + r] * b[c * 4 + 2] + a[12 + r] * b[c * 4 + 3];
    }
    return o;
  },
  persp(fovy, aspect, near, far) {
    const f = 1 / Math.tan(fovy / 2), m = new Float32Array(16);
    m[0] = f / aspect; m[5] = f; m[10] = (far + near) / (near - far); m[11] = -1; m[14] = (2 * far * near) / (near - far);
    return m;
  },
  trans(x, y, z) { const m = M4.ident(); m[12] = x; m[13] = y; m[14] = z; return m; },
  // Roblox CFrame components (x,y,z,r00..r22) -> column-major matrix
  fromCF(c) {
    const m = M4.ident();
    m[0] = c[3]; m[4] = c[4]; m[8] = c[5];
    m[1] = c[6]; m[5] = c[7]; m[9] = c[8];
    m[2] = c[9]; m[6] = c[10]; m[10] = c[11];
    m[12] = c[0]; m[13] = c[1]; m[14] = c[2];
    return m;
  },
  // rotation by an axis-angle vector (CFrameLib.fromAxisAngle)
  axisAngle(v) {
    const th = Math.hypot(v[0], v[1], v[2]);
    if (th < 1e-9) return M4.ident();
    const x = v[0] / th, y = v[1] / th, z = v[2] / th, c = Math.cos(th), s = Math.sin(th), C = 1 - c;
    const m = M4.ident();
    m[0] = c + x * x * C; m[4] = x * y * C - z * s; m[8] = x * z * C + y * s;
    m[1] = y * x * C + z * s; m[5] = c + y * y * C; m[9] = y * z * C - x * s;
    m[2] = z * x * C - y * s; m[6] = z * y * C + x * s; m[10] = c + z * z * C;
    return m;
  },
  rotY(a) { const m = M4.ident(), c = Math.cos(a), s = Math.sin(a); m[0] = c; m[8] = s; m[2] = -s; m[10] = c; return m; },
  rotX(a) { const m = M4.ident(), c = Math.cos(a), s = Math.sin(a); m[5] = c; m[9] = -s; m[6] = s; m[10] = c; return m; },
  scale(x, y, z) { const m = M4.ident(); m[0] = x; m[5] = y; m[10] = z; return m; },
  invRigid(m) {
    // inverse of a rotation+translation matrix
    const o = M4.ident();
    o[0] = m[0]; o[1] = m[4]; o[2] = m[8];
    o[4] = m[1]; o[5] = m[5]; o[6] = m[9];
    o[8] = m[2]; o[9] = m[6]; o[10] = m[10];
    o[12] = -(o[0] * m[12] + o[4] * m[13] + o[8] * m[14]);
    o[13] = -(o[1] * m[12] + o[5] * m[13] + o[9] * m[14]);
    o[14] = -(o[2] * m[12] + o[6] * m[13] + o[10] * m[14]);
    return o;
  },
  apply(m, p) {
    return [m[0] * p[0] + m[4] * p[1] + m[8] * p[2] + m[12], m[1] * p[0] + m[5] * p[1] + m[9] * p[2] + m[13], m[2] * p[0] + m[6] * p[1] + m[10] * p[2] + m[14]];
  },
  lookAt(eye, at) {
    // camera-to-world matrix looking from eye to at (camera looks down -Z)
    let fz = [eye[0] - at[0], eye[1] - at[1], eye[2] - at[2]];
    const l = Math.hypot(...fz) || 1; fz = fz.map((v) => v / l);
    let rx = [fz[2], 0, -fz[0]];
    const lr = Math.hypot(...rx) || 1; rx = rx.map((v) => v / lr);
    const uy = [fz[1] * rx[2] - fz[2] * rx[1], fz[2] * rx[0] - fz[0] * rx[2], fz[0] * rx[1] - fz[1] * rx[0]];
    const m = M4.ident();
    m[0] = rx[0]; m[1] = rx[1]; m[2] = rx[2];
    m[4] = uy[0]; m[5] = uy[1]; m[6] = uy[2];
    m[8] = fz[0]; m[9] = fz[1]; m[10] = fz[2];
    m[12] = eye[0]; m[13] = eye[1]; m[14] = eye[2];
    return m;
  },
};

const LIT_VS = `#version 300 es
in vec3 aPos; in vec3 aNorm; in vec4 aCol;
uniform mat4 uProj, uView, uModel;
out vec3 vNorm; out vec4 vCol; out vec3 vWorld;
void main() {
  vec4 w = uModel * vec4(aPos, 1.0);
  vWorld = w.xyz;
  vNorm = mat3(uModel) * aNorm;
  vCol = aCol;
  gl_Position = uProj * uView * w;
}`;
const LIT_FS = `#version 300 es
precision highp float;
in vec3 vNorm; in vec4 vCol; in vec3 vWorld;
uniform vec3 uLight; uniform vec3 uEye; uniform vec3 uFog; uniform vec2 uFogRange;
uniform float uAlphaMul;
out vec4 frag;
void main() {
  vec3 n = normalize(vNorm);
  float diff = max(dot(n, uLight), 0.0);
  float rim = max(dot(n, normalize(uEye - vWorld)), 0.0);
  vec3 c = vCol.rgb * (0.4 + 0.6 * diff) + vCol.rgb * 0.08 * rim;
  float alpha = vCol.a * uAlphaMul;
  if (vCol.a < 0.0) { c = vCol.rgb * 1.5; alpha = uAlphaMul; } // neon parts glow
  float d = distance(uEye, vWorld);
  float f = clamp((d - uFogRange.x) / (uFogRange.y - uFogRange.x), 0.0, 1.0);
  frag = vec4(mix(c, uFog, f), alpha);
}`;

const GRID_VS = `#version 300 es
in vec3 aPos;
uniform mat4 uProj, uView;
out vec3 vWorld;
void main() { vWorld = aPos; gl_Position = uProj * uView * vec4(aPos, 1.0); }`;
const GRID_FS = `#version 300 es
precision highp float;
in vec3 vWorld;
uniform vec3 uEye; uniform vec3 uFog; uniform vec2 uFogRange;
uniform vec3 uBase; uniform vec3 uLine; uniform vec3 uMajor; uniform int uAxis; // 0 ground (xz), 1 wall (xy)
out vec4 frag;
float gridLine(vec2 p, float size) {
  vec2 g = abs(fract(p / size - 0.5) - 0.5) / fwidth(p / size);
  return 1.0 - min(min(g.x, g.y), 1.0);
}
void main() {
  vec2 p = uAxis == 0 ? vWorld.xz : vWorld.xy;
  float minor = gridLine(p, 4.0);
  float major = gridLine(p, 40.0);
  vec3 c = uBase;
  c = mix(c, uLine, minor * 0.55);
  c = mix(c, uMajor, major * 0.8);
  float d = distance(uEye, vWorld);
  float f = clamp((d - uFogRange.x) / (uFogRange.y - uFogRange.x), 0.0, 1.0);
  frag = vec4(mix(c, uFog, f), 1.0);
}`;

const PT_VS = `#version 300 es
in vec3 aPos; in vec4 aCol; in float aSize;
uniform mat4 uProj, uView; uniform float uScale;
out vec4 vCol;
void main() {
  vec4 v = uView * vec4(aPos, 1.0);
  gl_Position = uProj * v;
  gl_PointSize = clamp(aSize * uScale / max(-v.z, 0.05), 1.5, 220.0);
  vCol = aCol;
}`;
const PT_FS = `#version 300 es
precision highp float;
in vec4 vCol; uniform int uSoft;
out vec4 frag;
void main() {
  vec2 d = gl_PointCoord - 0.5;
  float r = length(d) * 2.0;
  if (r > 1.0) discard;
  float a = uSoft == 1 ? pow(1.0 - r, 1.6) : (r > 0.72 ? 0.85 : 1.0);
  vec3 c = uSoft == 1 ? vCol.rgb : (r > 0.72 ? vCol.rgb * 0.35 : vCol.rgb);
  frag = vec4(c, vCol.a * a);
}`;

const LINE_VS = `#version 300 es
in vec3 aPos; in vec4 aCol;
uniform mat4 uProj, uView;
out vec4 vCol;
void main() { vCol = aCol; gl_Position = uProj * uView * vec4(aPos, 1.0); }`;
const LINE_FS = `#version 300 es
precision highp float;
in vec4 vCol; out vec4 frag;
void main() { frag = vCol; }`;

function hexRGB(h) {
  const n = parseInt(h || "888888", 16);
  return [((n >> 16) & 255) / 255, ((n >> 8) & 255) / 255, (n & 255) / 255];
}

/* -------------------------------------------------------------- geometry */
const Geo = {
  box(out, M, sx, sy, sz, col) {
    const hx = sx / 2, hy = sy / 2, hz = sz / 2;
    const faces = [
      [[1, 0, 0], [[hx, -hy, -hz], [hx, hy, -hz], [hx, hy, hz], [hx, -hy, hz]]],
      [[-1, 0, 0], [[-hx, -hy, hz], [-hx, hy, hz], [-hx, hy, -hz], [-hx, -hy, -hz]]],
      [[0, 1, 0], [[-hx, hy, -hz], [-hx, hy, hz], [hx, hy, hz], [hx, hy, -hz]]],
      [[0, -1, 0], [[-hx, -hy, hz], [-hx, -hy, -hz], [hx, -hy, -hz], [hx, -hy, hz]]],
      [[0, 0, 1], [[hx, -hy, hz], [hx, hy, hz], [-hx, hy, hz], [-hx, -hy, hz]]],
      [[0, 0, -1], [[-hx, -hy, -hz], [-hx, hy, -hz], [hx, hy, -hz], [hx, -hy, -hz]]],
    ];
    for (const [n, q] of faces) Geo.quad(out, M, q, n, col);
  },
  wedge(out, M, sx, sy, sz, col) {
    // Roblox WedgePart: full bottom and back (+Z) faces, slope rising towards +Z
    const hx = sx / 2, hy = sy / 2, hz = sz / 2;
    Geo.quad(out, M, [[-hx, -hy, hz], [-hx, -hy, -hz], [hx, -hy, -hz], [hx, -hy, hz]], [0, -1, 0], col);
    Geo.quad(out, M, [[hx, -hy, hz], [hx, hy, hz], [-hx, hy, hz], [-hx, -hy, hz]], [0, 0, 1], col);
    const ny = sz, nz = -sy, l = Math.hypot(ny, nz);
    Geo.quad(out, M, [[-hx, -hy, -hz], [-hx, hy, hz], [hx, hy, hz], [hx, -hy, -hz]], [0, ny / l, nz / l], col);
    Geo.tri(out, M, [hx, -hy, -hz], [hx, hy, hz], [hx, -hy, hz], [1, 0, 0], col);
    Geo.tri(out, M, [-hx, -hy, hz], [-hx, hy, hz], [-hx, -hy, -hz], [-1, 0, 0], col);
  },
  cylinder(out, M, len, rad1, rad2, axis, col, seg = 14) {
    // axis 0: along X (Part cylinder), 1: along Y (cylinder mesh)
    // axis 2: along Z (used for tube-shaped mesh proxies)
    const P = (a, h) => {
      const c = Math.cos(a), s = Math.sin(a);
      return axis === 0 ? [h, c * rad1, s * rad2] : axis === 1 ? [c * rad1, h, s * rad2] : [c * rad1, s * rad2, h];
    };
    const N = (a) => (axis === 0 ? [0, Math.cos(a), Math.sin(a)] : axis === 1 ? [Math.cos(a), 0, Math.sin(a)] : [Math.cos(a), Math.sin(a), 0]);
    const h = len / 2;
    const cap1 = axis === 0 ? [h, 0, 0] : axis === 1 ? [0, h, 0] : [0, 0, h];
    const cap0 = cap1.map((v) => -v);
    const n1 = axis === 0 ? [1, 0, 0] : axis === 1 ? [0, 1, 0] : [0, 0, 1];
    for (let i = 0; i < seg; i++) {
      const a0 = (i / seg) * Math.PI * 2, a1 = ((i + 1) / seg) * Math.PI * 2;
      Geo.triN(out, M, [P(a0, -h), P(a1, -h), P(a1, h)], [N(a0), N(a1), N(a1)], col);
      Geo.triN(out, M, [P(a0, -h), P(a1, h), P(a0, h)], [N(a0), N(a1), N(a0)], col);
      Geo.tri(out, M, cap1, P(a0, h), P(a1, h), n1, col);
      Geo.tri(out, M, cap0, P(a1, -h), P(a0, -h), n1.map((v) => -v), col);
    }
  },
  sphere(out, M, sx, sy, sz, col, seg = 10) {
    for (let i = 0; i < seg; i++) for (let j = 0; j < seg * 2; j++) {
      const t0 = (i / seg) * Math.PI, t1 = ((i + 1) / seg) * Math.PI;
      const p0 = (j / (seg * 2)) * Math.PI * 2, p1 = ((j + 1) / (seg * 2)) * Math.PI * 2;
      const S = (t, p) => [Math.sin(t) * Math.cos(p), Math.cos(t), Math.sin(t) * Math.sin(p)];
      const pts = [S(t0, p0), S(t1, p0), S(t1, p1), S(t0, p1)];
      const c = S((t0 + t1) / 2, (p0 + p1) / 2);
      Geo.quad(out, M, pts.map((p) => [p[0] * sx / 2, p[1] * sy / 2, p[2] * sz / 2]), c, col);
    }
  },
  mesh(out, M, mesh, sx, sy, sz, col) {
    const v = mesh.v, f = mesh.f, ms = mesh.size;
    const kx = sx / (ms[0] || 1), ky = sy / (ms[1] || 1), kz = sz / (ms[2] || 1);
    for (let i = 0; i < f.length; i += 3) {
      const a = [v[f[i] * 3] * kx, v[f[i] * 3 + 1] * ky, v[f[i] * 3 + 2] * kz];
      const b = [v[f[i + 1] * 3] * kx, v[f[i + 1] * 3 + 1] * ky, v[f[i + 1] * 3 + 2] * kz];
      const c = [v[f[i + 2] * 3] * kx, v[f[i + 2] * 3 + 1] * ky, v[f[i + 2] * 3 + 2] * kz];
      const u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]], w = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
      const n = [u[1] * w[2] - u[2] * w[1], u[2] * w[0] - u[0] * w[2], u[0] * w[1] - u[1] * w[0]];
      const l = Math.hypot(...n) || 1;
      Geo.tri(out, M, a, b, c, n.map((x) => x / l), col);
    }
  },
  roundedBox(out, M, sx, sy, sz, col, e = 0.28, seg = 8) {
    // superellipsoid: a box with softened edges, smooth normals
    const a = [sx / 2, sy / 2, sz / 2];
    const sp = (v, k) => Math.sign(v) * Math.pow(Math.abs(v), k);
    const P = (t, p) => [a[0] * sp(Math.sin(t), e) * sp(Math.cos(p), e), a[1] * sp(Math.cos(t), e), a[2] * sp(Math.sin(t), e) * sp(Math.sin(p), e)];
    const Nn = (t, p) => {
      const n = [sp(Math.sin(t), 2 - e) * sp(Math.cos(p), 2 - e) / a[0], sp(Math.cos(t), 2 - e) / a[1], sp(Math.sin(t), 2 - e) * sp(Math.sin(p), 2 - e) / a[2]];
      const l = Math.hypot(...n) || 1;
      return n.map((v) => v / l);
    };
    const rows = seg, cols = seg * 2;
    for (let i = 0; i < rows; i++) for (let j = 0; j < cols; j++) {
      const t0 = (i / rows) * Math.PI, t1 = ((i + 1) / rows) * Math.PI;
      const p0 = (j / cols) * Math.PI * 2, p1 = ((j + 1) / cols) * Math.PI * 2;
      const q = [[t0, p0], [t1, p0], [t1, p1], [t0, p1]];
      const pts = q.map(([t, p]) => P(t, p)), ns = q.map(([t, p]) => Nn(t, p));
      Geo.triN(out, M, [pts[0], pts[1], pts[2]], [ns[0], ns[1], ns[2]], col);
      Geo.triN(out, M, [pts[0], pts[2], pts[3]], [ns[0], ns[2], ns[3]], col);
    }
  },
  triN(out, M, ps, ns, col) {
    for (let k = 0; k < 3; k++) {
      const n = ns[k], p = ps[k];
      const t = M4.apply(M, p);
      out.push(t[0], t[1], t[2], M[0] * n[0] + M[4] * n[1] + M[8] * n[2], M[1] * n[0] + M[5] * n[1] + M[9] * n[2], M[2] * n[0] + M[6] * n[1] + M[10] * n[2], col[0], col[1], col[2], col[3]);
    }
  },
  quad(out, M, q, n, col) { Geo.tri(out, M, q[0], q[1], q[2], n, col); Geo.tri(out, M, q[0], q[2], q[3], n, col); },
  tri(out, M, a, b, c, n, col) {
    const tn = [M[0] * n[0] + M[4] * n[1] + M[8] * n[2], M[1] * n[0] + M[5] * n[1] + M[9] * n[2], M[2] * n[0] + M[6] * n[1] + M[10] * n[2]];
    for (const p of [a, b, c]) {
      const t = M4.apply(M, p);
      out.push(t[0], t[1], t[2], tn[0], tn[1], tn[2], col[0], col[1], col[2], col[3]);
    }
  },
};

/* Build gun geometry from exported parts (main-part space).
   Roblox only lets Studio read the shape of meshes you own, so most mesh parts
   and unions arrive as bounding boxes. Those are drawn as stand-in shapes:
   tube-like boxes become cylinders, lenses become tinted discs, and the rest
   become slightly shrunk boxes with softened edges. */
function proxyShape(out, M, sx, sy, sz, col) {
  const d = [sx, sy, sz];
  const order = [0, 1, 2].sort((i, j) => d[j] - d[i]);
  const [L, Mi, S] = order.map((i) => d[i]);
  if (L >= 1.5 * Mi && Mi <= 1.35 * S && S > 0.02) {
    // tube along its longest axis (scope bodies, suppressors, barrels, rails)
    const ax = order[0];
    const r = ((Mi + S) / 2) * 0.47;
    if (ax === 0) Geo.cylinder(out, M, L, r, r, 0, col, 18);
    else if (ax === 1) Geo.cylinder(out, M, L, r, r, 1, col, 18);
    else Geo.cylinder(out, M, L, r, r, 2, col, 18);
    return;
  }
  if (S < 0.04 || S < 0.12 * L) { Geo.box(out, M, sx * 0.96, sy * 0.96, sz * 0.96, col); return; }
  Geo.roundedBox(out, M, sx * 0.94, sy * 0.94, sz * 0.94, col, 0.3, 6);
}
function lensDisc(out, M, sx, sy, sz) {
  const d = [sx, sy, sz];
  const thin = d.indexOf(Math.min(...d));
  const rest = d.filter((_, i) => i !== thin);
  const r1 = rest[0] / 2, r2 = rest[1] / 2;
  const col = [0.55, 0.75, 0.95, 0.22];
  if (thin === 0) Geo.cylinder(out, M, d[0], r1, r2, 0, col, 24);
  else if (thin === 1) Geo.cylinder(out, M, d[1], r1, r2, 1, col, 24);
  else Geo.cylinder(out, M, d[2], r1, r2, 2, col, 24);
}

function buildPartGeometry(parts, meshes) {
  const opaque = [], clear = [];
  for (const p of parts) {
    const t = p.t || 0;
    if (t >= 0.99) continue;
    const rgb = hexRGB(p.c);
    let alpha = 1 - t;
    // Roblox glass only looks see-through once the part has some transparency
    if (p.m === "Glass") alpha = t < 0.05 ? 1 : Math.min(alpha, 0.4);
    if (p.m === "ForceField") alpha = Math.min(alpha, 0.2);
    const isLens = /lens|glass/i.test(p.n || "") && (t > 0.3 || p.m === "Glass" || p.m === "Neon");
    const col = p.m === "Neon" && !isLens ? [...rgb, -1.2] : [...rgb, alpha >= 0.99 ? 1 : alpha];
    const out = alpha >= 0.99 && !isLens ? opaque : clear;
    let M = M4.fromCF(p.cf);
    let [sx, sy, sz] = p.s;
    if (isLens) { lensDisc(clear, M, sx, sy, sz); continue; }
    if (p.sm) {
      const o = p.sm.o || [0, 0, 0];
      if (o[0] || o[1] || o[2]) M = M4.mul(M, M4.trans(o[0], o[1], o[2]));
      const sc = p.sm.s || [1, 1, 1];
      if (p.sm.t === "FileMesh") { proxyShape(out, M, sx, sy, sz, col); continue; }
      sx *= sc[0]; sy *= sc[1]; sz *= sc[2];
      if (p.sm.t === "Cylinder") { Geo.cylinder(out, M, sy, sx / 2, sz / 2, 1, col); continue; }
      if (p.sm.t === "Sphere") { Geo.sphere(out, M, sx, sy, sz, col); continue; }
      if (p.sm.t === "Wedge") { Geo.wedge(out, M, sx, sy, sz, col); continue; }
    }
    if (p.bm) {
      const sc = p.bm.s || [1, 1, 1];
      sx *= sc[0]; sy *= sc[1]; sz *= sc[2];
      if (p.bm.t === "CylinderMesh") { Geo.cylinder(out, M, sy, sx / 2, sz / 2, 1, col); continue; }
    }
    if (p.k === "M" && p.mid && meshes && meshes[p.mid]) { Geo.mesh(out, M, meshes[p.mid], sx, sy, sz, col); continue; }
    if (p.k === "M" || p.k === "U") { proxyShape(out, M, sx, sy, sz, col); continue; }
    if (p.k === "W") { Geo.wedge(out, M, sx, sy, sz, col); continue; }
    if (p.k === "P" && p.sh === "Cylinder") { Geo.cylinder(out, M, sx, sy / 2, sz / 2, 0, col); continue; }
    if (p.k === "P" && p.sh === "Ball") { Geo.sphere(out, M, sx, sy, sz, col); continue; }
    Geo.box(out, M, sx, sy, sz, col);
  }
  return { opaque, clear };
}

/* -------------------------------------------------------------- renderer */
class RangeRenderer {
  constructor(canvas) {
    this.canvas = canvas;
    const gl = canvas.getContext("webgl2", { antialias: true, alpha: false, preserveDrawingBuffer: true });
    if (!gl) throw new Error("WebGL2 is not available in this browser");
    this.gl = gl;
    this.lit = this.program(LIT_VS, LIT_FS);
    this.grid = this.program(GRID_VS, GRID_FS);
    this.pt = this.program(PT_VS, PT_FS);
    this.line = this.program(LINE_VS, LINE_FS);
    this.meshes = {};
    this.dyn = gl.createBuffer();
    this.fog = [0.62, 0.7, 0.78];
    gl.enable(gl.DEPTH_TEST);
    gl.disable(gl.CULL_FACE); // exported parts don't share one winding order
  }

  program(vs, fs) {
    const gl = this.gl;
    const mk = (type, src) => {
      const s = gl.createShader(type);
      gl.shaderSource(s, src); gl.compileShader(s);
      if (!gl.getShaderParameter(s, gl.COMPILE_STATUS)) throw new Error(gl.getShaderInfoLog(s));
      return s;
    };
    const p = gl.createProgram();
    gl.attachShader(p, mk(gl.VERTEX_SHADER, vs)); gl.attachShader(p, mk(gl.FRAGMENT_SHADER, fs));
    gl.linkProgram(p);
    if (!gl.getProgramParameter(p, gl.LINK_STATUS)) throw new Error(gl.getProgramInfoLog(p));
    const u = {};
    const n = gl.getProgramParameter(p, gl.ACTIVE_UNIFORMS);
    for (let i = 0; i < n; i++) { const info = gl.getActiveUniform(p, i); u[info.name] = gl.getUniformLocation(p, info.name); }
    const a = {};
    const na = gl.getProgramParameter(p, gl.ACTIVE_ATTRIBUTES);
    for (let i = 0; i < na; i++) { const info = gl.getActiveAttrib(p, i); a[info.name] = gl.getAttribLocation(p, info.name); }
    return { p, u, a };
  }

  upload(name, data) {
    const gl = this.gl;
    let m = this.meshes[name];
    if (!m) { m = { buf: gl.createBuffer(), count: 0 }; this.meshes[name] = m; }
    gl.bindBuffer(gl.ARRAY_BUFFER, m.buf);
    gl.bufferData(gl.ARRAY_BUFFER, new Float32Array(data), gl.STATIC_DRAW);
    m.count = data.length / 10;
    return m;
  }

  resize() {
    const dpr = Math.min(window.devicePixelRatio || 1, 2);
    const w = Math.round(this.canvas.clientWidth * dpr), h = Math.round(this.canvas.clientHeight * dpr);
    if (this.canvas.width !== w || this.canvas.height !== h) { this.canvas.width = w; this.canvas.height = h; }
    this.gl.viewport(0, 0, w, h);
    return { w, h, dpr };
  }

  begin(cam) {
    // cam: {world (camera-to-world), fovy, near, far}
    const gl = this.gl;
    const { w, h, dpr } = this.resize();
    this.w = w; this.h = h; this.dpr = dpr;
    this.proj = M4.persp(cam.fovy, w / h, cam.near || 0.05, cam.far || 20000);
    this.view = M4.invRigid(cam.world);
    this.eye = [cam.world[12], cam.world[13], cam.world[14]];
    this.camWorld = cam.world;
    gl.clearColor(...this.fog, 1);
    gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT);
  }

  drawPlane(corners, axis, base, line, major, fogRange) {
    const gl = this.gl, g = this.grid;
    gl.useProgram(g.p);
    const data = [];
    for (const i of [0, 1, 2, 0, 2, 3]) data.push(...corners[i]);
    gl.bindBuffer(gl.ARRAY_BUFFER, this.dyn);
    gl.bufferData(gl.ARRAY_BUFFER, new Float32Array(data), gl.DYNAMIC_DRAW);
    gl.enableVertexAttribArray(g.a.aPos);
    gl.vertexAttribPointer(g.a.aPos, 3, gl.FLOAT, false, 12, 0);
    gl.uniformMatrix4fv(g.u.uProj, false, this.proj);
    gl.uniformMatrix4fv(g.u.uView, false, this.view);
    gl.uniform3fv(g.u.uEye, this.eye);
    gl.uniform3fv(g.u.uFog, this.fog);
    gl.uniform2fv(g.u.uFogRange, fogRange);
    gl.uniform3fv(g.u.uBase, base); gl.uniform3fv(g.u.uLine, line); gl.uniform3fv(g.u.uMajor, major);
    gl.uniform1i(g.u.uAxis, axis);
    gl.drawArrays(gl.TRIANGLES, 0, 6);
    gl.disableVertexAttribArray(g.a.aPos);
  }

  drawMesh(name, model, opts = {}) {
    const m = this.meshes[name];
    if (!m || !m.count) return;
    const gl = this.gl, L = this.lit;
    gl.useProgram(L.p);
    gl.bindBuffer(gl.ARRAY_BUFFER, m.buf);
    const st = 40;
    gl.enableVertexAttribArray(L.a.aPos); gl.vertexAttribPointer(L.a.aPos, 3, gl.FLOAT, false, st, 0);
    gl.enableVertexAttribArray(L.a.aNorm); gl.vertexAttribPointer(L.a.aNorm, 3, gl.FLOAT, false, st, 12);
    gl.enableVertexAttribArray(L.a.aCol); gl.vertexAttribPointer(L.a.aCol, 4, gl.FLOAT, false, st, 24);
    gl.uniformMatrix4fv(L.u.uProj, false, opts.proj || this.proj);
    gl.uniformMatrix4fv(L.u.uView, false, this.view);
    gl.uniformMatrix4fv(L.u.uModel, false, model || M4.ident());
    const ld = [-0.35, 0.85, 0.4], ll = Math.hypot(...ld);
    gl.uniform3fv(L.u.uLight, ld.map((v) => v / ll));
    gl.uniform3fv(L.u.uEye, this.eye);
    gl.uniform3fv(L.u.uFog, this.fog);
    gl.uniform2fv(L.u.uFogRange, opts.fogRange || [400, 6000]);
    const ghost = opts.alpha != null && opts.alpha < 0.999;
    gl.uniform1f(L.u.uAlphaMul, ghost ? opts.alpha : 1);
    if (ghost && !opts.blend) {
      // see-through gun: depth pre-pass so only the front-most surface shows
      gl.colorMask(false, false, false, false);
      gl.drawArrays(gl.TRIANGLES, 0, m.count);
      gl.colorMask(true, true, true, true);
      gl.depthFunc(gl.LEQUAL);
      gl.enable(gl.BLEND); gl.blendFunc(gl.SRC_ALPHA, gl.ONE_MINUS_SRC_ALPHA); gl.depthMask(false);
      gl.drawArrays(gl.TRIANGLES, 0, m.count);
      gl.disable(gl.BLEND); gl.depthMask(true); gl.depthFunc(gl.LESS);
    } else {
      if (opts.blend) {
        gl.enable(gl.BLEND); gl.blendFunc(gl.SRC_ALPHA, gl.ONE_MINUS_SRC_ALPHA); gl.depthMask(false);
      }
      gl.drawArrays(gl.TRIANGLES, 0, m.count);
      if (opts.blend) { gl.disable(gl.BLEND); gl.depthMask(true); }
    }
    gl.disableVertexAttribArray(L.a.aPos); gl.disableVertexAttribArray(L.a.aNorm); gl.disableVertexAttribArray(L.a.aCol);
  }

  drawPoints(points, soft, additive) {
    // points: [[x,y,z, r,g,b,a, size], ...]
    if (!points.length) return;
    const gl = this.gl, P = this.pt;
    gl.useProgram(P.p);
    const data = new Float32Array(points.length * 8);
    points.forEach((p, i) => data.set(p, i * 8));
    gl.bindBuffer(gl.ARRAY_BUFFER, this.dyn);
    gl.bufferData(gl.ARRAY_BUFFER, data, gl.DYNAMIC_DRAW);
    gl.enableVertexAttribArray(P.a.aPos); gl.vertexAttribPointer(P.a.aPos, 3, gl.FLOAT, false, 32, 0);
    gl.enableVertexAttribArray(P.a.aCol); gl.vertexAttribPointer(P.a.aCol, 4, gl.FLOAT, false, 32, 12);
    gl.enableVertexAttribArray(P.a.aSize); gl.vertexAttribPointer(P.a.aSize, 1, gl.FLOAT, false, 32, 28);
    gl.uniformMatrix4fv(P.u.uProj, false, this.proj);
    gl.uniformMatrix4fv(P.u.uView, false, this.view);
    gl.uniform1f(P.u.uScale, this.proj[5] * this.h / 2);
    gl.uniform1i(P.u.uSoft, soft ? 1 : 0);
    gl.enable(gl.BLEND);
    gl.blendFunc(gl.SRC_ALPHA, additive ? gl.ONE : gl.ONE_MINUS_SRC_ALPHA);
    gl.depthMask(false);
    gl.drawArrays(gl.POINTS, 0, points.length);
    gl.depthMask(true);
    gl.disable(gl.BLEND);
    gl.disableVertexAttribArray(P.a.aPos); gl.disableVertexAttribArray(P.a.aCol); gl.disableVertexAttribArray(P.a.aSize);
  }

  drawRibbons(segs) {
    // segs: [[a(xyz), b(xyz), width, r,g,b,a]] drawn as camera-facing quads
    if (!segs.length) return;
    const gl = this.gl, L = this.line;
    const data = [];
    for (const [a, b, wdt, r, g, bl, al] of segs) {
      const d = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
      const e = [this.eye[0] - a[0], this.eye[1] - a[1], this.eye[2] - a[2]];
      let s = [d[1] * e[2] - d[2] * e[1], d[2] * e[0] - d[0] * e[2], d[0] * e[1] - d[1] * e[0]];
      const l = Math.hypot(...s) || 1; s = s.map((v) => (v / l) * wdt / 2);
      const p = [[a[0] - s[0], a[1] - s[1], a[2] - s[2]], [a[0] + s[0], a[1] + s[1], a[2] + s[2]], [b[0] + s[0], b[1] + s[1], b[2] + s[2]], [b[0] - s[0], b[1] - s[1], b[2] - s[2]]];
      for (const i of [0, 1, 2, 0, 2, 3]) data.push(...p[i], r, g, bl, i === 0 || i === 1 ? al * 0.15 : al);
    }
    gl.useProgram(L.p);
    gl.bindBuffer(gl.ARRAY_BUFFER, this.dyn);
    gl.bufferData(gl.ARRAY_BUFFER, new Float32Array(data), gl.DYNAMIC_DRAW);
    gl.enableVertexAttribArray(L.a.aPos); gl.vertexAttribPointer(L.a.aPos, 3, gl.FLOAT, false, 28, 0);
    gl.enableVertexAttribArray(L.a.aCol); gl.vertexAttribPointer(L.a.aCol, 4, gl.FLOAT, false, 28, 12);
    gl.uniformMatrix4fv(L.u.uProj, false, this.proj);
    gl.uniformMatrix4fv(L.u.uView, false, this.view);
    gl.enable(gl.BLEND); gl.blendFunc(gl.SRC_ALPHA, gl.ONE); gl.depthMask(false);
    gl.drawArrays(gl.TRIANGLES, 0, data.length / 7);
    gl.depthMask(true); gl.disable(gl.BLEND);
    gl.disableVertexAttribArray(L.a.aPos); gl.disableVertexAttribArray(L.a.aCol);
  }

  clearDepth() { this.gl.clear(this.gl.DEPTH_BUFFER_BIT); }

  // world point -> CSS pixel position (or null when behind the camera)
  project(p) {
    const v = M4.apply(this.view, p);
    if (v[2] > -0.05) return null;
    const x = (this.proj[0] * v[0]) / -v[2], y = (this.proj[5] * v[1]) / -v[2];
    return [((x + 1) / 2) * this.w / this.dpr, ((1 - y) / 2) * this.h / this.dpr];
  }
}

window.M4 = M4;
window.Geo = Geo;
window.RangeRenderer = RangeRenderer;
window.buildPartGeometry = buildPartGeometry;

;
/* RecoilSim front-end — shared state, helpers, storage and small UI widgets.
   Script order: renderer.js, core.js, range.js, panels.js, finder.js, export.js, main.js */
"use strict";

const $ = (id) => document.getElementById(id);
const SLOTS = ["Optics", "Barrel", "Underbarrel", "Other", "Ammo"];
const PART_GROUP = ["head", "torso", "limb", "limb", "limb", "limb"];
const COLORS = { head: "#ff5c7a", torso: "#ffb224", limb: "#4cc3ff", miss: "#7d8794", accent: "#ffb224", text: "#eef1f5", text2: "#a9b1bd", text3: "#6f7885" };
const PART_COLORS = [COLORS.head, COLORS.torso, COLORS.limb, COLORS.limb, COLORS.limb, COLORS.limb];
const PART_RGB = PART_COLORS.map((c) => [1, 3, 5].map((k) => parseInt(c.slice(k, k + 2), 16) / 255));
const SNAP_COLORS = ["#b48cff", "#4dffb5", "#ff7ad9", "#7ab8ff", "#ffe066", "#ff9a5c"];
const STORE_KEY = "recoilsim.v2";
const PREFS_KEY = "recoilsim.prefs";
const TARGET_BASE = 3.0;   // torso centre height above the baseplate
const WALL_GAP = 12;       // back wall distance behind the target
const FONT = '"Inter", "Segoe UI Variable Text", "Segoe UI", system-ui, sans-serif';

const state = {
  catalog: null, hitboxes: [], aimPoints: {},
  weapon: null, weaponInfo: null, attachments: {}, attNames: {},
  stats: null, lastDump: null, lastWatch: null,
  holes: [], anim: null,
  patternView: "heat", patternFit: "all", patternZoom: 1,
  aiming: false, stance: "stand", view: "first", sound: true,
  aimBlend: 0, scene: null, orbit: { yaw: 0.75, pitch: 0.2, dist: 6.5 },
  snapshots: [], saved: {}, excludes: {},
  optResults: {}, // last best-setup result per gun (for export)
  statExtras: {}, // gun -> imported values RecoilSim doesn't use (they go back out on export)
  statEdits: {}, // gun -> edited stats (Gun stats tab)
  recoilEdits: {}, // gun -> edited recoil (Recoil tab), used by every simulation
};

/* ------------------------------------------------------------------ preferences (always kept) */
const PREF_DEFAULTS = { fov: 80, fovSet: false, ghost: 20, tracers: true, markers: true, numbers: true, heat: "thermal", vol: 70, glass: true, skipRestricted: true, defExcl: null, defExclSeen: null };
let prefs = { ...PREF_DEFAULTS };
function loadPrefs() {
  try { prefs = { ...PREF_DEFAULTS, ...(JSON.parse(localStorage.getItem(PREFS_KEY) || "{}") || {}) }; } catch (e) { prefs = { ...PREF_DEFAULTS }; }
  // field of view: 60–120°, 80 unless you've set it yourself (older saves kept the old default)
  if (!prefs.fovSet) prefs.fov = PREF_DEFAULTS.fov;
  prefs.fov = Math.max(60, Math.min(120, +prefs.fov || PREF_DEFAULTS.fov));
}
/* default exclusion list: attachment names (any gun) and "GUN::name" (that gun
   only). The user's own list when they've edited it, else the built-in one. */
function builtinTokens() {
  const d = (state.catalog && state.catalog.default_excludes) || {};
  return [...(d["*"] || []), ...Object.entries(d).filter(([w]) => w !== "*").flatMap(([w, l]) => l.map((n) => `${w}::${n}`))];
}
/* unlock requirements as shown next to guns / attachments */
function rankLabel(r, test) { return `${r == null ? "–" : `Rank ${r}`}${test ? " · test" : ""}`; }
function killLabel(k, test) { return `${k == null ? "–" : k === 0 ? "free" : `${k.toLocaleString()} kills`}${test ? " · test only" : ""}`; }

/* the arrow in a range / fps box: a menu of common values (the box still takes any value) */
const FPS_PRESETS = [30, 60, 75, 120, 144, 165, 240, 360];
const RANGE_PRESETS = [10, 25, 50, 75, 100, 150, 200, 300, 500];
function presetButton(values, unit, title) {
  return `<button type="button" class="fps-dd" tabindex="-1" title="${title}" data-presets="${values.join(",")}" data-unit="${unit}"><svg class="ic"><use href="#i-chev"/></svg></button>`;
}
function closeFpsMenu() { const m = document.querySelector(".fpsmenu"); if (m) m.remove(); }
document.addEventListener("click", (e) => {
  const dd = e.target.closest(".fps-dd");
  if (!dd) { if (!e.target.closest(".fpsmenu")) closeFpsMenu(); return; }
  e.preventDefault();
  const input = dd.parentElement.querySelector("input");
  const open = document.querySelector(".fpsmenu");
  closeFpsMenu();
  if (open && open.dataset.for === (input.id || input.dataset.o)) return;
  const values = (dd.dataset.presets || FPS_PRESETS.join(",")).split(",").map(Number);
  const unit = dd.dataset.unit || "fps";
  const m = document.createElement("div");
  m.className = "fpsmenu";
  m.dataset.for = input.id || input.dataset.o;
  m.innerHTML = values.map((v) => `<button type="button" data-fps="${v}" class="${+input.value === v ? "cur" : ""}">${v}<span>${unit}</span></button>`).join("");
  document.body.appendChild(m);
  const r = dd.parentElement.getBoundingClientRect();
  const h = m.offsetHeight;
  m.style.left = `${Math.max(8, r.right - m.offsetWidth)}px`;
  m.style.top = `${r.bottom + 4 + h > innerHeight ? r.top - h - 4 : r.bottom + 4}px`;
  m.addEventListener("click", (ev) => {
    const b = ev.target.closest("[data-fps]");
    if (!b) return;
    input.value = b.dataset.fps;
    input.dispatchEvent(new Event("input", { bubbles: true }));
    input.dispatchEvent(new Event("change", { bubbles: true }));
    closeFpsMenu();
  });
});
document.addEventListener("keydown", (e) => {
  if (e.key === "Escape" && document.querySelector(".fpsmenu")) { closeFpsMenu(); e.stopPropagation(); }
}, true);
window.addEventListener("resize", closeFpsMenu);

/* any frame rate the player types (1-1000 fps); empty / nonsense -> 60 */
function clampFps(v) {
  const n = Number(v);
  return Number.isFinite(n) && n > 0 ? Math.min(1000, Math.max(1, n)) : 60;
}
function defaultTokenList() { return prefs.defExcl || builtinTokens(); }
/* entries added to the built-in default list in an update also join an edited
   default list (once; removing them again afterwards sticks) */
function mergeNewDefaultExcludes() {
  const now = builtinTokens();
  // (lists saved before this was tracked: the .223 entries are the ones added since,
  // and these used to be built in)
  const formerly = ["Banana", "Fun Switch", "Spring Mod", "Engravings", "M107 Rat Shot", "Uzi .22LR Conversion"];
  const seen = prefs.defExclSeen || [...now.filter((t) => !t.startsWith(".223 Remington") && t !== ".17 Wildcat"), ...formerly];
  if (prefs.defExcl && Array.isArray(seen)) {
    // entries added to the built-in list join yours; entries taken off it leave yours
    const added = now.filter((t) => !seen.includes(t) && !prefs.defExcl.includes(t));
    const removed = new Set(seen.filter((t) => !now.includes(t)));
    prefs.defExcl = [...prefs.defExcl.filter((t) => !removed.has(t)), ...added];
  }
  prefs.defExclSeen = now;
  savePrefs();
}
/* results that take a while to make — Best setup results, every-gun export
   tables, an imported sheet — are kept with the session (separately, as they
   can be large) and come back with "Load previous session" */
const RESULTS_KEY = "recoilsim.results.v1";
function storeResults() {
  if (state.awaitingLoadChoice || state.restoring) return;
  const recent = Object.keys(state.optResults || {}).slice(-6);
  const jobs = {};
  for (const [k, j] of Object.entries((typeof ex !== "undefined" && ex.jobs) || {})) {
    if (j && j.done && j.table) jobs[k] = { done: true, error: j.error || null, rows: j.rows, elapsed: j.elapsed, guns_done: j.guns_done, guns_total: j.guns_total, progress: 1, table: j.table };
  }
  const data = { optResults: Object.fromEntries(recent.map((w) => [w, state.optResults[w]])), lastOptWeapon: state.lastOptWeapon || null,
    jobs, imported: (typeof ex !== "undefined" && ex.imported) || null };
  for (const drop of [[], ["imported"], ["imported", "jobs"]]) {
    const d = { ...data };
    for (const k of drop) d[k] = k === "jobs" ? {} : null;
    try { localStorage.setItem(RESULTS_KEY, JSON.stringify(d)); return; } catch (e) { /* too big: try without the largest parts */ }
  }
}
function loadResults() {
  try { return JSON.parse(localStorage.getItem(RESULTS_KEY) || "null"); } catch (e) { return null; }
}
function clearResults() { try { localStorage.removeItem(RESULTS_KEY); } catch (e) { /* ignore */ } }
function savePrefs() { try { localStorage.setItem(PREFS_KEY, JSON.stringify(prefs)); } catch (e) { /* storage unavailable */ } }

/* ------------------------------------------------------------------ session storage */
function store() {
  if (state.awaitingLoadChoice) return; // don't overwrite the old save before the user decides
  try {
    state.saved.snapshots = state.snapshots;
    state.saved.excludes = state.excludes;
    state.saved.recoilEdits = state.recoilEdits;
    state.saved.statEdits = state.statEdits;
    state.saved.statExtras = state.statExtras;
    localStorage.setItem(STORE_KEY, JSON.stringify(state.saved));
  } catch (e) { /* storage unavailable or full */ }
}
function loadStore() {
  // every start begins from the defaults; the previous save is only offered
  let prev = {};
  try { prev = JSON.parse(localStorage.getItem(STORE_KEY) || "{}") || {}; } catch (e) { prev = {}; }
  state.prevSave = prev && (prev.weapon || (prev.snapshots && prev.snapshots.length)) ? prev : null;
  state.awaitingLoadChoice = !!state.prevSave;
  state.saved = {};
  state.snapshots = [];
  state.excludes = {};
}
function stableJSON(v) {
  if (Array.isArray(v)) return `[${v.map(stableJSON).join(",")}]`;
  if (v && typeof v === "object") return `{${Object.keys(v).sort().map((k) => `${JSON.stringify(k)}:${stableJSON(v[k])}`).join(",")}}`;
  return JSON.stringify(v === undefined ? null : v);
}

/* ------------------------------------------------------------------ server */
async function api(path, body, signal, timeoutMs = 60000) {
  // every request gets a timeout so a busy server can't leave the UI stuck
  // hosted build: the in-browser engine is slower, and may still be starting (hosted.js waits for
  // it; answers that don't need it, such as the gun list, come at once)
  if (window.HOSTED) timeoutMs *= window.HOSTED.timeoutScale;
  const ctl = new AbortController();
  const timer = setTimeout(() => ctl.abort(), timeoutMs);
  if (signal) signal.addEventListener("abort", () => ctl.abort());
  const opt = body === undefined ? { signal: ctl.signal } : { method: "POST", body: JSON.stringify(body), headers: { "Content-Type": "application/json" }, signal: ctl.signal };
  let r;
  try { r = await fetch(path, opt); } catch (e) {
    if (signal && signal.aborted) throw e;
    if (ctl.signal.aborted) throw new Error("the simulator took too long to answer");
    throw new Error(window.HOSTED ? String((e && e.message) || e) : "can't reach the simulator — is the RecoilSim window still open?");
  } finally { clearTimeout(timer); }
  const data = await r.json();
  // a job's status carries its own "error" (e.g. "cancelled") as data, not as a failed request
  if (!r.ok || (data.error && data.done === undefined)) throw new Error(data.error || r.statusText);
  return data;
}

/* ------------------------------------------------------------------ formatting */
function debounce(fn, ms) { let t = null; return (...a) => { clearTimeout(t); t = setTimeout(() => fn(...a), ms); }; }
const fmt = (v, d = 1) => (v === null || v === undefined || Number.isNaN(v)) ? "–" : Number(v).toFixed(d);
const pct = (v, d = 1) => (v === null || v === undefined) ? "–" : (v * 100).toFixed(d) + "%";
const esc = (s) => String(s).replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" }[c]));
const titleCase = (s) => String(s).toLowerCase().replace(/(^|[\s-])([a-z])/g, (m, a, b) => a + b.toUpperCase()).replace(/\b(Lmg|Pdw|Dmr|Smg)\b/g, (x) => x.toUpperCase());
const norm = (t) => String(t).toLowerCase().replace(/[^a-z0-9]+/g, "");
const icon = (name, cls = "ic") => `<svg class="${cls}"><use href="#i-${name}"/></svg>`;
function prettyMode(l) { return l === "AUTO" ? "Auto" : l === "SEMI" ? "Semi" : l.startsWith("BURST") ? `Burst ${l.slice(6)}` : titleCase(l); }
function aimOffset() { return state.aimPoints[$("aimPoint").value] || 0; }
/* the game's loadout slots: classes after these are primaries' counterparts */
const SECONDARY_CLASSES = ["PISTOLS", "MACHINE PISTOLS", "REVOLVERS", "OTHER"];
const slotOfClass = (cls) => (SECONDARY_CLASSES.includes(cls) ? "Secondaries" : "Primaries");
function allWeapons() { return Object.entries(state.catalog.classes).flatMap(([cls, l]) => l.map((w) => ({ ...w, cls }))); }
function findWeapon(name) { return allWeapons().find((w) => w.name === name) || null; }
function attLabel(slot, name) {
  const o = state.attNames[slot] && state.attNames[slot][name];
  return o ? o.displayname : name;
}

function setupCanvas(cv) {
  const r = cv.getBoundingClientRect();
  const dpr = window.devicePixelRatio || 1;
  const w = Math.max(1, Math.round(r.width * dpr)), h = Math.max(1, Math.round(r.height * dpr));
  if (cv.width !== w || cv.height !== h) { cv.width = w; cv.height = h; }
  const ctx = cv.getContext("2d");
  ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
  return { ctx, w: r.width, h: r.height };
}
function roundRect(ctx, x, y, w, h, r) {
  ctx.beginPath();
  ctx.moveTo(x + r, y); ctx.lineTo(x + w - r, y); ctx.quadraticCurveTo(x + w, y, x + w, y + r);
  ctx.lineTo(x + w, y + h - r); ctx.quadraticCurveTo(x + w, y + h, x + w - r, y + h);
  ctx.lineTo(x + r, y + h); ctx.quadraticCurveTo(x, y + h, x, y + h - r);
  ctx.lineTo(x, y + r); ctx.quadraticCurveTo(x, y, x + r, y); ctx.closePath();
}

/* ------------------------------------------------------------------ widgets */
function seg(id, onChange) {
  // segmented control: returns a setter that changes the shown value without firing onChange
  const el = $(id);
  el.addEventListener("click", (e) => {
    const b = e.target.closest("button");
    if (!b || b.disabled) return;
    el.querySelectorAll("button").forEach((x) => x.classList.toggle("on", x === b));
    onChange(b.dataset.v);
  });
  return (v) => el.querySelectorAll("button").forEach((x) => x.classList.toggle("on", x.dataset.v === v));
}
function paintRange(el) {
  // filled part of a slider track (WebKit has no native "progress" part)
  const min = +el.min || 0, max = +el.max || 100;
  el.style.setProperty("--p", `${((+el.value - min) / (max - min)) * 100}%`);
}
function setRange(id, v) { const el = $(id); el.value = v; paintRange(el); }

let toastTimer = null;
function toast(msg, ms = 2200) {
  const el = $("toast");
  el.textContent = msg;
  el.classList.remove("hidden");
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => el.classList.add("hidden"), ms);
}
function showError(msg) {
  const el = $("errBanner");
  el.querySelector(".msg").textContent = msg;
  el.classList.remove("hidden");
}
function hideError() { $("errBanner").classList.add("hidden"); }

/* popovers: one open at a time, closed by Esc / clicking elsewhere */
let openPop = null;
function showPopover(id, anchor, place = "below") {
  closePopover();
  const pop = $(id);
  pop.classList.remove("hidden");
  const a = anchor.getBoundingClientRect(), p = pop.getBoundingClientRect();
  let left, top;
  if (place === "right") { left = a.right + 8; top = a.top - 6; }
  else if (place === "below-right") { left = a.right - p.width; top = a.bottom + 8; }
  else { left = a.left; top = a.bottom + 8; }
  left = Math.max(8, Math.min(left, innerWidth - p.width - 8));
  top = Math.max(8, Math.min(top, innerHeight - p.height - 8));
  pop.style.left = `${left}px`; pop.style.top = `${top}px`;
  openPop = { id, anchor };
  anchor.classList.add("open");
}
function closePopover() {
  if (!openPop) return;
  $(openPop.id).classList.add("hidden");
  openPop.anchor.classList.remove("open");
  const cb = openPop.onClose;
  openPop = null;
  if (cb) cb();
}
document.addEventListener("mousedown", (e) => {
  if (!openPop) return;
  if ($(openPop.id).contains(e.target) || openPop.anchor.contains(e.target)) return;
  closePopover();
});

/* modals */
function openModal(id) { closePopover(); $(id).classList.remove("hidden"); }
function closeModal(id) { $(id).classList.add("hidden"); }
function topModal() { return [...document.querySelectorAll(".modal:not(.hidden)")].pop() || null; }

/* tooltips for the little "?" marks */
(function wireTooltips() {
  const tip = () => $("tooltip");
  document.addEventListener("mouseover", (e) => {
    const t = e.target.closest("[data-tip]");
    if (!t) return;
    const el = tip();
    el.textContent = t.dataset.tip;
    el.classList.remove("hidden");
    const r = t.getBoundingClientRect(), p = el.getBoundingClientRect();
    let left = Math.min(Math.max(8, r.left + r.width / 2 - p.width / 2), innerWidth - p.width - 8);
    let top = r.top - p.height - 8;
    if (top < 8) top = r.bottom + 8;
    el.style.left = `${left}px`; el.style.top = `${top}px`;
  });
  document.addEventListener("mouseout", (e) => { if (e.target.closest("[data-tip]")) tip().classList.add("hidden"); });
})();

/* keyboard navigation for list popovers (weapon / attachment pickers) */
function listNav(input, list, onPick) {
  input.addEventListener("keydown", (e) => {
    const items = [...list.querySelectorAll(".pk-item")];
    if (!items.length) return;
    let i = items.findIndex((x) => x.classList.contains("hl"));
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      i = e.key === "ArrowDown" ? Math.min(items.length - 1, i + 1) : Math.max(0, i - 1);
      items.forEach((x, k) => x.classList.toggle("hl", k === i));
      items[i].scrollIntoView({ block: "nearest" });
    } else if (e.key === "Enter") {
      e.preventDefault();
      onPick((items[i >= 0 ? i : 0]).dataset.v);
    }
  });
}

/* ------------------------------------------------------------------ selects with hover descriptions
   A <select data-hints="name"> opens this menu instead of the browser's list:
   hovering an option shows its description (HINT_SETS[name][value]) under the
   list, and hovering the closed select shows the chosen one's. */
const HINT_SETS = {};
function closeSelMenu() { const m = document.querySelector(".selmenu"); if (m) m.remove(); }
function hintsOf(sel) { return HINT_SETS[sel.dataset.hints] || {}; }
function openSelMenu(sel) {
  const open = document.querySelector(".selmenu");
  closeSelMenu();
  if (open && open._sel === sel) return;
  const hints = hintsOf(sel);
  const m = document.createElement("div");
  m.className = "selmenu";
  m._sel = sel;
  m.innerHTML = `<div class="selmenu-list">${[...sel.options].map((o) => `<button type="button" data-v="${esc(o.value)}" class="${o.value === sel.value ? "cur" : ""}">${esc(o.text)}</button>`).join("")}</div>
    <p class="selmenu-desc"></p>`;
  const desc = m.querySelector(".selmenu-desc");
  const show = (v) => { desc.textContent = hints[v] || ""; desc.hidden = !hints[v]; };
  show(sel.value);
  document.body.appendChild(m);
  const r = sel.getBoundingClientRect();
  m.style.width = `${Math.max(r.width, 340)}px`;
  m.style.left = `${Math.max(8, Math.min(r.left, innerWidth - m.offsetWidth - 8))}px`;
  const h = m.offsetHeight;
  m.style.top = `${r.bottom + 4 + h > innerHeight - 8 ? Math.max(8, r.top - h - 4) : r.bottom + 4}px`;
  m.addEventListener("mouseover", (ev) => { const b = ev.target.closest("[data-v]"); if (b) show(b.dataset.v); });
  m.addEventListener("mouseleave", () => show(sel.value));
  m.addEventListener("click", (ev) => {
    const b = ev.target.closest("[data-v]");
    if (!b) return;
    closeSelMenu();
    if (sel.value !== b.dataset.v) {
      sel.value = b.dataset.v;
      sel.dispatchEvent(new Event("input", { bubbles: true }));
      sel.dispatchEvent(new Event("change", { bubbles: true }));
    }
    sel.title = hints[sel.value] || "";
    sel.focus();
  });
}
document.addEventListener("mousedown", (e) => {
  const sel = e.target.closest("select[data-hints]");
  if (!sel) { if (!e.target.closest(".selmenu")) closeSelMenu(); return; }
  if (e.button !== 0 || sel.disabled) return;
  e.preventDefault();
  sel.focus();
  openSelMenu(sel);
}, true);
document.addEventListener("keydown", (e) => {
  if (e.key === "Escape" && document.querySelector(".selmenu")) { closeSelMenu(); e.stopPropagation(); return; }
  const sel = e.target.closest && e.target.closest("select[data-hints]");
  if (sel && (e.key === "Enter" || e.key === " " || (e.altKey && e.key === "ArrowDown"))) { e.preventDefault(); openSelMenu(sel); }
}, true);
// the closed select's own hover text: the chosen option's description
document.addEventListener("mouseover", (e) => {
  const sel = e.target.closest && e.target.closest("select[data-hints]");
  if (sel) sel.title = hintsOf(sel)[sel.value] || "";
});
window.addEventListener("resize", closeSelMenu);
document.addEventListener("scroll", (e) => { if (!(e.target.closest && e.target.closest(".selmenu"))) closeSelMenu(); }, true);

/* ------------------------------------------------------------------ tie-breakers
   What decides between setups that are equal on the goal (for First STK goals:
   equal range). "Default" keeps the built-in order; "Custom" is the user's own
   list — tick what counts and move it up or down. Shared by the Best setup
   finder and the every-gun export; fewer attachments always comes last. */
const TB_DEFS = {
  recoil: ["Less recoil", "Average distance of every bullet from the aim point, after recoil control."],
  handling: ["Better handling", "Aim / unaim, walk (hip and aimed), sprint, sprint-to-fire and equip speed vs the bare gun."],
  damage: ["More damage / mag", "Average damage a full magazine deals to the target."],
  climb: ["Less climb", "How far the recoil drags the average pattern from the aim point, before recoil control."],
  spread: ["Less spread", "Random scatter around the average pattern."],
};
const TB_DEFAULT_TIP = "Built-in order. First STK goals: one-shots go handling, then less recoil; setups that need more than one shot go less recoil, then handling. Other goals: more damage per mag. Then fewer attachments.";
function tbPrefs() {
  const t = prefs.tiebreak && typeof prefs.tiebreak === "object" ? prefs.tiebreak : {};
  const order = (Array.isArray(t.order) ? t.order.filter((k) => TB_DEFS[k]) : []);
  for (const k of Object.keys(TB_DEFS)) if (!order.includes(k)) order.push(k);
  const on = { recoil: true, handling: true, ...(t.on || {}) };
  return { custom: !!t.custom, order, on };
}
/* what the server gets: null = built-in order, else the ticked names in order */
function tiebreakList() {
  const t = tbPrefs();
  return t.custom ? t.order.filter((k) => t.on[k]) : null;
}
function tiebreakText(list) {
  return list && list.length ? list.map((k) => TB_DEFS[k][0].toLowerCase()).join(" → ") : "nothing (fewer attachments only)";
}
/* the built-in order for a goal (goal "stk_..." or another; "+os": one-shot guns
   are ranked by their first STK range): [short line, full list for the hover] */
function tiebreakDefault(goal) {
  const g = String(goal || ""), stk = /^stk/.test(g), os = g.endsWith("+os");
  const h = TB_DEFS.handling[0].toLowerCase(), r = TB_DEFS.recoil[0].toLowerCase(), d = TB_DEFS.damage[0].toLowerCase();
  if (stk) return [`1-shot: ${h} → ${r} · more shots: ${r} → ${h}`,
    `Built-in order (First STK goals):\n• Setups that kill in one shot: 1. ${TB_DEFS.handling[0]}  2. ${TB_DEFS.recoil[0]}\n• Setups that need more shots: 1. ${TB_DEFS.recoil[0]}  2. ${TB_DEFS.handling[0]}\nThen fewer attachments.`];
  if (!g) return [`${d} (First STK goals: handling / recoil)`, TB_DEFAULT_TIP];
  return [`${d}${os ? ` · one-shot guns: ${h} → ${r}` : ""}`,
    `Built-in order:\n1. ${TB_DEFS.damage[0]}\nThen fewer attachments.${os ? `\n\nOne-shot guns (ranked by first STK range): 1. ${TB_DEFS.handling[0]}  2. ${TB_DEFS.recoil[0]}; if they need more than one shot: ${TB_DEFS.recoil[0]} first.` : ""}`];
}
function tiebreakFull(list) {
  const t = tbPrefs();
  return `Your order:\n${t.order.filter((k) => t.on[k]).map((k, i) => `${i + 1}. ${TB_DEFS[k][0]}`).join("\n") || "(nothing ticked)"}\nThen fewer attachments.${t.order.some((k) => !t.on[k]) ? `\n\nNot used: ${t.order.filter((k) => !t.on[k]).map((k) => TB_DEFS[k][0]).join(", ")}` : ""}\n\nClick to change it.`;
}
/* compact control: Default | Custom, and under it the order in one line (long
   ones end in "..."; hover shows all of it). Custom's line opens the list as a
   dropdown, so the panel around it never changes size */
function tiebreakHtml(goal) {
  const t = tbPrefs();
  let sum;
  if (t.custom) sum = `<button type="button" class="tb-sum" data-tb="open" title="${esc(tiebreakFull())}"><span class="tb-txt">${esc(tiebreakText(tiebreakList()))}</span><svg class="ic"><use href="#i-chev"/></svg></button>`;
  else { const [line, full] = tiebreakDefault(goal); sum = `<span class="tb-sum tb-def" title="${esc(full)}"><span class="tb-txt">${esc(line)}</span></span>`; }
  return `<div class="tiebox"><div class="seg mini"><button type="button" data-tb="mode" data-v="default" class="${t.custom ? "" : "on"}" title="${esc(tiebreakDefault(goal)[1])}">Default</button><button type="button" data-tb="mode" data-v="custom" class="${t.custom ? "on" : ""}" title="Pick your own order">Custom</button></div>${sum}</div>`;
}
function tiebreakListHtml() {
  const t = tbPrefs();
  return `<div class="tb-pop-head"><b>Tie-breakers</b><span class="hint">top to bottom, then fewer attachments</span></div>
    <ol class="tb-list">${t.order.map((k, i) => `<li class="${t.on[k] ? "" : "off"}" title="${esc(TB_DEFS[k][1])}">
      <label><input type="checkbox" data-tb="on" data-k="${k}" ${t.on[k] ? "checked" : ""}>${esc(TB_DEFS[k][0])}</label>
      <button type="button" class="iconbtn tiny" data-tb="up" data-k="${k}" ${i === 0 ? "disabled" : ""} title="Move up">▲</button>
      <button type="button" class="iconbtn tiny" data-tb="down" data-k="${k}" ${i === t.order.length - 1 ? "disabled" : ""} title="Move down">▼</button></li>`).join("")}</ol>
    <p class="hint">An attachment only stays in a setup if it helps the goal or one of the ticked ones.</p>`;
}
let tbAnchor = null;
function closeTbPop() { const p = document.querySelector(".tb-pop"); if (p) p.remove(); tbAnchor = null; }
function openTbPop(anchor) {
  closeTbPop();
  const host = anchor.closest(".tiebox-host");
  if (!host) return;
  tbAnchor = host;
  const p = document.createElement("div");
  p.className = "tb-pop";
  p.innerHTML = tiebreakListHtml();
  document.body.appendChild(p);
  placeTbPop();
}
function placeTbPop() {
  const p = document.querySelector(".tb-pop");
  if (!p || !tbAnchor || !document.body.contains(tbAnchor)) { closeTbPop(); return; }
  const r = tbAnchor.getBoundingClientRect(), h = p.offsetHeight, w = p.offsetWidth;
  p.style.left = `${Math.max(8, Math.min(r.left, innerWidth - w - 8))}px`;
  p.style.top = `${r.bottom + 4 + h > innerHeight - 8 ? Math.max(8, r.top - h - 4) : r.bottom + 4}px`;
}
function renderTieboxes() {
  document.querySelectorAll(".tiebox-host").forEach((h) => { h.innerHTML = tiebreakHtml(h.dataset.goal); });
  const p = document.querySelector(".tb-pop");
  if (p) {
    // keep the open list where it was (same host, re-rendered)
    if (!tiebreakList()) { closeTbPop(); return; }
    p.innerHTML = tiebreakListHtml();
    placeTbPop();
  }
}
document.addEventListener("click", (e) => {
  const b = e.target.closest("[data-tb]");
  if (!b) { if (!e.target.closest(".tb-pop")) closeTbPop(); return; }
  if (b.dataset.tb === "on") return;
  if (b.dataset.tb === "open") { document.querySelector(".tb-pop") && tbAnchor === b.closest(".tiebox-host") ? closeTbPop() : openTbPop(b); return; }
  const t = tbPrefs();
  if (b.dataset.tb === "mode") {
    const host = b.closest(".tiebox-host");  // (before re-rendering replaces the button)
    t.custom = b.dataset.v === "custom";
    prefs.tiebreak = t; savePrefs(); renderTieboxes();
    // picking Custom opens the list straight away
    if (t.custom && host) { const sum = host.querySelector("[data-tb='open']"); if (sum) openTbPop(sum); } else closeTbPop();
    return;
  }
  const i = t.order.indexOf(b.dataset.k), j = b.dataset.tb === "up" ? i - 1 : i + 1;
  if (i < 0 || j < 0 || j >= t.order.length) return;
  [t.order[i], t.order[j]] = [t.order[j], t.order[i]];
  prefs.tiebreak = t; savePrefs(); renderTieboxes();
});
document.addEventListener("change", (e) => {
  const c = e.target.closest("[data-tb='on']");
  if (!c) return;
  const t = tbPrefs();
  t.on[c.dataset.k] = c.checked;
  prefs.tiebreak = t; savePrefs(); renderTieboxes();
});
document.addEventListener("keydown", (e) => { if (e.key === "Escape" && document.querySelector(".tb-pop")) { closeTbPop(); e.stopPropagation(); } }, true);
window.addEventListener("resize", closeTbPop);
document.addEventListener("scroll", (e) => { if (!(e.target.closest && e.target.closest(".tb-pop"))) placeTbPop(); }, true);

/* ------------------------------------------------------------------ start-up screen */
let bootFinished = false, bootResolve = null;
const bootReady = new Promise((r) => { bootResolve = r; });
function bootMsg(t) { const el = $("bootMsg"); if (el) el.textContent = t; }
function bootDone() {
  if (bootFinished) return;
  bootFinished = true;
  const b = $("boot");
  if (b) { b.classList.add("done"); setTimeout(() => b.remove(), 800); }
  bootResolve();
}

;
/* RecoilSim front-end — the 3D range: gun model, replaying shots, hold-to-fire,
   the on-screen readout and gunshot sound. */
"use strict";

let R = null; // RangeRenderer

/* ------------------------------------------------------------------ gun model + target */
let sceneReq = 0;
async function loadScene() {
  const id = ++sceneReq;
  try {
    const { scene } = await api("/api/model", { weapon: state.weapon, attachments: state.attachments, settings: edits() });
    if (id !== sceneReq) return;
    state.scene = scene;
    if (R && scene) {
      const geo = buildPartGeometry(scene.parts, scene.meshes);
      R.upload("gun", geo.opaque);
      R.upload("gunClear", geo.clear);
      scene.hipM = M4.fromCF(scene.hip);
      scene.aimM = M4.fromCF(scene.aim);
    }
    state.sceneVer = (state.sceneVer || 0) + 1;
  } catch (e) { console.warn("model", e); }
}

function buildTargetGeometry() {
  if (!R) return;
  const out = [];
  const col = { Head: [0.95, 0.8, 0.45], Torso: [0.16, 0.36, 0.72], "Left Arm": [0.95, 0.8, 0.45], "Right Arm": [0.95, 0.8, 0.45], "Left Leg": [0.3, 0.55, 0.25], "Right Leg": [0.3, 0.55, 0.25] };
  for (const [name, hx, hy, hw, hh] of state.hitboxes) {
    Geo.box(out, M4.trans(hx, TARGET_BASE + hy, 0), hw * 2, hh * 2, 1, [...(col[name] || [0.7, 0.7, 0.7]), 1]);
  }
  Geo.box(out, M4.trans(0, 0.06, 0), 3.2, 0.12, 1.6, [0.35, 0.36, 0.4, 1]);
  R.upload("target", out);
}

function buildMount(eyeY) {
  if (!R) return;
  const out = [];
  Geo.cylinder(out, M4.trans(0, (eyeY - 0.5) / 2, -0.9), eyeY - 0.5, 0.07, 0.07, 1, [0.22, 0.23, 0.26, 1]);
  for (let i = 0; i < 3; i++) {
    const a = (i / 3) * Math.PI * 2;
    const M = M4.mul(M4.trans(Math.cos(a) * 0.45, 0.35, -0.9 + Math.sin(a) * 0.45), M4.mul(M4.rotY(-a), M4.axisAngle([0, 0, 0.9])));
    Geo.cylinder(out, M, 1.0, 0.04, 0.04, 1, [0.22, 0.23, 0.26, 1]);
  }
  Geo.box(out, M4.trans(0, eyeY - 0.5, -0.9), 0.35, 0.08, 0.6, [0.3, 0.31, 0.34, 1]);
  R.upload("mount", out);
  state.mountEye = eyeY;
}

/* ------------------------------------------------------------------ spring state over time */
const POSE_KEYS = ["body", "rot", "trans", "spread", "head", "comp"];
function poseDiff(a, b) { const o = {}; for (const k of POSE_KEYS) o[k] = a[k].map((v, i) => v - b[k][i]); return o; }
/* The recorded track ends a moment after the last shot, but the springs don't: they go on
   recovering (or never do) until the next shot starts from wherever they are. So past its
   end the view is worked out from the springs' state there, with the simulator's maths. */
function springStep(p, v, d, s, dt) {
  // springs.py spring_coeffs, target 0
  if (s === 0) return [p + v * dt, v];
  const x = s * dt, d2 = d * d;
  let w, co, si;
  if (d2 < 1) { w = Math.sqrt(1 - d2); const e = Math.exp(-d * x) / w; co = e * Math.cos(w * x); si = e * Math.sin(w * x); }
  else if (d2 === 1) { w = 1; co = Math.exp(-d * x); si = co * x; }
  else { w = Math.sqrt(d2 - 1); const a = Math.exp((-d + w) * x) / (2 * w), b = Math.exp((-d - w) * x) / (2 * w); co = a + b; si = a - b; }
  return [(w * co + d * si) * p + (si / s) * v, -s * si * p + (w * co - d * si) * v];
}
function tailGroup(axes, t0, t, still) {
  return axes.map((layers) => {
    let sum = 0;
    for (const [p0, v0, d0, s0, due, rd, rs] of layers) {
      let p = p0, v = v0, d = d0, s = s0, from = t0;
      if (due !== undefined && due < t) { if (due > from) { [p, v] = springStep(p, v, d, s, due - from); from = due; } d = rd; s = rs; }
      [p, v] = springStep(p, v, d, s, Math.max(0, t - from));
      sum += p;
      if (still) still.max = Math.max(still.max, Math.abs(p) + Math.abs(v) / Math.max(s, 1));
    }
    return sum;
  });
}
function tailState(T, t, D, still) {
  const g = (k, scale = 1) => { const m = { max: 0 }, r = tailGroup(T[k], T.t, t, m); if (still) still.max = Math.max(still.max, m.max * scale); return r; };
  // gun movement is in studs close to the camera: a tenth as visible as turning
  const sp = { body: g("body"), rot: g("rot"), trans: g("trans", 0.1), spread: g("spread"), head: g("head"), x: 0, y: 0, comp: [0, 0] };
  const M = M4.mul(M4.axisAngle(sp.body), M4.mul(M4.axisAngle(sp.spread), M4.axisAngle(sp.rot)));
  const k = D / Math.max(M[10], 1e-6);
  sp.x = -M[8] * k; sp.y = -M[9] * k;
  if (T.comp) {
    const m = tailState(T.comp.tail, t, D, still);
    sp.comp = [m.x * T.comp.amount, m.y * T.comp.amount];
    sp.x -= sp.comp[0]; sp.y -= sp.comp[1];
  }
  return sp;
}
function tailSettled(A, t) {
  if (!A.tail) return true;
  const still = { max: 0 };
  tailState(A.tail, t + A.t0, A.res.distance, still);
  return still.max < 1e-4;  // half a hundredth of a stud at 50 studs
}
/* the view is put back on purpose (new magazine, stop): glide there instead of jumping */
function glideFrom(pose) { state.glide = { start: performance.now(), dur: 220, offset: pose }; }
function trackState(t) {
  const A = state.anim;
  const sp = trackStateOf(A, t);
  if (state.glide) {
    const k = (performance.now() - state.glide.start) / state.glide.dur;
    if (k >= 1) state.glide = null;
    else {
      const w = 1 - k * k * (3 - 2 * k);
      for (const key of POSE_KEYS) sp[key] = sp[key].map((v, i) => v + state.glide.offset[key][i] * w);
    }
  }
  if (A && A.blend) {
    const k = (performance.now() - A.blend.start) / A.blend.dur;
    if (k >= 1) A.blend = null;
    else {
      const w = 1 - k * k * (3 - 2 * k); // smoothstep fade of the old-new difference
      for (const key of POSE_KEYS) sp[key] = sp[key].map((v, i) => v + A.blend.offset[key][i] * w);
    }
  }
  return sp;
}
function trackStateOf(A, t) {
  // spring state for the replay at time t (seconds since the first shot)
  const zero = { body: [0, 0, 0], rot: [0, 0, 0], trans: [0, 0, 0], spread: [0, 0, 0], head: [0, 0, 0], x: 0, y: 0, comp: [0, 0] };
  if (!A || !A.track.length) return zero;
  const tr = A.track;
  if (A.freezeAt != null) t = Math.min(t, A.freezeAt);
  if (A.tail && t > tr[tr.length - 1][0]) return tailState(A.tail, t + A.t0, A.res.distance);
  let i = A.trackIdx || 0;
  if (i >= tr.length || tr[i][0] > t) i = 0;
  while (i < tr.length - 1 && tr[i + 1][0] <= t) i++;
  A.trackIdx = i;
  const a = tr[i], b = tr[Math.min(i + 1, tr.length - 1)];
  const f = b[0] > a[0] ? Math.min(1, Math.max(0, (t - a[0]) / (b[0] - a[0]))) : 0;
  const L = (k) => a[k] + (b[k] - a[k]) * f;
  return {
    x: L(1), y: L(2),
    body: [L(3), L(4), L(5)], rot: [L(6), L(7), L(8)], trans: [L(9), L(10), L(11)],
    spread: [L(12), L(13), L(14)], head: [L(15), L(16), L(17)],
    comp: a.length > 19 ? [L(18), L(19)] : [0, 0],
  };
}

function gunMatrices(eyeY, sp) {
  // mirrors FirearmObject: mainC0 = shake * mainoffset * T(pose.p) * R(spread) * T(trans) * R(rot) * Rot(pose)
  const sc = state.scene;
  // recoil control: the shooter turns the camera against the average climb
  const Dc = (state.anim && state.anim.res && state.anim.res.distance) || settings().distance;
  const ua = userAimStuds(Dc);
  const cx = sp.comp[0] - ua[0], cy = sp.comp[1] - ua[1];
  const C = M4.mul(M4.rotY(Math.atan2(cx, Dc)), M4.rotX(-Math.atan2(cy, Dc)));
  const B = M4.mul(M4.trans(0, eyeY, 0), M4.mul(C, M4.axisAngle(sp.body)));
  if (!sc) return { B, gun: null };
  const hip = sc.hipM, aim = sc.aimM, k = state.aimBlend;
  const pose = new Float32Array(hip);
  for (let i = 12; i < 15; i++) pose[i] = hip[i] + (aim[i] - hip[i]) * k;
  if (k > 0.5) for (const i of [0, 1, 2, 4, 5, 6, 8, 9, 10]) pose[i] = aim[i];
  const rotOnly = new Float32Array(pose); rotOnly[12] = rotOnly[13] = rotOnly[14] = 0;
  const C0 = M4.mul(M4.trans(pose[12], pose[13], pose[14]),
    M4.mul(M4.axisAngle(sp.spread), M4.mul(M4.trans(sp.trans[0], sp.trans[1], sp.trans[2]), M4.mul(M4.axisAngle(sp.rot), rotOnly))));
  return { B, gun: M4.mul(B, C0) };
}

/* ------------------------------------------------------------------ frame loop */
function frame(now) {
  requestAnimationFrame(frame);
  try {
    renderFrame(now);
    // the start-up screen fades once the range has drawn the gun
    if (!bootFinished && state.scene && R && !R.lost) bootDone();
  } catch (e) {
    state.lastSig = null;
    // never let one bad frame freeze the range: drop the replay and report it
    console.error(e);
    state.anim = null; state.session = null; state.glide = null;
    showError(`Replay error (firing was reset): ${e.message}`);
  }
}
function renderFrame(now) {
  if (!R || R.lost) { drawOverlay(null); return; }
  const s = settings();
  const D = s.distance;
  const eyeY = TARGET_BASE + aimOffset();
  const A = state.anim;
  const t = animTime(A);
  const sp = trackState(t);
  // smooth aim transition
  const target = state.aiming ? 1 : 0;
  const dt = Math.min(0.05, (now - (state.lastNow || now)) / 1000);
  state.lastNow = now;
  state.aimBlend += (target - state.aimBlend) * (1 - Math.exp(-dt * 12));
  if (Math.abs(target - state.aimBlend) < 0.002) state.aimBlend = target;

  // nothing moving and nothing changed: keep the last frame (saves the GPU / battery)
  const sig = A || state.glide || (state.session && state.session.holding) ? null
    : [D, eyeY, state.aimBlend, state.view, state.orbit.yaw, state.orbit.pitch, state.orbit.dist, state.sceneVer,
      state.holes.length, prefs.fov, prefs.ghost, prefs.markers, innerWidth, innerHeight, state.userAng[0], state.userAng[1]].join("|");
  if (sig && sig === state.lastSig) { updateReadout(t, A); return; }
  state.lastSig = sig;

  const { B, gun } = gunMatrices(eyeY, sp);
  const sc = state.scene;
  const first = state.view === "first";
  let camWorld, fovy;
  if (first) {
    camWorld = M4.mul(B, M4.axisAngle(sp.head));
    const zoom = sc ? 1 + (sc.zoom - 1) * state.aimBlend : 1;
    fovy = 2 * Math.atan(Math.tan((prefs.fov * Math.PI) / 360) / zoom);
  } else {
    const o = state.orbit;
    const c = [0, eyeY, -1.2];
    const eye = [c[0] + Math.sin(o.yaw) * Math.cos(o.pitch) * o.dist, c[1] + Math.sin(o.pitch) * o.dist, c[2] + Math.cos(o.yaw) * Math.cos(o.pitch) * o.dist];
    camWorld = M4.lookAt(eye, [0, eyeY - 0.4, -Math.min(D * 0.3, 8) - 1.5]);
    fovy = (55 * Math.PI) / 180;
  }
  R.begin({ world: camWorld, fovy, near: first ? 0.03 : 0.1, far: 30000 });
  const fog = [Math.max(250, D * 1.5), Math.max(2500, D * 6)];
  R.drawPlane([[-20000, 0, 20000], [20000, 0, 20000], [20000, 0, -20000], [-20000, 0, -20000]], 0, [0.43, 0.45, 0.42], [0.36, 0.38, 0.35], [0.3, 0.32, 0.29], fog);
  const wz = -(D + WALL_GAP);
  R.drawPlane([[-20000, -1, wz], [20000, -1, wz], [20000, 8000, wz], [-20000, 8000, wz]], 1, [0.52, 0.5, 0.46], [0.46, 0.44, 0.4], [0.4, 0.38, 0.35], fog);
  R.drawMesh("target", M4.trans(0, 0, -D), { fogRange: fog });
  if (!first) {
    if (state.mountEye !== eyeY) buildMount(eyeY);
    R.drawMesh("mount", null, { fogRange: fog });
  }

  // bullet holes
  const pts = [];
  for (const h of state.holes) {
    if (A && h.anim === A && (h.time > t || (A.cutoff != null && h.shot >= A.cutoff))) continue;
    const c = h.part >= 0 ? PART_RGB[h.part] : [0.16, 0.16, 0.16];
    pts.push([h.w[0], h.w[1], h.w[2], c[0], c[1], c[2], 0.95, h.part >= 0 ? 0.16 : 0.22]);
  }
  R.drawPoints(pts, false, false);

  // tracers + muzzle flash
  let flash = false;
  if (A) {
    for (const b of A.bullets) if (!b.aimed && t >= b.t0 && !(A.cutoff != null && b.t0 >= A.cutoff)) aimBullet(A, b, D, eyeY);
    for (const b of A.bullets) if (!b.from && t >= b.t0) b.from = gun && sc ? Array.from(M4.apply(gun, sc.muzzle)) : [0, eyeY - 0.3, -2];
    const segs = [];
    for (const b of A.bullets) {
      const d = t - b.t0;
      if (d >= 0 && d < 0.045 && !(A.cutoff != null && b.t0 >= A.cutoff)) flash = true;
      if (!prefs.tracers || d < 0 || d > b.tt + 0.02 || !b.from || (A.cutoff != null && b.t0 >= A.cutoff)) continue;
      const f = Math.min(1, d / b.tt);
      const head = b.from.map((v, i) => v + (b.to[i] - v) * f);
      const tf = Math.max(0, f - Math.min(0.5, 14 / (b.dist + 1)));
      const tail = b.from.map((v, i) => v + (b.to[i] - v) * tf);
      segs.push([tail, head, 0.05, 1, 0.55, 0.35, 0.95]);
    }
    R.drawRibbons(segs);
  }

  // gun: in 1st person it fades while aiming so the target stays visible
  const hideGun = first && sc && sc.blackscope && state.aimBlend > 0.85;
  const ghost = prefs.ghost / 100;
  const alpha = first ? 1 - (1 - ghost) * Math.max(0, (state.aimBlend - 0.4) / 0.6) : 1;
  if (gun && !hideGun && alpha > 0.02) {
    R.drawMesh("gun", gun, { alpha, fogRange: [1e5, 2e5] });
    R.drawMesh("gunClear", gun, { blend: true, alpha: Math.max(alpha, Math.min(0.35, alpha * 3)), fogRange: [1e5, 2e5] });
  }
  if (flash && gun && sc && !hideGun) {
    const m = M4.apply(gun, sc.muzzle);
    R.drawPoints([[m[0], m[1], m[2], 1, 0.78, 0.4, 0.95, 0.9]], true, true);
  }
  drawOverlay({ D, t, A, first });
  if (A && t > A.end && !(state.session && state.session.holding && A.sess === state.session.id)) {
    // the shooting is over, but the view stays on the springs until they've come to rest
    if (!A.ended) {
      A.ended = true; drawPattern();
      if (state.session && state.session.empty) state.session = null;
    }
    if (A.freezeAt == null && tailSettled(A, t)) state.anim = null;
  }
  const firing = isFiring();
  if (state.fireLabel !== firing) {
    state.fireLabel = firing;
    const b = $("fireBtn");
    b.classList.toggle("on", firing);
    b.querySelector("use").setAttribute("href", firing ? "#i-stop" : "#i-play");
    b.querySelector("span").textContent = firing ? "Stop" : "Fire mag";
  }
}

/* ------------------------------------------------------------------ overlay: range markers, reticle, readout */
function drawOverlay(o) {
  const cv = $("overlay");
  const { ctx, w, h } = setupCanvas(cv);
  ctx.clearRect(0, 0, w, h);
  if (!o) return;
  const { D, t, A, first } = o;
  if (prefs.markers) {
    ctx.font = `600 12px ${FONT}`; ctx.textAlign = "center";
    for (const m of [10, 25, 50, 75, 100, 150, 200, 250, 300, 400, 500, 600, 800, 1000, 1500]) {
      if (m >= D - 2) break;
      const p = R.project([-5, 0.05, -m]);
      if (!p) continue;
      ctx.fillStyle = "rgba(15,18,22,0.55)"; ctx.fillText(`${m}`, p[0] + 1, p[1] + 1);
      ctx.fillStyle = "rgba(255,248,230,0.95)"; ctx.fillText(`${m}`, p[0], p[1]);
    }
    const tp = R.project([0, TARGET_BASE + 3, -D]);
    if (tp && !(first && state.aimBlend > 0.5)) {
      const txt = `${D} st`;
      ctx.font = `600 11.5px ${FONT}`;
      const tw = ctx.measureText(txt).width + 12;
      ctx.fillStyle = "rgba(16,19,25,0.78)"; roundRect(ctx, tp[0] - tw / 2, tp[1] - 22, tw, 18, 9); ctx.fill();
      ctx.fillStyle = "#eef1f5"; ctx.fillText(txt, tp[0], tp[1] - 9);
    }
    ctx.textAlign = "left";
  }

  // reticle / scope
  const cx = w / 2, cy = h / 2;
  const sc = state.scene;
  if (first) {
    if (state.aimBlend > 0.85) {
      if (sc && sc.blackscope) {
        const r = Math.min(w, h) * 0.44;
        ctx.fillStyle = "#000";
        ctx.beginPath(); ctx.rect(0, 0, w, h); ctx.arc(cx, cy, r, 0, Math.PI * 2, true); ctx.fill();
        ctx.strokeStyle = "rgba(0,0,0,0.85)"; ctx.lineWidth = 1.5;
        ctx.beginPath(); ctx.moveTo(cx - r, cy); ctx.lineTo(cx - 8, cy); ctx.moveTo(cx + 8, cy); ctx.lineTo(cx + r, cy); ctx.moveTo(cx, cy + 8); ctx.lineTo(cx, cy + r); ctx.stroke();
      }
      ctx.fillStyle = "rgba(255,40,40,0.95)"; ctx.beginPath(); ctx.arc(cx, cy, 2.2, 0, Math.PI * 2); ctx.fill();
    } else if (state.aimBlend < 0.2) {
      ctx.strokeStyle = "rgba(255,255,255,0.9)"; ctx.lineWidth = 1.5;
      const g = 9, l = 7;
      ctx.beginPath();
      ctx.moveTo(cx - g - l, cy); ctx.lineTo(cx - g, cy); ctx.moveTo(cx + g, cy); ctx.lineTo(cx + g + l, cy);
      ctx.moveTo(cx, cy - g - l); ctx.lineTo(cx, cy - g); ctx.moveTo(cx, cy + g); ctx.lineTo(cx, cy + g + l);
      ctx.stroke();
    }
  }
  updateReadout(t, A);
}

let readoutKey = "";
function setReadout(items) {
  const key = JSON.stringify(items);
  if (key === readoutKey) return;
  readoutKey = key;
  const el = $("hud");
  el.innerHTML = items.map(([k, v, cls]) => `<div class="ro ${cls || ""}"><span class="k">${k}</span><span class="v">${v}</span></div>`).join("");
  fitReadout();
}
function fitReadout() {
  // drop the less important read-outs when the space between the panels is tight
  const el = $("hud");
  el.classList.remove("compact");
  const l = $("leftPanel"), r = $("rightPanel");
  const left = l.classList.contains("hidden") ? 0 : l.getBoundingClientRect().right;
  const right = r.classList.contains("hidden") ? innerWidth : r.getBoundingClientRect().left;
  const mid = parseFloat(el.style.left) || innerWidth / 2;
  if (el.getBoundingClientRect().width > 2 * Math.min(mid - left, right - mid) - 24) el.classList.add("compact");
}
function updateReadout(t, A) {
  if (A && !A.ended) {
    const live = (x) => x <= t && !(A.cutoff != null && x >= A.cutoff);
    const fired = A.times.filter(live).length;
    let hits = 0, head = 0, torso = 0, limb = 0, dmg = 0, killAt = null;
    const hp = (A.health || settings().health);
    for (const b of A.bullets) if (b.t0 + b.tt <= t && b.part >= 0 && !(A.cutoff != null && b.t0 >= A.cutoff)) {
      hits++; dmg += b.dmg;
      if (killAt === null && dmg >= hp - 1e-9) killAt = b.t0 + b.tt;
      const g = PART_GROUP[b.part]; if (g === "head") head++; else if (g === "torso") torso++; else limb++;
    }
    const pellets = (A.res.impacts[0][0] || [0]).length;
    const mag = A.sess ? magShots() : A.times.length;
    const items = [
      [prettyMode(A.firemode), `${liveRpm(A, t)}<small>rpm</small>`],
      ["Ammo", `${Math.max(0, mag - fired)}<small>/ ${mag}</small>`],
      ["Hits", `${hits}<small>/ ${fired * pellets}</small>`],
      ["Head · Torso · Limb", `<span class="h">${head}</span> · <span class="t">${torso}</span> · <span class="l">${limb}</span>`, "opt"],
      ["Damage", `${Math.round(dmg)}`],
    ];
    if (killAt != null) items.push(["Kill", `${Math.round(killAt * 1000)}<small>ms</small>`, "kill"]);
    setReadout(items);
    const count = A.shotArrivals.filter((x, i) => x <= t && !(A.cutoff != null && A.times[i] >= A.cutoff)).length;
    if (count !== A.lastCount) { A.lastCount = count; drawPattern({ impacts: A.res.impacts[0], parts: A.res.parts[0], count, from: A.clearFrom || 0 }); }
    while (A.nextSound < A.times.length && A.times[A.nextSound] <= t && !(A.cutoff != null && A.times[A.nextSound] >= A.cutoff)) { shotSound(); A.lastSoundT = A.times[A.nextSound]; A.nextSound++; }
  } else {
    const S = state.session;
    const items = [[prettyMode(currentModeLabel()), `${nominalRpm()}<small>rpm</small>`]];
    if (S && !S.empty && S.fired) items.push(["Ammo", `${magShots() - S.fired}<small>/ ${magShots()}</small>`]);
    else items.push(["Ammo", `${magShots()}<small>/ ${magShots()}</small>`]);
    if (state.reloadNote && performance.now() - state.reloadNote < 1500) items.push(["", "Reloaded", "note flash"]);
    else if (!state.hasFired) items.push(["", "Hold left click on the range to shoot", "note opt"]);
    setReadout(items);
  }
}

/* ------------------------------------------------------------------ fire rate shown on screen */
function currentModeLabel() {
  const sel = $("firemode");
  return sel.options[sel.selectedIndex] ? sel.options[sel.selectedIndex].text : "AUTO";
}
function nominalRpm() {
  // the selected fire mode's rate (aimed fire rate when aiming, if the gun has one)
  const st = state.stats;
  if (!st) return "–";
  if (state.aiming && st.aimedfirerate) return Math.round(st.aimedfirerate);
  const fmi = +$("firemode").value || 0;
  const fr = st.firerate;
  const v = Array.isArray(fr) ? (st.variablefirerate ? fr[Math.min(fmi, fr.length - 1)] : fr[0]) : fr;
  return v ? Math.round(v) : "–";
}
function liveRpm(A, t) {
  // rate between the last shots actually fired (shows burst rates, heat ramp-up /
  // slow-down and auto-burst); falls back to the gun's rate in pauses
  let k = -1;
  for (let i = 0; i < A.times.length && A.times[i] <= t; i++) {
    if (A.cutoff != null && A.times[i] >= A.cutoff) break;
    k = i;
  }
  if (k >= 1) {
    const last = A.times[k] - A.times[k - 1];
    if (last > 1e-6 && last < 1 && t - A.times[k] < Math.max(0.35, last * 1.5)) {
      // average the last few intervals of this trigger pull: shots land on frame
      // boundaries, so single intervals jump between e.g. 600 and 720 rpm
      let j = k, n = 0;
      while (j >= 1 && n < 6) {
        const dt = A.times[j] - A.times[j - 1];
        if (dt > Math.max(2.2 * last, last + 0.05)) break; // a pause: new pull
        j--; n++;
      }
      return Math.round((60 * n) / (A.times[k] - A.times[k - n]));
    }
  }
  return nominalRpm();
}

/* ------------------------------------------------------------------ sound */
let audioCtx = null;
function ensureAudio() {
  try {
    if (!audioCtx) audioCtx = new (window.AudioContext || window.webkitAudioContext)();
    if (audioCtx.state === "suspended") audioCtx.resume();
  } catch (e) { /* no audio */ }
}
function shotSound() {
  if (!state.sound || !audioCtx || prefs.vol <= 0) return;
  try {
    const ac = audioCtx, len = 0.18;
    const buf = ac.createBuffer(1, Math.floor(ac.sampleRate * len), ac.sampleRate);
    const d = buf.getChannelData(0);
    for (let i = 0; i < d.length; i++) d[i] = (Math.random() * 2 - 1) * Math.pow(1 - i / d.length, 3.5);
    const src = ac.createBufferSource(); src.buffer = buf;
    const lp = ac.createBiquadFilter(); lp.type = "lowpass"; lp.frequency.value = 2400;
    const g = ac.createGain(); g.gain.value = 0.32 * (prefs.vol / 100);
    src.connect(lp); lp.connect(g); g.connect(ac.destination);
    src.start();
  } catch (e) { /* audio unavailable */ }
}

/* ------------------------------------------------------------------ the shooter's own mouse aim */
// Mouse control: while firing, moving the mouse turns the view (yaw / pitch in
// radians, + = right / up). Every bullet lands where the aim was when it fired:
// the simulated impact plus the aim offset on the target plane (the recoil
// springs are additive, so this is the same as turning the camera in game).
state.userAng = [0, 0];
function userAimStuds(D) {
  return [D * Math.tan(state.userAng[0]), D * Math.tan(state.userAng[1])];
}
function resetUserAim() { state.userAng = [0, 0]; }
function mouseAimMove(dx, dy) {
  // one pixel turns the view by one pixel's worth of the current field of view
  const sc = state.scene;
  const zoom = sc ? 1 + (sc.zoom - 1) * state.aimBlend : 1;
  const fovy = 2 * Math.atan(Math.tan((prefs.fov * Math.PI) / 360) / zoom);
  const per = (fovy / innerHeight) * (state.mouseSens || 1);
  state.userAng[0] = Math.max(-1.2, Math.min(1.2, state.userAng[0] + dx * per));
  state.userAng[1] = Math.max(-1.2, Math.min(1.2, state.userAng[1] - dy * per));
}
function classifyHit(x, y, cy) {
  // same rules as the simulator: 0.1-stud margin, head > torso > arms > legs
  const R = (state.catalog && state.catalog.hitbox_radius) || 0.1;
  let part = -1;
  const order = state.hitboxes.map((h, i) => [h[5] ?? i, i]).sort((a, b) => b[0] - a[0]);
  for (const [, i] of order) {
    const [, hx, hy, hw, hh] = state.hitboxes[i];
    const dx = Math.max(Math.abs(x - hx) - hw, 0), dy = Math.max(Math.abs(y - (hy + cy)) - hh, 0);
    if (dx * dx + dy * dy < R * R + 1e-12) part = i;
  }
  return part;
}
function aimBullet(A, b, D, eyeY) {
  // fix where this bullet goes: stored aim for already-fired shots, else the aim right now
  b.aimed = true;
  if (!A.aimOff[b.i]) A.aimOff[b.i] = state.mouseAim ? userAimStuds(D) : [0, 0];
  const [ox, oy] = A.aimOff[b.i];
  if ((!ox && !oy) || !Number.isFinite(b.x0)) return;
  const x = b.x0 + ox, y = b.y0 + oy;
  let part = classifyHit(x, y, A.res.target_cy);
  if (b.part0 < 0 && classifyHit(b.x0, b.y0, A.res.target_cy) >= 0) part = -1; // ran out of range: still a miss
  b.part = part;
  b.dmg = part < 0 ? 0 : A.res.summary.damage[PART_GROUP[part]];
  b.to = impactWorld(x, y, part, D, eyeY);
  A.res.impacts[0][b.i][b.k] = [x, y];
  A.res.parts[0][b.i][b.k] = part;
  if (b.hole) { b.hole.w = b.to; b.hole.part = part; }
}

/* ------------------------------------------------------------------ replaying a simulated magazine */
function impactWorld(x, y, part, D, eyeY) {
  if (part >= 0) return [x, eyeY + y, -D + 0.52];
  const s = (D + WALL_GAP) / D;
  const wy = eyeY + y * s;
  if (wy > 0) return [x * s, wy, -(D + WALL_GAP) + 0.05];
  const s2 = y < 0 ? eyeY / -y : s;
  return [x * s2, 0.03, -D * s2];
}

function setPlaybackSpeed(v) {
  // change speed mid-shot: keep the current moment and run on from it at the new speed
  const now = performance.now();
  const S = state.session, A = state.anim;
  if (S) { const t = ((now - S.start) / 1000) * S.speed; S.speed = v; S.start = now - (t / v) * 1000; }
  if (A) { const t = animTime(A); A.speed = v; A.start = now - (t / v) * 1000; }
}
function animTime(A) { return A ? ((performance.now() - A.start) / 1000) * A.speed : 0; }
function isFiring() {
  const S = state.session, A = state.anim;
  if (S && S.holding) return true;
  if (A && A.sess) return animTime(A) < A.flightEnd; // paused hold-fire: only while bullets fly
  return !!A && !A.ended;
}

function buildAnim(res, s, start, speed, sess) {
  // turn a /api/simulate answer (one run, with track) into a replay timeline
  const D = res.distance;
  const bspeed = state.stats ? state.stats.bulletspeed : 2000;
  const eyeY = TARGET_BASE + aimOffset();
  const t0 = sess ? 0 : (res.fire_times[0] || 0);
  const times = res.fire_times.map((x) => x - t0);
  const dmgs = res.summary.damage;
  const bullets = [], shotArrivals = [];
  const anim = { start, speed, times, bullets, res, firemode: res.firemode, nextSound: 0, lastCount: -1, shotArrivals, sess: sess ? sess.id : null,
    health: s.health, aimOff: sess ? (sess.aimOff = sess.aimOff || {}) : {} };
  if (sess) state.holes = state.holes.filter((h) => h.sess !== sess.id);
  res.impacts[0].forEach((shot, i) => {
    shot.forEach((p, k) => {
      const part = res.parts[0][i][k];
      const dmg = part < 0 ? 0 : dmgs[PART_GROUP[part]];
      const to = impactWorld(p[0], p[1], part, D, eyeY);
      const dist = Math.hypot(to[0], to[1] - eyeY, to[2]);
      const tt = Math.min(2, dist / bspeed);
      const b = { t0: times[i], tt, to, dist, part, dmg, from: null, i, k, x0: p[0], y0: p[1], part0: part, aimed: false };
      bullets.push(b);
      // shots from before the last "Clear holes" stay cleared when the session's
      // timeline is rebuilt on the next trigger press
      if (!(sess && i < (sess.clearFrom || 0))) { b.hole = { w: to, part, time: times[i] + tt, shot: times[i], anim, sess: sess ? sess.id : null }; state.holes.push(b.hole); }
      if (k === 0) shotArrivals.push(times[i] + tt);
      // shots already fired in this session keep the aim they were fired with
      if (anim.aimOff[i]) aimBullet(anim, b, D, eyeY);
    });
  });
  if (state.holes.length > 3000) state.holes = state.holes.slice(-3000);
  anim.track = (res.track || []).map((r) => { const c = r.slice(); c[0] -= t0; return c; });
  anim.tail = res.tail || null; anim.t0 = t0;
  const lastShot = times[times.length - 1] || 0;
  anim.end = lastShot + Math.min(2, D / bspeed) + 0.7;
  anim.flightEnd = lastShot + Math.min(2, D / bspeed) + 0.15;
  if (sess && anim.track.length) anim.end = Math.max(anim.end, anim.track[anim.track.length - 1][0]);
  anim.clearFrom = sess && sess.clearFrom ? Math.min(sess.clearFrom, times.length) : 0;
  state.dotsCleared = false;
  // when replacing a running timeline, don't replay sounds / shots already shown
  const now = animTime(anim);
  while (anim.nextSound < times.length && times[anim.nextSound] < now - 0.03) anim.nextSound++;
  return anim;
}

function stopFiring() {
  const A = state.anim;
  if (A) {
    const t = animTime(A);
    state.holes = state.holes.filter((h) => h.anim !== A || h.time <= t);
    // keep the last mag view in sync with what was actually shown
    const shown = A.shotArrivals.filter((x) => x <= t).length;
    if (shown && A.res) {
      state.lastWatch = { ...A.res, impacts: [A.res.impacts[0].slice(0, shown)], parts: [A.res.parts[0].slice(0, shown)] };
    }
  }
  if (A) glideFrom(trackState(animTime(A)));
  state.anim = null;
  if (state.session) state.session.reqId++;
  state.session = null;
  drawPattern();
}

let fireToken = 0;
async function fireMag() {
  if (isFiring()) { stopFiring(); return; }
  state.hasFired = true;
  state.session = null;
  ensureAudio();
  const s = settings();
  const token = ++fireToken;
  try {
    const res = await api("/api/simulate", { weapon: state.weapon, attachments: state.attachments, settings: s, runs: 1, track: true, return_runs: 1 });
    if (token !== fireToken || state.session) return;
    state.lastWatch = res;
    if (state.anim) glideFrom(trackState(animTime(state.anim)));  // still recovering from the last one: a fresh magazine starts centred
    state.anim = buildAnim(res, s, performance.now(), +$("speed").value, null);
  } catch (e) {
    showError(`Couldn't fire: ${e.message}`);
  }
}

function reloadMag() {
  // R: fresh magazine for hold-to-fire (and stop whatever is firing)
  stopFiring();
  state.session = null;
  state.reloadNote = performance.now();
  resetUserAim();
}

function clearHoles() {
  state.holes = state.holes.filter((h) => state.anim && h.anim === state.anim && h.time > animTime(state.anim));
  const firedSoFar = state.lastWatch && state.lastWatch.fire_times ? state.lastWatch.fire_times.length : 0;
  state.lastWatch = null;
  state.dotsCleared = true;
  const A = state.anim;
  if (A) { const t = animTime(A); A.clearFrom = A.shotArrivals.filter((x) => x <= t).length; A.lastCount = -1; }
  const S = state.session;
  if (S) S.clearFrom = Math.max(S.clearFrom || 0, A && A.sess === S.id ? A.clearFrom : (S.fired || firedSoFar));
  drawPattern();
}

/* hold the left mouse button to shoot; letting go pauses, the springs keep
   recovering, and the next press carries on with the same magazine */
function magShots() {
  const s = settings();
  return s.shots || Math.ceil((state.stats && state.stats.magsize) || 30);
}
function triggerDown() {
  ensureAudio();
  state.hasFired = true;
  fireToken++; // cancel a pending "Fire mag"
  let S = state.session;
  if (S && S.empty) S = null;
  // Press and release take effect a few ms in the future (about one server
  // round trip), so the new timeline is back before it starts: no snapping.
  const lead = inputLead();
  if (!S) {
    if (state.anim) stopFiring();
    // your aim carries over between magazines; only R (reload) re-centres it
    S = state.session = {
      id: Date.now(), seed: Math.floor(Math.random() * 2 ** 31), start: performance.now() + lead,
      speed: +$("speed").value, holds: [], reqId: 0, holding: false, settings: settings(),
    };
  }
  const t = Math.max(0, ((performance.now() + lead - S.start) / 1000) * S.speed);
  S.holds.push([t, null]);
  S.holding = true;
  requestSession(S, null, t - 0.4);
}
function triggerUp() {
  const S = state.session;
  if (!S || !S.holding) return;
  // Release takes effect immediately (no extra shots). Until the simulator
  // answers, the view holds its pose instead of playing shots that won't happen.
  const h = S.holds[S.holds.length - 1];
  const t = Math.max(h[0], ((performance.now() - S.start) / 1000) * S.speed);
  h[1] = t;
  S.holding = false;
  S.releasedAt = t;
  if (state.anim && state.anim.sess === S.id) {
    // the old (still-held) timeline must not show shots from the release frame on
    const fps = S.settings.fps || 60;
    state.anim.cutoff = Math.ceil(t * fps - 1e-9) / fps - 1e-6;
    state.anim.freezeAt = t;
  }
  requestSession(S, t + 3, h[0] - 0.4);
}
function inputLead() {
  // milliseconds: ~1.5 measured round trips plus a frame, within sane limits
  return Math.min(120, Math.max(40, (state.rtt || 40) * 1.4 + 15));
}
function requestSession(S, trackEnd, trackStart) {
  // At most one replay request in flight: while one is running, only the
  // newest trigger state is remembered and sent when it returns. Spamming the
  // trigger then costs one request per round trip instead of two per click.
  S.pending = { trackEnd, trackStart };
  if (S.inFlight) return;
  const next = S.pending;
  S.pending = null;
  S.inFlight = true;
  sendSession(S, next.trackEnd, next.trackStart).finally(() => {
    S.inFlight = false;
    if (S.pending && state.session === S) requestSession(S, S.pending.trackEnd, S.pending.trackStart);
  });
}
async function sendSession(S, trackEnd, trackStart) {
  const id = ++S.reqId;
  // only the part of the timeline around "now" is needed for the replay
  const s = { ...S.settings, seed: S.seed, trigger_holds: S.holds.map((h) => h.slice()), track_end: trackEnd, track_start: Math.max(0, trackStart || 0) };
  try {
    const t0 = performance.now();
    const res = await api("/api/simulate", { weapon: state.weapon, attachments: state.attachments, settings: s, runs: 1, track: true, return_runs: 1 });
    state.rtt = 0.7 * (state.rtt || 60) + 0.3 * (performance.now() - t0);
    if (state.session !== S || id !== S.reqId) return;
    S.fired = res.fire_times.length;
    const cf = Math.min(S.clearFrom || 0, res.impacts[0].length);
    state.lastWatch = cf ? { ...res, impacts: [res.impacts[0].slice(cf)], parts: [res.parts[0].slice(cf)] } : res;
    const prev = state.anim && state.anim.sess === S.id ? state.anim : null;
    const A = buildAnim(res, s, S.start, S.speed, S);
    // If the trigger was let go while this request was on its way, the answer
    // still has it held: hide its shots from the release frame on, and hold the
    // pose there until the next answer (sent right after this one) arrives.
    const snapLast = s.trigger_holds.length - 1;
    const now = S.holds[snapLast];
    if (s.trigger_holds[snapLast][1] == null && now && now[1] != null) {
      const fps = S.settings.fps || 60;
      A.cutoff = Math.ceil(now[1] * fps - 1e-9) / fps - 1e-6;
      A.freezeAt = now[1];
    }
    if (prev) {
      // never replay a shot sound the previous timeline already played
      const lt = prev.lastSoundT ?? -1;
      A.nextSound = 0;
      while (A.nextSound < A.times.length && A.times[A.nextSound] <= lt + 1e-6) A.nextSound++;
      A.lastSoundT = prev.lastSoundT;
      // if the answer arrived a little late, glide from the shown pose instead of snapping
      const t = animTime(A);
      const from = trackStateOf(prev, t), to = trackStateOf(A, t);
      A.blend = { start: performance.now(), dur: 110, offset: poseDiff(from, to) };
    }
    const closed = s.trigger_holds[s.trigger_holds.length - 1][1] != null;
    S.empty = closed && res.fire_times.length >= magShots();
    state.anim = A;
  } catch (e) {
    if (state.anim) state.anim.freezeAt = null;
    showError(`Couldn't fire: ${e.message}`);
  }
}

async function warmupRtt() {
  // measure how long a replay request takes so hold-to-fire can hide it
  for (let i = 0; i < 3; i++) {
    const t0 = performance.now();
    try { await api("/api/simulate", { weapon: state.weapon, attachments: state.attachments, settings: { ...settings(), seed: 1, trigger_holds: [[0, 0.2]], track_end: 1 }, runs: 1, track: true }); } catch (e) { return; }
    const dt = performance.now() - t0;
    state.rtt = state.rtt ? 0.5 * state.rtt + 0.5 * dt : dt;
  }
}

;
/* RecoilSim front-end — the Setup panel (gun, attachments, target, shooting)
   and the Analysis panel (pattern, simulation results, saved patterns, gun stats). */
"use strict";

/* ------------------------------------------------------------------ the scenario the range uses */
function settings() {
  return {
    distance: +$("distanceNum").value || 50,
    aiming: state.aiming,
    stance: state.stance,
    firemode_index: +$("firemode").value || 0,
    firemode_label: $("firemode").selectedIndex >= 0 ? $("firemode").options[$("firemode").selectedIndex].text : null,
    shots: $("shots").value ? +$("shots").value : null,
    trigger_rpm: $("triggerRpm").value ? +$("triggerRpm").value : null,
    compensation: +$("comp").value,
    aim_point: $("aimPoint").value,
    gravity: $("gravity").checked,
    fps: clampFps($("fps").value),
    health: +$("health").value || 100,
    controller: !!state.controller,
    ...edits(),
  };
}
function applySavedSettings(s) {
  if (s.distance) { $("distanceNum").value = s.distance; setRange("distance", Math.min(600, s.distance)); }
  state.aiming = s.aiming !== false; setAimSeg(state.aiming ? "aim" : "hip"); state.aimBlend = state.aiming ? 1 : 0;
  state.stance = s.stance || "stand"; setStanceSeg(state.stance);
  state.controller = !!s.controller; setInputSeg(state.controller ? "pad" : "kbm");
  $("shots").value = s.shots || "";
  $("triggerRpm").value = s.trigger_rpm || "";
  setRange("comp", s.compensation || 0); $("compVal").textContent = `${$("comp").value}%`;
  if (s.aim_point) $("aimPoint").value = s.aim_point;
  $("gravity").checked = s.gravity !== false;
  if (s.fps) $("fps").value = String(s.fps);
  if (s.health) $("health").value = s.health;
  if (s.firemode_label) {
    const o = [...$("firemode").options].find((x) => x.text === s.firemode_label);
    if (o) { $("firemode").value = o.value; renderFiremodeSeg(); }
  }
}

/* ------------------------------------------------------------------ gun picker */
let pickerClass = "";
// what the gun picker is choosing for: the range (default) or the setup finder
let pickerTarget = { current: () => state.weapon, pick: (name) => equipWeapon(name) };
function openWeaponPicker(anchor = $("weaponChip"), target = null) {
  if (openPop && openPop.id === "weaponPicker" && openPop.anchor === anchor) { closePopover(); return; }
  pickerTarget = target || { current: () => state.weapon, pick: (name) => equipWeapon(name) };
  $("weaponSearch").value = "";
  pickerClass = "";
  renderWeaponCats();
  renderWeaponList();
  showPopover("weaponPicker", anchor);
  $("weaponSearch").focus();
  const cur = $("weaponList").querySelector(".pk-item.cur");
  if (cur) cur.scrollIntoView({ block: "center" });
}
function renderWeaponCats() {
  const classes = Object.keys(state.catalog.classes);
  // primaries, then secondaries (a thin divider between them), as in the game's loadout
  let last = null;
  $("weaponCats").innerHTML = [["", "All"], ...classes.map((c) => [c, titleCase(c)])]
    .map(([k, l]) => {
      const sl = k ? slotOfClass(k) : null, gap = sl && last && sl !== last ? `<span class="cat-gap" title="${sl}"></span>` : "";
      if (sl) last = sl;
      return `${gap}<button data-c="${esc(k)}" class="${k === pickerClass ? "on" : ""}" title="${sl ? `${sl.slice(0, -1)}` : "Every class"}">${esc(l)}</button>`;
    }).join("");
}
function renderWeaponList() {
  const f = norm($("weaponSearch").value);
  const groups = [];
  let n = 0, lastSlot = null;
  for (const [cls, list] of Object.entries(state.catalog.classes)) {
    if (pickerClass && cls !== pickerClass) continue;
    const items = list.filter((w) => !f || norm(w.displayname).includes(f) || norm(w.name).includes(f) || norm(cls).includes(f));
    if (!items.length) continue;
    n += items.length;
    if (!pickerClass && slotOfClass(cls) !== lastSlot) { lastSlot = slotOfClass(cls); groups.push(`<div class="pk-slot">${lastSlot}</div>`); }
    groups.push(`<div class="pk-group">${esc(titleCase(cls))}</div>` + items.map((w) =>
      `<button class="pk-item ${w.name === pickerTarget.current() ? "cur" : ""}" data-v="${esc(w.name)}"><span class="t"><span class="n">${esc(w.displayname)}</span></span><span class="m">${rankLabel(w.rank, w.test)}</span>${icon("check")}</button>`).join(""));
  }
  $("weaponList").innerHTML = groups.join("") || `<div class="pk-empty">No guns match “${esc($("weaponSearch").value)}”.</div>`;
  if (f && n) $("weaponList").querySelector(".pk-item").classList.add("hl");
}
function pickWeapon(name) {
  closePopover();
  if (name) pickerTarget.pick(name);
}
function equipWeapon(name) {
  closePopover();
  if (!name || name === state.weapon) return;
  selectWeapon(name, (state.saved.attachments || {})[name]);
}

async function selectWeapon(name, atts) {
  // switching guns always ends any firing in progress
  try { stopFiring(); } catch (e) { state.anim = null; }
  state.session = null;
  state.weapon = name;
  const info = await api("/api/weapon", { name, settings: edits() });
  state.weaponInfo = info;
  $("weaponName").textContent = info.displayname;
  $("weaponClass").textContent = titleCase(info.class || "");
  $("weaponChip").title = info.description ? `${info.description}\n\nChange gun (G)` : "Change gun (G)";
  renderAbout(); renderRecoilTab();
  const fm = $("firemode");
  fm.innerHTML = "";
  info.firemodes.forEach((l, i) => fm.add(new Option(l, i)));
  const savedFm = state.saved.settings && state.saved.settings.firemode_index;
  if (savedFm !== undefined && savedFm < info.firemodes.length && state.saved.weapon === name) fm.value = savedFm;
  renderFiremodeSeg();
  state.attachments = {};
  state.attNames = {};
  for (const slot of SLOTS) {
    state.attNames[slot] = {};
    for (const o of info.attachments[slot] || []) state.attNames[slot][o.name] = o;
    if (atts && atts[slot] && state.attNames[slot][atts[slot]]) state.attachments[slot] = atts[slot];
  }
  renderSlots();
  $("attInfo").textContent = "";
  state.holes = [];
  state.lastWatch = null;
  state.dmgView = null;
  if (typeof onWeaponChangedFinder === "function") onWeaponChangedFinder();
  onLoadoutChanged();
}

/* ------------------------------------------------------------------ attachment slots */
function renderSlots() {
  const info = state.weaponInfo;
  $("attachmentSlots").innerHTML = SLOTS.map((slot) => {
    const n = ((info && info.attachments[slot]) || []).length;
    const cur = state.attachments[slot];
    const o = cur && state.attNames[slot][cur];
    const tip = o ? `${o.displayname} — ${killLabel(o.kills, o.test)}${o.info ? `\n\n${o.info}` : ""}` : "";
    const bad = cur ? conflictsWith(slot, cur).map((c) => attLabel(c.slot, c.name)) : [];
    return `<button class="slot ${cur ? "set" : ""} ${bad.length ? "bad" : ""}" data-slot="${slot}" ${n ? "" : "disabled"} title="${esc(`${bad.length ? `Not allowed in game together with ${bad.join(", ")}.\n\n` : ""}${tip}`)}">
      <span class="sl">${slot}</span><span class="sv ${cur ? "" : "none"}">${cur ? esc(attLabel(slot, cur)) : n ? "None" : "—"}</span>${icon("chev")}</button>`;
  }).join("");
  const pairs = activeConflicts();
  $("attWarn").classList.toggle("hidden", !pairs.length);
  $("attWarn").innerHTML = pairs.map(([a, b]) => `<b>${esc(a)}</b> and <b>${esc(b)}</b> can't be used together in game.`).join("<br>");
}
/* the game's attachment restrictions: pairs a gun doesn't allow together */
function conflictsWith(slot, name, atts = state.attachments) {
  const out = [];
  for (const [a, b] of (state.weaponInfo && state.weaponInfo.conflicts) || []) {
    const other = a === name ? b : b === name ? a : null;
    if (!other) continue;
    for (const s of SLOTS) if (s !== slot && atts[s] === other && !out.some((o) => o.slot === s)) out.push({ slot: s, name: other });
  }
  return out;
}
function activeConflicts() {
  const out = [], seen = new Set();
  for (const s of SLOTS) {
    if (!state.attachments[s]) continue;
    for (const c of conflictsWith(s, state.attachments[s])) {
      const k = [s, c.slot].sort().join("|");
      if (!seen.has(k)) { seen.add(k); out.push([attLabel(s, state.attachments[s]), attLabel(c.slot, c.name)]); }
    }
  }
  return out;
}
/* warn before equipping something the game wouldn't allow: cancel, swap, or equip it anyway */
function askConflict(slot, name, bad) {
  const names = bad.map((c) => `<b>${esc(attLabel(c.slot, c.name))}</b> (${c.slot})`).join(", ");
  $("confText").innerHTML = `On the ${esc(state.weaponInfo.displayname)}, the game doesn't allow <b>${esc(attLabel(slot, name))}</b> together with ${names}. You can equip it anyway to see how it would perform, but you won't be able to use this setup in game.`;
  $("confSwap").textContent = bad.length === 1 ? `Remove ${attLabel(bad[0].slot, bad[0].name)}` : "Remove the others";
  $("confCancel").onclick = () => closeModal("confModal");
  $("confForce").onclick = () => { closeModal("confModal"); setAttachment(slot, name, true); };
  $("confSwap").onclick = () => { closeModal("confModal"); for (const c of bad) delete state.attachments[c.slot]; setAttachment(slot, name, true); };
  openModal("confModal");
  $("confCancel").focus();
}
let attSlot = null;
function openAttPicker(slot, anchor) {
  if (openPop && openPop.id === "attPicker" && attSlot === slot) { closePopover(); return; }
  attSlot = slot;
  $("attSearch").value = "";
  $("attSearch").placeholder = `Search ${slot.toLowerCase()}…`;
  renderAttList();
  showPopover("attPicker", anchor, "right");
  $("attSearch").focus();
  const cur = $("attList").querySelector(".pk-item.cur");
  if (cur) cur.scrollIntoView({ block: "center" });
}
function renderAttList() {
  const slot = attSlot;
  const opts = (state.weaponInfo.attachments[slot] || []);
  const f = norm($("attSearch").value);
  const cur = state.attachments[slot] || "";
  const clash = (v) => (v ? conflictsWith(slot, v).map((c) => attLabel(c.slot, c.name)) : []);
  const item = (v, name, desc, kills, test, bad = clash(v)) => `<button class="pk-item ${v === cur ? "cur" : ""} ${bad.length ? "bad" : ""}" data-v="${esc(v)}" title="${esc(desc || "")}"><span class="t"><span class="n">${esc(name)}</span>${bad.length ? `<span class="d warn">Not allowed with ${esc(bad.join(", "))}</span>` : ""}${desc ? `<span class="d">${esc(desc)}</span>` : ""}</span>${kills === undefined ? "" : `<span class="m">${killLabel(kills, test)}</span>`}${icon("check")}</button>`;
  const out = [];
  if (!f) out.push(item("", "None", "Leave the slot empty"));
  // the game's loadout order: by kills needed to unlock, then name
  for (const o of opts) {
    if (f && !norm(o.displayname).includes(f) && !norm(o.category).includes(f)) continue;
    out.push(item(o.name, o.displayname, o.info, o.kills, o.test));
  }
  $("attList").innerHTML = out.join("") || `<div class="pk-empty">Nothing matches.</div>`;
  if (f && $("attList").querySelector(".pk-item")) $("attList").querySelector(".pk-item").classList.add("hl");
}
function setAttachment(slot, name, force = false) {
  closePopover();
  if ((state.attachments[slot] || "") === (name || "")) return;
  const bad = name && !force ? conflictsWith(slot, name) : [];
  if (bad.length) { askConflict(slot, name, bad); return; }
  if (name) state.attachments[slot] = name; else delete state.attachments[slot];
  renderSlots();
  // the description only shows when hovering the slot (no text under the slots)
  $("attInfo").textContent = "";
  onLoadoutChanged();
}
function resetAttachments() {
  state.attachments = {};
  renderSlots();
  $("attInfo").textContent = "";
  onLoadoutChanged();
}

/* ------------------------------------------------------------------ fire modes */
function renderFiremodeSeg() {
  const sel = $("firemode"), segEl = $("firemodeSeg");
  const opts = [...sel.options];
  const useSeg = opts.length <= 4;
  segEl.classList.toggle("hidden", !useSeg);
  sel.classList.toggle("hidden", useSeg);
  segEl.innerHTML = opts.map((o) => `<button data-v="${o.value}" class="${o.value === sel.value ? "on" : ""}" ${opts.length === 1 ? "disabled" : ""}>${esc(prettyMode(o.text))}</button>`).join("");
  updateTriggerRow();
}
function syncFiremodes(labels) {
  // attachments (e.g. conversion kits) can change which fire modes exist:
  // rebuild the list from the compiled gun and keep the same mode by name
  if (!Array.isArray(labels) || !labels.length) return;
  const fm = $("firemode");
  const cur = [...fm.options].map((o) => o.text);
  if (cur.length === labels.length && cur.every((t, i) => t === labels[i])) return;
  const prev = fm.options[fm.selectedIndex] ? fm.options[fm.selectedIndex].text : null;
  fm.innerHTML = "";
  labels.forEach((l, i) => fm.add(new Option(l, i)));
  const keep = labels.indexOf(prev);
  fm.value = String(keep >= 0 ? keep : 0);
  renderFiremodeSeg();
  if (keep < 0 && prev) $("attInfo").textContent = `${prettyMode(prev)} isn't available with this setup, so the fire mode switched to ${prettyMode(labels[0])}.`;
  saveSettings();
  if (state.lastDump) autoRun();
}
function updateTriggerRow() {
  const label = currentModeLabel();
  $("triggerRow").classList.toggle("hidden", label === "AUTO" || label === "SWITCH");
}

/* ------------------------------------------------------------------ description tab */
function renderAbout() {
  const info = state.weaponInfo, st = state.stats;
  if (!info) return;
  const facts = [["Class", titleCase(info.class || "")], ["Unlock", rankLabel(info.rank, info.test)]];
  if (st && st.ammotype) facts.push(["Ammo", st.ammotype]);
  if (st && st.magsize) facts.push(["Magazine", `${st.magsize} + ${st.sparerounds ?? "?"}`]);
  $("aboutCard").innerHTML = `<h3>${esc(info.displayname)}</h3>
    <div class="about-facts">${facts.map(([k, v]) => `<span><em>${esc(k)}</em>${esc(String(v))}</span>`).join("")}</div>
    <p class="about-text">${info.description ? esc(info.description).replace(/\n/g, "<br>") : `<span class="hint">This gun has no description in the game.</span>`}</p>`;
}

/* ------------------------------------------------------------------ gun stats tab */
async function refreshStats() {
  const s = settings();
  try {
    state.stats = await api("/api/stats", { weapon: state.weapon, attachments: state.attachments, distance: s.distance, health: s.health, aiming: s.aiming, settings: edits() });
  } catch (e) { return; }
  const st = state.stats;
  syncFiremodes(st.firemodes);
  // rate of the selected fire mode (guns with variable fire rates list one per mode)
  const fmi = Math.min(+$("firemode").value || 0, Array.isArray(st.firerate) ? st.firerate.length - 1 : 0);
  const frv = Array.isArray(st.firerate) ? (st.variablefirerate ? st.firerate[fmi] : st.firerate[0]) : st.firerate;
  const stk = st.shots_to_kill;
  const items = [
    ["Fire rate", `${Math.round(frv)}<small> rpm</small>`],
    ["Magazine", `${st.magsize}<small> +${st.sparerounds ?? "?"}</small>`],
    ["Fire cap", st.firecap ? `${Math.round(st.firecap)}<small> rpm${st.forcecap ? " (forced)" : ""}</small>` : "none"],
    ["Aimed rate", st.aimedfirerate ? `${Math.round(st.aimedfirerate)}<small> rpm</small>` : "same"],
    [`Damage @ ${s.distance}`, `${fmt(st.damage_here.base, 1)}${st.pelletcount > 1 ? `<small> ×${st.pelletcount}</small>` : ""}`],
    ["Bullet speed", `${Math.round(st.bulletspeed)}<small> st/s</small>`],
    ["Penetration", st.penetrationdepth != null ? `${fmt(st.penetrationdepth, 2)}<small> st</small>` : "–"],
    ["Shots to kill", stk.head ? `<span style="color:${COLORS.head}">${stk.head}</span> · <span style="color:${COLORS.torso}">${stk.torso}</span> · <span style="color:${COLORS.limb}">${stk.limb}</span>` : "–"],
    ["Head", `${fmt(st.damage_here.head, 1)}<small> ×${fmt(st.multhead, 2)}</small>`, "head"],
    ["Torso", `${fmt(st.damage_here.torso, 1)}<small> ×${fmt(st.multtorso, 2)}</small>`, "torso"],
    ["Limbs", `${fmt(st.damage_here.limb, 1)}<small> ×${fmt(st.multlimb, 2)}</small>`, "limb"],
    ["Pellets", st.pelletcount > 1 ? `${st.pelletcount}<small> per shot</small>` : "1"],
  ];
  // pellet spread and the test place's center spread, with roughly how far that is at the range
  const spreadTip = "Pellet spread: how far each pellet scatters (gaussian). Center spread: each shot's pellet pattern is first centred on a random point up to this far from where you aim (slugs only use center spread, buckshot only spread, flechette / duplex / bolo both). The st value is the size at the current range.";
  if (st.spread) items.push([`Spread <span class="tip" data-tip="${esc(spreadTip)}">?</span>`, `${fmt(st.spread, 4)}<small> ≈ ${fmt(st.spread * s.distance, 2)} st</small>`]);
  if (st.centerspread) items.push([st.spread ? "Center spread" : `Center spread <span class="tip" data-tip="${esc(spreadTip)}">?</span>`, `${fmt(st.centerspread, 4)}<small> ≤ ${fmt(st.centerspread * s.distance, 2)} st</small>`]);
  const os = st.one_shot_avg;
  if (os && (os.head != null || os.torso != null || os.limb != null)) {
    const tip = `Where the first shot kills in one hit at least half the time when aimed there: a number is the average one-shot range from point blank, a–b a band (damage peaks mid-range), a+ from there on (damage rises with range)${st.pelletcount > 1 ? ", with every pellet's spread counted" : ""}. – = can't one-shot there.`;
    for (const [p, l] of [["head", "1-shot head"], ["torso", "1-shot torso"], ["limb", "1-shot legs"]]) {
      items.push([p === "head" ? `${l} <span class="tip" data-tip="${esc(tip)}">?</span>` : l, os[p] == null ? "–" : `${esc(os[p].text)}${/\d\+?$/.test(os[p].text) ? "<small> st</small>" : ""}`, p]);
    }
  }
  renderAbout(); renderRecoilTab(); renderGunStats();
  $("statsCard").innerHTML = items.map(([k, v, c]) => `<div class="r ${c || ""}"><span class="k">${k}</span><span class="v">${v}</span></div>`).join("");
  drawDamageGraph();
}

function niceStep(span, target) {
  const raw = span / Math.max(target, 1), mag = Math.pow(10, Math.floor(Math.log10(raw)));
  const f = raw / mag;
  return (f < 1.5 ? 1 : f < 3.5 ? 2 : f < 7.5 ? 5 : 10) * mag;
}
function dmgAt(g, d) {
  for (let i = 0; i < g.length; i++) {
    if (d < g[i].distance) {
      if (i === 0) return g[0].damage;
      const a = g[i - 1], b = g[i], f = (d - a.distance) / (b.distance - a.distance);
      return a.damage + (b.damage - a.damage) * f;
    }
  }
  return g[g.length - 1].damage;
}
function graphFull(st) {
  const g = st.damageGraph || [];
  return Math.max((g.length ? g[g.length - 1].distance : 100) * 1.3, settings().distance * 1.15, 60);
}

function drawDamageGraph() {
  const st = state.stats, cv = $("dmgGraph");
  if (!st || !cv.offsetParent) return;
  const { ctx, w, h } = setupCanvas(cv);
  ctx.clearRect(0, 0, w, h);
  const g = st.damageGraph || [];
  if (!g.length) return;
  const D = settings().distance;
  const full = graphFull(st);
  const view = state.dmgView || { x0: 0, x1: full };
  const x0 = Math.max(0, view.x0), x1 = Math.max(x0 + 1, view.x1);
  const parts = [["head", st.multhead || 1, COLORS.head], ["torso", st.multtorso || 1, COLORS.torso], ["limb", st.multlimb || 1, COLORS.limb]];
  const pellets = st.pelletcount || 1;
  // y range: whole graph when zoomed out, otherwise fit the visible part
  let lo = Infinity, hi = -Infinity;
  for (let k = 0; k <= 60; k++) {
    const d = x0 + ((x1 - x0) * k) / 60, base = dmgAt(g, d);
    for (const [, m] of parts) { lo = Math.min(lo, base * m); hi = Math.max(hi, base * m); }
  }
  const zoomed = x1 - x0 < full * 0.98;
  const y0 = zoomed ? Math.max(0, lo - (hi - lo) * 0.15 - 1) : 0, y1 = hi + Math.max((hi - lo) * 0.12, hi * 0.06, 1);
  const bandH = 14;
  const pad = { l: 34, r: 6, t: 8 };
  const axisY = h - 28 - bandH * 3;          // bottom of the damage plot
  const bandsTop = axisY + 6;
  const X = (d) => pad.l + ((d - x0) / (x1 - x0)) * (w - pad.l - pad.r);
  const Y = (v) => axisY - ((v - y0) / (y1 - y0)) * (axisY - pad.t);
  state.dmgGeom = { X, x0, x1, pad, w, h, axisY, bandsTop, bandH };
  ctx.font = `10.5px ${FONT}`; ctx.lineWidth = 1;
  const ys = niceStep(y1 - y0, 5), xs = niceStep(x1 - x0, Math.max(3, Math.floor((w - pad.l) / 60)));
  ctx.textAlign = "right";
  for (let v = Math.ceil(y0 / ys) * ys; v <= y1 + 1e-9; v += ys) {
    const y = Y(v);
    ctx.strokeStyle = "rgba(255,255,255,0.06)"; ctx.beginPath(); ctx.moveTo(pad.l, y); ctx.lineTo(w - pad.r, y); ctx.stroke();
    ctx.fillStyle = COLORS.text3; ctx.fillText(String(+v.toFixed(2)), pad.l - 6, y + 3.5);
  }
  ctx.textAlign = "center";
  for (let d = Math.ceil(x0 / xs) * xs; d <= x1 + 1e-9; d += xs) {
    const x = X(d);
    ctx.strokeStyle = "rgba(255,255,255,0.045)"; ctx.beginPath(); ctx.moveTo(x, pad.t); ctx.lineTo(x, bandsTop + bandH * 3); ctx.stroke();
    ctx.fillStyle = COLORS.text3; ctx.fillText(String(+d.toFixed(1)), x, h - 14);
  }
  ctx.strokeStyle = "rgba(255,255,255,0.18)"; ctx.lineWidth = 1;
  ctx.beginPath(); ctx.moveTo(pad.l, axisY); ctx.lineTo(w - pad.r, axisY); ctx.stroke();
  ctx.fillStyle = COLORS.text3; ctx.fillText("range (st)", (pad.l + w - pad.r) / 2, h - 1);
  ctx.save(); ctx.translate(9, (pad.t + axisY) / 2); ctx.rotate(-Math.PI / 2); ctx.fillText(`damage${pellets > 1 ? " / pellet" : ""}`, 0, 0); ctx.restore();
  ctx.save(); ctx.beginPath(); ctx.rect(pad.l, pad.t - 2, w - pad.l - pad.r, bandsTop + bandH * 3 - pad.t + 2); ctx.clip();
  // limb, torso, head; a curve exactly on top of an earlier one is dashed so both show
  const drawn = [];
  for (const [, m, c] of [parts[2], parts[1], parts[0]]) {
    ctx.strokeStyle = c; ctx.lineWidth = 2; ctx.lineJoin = "round";
    ctx.setLineDash(drawn.some((q) => Math.abs(q - m) < 1e-6) ? [6, 6] : []);
    ctx.beginPath();
    const pts = [{ distance: Math.min(x0, g[0].distance), damage: g[0].damage }, ...g, { distance: Math.max(x1, g[g.length - 1].distance) + 1, damage: g[g.length - 1].damage }];
    pts.forEach((p, i) => (i ? ctx.lineTo(X(p.distance), Y(p.damage * m)) : ctx.moveTo(X(p.distance), Y(p.damage * m))));
    ctx.stroke(); ctx.setLineDash([]);
    drawn.push(m);
  }
  // current range
  ctx.strokeStyle = "rgba(255,255,255,0.55)"; ctx.lineWidth = 1; ctx.setLineDash([3, 3]);
  ctx.beginPath(); ctx.moveTo(X(D), pad.t); ctx.lineTo(X(D), bandsTop + bandH * 3); ctx.stroke(); ctx.setLineDash([]);
  // shots-to-kill bands below the plot, breakpoint dots on the curves
  const bands = st.stk_bands || {};
  const labels = [];
  parts.forEach(([name, m, c], i) => {
    const y = bandsTop + i * bandH;
    for (const b of bands[name] || []) {
      const bx0 = X(Math.max(b.from, x0)), bx1 = X(b.to == null ? x1 : Math.min(b.to, x1));
      if (bx1 > bx0) {
        ctx.fillStyle = c; ctx.globalAlpha = 0.14 + 0.12 * ((b.stk || 0) % 2); ctx.fillRect(bx0, y, bx1 - bx0 - 1, bandH - 2); ctx.globalAlpha = 1;
        ctx.fillStyle = COLORS.text; ctx.textAlign = "center";
        if (bx1 - bx0 > 16) ctx.fillText(`${b.stk ?? "–"}`, (bx0 + bx1) / 2, y + 10);
      }
      if (b.from > 0 && b.from >= x0 && b.from <= x1) {
        const px = X(b.from), py = Y(dmgAt(g, b.from) * m);
        const same = labels.find((q) => Math.abs(q.px - px) < 2 && Math.abs(q.py - py) < 2);
        if (same) same.c2 = c; else labels.push({ px, py, c, text: `${+b.from.toFixed(1)}` });
      }
    }
  });
  for (const L of labels) {
    ctx.fillStyle = "#0b0d11"; ctx.beginPath(); ctx.arc(L.px, L.py, 4.6, 0, Math.PI * 2); ctx.fill();
    ctx.fillStyle = L.c; ctx.beginPath(); ctx.arc(L.px, L.py, 3.4, 0, Math.PI * 2); ctx.fill();
    if (L.c2) { ctx.fillStyle = L.c2; ctx.beginPath(); ctx.arc(L.px, L.py, 3.4, -Math.PI / 2, Math.PI / 2); ctx.fill(); }
  }
  // breakpoint ranges next to their dots, nudged so they don't overlap
  ctx.textAlign = "left"; ctx.font = `600 10px ${FONT}`;
  const placed = [];
  for (const L of labels.sort((a, b) => a.px - b.px)) {
    let ty = L.py - 7;
    while (placed.some((q) => Math.abs(q.x - (L.px + 5)) < 26 && Math.abs(q.y - ty) < 10)) ty -= 10;
    if (ty < pad.t + 8) ty = L.py + 14;
    placed.push({ x: L.px + 5, y: ty });
    ctx.fillStyle = "rgba(11,13,17,0.8)"; ctx.fillRect(L.px + 4, ty - 9, ctx.measureText(L.text).width + 3, 11);
    ctx.fillStyle = L.c; ctx.fillText(L.text, L.px + 5, ty);
  }
  ctx.restore();
  ctx.font = `600 10px ${FONT}`; ctx.textAlign = "left";
  parts.forEach(([name, , c], i) => { ctx.fillStyle = c; ctx.fillText(name[0].toUpperCase(), pad.l - 12, bandsTop + i * bandH + 10); });
  // hover read-out
  const hv = state.dmgHover;
  if (hv != null && hv >= x0 && hv <= x1) {
    const x = X(hv), base = dmgAt(g, hv);
    ctx.strokeStyle = "rgba(255,255,255,0.35)"; ctx.lineWidth = 1; ctx.beginPath(); ctx.moveTo(x, pad.t); ctx.lineTo(x, axisY); ctx.stroke();
    const stkAt = (name) => { const b = (bands[name] || []).find((q) => hv >= q.from && (q.to == null || hv < q.to)); return b ? b.stk : "–"; };
    const rows = [[`${hv.toFixed(1)} st`, COLORS.text], ...parts.map(([name, m, c]) => [`${titleCase(name)} ${(base * m).toFixed(1)} · ${stkAt(name)} to kill`, c])];
    ctx.font = `11px ${FONT}`;
    const bw = Math.max(...rows.map((r) => ctx.measureText(r[0]).width)) + 14, bh = rows.length * 14 + 8;
    const bxp = x + 10 + bw > w - pad.r ? x - 10 - bw : x + 10;
    ctx.fillStyle = "rgba(14,16,21,0.94)"; roundRect(ctx, bxp, pad.t + 2, bw, bh, 6); ctx.fill();
    ctx.strokeStyle = "rgba(255,255,255,0.1)"; ctx.stroke();
    rows.forEach(([t, c], i) => { ctx.fillStyle = c; ctx.fillText(t, bxp + 7, pad.t + 17 + i * 14); });
  }
  const lines = parts.map(([name, , c]) => {
    const segs = (bands[name] || []).map((b) => `<b>${b.stk}</b> ${b.to == null ? `beyond ${fmt(b.from, 1)}` : `to ${fmt(b.to, 1)}`}`);
    return `<span style="color:${c}">●</span> ${titleCase(name)}: ${segs.join(" → ")} st`;
  });
  $("stkText").innerHTML = `Shots to kill ${st.health} HP${pellets > 1 ? " (all pellets hitting)" : ""}<br>${lines.join("<br>")}`;
}

function wireDamageGraph() {
  const cv = $("dmgGraph");
  const toDist = (e) => {
    const G = state.dmgGeom; if (!G) return null;
    const r = cv.getBoundingClientRect(), x = e.clientX - r.left;
    return G.x0 + ((x - G.pad.l) / (G.w - G.pad.l - G.pad.r)) * (G.x1 - G.x0);
  };
  const clampView = (a, b) => {
    const full = graphFull(state.stats);
    const span = Math.min(Math.max(b - a, 2), full);
    a = Math.max(0, Math.min(a, full - span));
    return { x0: a, x1: a + span };
  };
  const zoomBy = (f) => { const G = state.dmgGeom; if (!G) return; const c = (G.x0 + G.x1) / 2, s2 = ((G.x1 - G.x0) * f) / 2; state.dmgView = clampView(c - s2, c + s2); drawDamageGraph(); };
  cv.addEventListener("wheel", (e) => {
    if (!state.stats || !state.dmgGeom) return;
    e.preventDefault();
    const G = state.dmgGeom, d = toDist(e), f = e.deltaY < 0 ? 0.8 : 1.25;
    state.dmgView = clampView(d - (d - G.x0) * f, d + (G.x1 - d) * f);
    drawDamageGraph();
  }, { passive: false });
  let drag = null;
  cv.addEventListener("mousedown", (e) => { if (state.dmgGeom) drag = { x: e.clientX, v: { x0: state.dmgGeom.x0, x1: state.dmgGeom.x1 } }; });
  window.addEventListener("mouseup", () => { drag = null; });
  cv.addEventListener("mousemove", (e) => {
    const G = state.dmgGeom; if (!G) return;
    if (drag) {
      const per = (drag.v.x1 - drag.v.x0) / (G.w - G.pad.l - G.pad.r);
      const dd = -(e.clientX - drag.x) * per;
      state.dmgView = clampView(drag.v.x0 + dd, drag.v.x1 + dd);
    }
    state.dmgHover = toDist(e);
    drawDamageGraph();
  });
  cv.addEventListener("mouseleave", () => { state.dmgHover = null; drawDamageGraph(); });
  cv.addEventListener("dblclick", () => { state.dmgView = null; drawDamageGraph(); });
  $("dmgReset").addEventListener("click", () => { state.dmgView = null; drawDamageGraph(); });
  $("dmgZoomIn").addEventListener("click", () => zoomBy(0.7));
  $("dmgZoomOut").addEventListener("click", () => zoomBy(1.5));
}

/* ------------------------------------------------------------------ mag-dump simulation */
let dumpAbort = null;
async function runDumps() {
  const n = clampDumps();
  if (dumpAbort) dumpAbort.abort();
  dumpAbort = new AbortController();
  $("dumpStatus").textContent = `Simulating ${n.toLocaleString()} magazines…`;
  $("dumpBtn").disabled = true;
  try {
    const res = await api("/api/simulate", { weapon: state.weapon, attachments: state.attachments, settings: settings(), runs: n, return_runs: 1, heatmap: true, dump: true }, dumpAbort.signal, 180000);
    state.lastDump = res;
    state.lastDump.label = currentLabel();
    // the next session's "Load previous session" re-runs it (results are too big to keep)
    state.saved.dump = n; store();
    state.dotsCleared = false;
    $("dumpStatus").innerHTML = `<b>${res.runs.toLocaleString()}</b> mags · <b>${res.summary.bullets.toLocaleString()}</b> bullets at ${res.distance} st · ${res.elapsed}s` +
      (res.capped_from ? ` · capped from ${res.capped_from.toLocaleString()} (3 million bullet limit)` : "");
    renderResults(res.summary);
    drawPattern(); drawPerShot(); renderCompare();
  } catch (e) {
    if (e.name !== "AbortError" && e.message !== "cancelled") $("dumpStatus").innerHTML = `<span class="error">${esc(e.message)}</span>`;
  } finally { $("dumpBtn").disabled = false; }
}
function clearDumps() {
  if (dumpAbort) dumpAbort.abort();
  state.lastDump = null;
  if (state.saved.dump) { delete state.saved.dump; store(); }
  renderResults(null);
  $("dumpStatus").textContent = "Results cleared.";
  drawPerShot(); drawPattern(); renderCompare();
}
function setupLabel() {
  const atts = SLOTS.filter((k) => state.attachments[k]).map((k) => attLabel(k, state.attachments[k]));
  return `${state.weaponInfo ? state.weaponInfo.displayname : state.weapon}${atts.length ? " · " + atts.join(", ") : ""}`;
}
function currentLabel() {
  const s = settings();
  return `${setupLabel()} · ${s.aiming ? "aimed" : "hip"} · ${s.distance} st${s.compensation ? ` · ${s.compensation}% control` : ""}`;
}

const RESULT_TILES = [
  ["On target", (s) => pct(s.hit_rate)], ["Headshots", (s) => pct(s.head_rate), "head"], ["Avg TTK", (s) => (s.ttk_mean != null ? `${Math.round(s.ttk_mean * 1000)}<small>ms</small>` : "–")],
  ["Climb", (s) => `${fmt(s.final_climb, 2)}<small>st</small>`], ["Spread", (s) => `${fmt(s.random_radius, 2)}<small>st</small>`], ["Kills / mag", (s) => pct(s.kill_rate, 0)],
  ["Torso", (s) => pct(s.torso_rate), "torso"], ["Limbs", (s) => pct(s.limb_rate), "limb"], ["Dist. from aim", (s) => `${fmt(s.aim_error, 2)}<small>st</small>`],
  ["Shots to kill", (s) => fmt(s.stk_mean, 2)], ["Damage / mag", (s) => fmt(s.avg_mag_damage, 0)], ["Fire rate", (s) => (s.effective_rpm ? `${Math.round(s.effective_rpm)}<small>rpm</small>` : prettyMode(s.firemode))],
];
const TILE_TIPS = {
  Climb: "Where the average pattern ends up after the whole mag, relative to the aim point (after your recoil control). Learnable.",
  Spread: "Random scatter around the average pattern. Nobody can learn this away.",
  "Dist. from aim": "Average distance of every bullet from where you aim (the aim point), in studs. Lower = tighter, more accurate. Bullets that miss the dummy count too.",
};
function renderResults(s) {
  const more = state.showMoreResults;
  $("results").innerHTML = s ? RESULT_TILES.slice(0, more ? 12 : 6).map(([k, f, c]) => `<div class="tile ${c || ""}" ${TILE_TIPS[k] ? `data-tip="${esc(TILE_TIPS[k])}"` : ""}><div class="k">${k}</div><div class="v">${f(s)}</div></div>`).join("") : "";
  $("moreResults").classList.toggle("hidden", !s);
  $("moreResults").textContent = more ? "Fewer results" : "Show all results";
  $("perShotWrap").classList.toggle("hidden", !s || !more);
  if (s && more) drawPerShot();
}
function drawPerShot() {
  const cv = $("perShot");
  if (!cv.offsetParent) return;
  const { ctx, w, h } = setupCanvas(cv);
  ctx.clearRect(0, 0, w, h);
  const s = state.lastDump && state.lastDump.summary;
  if (!s) return;
  const v = s.per_shot_hit, n = v.length;
  const bw = w / n;
  for (let i = 0; i < n; i++) {
    const bh = Math.max(1, (h - 2) * v[i]);
    ctx.fillStyle = `hsl(${v[i] * 120}, 62%, 52%)`;
    ctx.fillRect(i * bw + 0.5, h - bh, Math.max(1, bw - 1), bh);
  }
}

/* ------------------------------------------------------------------ pattern view */
function patternBounds(w, h) {
  const res = state.lastDump || state.lastWatch;
  const cy = res ? res.target_cy : -aimOffset();
  let x0 = -3.0, x1 = 3.0, y0 = cy - 3.3, y1 = cy + 2.5;
  if (state.patternFit === "all") {
    // fit only what is actually drawn right now (cleared shots / results don't count)
    const pts = [];
    const heat = state.patternView !== "dots", dots = state.patternView !== "heat";
    if (heat && state.lastDump && state.lastDump.cloud) pts.push(...state.lastDump.cloud);
    if (dots) {
      if (state.lastWatch) { for (const shot of state.lastWatch.impacts[0]) for (const p of shot) pts.push(p); }
      else if (state.lastDump && !state.dotsCleared) for (const shot of state.lastDump.impacts[0]) for (const p of shot) pts.push(p);
    }
    for (const sn of state.snapshots) if (sn.visible) pts.push(...sn.cloud);
    const xs = pts.map((p) => p[0]).filter(Number.isFinite).sort((a, b) => a - b);
    const ys = pts.map((p) => p[1]).filter(Number.isFinite).sort((a, b) => a - b);
    if (xs.length > 5) {
      const q = (a, f) => a[Math.min(a.length - 1, Math.max(0, Math.floor(f * (a.length - 1))))];
      x0 = Math.min(x0, q(xs, 0.005)); x1 = Math.max(x1, q(xs, 0.995));
      y0 = Math.min(y0, q(ys, 0.005)); y1 = Math.max(y1, q(ys, 0.995));
      const mx = (x1 - x0) * 0.06, my = (y1 - y0) * 0.06;
      x0 -= mx; x1 += mx; y0 -= my; y1 += my;
    }
  }
  // leave room for the controls drawn over the top and bottom of the view
  y1 += (y1 - y0) * 0.08; y0 -= (y1 - y0) * 0.06;
  const s0 = Math.max((x1 - x0) / w, (y1 - y0) / h);
  const s = s0 / state.patternZoom;
  // zoom towards the aim point when zoomed in
  const z = Math.min(1, Math.max(0, (state.patternZoom - 1) / 2));
  const cxm = ((x0 + x1) / 2) * (1 - z), cym = ((y0 + y1) / 2) * (1 - z);
  return { x0: cxm - (s * w) / 2, x1: cxm + (s * w) / 2, y0: cym - (s * h) / 2, y1: cym + (s * h) / 2, s, cy };
}

const HEAT_PALETTES = {
  thermal: [[0, [20, 30, 90, 0]], [0.12, [40, 70, 200, 120]], [0.35, [40, 200, 230, 170]], [0.6, [250, 230, 60, 200]], [0.85, [255, 120, 30, 225]], [1, [255, 40, 40, 240]]],
  ember: [[0, [60, 10, 20, 0]], [0.15, [120, 20, 40, 130]], [0.4, [220, 60, 40, 180]], [0.7, [255, 160, 40, 215]], [1, [255, 245, 200, 245]]],
  ice: [[0, [10, 30, 70, 0]], [0.15, [20, 60, 140, 120]], [0.45, [40, 150, 230, 180]], [0.75, [120, 220, 255, 215]], [1, [240, 255, 255, 245]]],
  mono: [[0, [255, 255, 255, 0]], [0.2, [255, 255, 255, 60]], [1, [255, 255, 255, 235]]],
};
function heatColor(t) {
  const stops = HEAT_PALETTES[prefs.heat] || HEAT_PALETTES.thermal;
  for (let i = 1; i < stops.length; i++) {
    if (t <= stops[i][0]) {
      const [a, ca] = stops[i - 1], [b, cb] = stops[i];
      const f = (t - a) / (b - a);
      return ca.map((v, k) => v + (cb[k] - v) * f);
    }
  }
  return stops[stops.length - 1][1];
}
function densityGrid(cloud, B, nx, ny) {
  const grid = new Float32Array(nx * ny);
  for (const [x, y] of cloud) {
    const i = Math.floor(((x - B.x0) / (B.x1 - B.x0)) * nx), j = Math.floor(((B.y1 - y) / (B.y1 - B.y0)) * ny);
    if (i >= 0 && i < nx && j >= 0 && j < ny) grid[j * nx + i] += 1;
  }
  const k = [0.05, 0.12, 0.2, 0.26, 0.2, 0.12, 0.05], tmp = new Float32Array(nx * ny);
  for (let j = 0; j < ny; j++) for (let i = 0; i < nx; i++) {
    let s = 0; for (let q = -3; q <= 3; q++) { const ii = i + q; if (ii >= 0 && ii < nx) s += grid[j * nx + ii] * k[q + 3]; } tmp[j * nx + i] = s;
  }
  let mx = 0;
  for (let j = 0; j < ny; j++) for (let i = 0; i < nx; i++) {
    let s = 0; for (let q = -3; q <= 3; q++) { const jj = j + q; if (jj >= 0 && jj < ny) s += tmp[jj * nx + i] * k[q + 3]; } grid[j * nx + i] = s; if (s > mx) mx = s;
  }
  return { grid, mx };
}
function gridImage(nx, ny, paint) {
  const off = document.createElement("canvas");
  off.width = nx; off.height = ny;
  const octx = off.getContext("2d");
  const img = octx.createImageData(nx, ny);
  paint(img.data);
  octx.putImageData(img, 0, 0);
  return off;
}
function drawHeat(ctx, B, w, h, cloud) {
  if (!cloud || !cloud.length) return;
  const nx = 140, ny = Math.max(20, Math.round((nx * h) / w));
  const { grid, mx } = densityGrid(cloud, B, nx, ny);
  if (mx <= 0) return;
  const off = gridImage(nx, ny, (d) => {
    for (let p = 0; p < nx * ny; p++) {
      const t = Math.pow(grid[p] / mx, 0.6);
      if (t < 0.02) continue;
      const c = heatColor(t);
      d[p * 4] = c[0]; d[p * 4 + 1] = c[1]; d[p * 4 + 2] = c[2]; d[p * 4 + 3] = c[3];
    }
  });
  ctx.save();
  ctx.imageSmoothingEnabled = true;
  ctx.globalCompositeOperation = "screen";
  ctx.drawImage(off, 0, 0, w, h);
  ctx.restore();
}

/* Saved patterns are drawn as outlines: the smallest areas that hold 50 %,
   80 % and 95 % of that pattern's bullets (marching squares on the density). */
const CONTOUR_LEVELS = [[0.5, 2.4, 0.95, []], [0.8, 1.6, 0.8, [6, 3]], [0.95, 1.1, 0.6, [2, 3]]];
function massThresholds(grid, fracs) {
  const v = Array.from(grid).filter((x) => x > 0).sort((a, b) => b - a);
  const total = v.reduce((a, b) => a + b, 0);
  const out = [];
  let acc = 0, k = 0;
  for (const f of fracs) {
    while (k < v.length && acc < f * total) acc += v[k++];
    out.push(v[Math.max(0, k - 1)] || 0);
  }
  return out;
}
const MS_SEGS = { 1: [[3, 2]], 2: [[2, 1]], 3: [[3, 1]], 4: [[0, 1]], 5: [[3, 0], [2, 1]], 6: [[0, 2]], 7: [[3, 0]], 8: [[3, 0]], 9: [[0, 2]], 10: [[3, 2], [0, 1]], 11: [[0, 1]], 12: [[3, 1]], 13: [[2, 1]], 14: [[3, 2]] };
function contourPath(ctx, grid, nx, ny, level, w, h) {
  const cx = (i) => ((i + 0.5) / nx) * w, cy = (j) => ((j + 0.5) / ny) * h;
  const g = (i, j) => grid[j * nx + i];
  const lerp = (p, q) => (level - p) / (q - p || 1e-9);
  ctx.beginPath();
  for (let j = 0; j < ny - 1; j++) for (let i = 0; i < nx - 1; i++) {
    const a = g(i, j), b = g(i + 1, j), c = g(i + 1, j + 1), d = g(i, j + 1);
    const idx = (a >= level ? 8 : 0) | (b >= level ? 4 : 0) | (c >= level ? 2 : 0) | (d >= level ? 1 : 0);
    if (idx === 0 || idx === 15) continue;
    // edge points: 0 top, 1 right, 2 bottom, 3 left
    const E = [
      [cx(i) + lerp(a, b) * (cx(i + 1) - cx(i)), cy(j)],
      [cx(i + 1), cy(j) + lerp(b, c) * (cy(j + 1) - cy(j))],
      [cx(i) + lerp(d, c) * (cx(i + 1) - cx(i)), cy(j + 1)],
      [cx(i), cy(j) + lerp(a, d) * (cy(j + 1) - cy(j))],
    ];
    for (const [p, q] of MS_SEGS[idx]) { ctx.moveTo(E[p][0], E[p][1]); ctx.lineTo(E[q][0], E[q][1]); }
  }
}
function drawContours(ctx, B, w, h, cloud, color) {
  if (!cloud || !cloud.length) return;
  const nx = 120, ny = Math.max(20, Math.round((nx * h) / w));
  const { grid, mx } = densityGrid(cloud, B, nx, ny);
  if (mx <= 0) return;
  const th = massThresholds(grid, CONTOUR_LEVELS.map((l) => l[0]));
  ctx.save();
  ctx.strokeStyle = color; ctx.lineCap = "round";
  // soft fill of the core (50 %) area so overlapping patterns stay readable
  const rgb = [1, 3, 5].map((k) => parseInt(color.slice(k, k + 2), 16));
  const off = gridImage(nx, ny, (d) => {
    for (let p = 0; p < nx * ny; p++) if (grid[p] >= th[0]) { d[p * 4] = rgb[0]; d[p * 4 + 1] = rgb[1]; d[p * 4 + 2] = rgb[2]; d[p * 4 + 3] = 46; }
  });
  ctx.imageSmoothingEnabled = true;
  ctx.drawImage(off, 0, 0, w, h);
  CONTOUR_LEVELS.forEach(([, lw, alpha, dash], k) => {
    if (!(th[k] > 0)) return;
    ctx.globalAlpha = alpha; ctx.lineWidth = lw; ctx.setLineDash(dash);
    contourPath(ctx, grid, nx, ny, th[k], w, h);
    ctx.stroke();
  });
  ctx.restore();
}

function drawPattern(liveHits) {
  const cv = $("patternCanvas");
  if (!cv.offsetParent) return;
  const { ctx, w, h } = setupCanvas(cv);
  const B = patternBounds(w, h);
  const X = (x) => ((x - B.x0) / (B.x1 - B.x0)) * w;
  const Y = (y) => ((B.y1 - y) / (B.y1 - B.y0)) * h;
  const px = 1 / B.s;
  ctx.fillStyle = "#0a0c10"; ctx.fillRect(0, 0, w, h);
  const step = px > 60 ? 0.5 : px > 25 ? 1 : px > 10 ? 2 : px > 4 ? 5 : 10;
  ctx.strokeStyle = "rgba(255,255,255,0.045)"; ctx.lineWidth = 1;
  ctx.beginPath();
  for (let x = Math.ceil(B.x0 / step) * step; x <= B.x1; x += step) { ctx.moveTo(Math.round(X(x)) + 0.5, 0); ctx.lineTo(Math.round(X(x)) + 0.5, h); }
  for (let y = Math.ceil(B.y0 / step) * step; y <= B.y1; y += step) { ctx.moveTo(0, Math.round(Y(y)) + 0.5); ctx.lineTo(w, Math.round(Y(y)) + 0.5); }
  ctx.stroke();
  const cy = B.cy;
  for (const [name, hx, hy, hw, hh] of state.hitboxes) {
    const c = name === "Head" ? COLORS.head : name === "Torso" ? COLORS.torso : COLORS.limb;
    const rgb = [1, 3, 5].map((k) => parseInt(c.slice(k, k + 2), 16)).join(",");
    ctx.fillStyle = `rgba(${rgb},0.09)`; ctx.strokeStyle = `rgba(${rgb},0.6)`; ctx.lineWidth = 1;
    const rx = X(hx - hw), ry = Y(hy + cy + hh), rw = 2 * hw * px, rh = 2 * hh * px;
    ctx.fillRect(rx, ry, rw, rh); ctx.strokeRect(rx + 0.5, ry + 0.5, rw - 1, rh - 1);
  }
  const dump = state.lastDump;
  if (state.patternView !== "dots" && dump) drawHeat(ctx, B, w, h, dump.cloud);
  for (const sn of state.snapshots) {
    if (!sn.visible) continue;
    drawContours(ctx, B, w, h, sn.cloud, sn.color);
    ctx.strokeStyle = sn.color; ctx.lineWidth = 1.6; ctx.setLineDash([5, 3]); ctx.beginPath();
    sn.mean_path.forEach(([x, y], i) => (i ? ctx.lineTo(X(x), Y(y)) : ctx.moveTo(X(x), Y(y))));
    ctx.stroke(); ctx.setLineDash([]);
  }
  if (dump && dump.summary && dump.summary.mean_path && state.patternView !== "dots") {
    ctx.strokeStyle = "rgba(255,255,255,0.85)"; ctx.lineWidth = 1.4; ctx.setLineDash([4, 3]); ctx.beginPath();
    dump.summary.mean_path.forEach(([x, y], i) => (i ? ctx.lineTo(X(x), Y(y)) : ctx.moveTo(X(x), Y(y))));
    ctx.stroke(); ctx.setLineDash([]);
  }
  let src = null, parts = null, count = Infinity;
  if (liveHits) { src = liveHits.impacts; parts = liveHits.parts; count = liveHits.count; }
  else if (state.lastWatch && state.patternView !== "heat") { src = state.lastWatch.impacts[0]; parts = state.lastWatch.parts[0]; }
  else if (dump && state.patternView !== "heat" && !state.dotsCleared) { src = dump.impacts[0]; parts = dump.parts[0]; }
  const from = liveHits ? liveHits.from || 0 : 0;
  if (src) {
    const n = Math.min(src.length, count);
    ctx.strokeStyle = "rgba(230,236,244,0.16)"; ctx.lineWidth = 1; ctx.beginPath();
    let started = false;
    for (let i = from; i < n; i++) {
      const p = src[i][0];
      if (!p || !Number.isFinite(p[0])) continue;
      if (!started) { ctx.moveTo(X(p[0]), Y(p[1])); started = true; } else ctx.lineTo(X(p[0]), Y(p[1]));
    }
    ctx.stroke();
    const showNum = prefs.numbers && n <= 60 && px > 12;
    ctx.font = `600 9px ${FONT}`;
    for (let i = from; i < n; i++) for (let k = 0; k < src[i].length; k++) {
      const p = src[i][k];
      if (!p || !Number.isFinite(p[0])) continue;
      const part = parts[i][k];
      ctx.fillStyle = part >= 0 ? PART_COLORS[part] : COLORS.miss; ctx.strokeStyle = "rgba(0,0,0,0.85)"; ctx.lineWidth = 1;
      ctx.beginPath(); ctx.arc(X(p[0]), Y(p[1]), src[i].length > 1 ? 2.5 : 3.4, 0, Math.PI * 2); ctx.fill(); ctx.stroke();
      if (showNum && k === 0) { ctx.fillStyle = "rgba(230,236,244,0.85)"; ctx.fillText(String(i + 1), X(p[0]) + 5, Y(p[1]) - 4); }
    }
  }
  // aim point
  ctx.strokeStyle = "#fff"; ctx.lineWidth = 1.3;
  const ax = X(0), ay = Y(0);
  ctx.beginPath(); ctx.moveTo(ax - 9, ay); ctx.lineTo(ax - 3, ay); ctx.moveTo(ax + 3, ay); ctx.lineTo(ax + 9, ay);
  ctx.moveTo(ax, ay - 9); ctx.lineTo(ax, ay - 3); ctx.moveTo(ax, ay + 3); ctx.lineTo(ax, ay + 9); ctx.stroke();
  // scale bar (bottom left)
  const D = settings().distance;
  const studs = step * (step < 2 ? 2 : 1), bar = studs * px;
  ctx.strokeStyle = "rgba(230,236,244,0.8)"; ctx.lineWidth = 1;
  ctx.beginPath(); ctx.moveTo(10, h - 14); ctx.lineTo(10 + bar, h - 14); ctx.moveTo(10, h - 18); ctx.lineTo(10, h - 10); ctx.moveTo(10 + bar, h - 18); ctx.lineTo(10 + bar, h - 10); ctx.stroke();
  ctx.font = `500 11px ${FONT}`; ctx.fillStyle = "rgba(230,236,244,0.85)";
  ctx.fillText(`${studs} st · ${((Math.atan2(studs, D) * 180) / Math.PI).toFixed(2)}°`, 16 + bar, h - 10);
  // legend (top right, stacked)
  const legend = [["Head", COLORS.head], ["Torso", COLORS.torso], ["Limb", COLORS.limb], ["Miss", COLORS.miss]];
  ctx.font = `500 11px ${FONT}`; ctx.textAlign = "left";
  const lw = Math.max(...legend.map(([t]) => ctx.measureText(t).width)) + 16;
  legend.forEach(([t, c], i) => {
    const y = 20 + i * 15;
    ctx.fillStyle = c; ctx.beginPath(); ctx.arc(w - lw - 4, y - 4, 3.5, 0, Math.PI * 2); ctx.fill();
    ctx.fillStyle = "rgba(230,236,244,0.75)"; ctx.fillText(t, w - lw + 4, y);
  });
  if (state.snapshots.some((x) => x.visible)) {
    ctx.fillStyle = "rgba(230,236,244,0.55)"; ctx.font = `11px ${FONT}`;
    ctx.fillText("Saved: solid 50% · dashed 80% · dotted 95% of bullets", 10, 46);
  }
  if (!dump && !src) {
    ctx.textAlign = "center";
    ctx.fillStyle = "rgba(230,236,244,0.8)"; ctx.font = `600 13px ${FONT}`;
    ctx.fillText("No pattern yet", w / 2, h / 2 - 8);
    ctx.fillStyle = "rgba(230,236,244,0.5)"; ctx.font = `12px ${FONT}`;
    ctx.fillText("Press Simulate, or shoot on the range", w / 2, h / 2 + 12);
    ctx.textAlign = "left";
  }
}
function setZoom(z) {
  state.patternZoom = Math.min(16, Math.max(0.25, z));
  $("zoomVal").textContent = `${state.patternZoom.toFixed(state.patternZoom < 10 ? 1 : 0)}×`;
  drawPattern();
  if (!state.restoring) saveSoon();
}
function setFit(fit) {
  state.patternFit = fit;
  $("fitBtn").classList.toggle("on", fit === "all");
  drawPattern();
}

/* ------------------------------------------------------------------ saved patterns */
function saveSnapshot() {
  const d = state.lastDump;
  if (!d) { toast("Simulate first, then save the pattern."); return; }
  let cloud = d.cloud || [];
  if (cloud.length > 4000) { const stepN = cloud.length / 4000; cloud = Array.from({ length: 4000 }, (_, i) => cloud[Math.floor(i * stepN)]); }
  const used = new Set(state.snapshots.map((s) => s.color));
  const color = SNAP_COLORS.find((c) => !used.has(c)) || SNAP_COLORS[state.snapshots.length % SNAP_COLORS.length];
  const s = d.summary;
  state.snapshots.push({
    id: Date.now(), name: d.label || currentLabel(), color, visible: true, distance: d.distance,
    cloud: cloud.map(([x, y]) => [Math.round(x * 1000) / 1000, Math.round(y * 1000) / 1000]),
    mean_path: s.mean_path,
    summary: { aim_error: s.aim_error, hit_rate: s.hit_rate, head_rate: s.head_rate, torso_rate: s.torso_rate, limb_rate: s.limb_rate, kill_rate: s.kill_rate, ttk_mean: s.ttk_mean, ttk_median: s.ttk_median, stk_mean: s.stk_mean, avg_mag_damage: s.avg_mag_damage, final_climb: s.final_climb, random_radius: s.random_radius },
  });
  if (state.snapshots.length > 6) state.snapshots.shift();
  store(); renderSnapList(); drawPattern(); renderCompare();
}
function renderSnapList() {
  $("snapList").innerHTML = state.snapshots.map((s, i) => `<div class="snap ${s.visible ? "" : "off"}" data-id="${s.id}">
    <span class="sw" style="background:${s.color}"></span><span class="no">#${i + 1}</span><span class="nm" title="${esc(s.name)}">${esc(s.name)}</span>
    <button class="iconbtn" data-act="toggle" title="${s.visible ? "Hide" : "Show"}">${icon(s.visible ? "eye" : "eyeoff")}</button>
    <button class="iconbtn" data-act="del" title="Delete">${icon("x")}</button></div>`).join("");
}
function onSnapClick(e) {
  const b = e.target.closest("[data-act]");
  if (!b) return;
  const id = +b.closest(".snap").dataset.id;
  if (b.dataset.act === "del") state.snapshots = state.snapshots.filter((x) => x.id !== id);
  else { const s = state.snapshots.find((x) => x.id === id); s.visible = !s.visible; }
  store(); renderSnapList(); drawPattern(); renderCompare();
}
const COMPARE_ROWS = [
  ["Dist. from aim", "aim_error", (v) => `${fmt(v, 2)} st`, -1], ["On target", "hit_rate", (v) => pct(v), 1], ["Headshots", "head_rate", (v) => pct(v), 1], ["Kills / mag", "kill_rate", (v) => pct(v, 0), 1],
  ["Avg TTK", "ttk_mean", (v) => (v == null ? "–" : `${Math.round(v * 1000)} ms`), -1], ["Shots to kill", "stk_mean", (v) => fmt(v, 2), -1],
  ["Damage / mag", "avg_mag_damage", (v) => fmt(v, 0), 1], ["Climb", "final_climb", (v) => `${fmt(v, 2)} st`, 0], ["Spread", "random_radius", (v) => `${fmt(v, 2)} st`, -1],
];
function renderCompare() {
  const shown = state.snapshots.filter((s) => s.visible);
  const cur = state.lastDump && state.lastDump.summary;
  if (!shown.length || !cur) { $("compare").innerHTML = ""; return; }
  const head = `<tr><th></th><th>Now</th>${shown.map((s) => `<th style="color:${s.color}" title="${esc(s.name)}">#${state.snapshots.indexOf(s) + 1}</th>`).join("")}</tr>`;
  const body = COMPARE_ROWS.map(([label, key, f, dir]) => `<tr><td>${label}</td><td>${f(cur[key])}</td>${shown.map((s) => {
    const v = s.summary[key];
    let cls = "";
    if (dir && v != null && cur[key] != null && Math.abs(v - cur[key]) > 1e-9) cls = (v - cur[key]) * dir > 0 ? "better" : "worse";
    return `<td class="${cls}">${f(v)}</td>`;
  }).join("")}</tr>`).join("");
  $("compare").innerHTML = `<table class="cmp">${head}${body}</table><p class="hint">Green / red: the saved pattern is better / worse than now.</p>`;
}

/* ------------------------------------------------------------------ layout */
/* The dock and readout sit in the middle of the window, and stay there when a side panel
   is collapsed or brought back. Only where the window is too narrow for that do they go
   in the middle of the space between the two panels (whether those are open or not). */
function dockMid() {
  if (innerWidth <= 760) return innerWidth / 2;
  const w = (id) => { const el = $(id); const hid = el.classList.contains("hidden"); if (hid) el.classList.remove("hidden"); const r = el.offsetWidth + 12; if (hid) el.classList.add("hidden"); return r; };
  const l = w("leftPanel"), r = innerWidth - w("rightPanel"), half = $("dock").offsetWidth / 2 + 8;
  return innerWidth / 2 - half >= l && innerWidth / 2 + half <= r ? innerWidth / 2 : (l + r) / 2;
}
function layoutDock() {
  const mid = dockMid();
  $("dock").style.left = `${mid}px`;
  $("hud").style.left = `${mid}px`;
  fitReadout();
}
function collapse(id, hide) {
  $(id).classList.toggle("hidden", hide);
  document.querySelector(`[data-reopen="${id}"]`).classList.toggle("show", hide);
  layoutDock();
  if (!hide) setTimeout(() => { drawPattern(); drawDamageGraph(); drawPerShot(); }, 30);
  if (!state.restoring && state.catalog) saveSoon();
}

;
/* RecoilSim front-end — the Recoil tab (view / edit the gun's recoil, add or
   remove layers, export / import the game's text format) and the recoil
   designer (draw where the shots should land, get recoil the game can make). */
"use strict";

const RC_GROUPS = {
  CameraBody: { label: "Camera", hint: "Turns the view (and with it the gun and the bullets): the main climb you pull against.", axes: { x: "pitch (up / down)", y: "yaw (left / right)", z: "roll" } },
  Rotation: { label: "Rotational", hint: "Turns the gun in front of the camera: where the bullets go moves with it, usually a quick kick that settles fast.", axes: { x: "pitch (up / down)", y: "yaw (left / right)", z: "roll" } },
  Translation: { label: "Translational", hint: "Moves the gun in front of the camera (mostly the visible kick back). Barely changes where bullets land.", axes: { x: "sideways", y: "up / down", z: "back / forward" } },
  CameraHead: { label: "Head Camera", hint: "Shakes what you see only — the gun and the bullets follow the camera, not this, so it doesn't change where shots land.", axes: { x: "pitch", y: "yaw", z: "roll" } },
};
/* what the text window is being used for: the saved file's name, and what Apply does with the text */
const rcText = { name: "recoil", apply: null };
const rc = { stance: "aim", group: "CameraBody", base: {}, timer: null };

const clone = (o) => JSON.parse(JSON.stringify(o));
async function rcBase(weapon) {
  if (!rc.base[weapon]) rc.base[weapon] = (await api("/api/recoil", { weapon })).recoil;
  return rc.base[weapon];
}
function rcEdited(weapon) { return !!(state.recoilEdits || {})[weapon]; }
async function rcCurrent(weapon) { return state.recoilEdits[weapon] || await rcBase(weapon); }

/* ------------------------------------------------------------------ the tab */
async function renderRecoilTab() {
  const pane = document.querySelector('[data-pane="recoil"]');
  if (!pane || !state.weapon) return;
  $("rcGun").textContent = state.weaponInfo ? state.weaponInfo.displayname : state.weapon;
  $("rcState").textContent = rcEdited(state.weapon) ? "edited" : "game values";
  $("rcState").classList.toggle("edited", rcEdited(state.weapon));
  $("rcGroupHint").textContent = RC_GROUPS[rc.group].hint;
  let rec;
  try { rec = await rcCurrent(state.weapon); } catch (e) { $("rcTable").innerHTML = `<p class="error">${esc(e.message)}</p>`; return; }
  const g = rc.stance + rc.group, gr = rec[g] || {}, rv = rec[g + "Recovery"] || {};
  const num = (path, v, title) => `<input type="number" step="any" data-rc="${path}" value="${+(+v).toFixed(4)}" title="${title}">`;
  const axes = RC_GROUPS[rc.group].axes;
  let html = `<table class="rc-grid"><thead><tr><th></th><th title="How strongly the spring resists bouncing (1 = no overshoot)">Damping</th><th title="How fast the spring moves">Speed</th><th title="Average kick per shot">Mean</th><th title="Random part of the kick: each shot is mean ± variance">Variance</th><th></th></tr></thead><tbody>`;
  for (const ax of ["x", "y", "z"]) {
    const rows = gr[ax] || [];
    html += `<tr class="rc-ax"><td colspan="6"><b>${ax}</b> <span class="hint">${axes[ax]}</span><button class="link" data-rcadd="${g}|${ax}">+ layer</button></td></tr>`;
    rows.forEach((r, i) => {
      html += `<tr><td class="rc-n">${i + 1}</td><td>${num(`${g}|${ax}|${i}|0`, r[0], "Damping")}</td><td>${num(`${g}|${ax}|${i}|1`, r[1], "Speed")}</td><td>${num(`${g}|${ax}|${i}|2`, r[2], "Mean")}</td><td>${num(`${g}|${ax}|${i}|3`, r[3], "Variance")}</td><td><button class="iconbtn tiny" data-rcdel="${g}|${ax}|${i}" title="Remove this layer">×</button></td></tr>`;
    });
    if (!rows.length) html += `<tr><td></td><td colspan="5" class="hint">No layers</td></tr>`;
  }
  html += `</tbody></table><div class="rc-rec"><div class="minihead">Recovery <span class="hint">· the springs used once the gun stops firing (after the delay)</span></div><table class="rc-grid"><thead><tr><th></th><th>Damping</th><th>Speed</th><th colspan="2"></th><th></th></tr></thead><tbody>`;
  for (const ax of ["x", "y", "z"]) {
    const a = rv[ax] || { layers: [], delay: 0 };
    html += `<tr class="rc-ax"><td colspan="6"><b>${ax}</b> <span class="hint">${axes[ax]}</span> <label class="rc-delay">delay ${num(`${g}Recovery|${ax}|delay`, a.delay, "Seconds after the last shot before recovery starts")}s</label><button class="link" data-rcadd="${g}Recovery|${ax}">+ layer</button></td></tr>`;
    a.layers.forEach((r, i) => {
      html += `<tr><td class="rc-n">${i + 1}</td><td>${num(`${g}Recovery|${ax}|${i}|0`, r[0], "Damping")}</td><td>${num(`${g}Recovery|${ax}|${i}|1`, r[1], "Speed")}</td><td colspan="2"></td><td><button class="iconbtn tiny" data-rcdel="${g}Recovery|${ax}|${i}" title="Remove this layer">×</button></td></tr>`;
    });
  }
  html += `</tbody></table></div>`;
  $("rcTable").innerHTML = html;
}
async function rcEdit(fn) {
  const w = state.weapon;
  const rec = clone(await rcCurrent(w));
  fn(rec);
  // back to exactly the game's values: no longer "edited"
  if (stableJSON(rec) === stableJSON(await rcBase(w))) delete state.recoilEdits[w];
  else state.recoilEdits[w] = rec;
  store();
  clearTimeout(rc.timer);
  rc.timer = setTimeout(() => onLoadoutChanged(), 350);
}
function wireRecoilTab() {
  rc.setStance = seg("rcStance", (v) => { rc.stance = v; renderRecoilTab(); });
  rc.setGroup = seg("rcGroup", (v) => { rc.group = v; renderRecoilTab(); });
  $("rcTable").addEventListener("change", (e) => {
    const inp = e.target.closest("[data-rc]");
    if (!inp) return;
    const [g, ax, i, j] = inp.dataset.rc.split("|");
    const v = Number(inp.value);
    if (!Number.isFinite(v)) { renderRecoilTab(); return; }
    rcEdit((rec) => {
      if (i === "delay") rec[g][ax].delay = v;
      else if (g.endsWith("Recovery")) rec[g][ax].layers[+i][+j] = v;
      else rec[g][ax][+i][+j] = v;
    }).then(renderRecoilTab);
  });
  $("rcTable").addEventListener("click", (e) => {
    const add = e.target.closest("[data-rcadd]"), del = e.target.closest("[data-rcdel]");
    if (add) {
      const [g, ax] = add.dataset.rcadd.split("|");
      rcEdit((rec) => {
        if (g.endsWith("Recovery")) { const L = rec[g][ax].layers; L.push(L.length ? [...L[L.length - 1]] : [1, 10]); }
        else { const L = rec[g][ax]; L.push(L.length ? [L[L.length - 1][0], L[L.length - 1][1], 0, 0] : [1, 20, 0, 0]); }
      }).then(renderRecoilTab);
    } else if (del) {
      const [g, ax, i] = del.dataset.rcdel.split("|");
      rcEdit((rec) => { (g.endsWith("Recovery") ? rec[g][ax].layers : rec[g][ax]).splice(+i, 1); }).then(renderRecoilTab);
    }
  });
  $("rcReset").addEventListener("click", () => {
    if (!rcEdited(state.weapon)) { toast("This gun already uses the game's recoil."); return; }
    delete state.recoilEdits[state.weapon]; store(); onLoadoutChanged(); renderRecoilTab(); toast("Recoil reset to the game's values.");
  });
  $("rcBlank").addEventListener("click", () => {
    // every table down to one layer of zeros (aimed and hip, recovery delays 0)
    rcEdit((rec) => {
      for (const g of Object.keys(rec)) {
        for (const ax of ["x", "y", "z"]) {
          if (g.endsWith("Recovery")) rec[g][ax] = { layers: [[0, 0]], delay: 0 };
          else rec[g][ax] = [[0, 0, 0, 0]];
        }
      }
    }).then(() => { renderRecoilTab(); toast("Recoil blanked: every value 0, one layer each. Reset brings the game's back."); });
  });
  $("rcExport").addEventListener("click", rcOpenExport);
  $("rcImport").addEventListener("click", rcOpenImport);
  $("rcTextClose").addEventListener("click", () => closeModal("rcTextModal"));
  $("rcTextModal").addEventListener("mousedown", (e) => { if (e.target === $("rcTextModal")) closeModal("rcTextModal"); });
  $("rcTextCopy").addEventListener("click", async () => {
    try { await navigator.clipboard.writeText($("rcText").value); toast("Copied."); } catch (e) { $("rcText").select(); document.execCommand("copy"); toast("Copied."); }
  });
  $("rcTextSave").addEventListener("click", () => {
    const blob = new Blob([$("rcText").value], { type: "text/plain" });
    const a = document.createElement("a");
    a.href = URL.createObjectURL(blob);
    a.download = `${(state.weaponInfo && state.weaponInfo.displayname) || state.weapon} ${rcText.name}.lua`;
    document.body.appendChild(a); a.click(); a.remove();
  });
  $("rcTextApply").addEventListener("click", async () => {
    $("rcTextErr").textContent = "";
    try { await rcText.apply($("rcText").value); } catch (e) { $("rcTextErr").textContent = e.message; }
  });
  wireDesigner();
}
async function rcImportText(text) {
  const { recoil } = await api("/api/recoil/parse", { text });
  await rcEdit((rec) => { for (const k of Object.keys(recoil)) rec[k] = recoil[k]; });
  closeModal("rcTextModal"); renderRecoilTab(); toast("Recoil imported.");
}
async function rcOpenExport() {
  rcText.name = "recoil";
  const rec = await rcCurrent(state.weapon);
  const { text } = await api("/api/recoil/lua", { recoil: rec });
  $("rcTextTitle").textContent = `${(state.weaponInfo && state.weaponInfo.displayname) || state.weapon} recoil`;
  $("rcTextHint").textContent = "The game's own recoil format (the weapon editor's recoil export): paste it into the editor or a weapon module. Argument order: damping, speed, mean, variance.";
  $("rcText").value = text; $("rcText").readOnly = true; $("rcTextErr").textContent = "";
  $("rcTextApply").hidden = true; $("rcTextCopy").hidden = false; $("rcTextSave").hidden = false;
  openModal("rcTextModal");
}
function rcOpenImport() {
  rcText.name = "recoil"; rcText.apply = rcImportText;
  $("rcTextTitle").textContent = `Import recoil for ${(state.weaponInfo && state.weaponInfo.displayname) || state.weapon}`;
  $("rcTextHint").textContent = 'Paste recoil in the game\'s format (gunData.recoil["aimRotation"] = { ... } and so on, all 8 tables and their Recovery tables).';
  $("rcText").value = ""; $("rcText").readOnly = false; $("rcTextErr").textContent = "";
  $("rcTextApply").hidden = false; $("rcTextCopy").hidden = true; $("rcTextSave").hidden = true;
  openModal("rcTextModal");
  $("rcText").focus();
}


;
/* RecoilSim front-end — the recoil designer.

   The design is a full recoil table (rd.recoil: camera, gun kick, view shake,
   each with its recovery springs) plus a pattern: one target per shot of the
   magazine — where it should land, how much that counts, and how widely it may
   spread (a ring). "Combine Recoil" fits the camera's pitch / yaw layers to the
   pattern (the engine's recoil_fit.rs); the Gun & view tab edits the other
   parts directly. Whatever the working table does is always shown: where each
   shot lands (orange), its spread, and the motion over time. */
"use strict";

const RD_W = { free: 0, soft: 0.35, normal: 1, strong: 4, lock: 25 };
const RD_PARTS = [
  { g: "Rotation", label: "Rotational", hint: "Turns the gun in front of the camera. Bullets follow it, so it changes the pattern too (Combine Recoil works around it).", axes: { x: "pitch (up / down)", y: "yaw (left / right)", z: "roll" } },
  { g: "Translation", label: "Translational", hint: "Moves the gun in front of the camera — mostly the visible kick back. Barely moves the bullets.", axes: { x: "sideways", y: "up / down", z: "back / forward" } },
  { g: "CameraHead", label: "Head Camera", hint: "Shakes what you see only; the bullets don't follow it.", axes: { x: "pitch", y: "yaw", z: "roll" } },
  { g: "CameraBody", label: "Camera roll", hint: "Tilts the view on each shot (the camera's pitch and yaw are on the Camera tab).", axes: { z: "roll" } },
];
/* simple starting points for a part: [axis] -> rows [damping, speed, kick, variance] */
const RD_PRESETS = {
  none: { label: "None", rows: {} },
  light: { label: "Light", k: 1 },
  medium: { label: "Medium", k: 2 },
  heavy: { label: "Heavy", k: 3.5, slow: 0.85 },
  snappy: { label: "Snappy", k: 1.6, fast: 1.6, damp: 0.95 },
  bouncy: { label: "Bouncy", k: 1.6, damp: 0.35 },
};
const RD_PRESET_BASE = {
  Rotation: { x: [0.8, 25, 0.4, 0.1], y: [0.7, 24, 0, 0.15], z: [0.6, 40, 0, 0.2] },
  Translation: { x: [0.85, 20, 0, 0.1], y: [0.85, 22, -0.2, 0.1], z: [1.0, 20, 3, 0.3] },
  CameraHead: { x: [0.65, 19, 0.3, 0.05], y: [0.65, 26, 0, 0.15], z: [0.65, 18, 0, 0.1] },
  CameraBody: { z: [0.45, 60, 0, 0.4] },
};
const rd = {
  weapon: null, stance: "aim", tool: "line", after: "settle", n: 30, cover: 30,
  ctrl: [], manual: {}, weight: {}, ring: {}, sel: -1,
  recoil: null, source: "this:edited", tags: { x: [], y: [] },
  live: null, fitInfo: null, partsChanged: false, scatter: null, busy: false, liveSeq: 0,
  feel: "game", layers: "auto", variance: 0.3, smooth: 0.3, snap: 0.6, snapOn: true, recD: 0.85, recS: 15, delay: 0.1, punch: 0, shake: 0,
  view: { cx: 0, cy: 3, scale: 30 }, drag: null, undo: [], redo: [],
  moShow: { camP: true, camY: true, gunP: true, view: false },
};
const rdG = (part) => rd.stance + part;          // e.g. "aimRotation"
const rdCam = () => rdG("CameraBody");

/* ------------------------------------------------------------------ pattern model */
const rdSnap = () => JSON.stringify({ ctrl: rd.ctrl, manual: rd.manual, weight: rd.weight, ring: rd.ring, cover: rd.cover, after: rd.after, n: rd.n,
  recoil: rd.recoil, tags: rd.tags, fitInfo: rd.fitInfo, hideLive: !!rd.hideLive });
function rdPush() { rd.undo.push(rdSnap()); if (rd.undo.length > 200) rd.undo.shift(); rd.redo = []; }
function rdRestore(json) {
  const o = JSON.parse(json);
  const recoilChanged = o.recoil && JSON.stringify(o.recoil) !== JSON.stringify(rd.recoil);
  Object.assign(rd, { ctrl: o.ctrl, manual: o.manual, weight: o.weight, ring: o.ring || {}, cover: o.cover, after: o.after, n: o.n });
  if (o.recoil) { rd.recoil = o.recoil; rd.tags = o.tags || { x: [], y: [] }; rd.fitInfo = o.fitInfo || null; rd.hideLive = !!o.hideLive; }
  $("rdShots").value = rd.n; $("rdCover").value = rd.cover; rd.setAfter(rd.after);
  if (recoilChanged) { rd.scatter = null; rdRenderLayers(); if (rd.tab === "parts") rdRenderParts(); rdLive(); }
  rdChanged(); rdDrawMotion();
  if (o.recoil) { rd.fitInfo = o.fitInfo ? JSON.parse(JSON.stringify(o.fitInfo)) : null; if (rd.fitInfo) rd.fitInfo.stale = !!(JSON.parse(json).fitInfo || {}).stale; rdShowResult(); }  // undo brings back whether it was up to date
}
const rdFirst = () => (rd.live && rd.live.path[0]) || [0, 0];
/* what the recoil does (orange path, spread, landing dots, motion) — hidden after
   Clear until you combine, reset, change the recoil or copy a pattern */
const rdShown = () => (rd.hideLive ? null : rd.live);
/* the drawn line; its first point is always shot 1, which fires before any recoil */
const rdCtrl = () => (rd.ctrl.length ? [rdFirst(), ...rd.ctrl.slice(1)] : []);
function rdAlongLine(count) {
  const P = rdCtrl();
  if (P.length < 2 || count < 1) return [];
  const seg = [], cum = [0];
  for (let i = 1; i < P.length; i++) { const d = Math.hypot(P[i][0] - P[i - 1][0], P[i][1] - P[i - 1][1]); seg.push(d); cum.push(cum[i - 1] + d); }
  const total = cum[cum.length - 1] || 1, out = [];
  for (let k = 0; k < count; k++) {
    const t = count === 1 ? 0 : (k / (count - 1)) * total;
    let i = 1;
    while (i < cum.length - 1 && cum[i] < t) i++;
    const f = seg[i - 1] ? (t - cum[i - 1]) / seg[i - 1] : 0;
    out.push([P[i - 1][0] + (P[i][0] - P[i - 1][0]) * f, P[i - 1][1] + (P[i][1] - P[i - 1][1]) * f]);
  }
  return out;
}
/* every shot: {x, y, src: "first" | "manual" | "line" | "after" | "free", w} */
function rdShotsList() {
  const n = rd.n, cover = Math.min(rd.cover, n), line = rdAlongLine(cover), out = [];
  // the shots you gave a place: from the line or placed / moved yourself
  const own = (i) => (i === 0 ? rdFirst() : rd.manual[i] ? rd.manual[i] : i < line.length ? line[i] : null);
  // "after the line" starts after the last of them (line or placed shots alike),
  // in the direction of the last few
  let lastI = -1;
  for (let i = n - 1; i >= 1; i--) if (own(i)) { lastI = i; break; }
  const last = lastI >= 1 ? own(lastI) : null;
  let step = null;
  if (last) {
    let j = lastI - 1, steps = 0;
    while (j >= 0 && !own(j)) j--;
    if (j >= 0) { const a = own(j); steps = lastI - j; step = [(last[0] - a[0]) / steps, (last[1] - a[1]) / steps]; }
  }
  for (let i = 0; i < n; i++) {
    let s;
    if (i === 0) { const f = rdFirst(); out.push({ x: f[0], y: f[1], src: "first", w: 0 }); continue; }
    if (rd.manual[i]) s = { x: rd.manual[i][0], y: rd.manual[i][1], src: "manual", w: RD_W.normal };
    else if (i < line.length) s = { x: line[i][0], y: line[i][1], src: "line", w: RD_W.normal };
    else if (last && i > lastI && rd.after === "settle") s = { x: last[0], y: last[1], src: "after", w: RD_W.soft };
    else if (last && i > lastI && rd.after === "trend" && step) {
      const j = i - lastI, f = (1 - Math.pow(0.85, j)) / (1 - 0.85);
      s = { x: last[0] + step[0] * f, y: last[1] + step[1] * f, src: "after", w: RD_W.soft };
    } else s = { x: null, y: null, src: "free", w: 0 };
    if (rd.weight[i] != null) s.w = RD_W[rd.weight[i]];
    if (s.x == null) s.w = 0;
    out.push(s);
  }
  return out;
}
function rdWeightName(i, sh) { return rd.weight[i] || (sh.src === "free" ? "free" : sh.src === "after" ? "soft" : "normal"); }
/* spread rings: set on some shots, the ones between follow smoothly; [±x, ±y] studs (~2 sigma) */
function rdRingKeys() { return Object.keys(rd.ring).map(Number).filter((i) => i > 0 && i < rd.n).sort((a, b) => a - b); }
function rdRingAt(i) {
  // a ring belongs to its own shot only (shots without one use Randomness)
  return i >= 1 && rd.ring[i] ? { r: rd.ring[i], key: true } : null;
}

/* ------------------------------------------------------------------ working recoil */
function rdRows(ax) {
  // the camera's pitch ("x") / yaw ("y") layers as [d, s, kick, var, rec d, rec s]
  const g = rdCam(), rows = rd.recoil[g][ax] || [], rl = (rd.recoil[g + "Recovery"][ax] || {}).layers || [];
  return rows.map((r, i) => [...r, ...(rl[i] || [r[0], r[1]])]);
}
function rdSetRows(ax, rows) {
  const g = rdCam();
  rd.recoil[g][ax] = rows.map((r) => r.slice(0, 4));
  rd.recoil[g + "Recovery"][ax] = { layers: rows.map((r) => [r[4], r[5]]), delay: (rd.recoil[g + "Recovery"][ax] || {}).delay ?? rd.delay };
}
function rdSyncTags() {
  for (const ax of ["x", "y"]) {
    const n = (rd.recoil[rdCam()][ax] || []).length;
    rd.tags[ax] = Array.from({ length: n }, (_, i) => rd.tags[ax][i] || "fit");
  }
}
function rdSimReq(extra) {
  const s = settings();
  return { weapon: rd.weapon, aiming: rd.stance === "aim", distance: +$("rdDist").value || 50, shots: rd.n, fps: s.fps,
    firemode_index: s.firemode_index, controller: s.controller, trigger_rpm: s.trigger_rpm, ...extra };
}
/* what the working recoil does: path, spread, motion (debounced; the latest request wins) */
let rdLiveTimer = null;
function rdLive(now) {
  clearTimeout(rdLiveTimer);
  const go = async () => {
    const seq = ++rd.liveSeq;
    try {
      const r = await api("/api/recoil/path", rdSimReq({ recoil: rd.recoil, sigma: true, track: true, runs: $("rdSpread").checked ? 150 : 0 }));
      if (seq !== rd.liveSeq) return;
      rd.live = { path: r.path, sigma: r.sigma, track: r.track, settle: r.settle, times: r.times };
      rd.scatter = rd.hideLive ? null : r.scatter || null;
      rdAfterLive();
    } catch (e) { if (seq === rd.liveSeq) $("rdResult").innerHTML = `<p class="error">${esc(e.message)}</p>`; }
  };
  if (now) return go();
  rdLiveTimer = setTimeout(go, 140);
}
function rdAfterLive() {
  rdShowResult(); rdRenderShot(); rdDrawMotion(); rdDraw();
}

/* ------------------------------------------------------------------ drawing */
function rdToScreen(x, y, cv) { const v = rd.view; return [cv.width / 2 + (x - v.cx) * v.scale, cv.height / 2 - (y - v.cy) * v.scale]; }
function rdToWorld(sx, sy, cv) { const v = rd.view; return [(sx - cv.width / 2) / v.scale + v.cx, -(sy - cv.height / 2) / v.scale + v.cy]; }
function rdSizeCanvas(cv) {
  const dpr = devicePixelRatio || 1, r = cv.getBoundingClientRect();
  if (cv.width !== Math.round(r.width * dpr) || cv.height !== Math.round(r.height * dpr)) { cv.width = Math.round(r.width * dpr); cv.height = Math.round(r.height * dpr); }
  return dpr;
}
function rdDraw() {
  const cv = $("rdCanvas");
  if (!cv || $("rdModal").classList.contains("hidden")) return;
  const dpr = rdSizeCanvas(cv), c = cv.getContext("2d"), s = rd.view.scale;
  c.setTransform(1, 0, 0, 1, 0, 0);
  c.fillStyle = "#11141a"; c.fillRect(0, 0, cv.width, cv.height);
  // grid: every stud (every 5 brighter); coarser when zoomed out
  const [x0, y1] = rdToWorld(0, 0, cv), [x1, y0] = rdToWorld(cv.width, cv.height, cv);
  const step = s < 6 ? 5 : s > 120 ? 0.25 : 1;
  c.lineWidth = 1;
  for (let gx = Math.ceil(x0 / step) * step; gx <= x1; gx += step) { const [sx] = rdToScreen(gx, 0, cv); c.strokeStyle = Math.abs(gx % 5) < 1e-9 ? "rgba(255,255,255,.1)" : "rgba(255,255,255,.035)"; c.beginPath(); c.moveTo(sx, 0); c.lineTo(sx, cv.height); c.stroke(); }
  for (let gy = Math.ceil(y0 / step) * step; gy <= y1; gy += step) { const [, sy] = rdToScreen(0, gy, cv); c.strokeStyle = Math.abs(gy % 5) < 1e-9 ? "rgba(255,255,255,.1)" : "rgba(255,255,255,.035)"; c.beginPath(); c.moveTo(0, sy); c.lineTo(cv.width, sy); c.stroke(); }
  const col = { Head: "rgba(255,92,122,.3)", Torso: "rgba(255,178,36,.24)" };
  for (const [name, hx, hy, hw, hh] of state.hitboxes || []) {
    const [a, b] = rdToScreen(hx - hw, hy + hh, cv);
    c.fillStyle = col[name] || "rgba(76,195,255,.18)"; c.fillRect(a, b, hw * 2 * s, hh * 2 * s);
    c.strokeStyle = "rgba(255,255,255,.16)"; c.strokeRect(a, b, hw * 2 * s, hh * 2 * s);
  }
  const [ax, ay] = rdToScreen(0, 0, cv);
  c.strokeStyle = "#fff"; c.lineWidth = 1.5 * dpr;
  c.beginPath(); c.moveTo(ax - 7 * dpr, ay); c.lineTo(ax + 7 * dpr, ay); c.moveTo(ax, ay - 7 * dpr); c.lineTo(ax, ay + 7 * dpr); c.stroke();
  const P = (p) => rdToScreen(p[0], p[1], cv);
  const poly = (pts, color, w, dash) => {
    const q = pts.filter(Boolean);
    if (q.length < 2) return;
    c.strokeStyle = color; c.lineWidth = w * dpr; c.setLineDash(dash ? dash.map((d) => d * dpr) : []);
    c.beginPath(); q.forEach((p, i) => { const [x, y] = P(p); i ? c.lineTo(x, y) : c.moveTo(x, y); }); c.stroke(); c.setLineDash([]);
  };
  const ellipse = (p, rx, ry, color, w, dash, fill) => {
    const [x, y] = P(p);
    c.beginPath(); c.ellipse(x, y, Math.max(1, rx * s), Math.max(1, ry * s), 0, 0, 7);
    if (fill) { c.fillStyle = fill; c.fill(); }
    c.strokeStyle = color; c.lineWidth = w * dpr; c.setLineDash(dash ? dash.map((d) => d * dpr) : []); c.stroke(); c.setLineDash([]);
  };
  if (rd.scatter) {
    c.fillStyle = "rgba(255,178,36,.16)";
    for (const mag of rd.scatter) for (const p of mag) { if (Math.abs(p[0]) > 1e5) continue; const [x, y] = P(p); c.fillRect(x - dpr, y - dpr, 2 * dpr, 2 * dpr); }
  }
  const shown = rdShown(), shots = rdShotsList(), live = shown && shown.path, rings = $("rdRings").checked;
  // what the recoil does now: spread (about 19 in 20 land inside) and path
  // orange: what the recoil being designed does now (the gun's own until you combine)
  if (live && rings && shown.sigma) live.forEach((p, i) => { const sg = shown.sigma[i]; if (sg && i > 0 && (sg[0] > 0.01 || sg[1] > 0.01)) ellipse(p, 2 * sg[0], 2 * sg[1], "rgba(255,178,36,.28)", 1); });
  // the targets: a line through them in order, their rings
  poly(shots.map((sh) => (sh.x == null ? null : [sh.x, sh.y])), "rgba(76,195,255,.35)", 1.2);
  if (rd.tool === "line") {
    poly(rdCtrl(), "rgba(76,195,255,.7)", 1.6, [5, 4]);
    rdCtrl().forEach((p, i) => { if (!i) return; const [x, y] = P(p); c.fillStyle = "#0b0d11"; c.strokeStyle = "#4cc3ff"; c.lineWidth = 2 * dpr; c.beginPath(); c.rect(x - 4.5 * dpr, y - 4.5 * dpr, 9 * dpr, 9 * dpr); c.fill(); c.stroke(); });
  }
  if (rings) shots.forEach((sh, i) => {
    if (sh.x == null) return;
    const rg = rdRingAt(i);
    if (rg) ellipse([sh.x, sh.y], rg.r[0], rg.r[1], rg.key ? "rgba(76,195,255,.75)" : "rgba(76,195,255,.3)", rg.key ? 1.4 : 1, rg.key ? null : [3, 3], rg.key ? "rgba(76,195,255,.05)" : null);
  });
  if (live) {
    c.strokeStyle = "rgba(255,107,107,.55)"; c.lineWidth = 1 * dpr;
    shots.forEach((sh, i) => { if (sh.x == null || !live[i] || i === 0) return; const [a, b] = P([sh.x, sh.y]), [x, y] = P(live[i]); c.beginPath(); c.moveTo(a, b); c.lineTo(x, y); c.stroke(); });
    poly(live, "#ffb224", 2);
  }
  const every = s > 40 ? 1 : s > 18 ? 5 : 10;
  shots.forEach((sh, i) => {
    const sel = i === rd.sel;
    if (live && live[i]) { const [x, y] = P(live[i]); c.fillStyle = sel ? "#ffd27a" : "#ffb224"; c.beginPath(); c.arc(x, y, (sel ? 4.5 : 3) * dpr, 0, 7); c.fill(); }
    if (sh.x == null) return;
    const [x, y] = P([sh.x, sh.y]);
    const rr = (sh.src === "manual" ? 5 : 4) * dpr;
    c.lineWidth = 1.6 * dpr;
    c.strokeStyle = sh.src === "after" ? "rgba(169,177,189,.7)" : sh.src === "first" ? "#fff" : "#4cc3ff";
    c.fillStyle = sh.src === "manual" ? "#4cc3ff" : sh.src === "first" ? "#fff" : "#0b0d11";
    c.beginPath(); c.arc(x, y, rr, 0, 7); c.fill(); c.stroke();
    if (rd.weight[i] === "lock" || rd.weight[i] === "strong") { c.beginPath(); c.arc(x, y, rr + 3 * dpr, 0, 7); c.stroke(); }
    if (sel) {
      c.strokeStyle = "#fff"; c.lineWidth = 2 * dpr; c.beginPath(); c.arc(x, y, rr + 5 * dpr, 0, 7); c.stroke();
      // ring handles: drag to resize the spread ring
      if (rings && i > 0 && rd.tool === "move") for (const h of rdRingHandles(i)) { const [hx, hy] = P(h.p); c.fillStyle = "#4cc3ff"; c.fillRect(hx - 3.5 * dpr, hy - 3.5 * dpr, 7 * dpr, 7 * dpr); }
    }
    if ((i + 1) % every === 0 || i === 0 || sel) { c.fillStyle = "rgba(238,241,245,.85)"; c.font = `${10 * dpr}px ${FONT}`; c.textAlign = "left"; c.textBaseline = "bottom"; c.fillText(String(i + 1), x + rr + 2 * dpr, y - 2 * dpr); }
  });
  c.fillStyle = "rgba(255,255,255,.6)"; c.font = `${11 * dpr}px ${FONT}`; c.textAlign = "left"; c.textBaseline = "alphabetic";
  const unit = s < 6 ? 5 : 1;
  c.fillRect(12 * dpr, cv.height - 14 * dpr, s * unit, 2 * dpr);
  c.fillText(`${unit} st at ${+$("rdDist").value || 50} st`, 12 * dpr, cv.height - 20 * dpr);
}
function rdRingHandles(i) {
  const sh = rdShotsList()[i];
  if (!sh || sh.x == null) return [];
  const rg = rdRingAt(i), r = rg ? rg.r : [0.3, 0.3];
  return [{ p: [sh.x + r[0], sh.y], axis: 0 }, { p: [sh.x, sh.y + r[1]], axis: 1 }];
}
/* the motion over time: camera, gun and view angles (degrees) */
const RD_MO = [
  { k: "camP", i: 1, label: "Camera ↕", color: "#ffb224" },
  { k: "camY", i: 2, label: "Camera ↔", color: "#ff7a45", dash: [4, 3] },
  { k: "gunP", i: 3, label: "Gun ↕", color: "#4cc3ff" },
  { k: "view", i: 6, label: "View shake ↕", color: "#b48cff" },
];
function rdDrawMotion() {
  const cv = $("rdMotion");
  if (!cv || $("rdModal").classList.contains("hidden")) return;
  const dpr = rdSizeCanvas(cv), c = cv.getContext("2d"), W = cv.width, H = cv.height;
  c.setTransform(1, 0, 0, 1, 0, 0);
  c.fillStyle = "#0e1116"; c.fillRect(0, 0, W, H);
  $("rdLegend").innerHTML = RD_MO.map((m) => `<button class="rd-chip${rd.moShow[m.k] ? " on" : ""}" data-mo="${m.k}" style="--c:${m.color}">${m.label}</button>`).join("");
  const tr = rdShown() && rd.live.track;
  const st = $("rdSettle");
  if (!tr || !tr.length) { st.textContent = ""; return; }
  const t0 = tr[0][0], t1 = tr[tr.length - 1][0], last = rd.live.times && rd.live.times.length ? rd.live.times[rd.live.times.length - 1] : 0;
  const shown = RD_MO.filter((m) => rd.moShow[m.k]);
  let lo = 0, hi = 0;
  for (const row of tr) for (const m of shown) { lo = Math.min(lo, row[m.i]); hi = Math.max(hi, row[m.i]); }
  const pad = (hi - lo) * 0.1 || 0.5; lo -= pad; hi += pad;
  const L = 34 * dpr, R = 8 * dpr, T = 6 * dpr, B = 16 * dpr;
  const X = (t) => L + ((t - t0) / Math.max(t1 - t0, 1e-6)) * (W - L - R), Y = (v) => T + (1 - (v - lo) / (hi - lo)) * (H - T - B);
  // after the last shot
  c.fillStyle = "rgba(255,255,255,.035)"; c.fillRect(X(last), T, W - R - X(last), H - T - B);
  c.strokeStyle = "rgba(255,255,255,.12)"; c.lineWidth = dpr; c.beginPath(); c.moveTo(L, Y(0)); c.lineTo(W - R, Y(0)); c.stroke();
  c.fillStyle = "rgba(255,255,255,.45)"; c.font = `${10 * dpr}px ${FONT}`; c.textAlign = "right"; c.textBaseline = "middle";
  c.fillText(`${hi.toFixed(1)}°`, L - 4 * dpr, Y(hi)); c.fillText(`${lo.toFixed(1)}°`, L - 4 * dpr, Y(lo)); c.fillText("0", L - 4 * dpr, Y(0));
  c.textAlign = "center"; c.textBaseline = "top";
  for (let t = Math.ceil(t0); t <= t1; t += 1) c.fillText(`${t}s`, X(t), H - B + 3 * dpr);
  c.textAlign = "left"; c.fillText("last shot", X(last) + 4 * dpr, T);
  for (const m of shown) {
    c.strokeStyle = m.color; c.lineWidth = 1.5 * dpr; c.setLineDash(m.dash ? m.dash.map((d) => d * dpr) : []);
    c.beginPath(); tr.forEach((row, j) => { const x = X(row[0]), y = Y(row[m.i]); j ? c.lineTo(x, y) : c.moveTo(x, y); }); c.stroke(); c.setLineDash([]);
  }
  const sv = rd.live.settle;
  st.innerHTML = sv == null ? `<span class="warn">The view is still off centre 3 s after the last shot</span>` : `Back at the centre <b>${sv.toFixed(2)} s</b> after the last shot`;
}
function rdFitView() {
  const pts = [...rd.ctrl, ...rdShotsList().filter((p) => p.x != null).map((p) => [p.x, p.y]), ...((rd.live && rd.live.path) || []), [-2.5, -3.5], [2.5, 2.5]];
  const xs = pts.map((p) => p[0]), ys = pts.map((p) => p[1]);
  const cv = $("rdCanvas"), dpr = devicePixelRatio || 1, r = cv.getBoundingClientRect();
  const w = Math.max(...xs) - Math.min(...xs) + 2, h = Math.max(...ys) - Math.min(...ys) + 2;
  rd.view = { cx: (Math.max(...xs) + Math.min(...xs)) / 2, cy: (Math.max(...ys) + Math.min(...ys)) / 2, scale: Math.max(2, Math.min((r.width * dpr) / w, (r.height * dpr) / h)) };
  rdDraw();
}

/* ------------------------------------------------------------------ panels */
const RD_HELP = {
  line: "The line starts at shot 1 (it fires before any recoil) · click to add points along the path · drag a square to move it · right-click a square to delete it · wheel: zoom · right / middle drag: pan",
  place: "Each click puts the next shot (2, 3, 4… — shot 1 always lands where you aim) · right-click a shot to free it · wheel: zoom · right / middle drag: pan",
  move: "Click a shot to select it, drag to move it · drag the small squares to size its spread ring (Shift+wheel too) · arrows nudge it (Shift: more) · [ and ]: previous / next shot · Delete: free it",
};
/* the pattern changed: the last fit no longer matches it */
function rdChanged() {
  if (rd.fitInfo) rd.fitInfo.stale = true;
  rdShowResult(); rdRenderShot(); rdRingInfo(); rdDraw();
}
function rdRingInfo() {
  const keys = rdRingKeys();
  $("rdRingInfo").textContent = keys.length ? `${keys.length} shot${keys.length === 1 ? "" : "s"} with a ring; shots without one spread by Randomness (Camera tab).` : "No rings: Randomness on the Camera tab decides the spread.";
}
function rdRenderShot() {
  const box = $("rdShotBox"), i = rd.sel, shots = rdShotsList();
  if (i < 0 || i >= shots.length) { box.innerHTML = `<h3>Shot</h3><p class="hint">Pick <b>Move shots</b> and click a shot to edit it: where it should land, how much that counts and how widely it may spread.</p>`; return; }
  const live = rdShown() && rd.live.path[i], sg = rdShown() && rd.live.sigma && rd.live.sigma[i];
  const t = rd.live && rd.live.times && rd.live.times[i] != null ? `${(rd.live.times[i] * 1000).toFixed(0)} ms` : "";
  const nav = `<span class="rd-nav"><button class="iconbtn tiny" data-rdnav="-1" title="Previous shot ([)" ${i ? "" : "disabled"}>‹</button><button class="iconbtn tiny" data-rdnav="1" title="Next shot (])">›</button></span>`;
  if (i === 0) {
    const f = shots[0];
    box.innerHTML = `<h3>Shot 1 <span class="hint">of ${rd.n}</span>${nav}</h3>
      <p class="hint">The first shot fires before any recoil, so it always lands at <b>${f.x.toFixed(2)}, ${f.y.toFixed(2)}</b> (where you aim${rd.stance === "hip" ? ", from the hip" : ""}). The pattern — and the drawn line — starts here.</p>`;
    return;
  }
  const sh = shots[i], wn = rdWeightName(i, sh), rg = rdRingAt(i);
  const miss = live && sh.x != null ? Math.hypot(live[0] - sh.x, live[1] - sh.y) : null;
  const r = rg ? rg.r : [0, 0];
  box.innerHTML = `<h3>Shot ${i + 1} <span class="hint">of ${rd.n}${t ? ` · ${t}` : ""}</span>${nav}</h3>
    <div class="field"><label>Counts <span class="tip" data-tip="How tightly the recoil has to land on this shot: Free — anywhere; Soft — a little; Normal; Strong; Lock — as exactly as the springs allow.">?</span></label>
      <div class="seg mini" id="rdW">${["free", "soft", "normal", "strong", "lock"].map((k) => `<button data-v="${k}" class="${k === wn ? "on" : ""}">${k[0].toUpperCase() + k.slice(1)}</button>`).join("")}</div></div>
    <div class="field"><label>Spread ring <span class="tip" data-tip="How widely this shot may land around its point: left / right and up / down, in studs (about 19 magazines in 20 land inside). The shots between rings you set follow smoothly.">?</span></label>
      <div class="rd-ring"><span>↔ ±</span><input type="number" step="0.05" min="0" data-rdring="0" value="${rg ? r[0].toFixed(2) : ""}" placeholder="–"><span>↕ ±</span><input type="number" step="0.05" min="0" data-rdring="1" value="${rg ? r[1].toFixed(2) : ""}" placeholder="–"><span class="hint">st</span></div></div>
    <input type="range" class="rd-ringslider" id="rdRingSlider" min="0" max="5" step="0.05" value="${Math.max(r[0], r[1]).toFixed(2)}" title="Both directions together">
    <p class="hint">${rg ? `Its own ring. <button class="link" data-rdringclr="1">Remove</button>` : "No ring: it spreads by Randomness (Camera tab). Set one to choose."}</p>
    <p class="hint">${sh.src === "manual" ? "Placed by you." : sh.src === "line" ? "From the line." : sh.src === "after" ? "After the line (soft target)." : "Free: no target."}
      ${live ? ` Lands at <b>${live[0].toFixed(2)}, ${live[1].toFixed(2)}</b>${miss != null ? ` — ${miss.toFixed(3)} st from its target` : ""}${sg ? `, spreading ±${(2 * sg[0]).toFixed(2)} ↔ ±${(2 * sg[1]).toFixed(2)} ↕` : ""}.` : ""}</p>
    ${rd.manual[i] ? `<button class="link" data-rdunset="1">Back to the line</button>` : ""}`;
  paintRange($("rdRingSlider"));
}
function rdShowResult() {
  const box = $("rdResult");
  const shots = rdShotsList(), path = rd.live && rd.live.path;
  if (rd.hideLive) { $("rdResult").innerHTML = `<p class="hint wrap">Cleared. Draw a line, place shots or Copy pattern, then Combine Recoil.</p>`; rdFitButton(); return; }
  const targeted = shots.filter((p) => p.w > 0).length;
  if (!path) { box.innerHTML = `<p class="hint">Working out what the recoil does…</p>`; return; }
  let s2 = 0, sw = 0, worst = -1, wm = -1;
  shots.forEach((sh, i) => {
    if (sh.x == null || !sh.w || !path[i]) return;
    const m = Math.hypot(path[i][0] - sh.x, path[i][1] - sh.y);
    s2 += sh.w * m * m; sw += sh.w;
    if (m > wm) { wm = m; worst = i; }
  });
  const rms = sw ? Math.sqrt(s2 / sw) : null;
  const nx = (rd.recoil[rdCam()].x || []).length, ny = (rd.recoil[rdCam()].y || []).length;
  const fi = rd.fitInfo;
  let html = "";
  if (!fi) {
    html += `<p class="hint wrap">${targeted ? `${targeted} of ${rd.n - 1} shots targeted. ` : "No targets yet: draw a line, place shots or Copy pattern. "}Orange: the recoil you started from.</p>`;
  } else if (!targeted) html += `<p class="hint wrap">No targets yet: draw a line, place shots or Copy pattern.</p>`;
  else html += `<p><b>Average miss: ${rms.toFixed(3)} st</b>${worst >= 0 ? ` <span class="hint">· furthest: <button class="link" data-rdgo="${worst}">shot ${worst + 1}</button> (${wm.toFixed(3)} st)</span>` : ""}</p>
    <p class="hint">${targeted} of ${rd.n - 1} shots targeted · camera ${nx} + ${ny} layers</p>`;
  if (rd.fitInfo && rd.fitInfo.stale) html += `<p class="hint warn">Changed since the last Combine Recoil.</p>`;
  box.innerHTML = html;
  rdFitButton();
}
/* the Combine Recoil button says whether the result is up to date */
function rdFitButton() {
  const b = $("rdFit"), fi = rd.fitInfo;
  if (!b) return;
  b.classList.toggle("due", (!fi || fi.stale) && !rd.busy);
  b.textContent = rd.busy ? "Combining…" : "Combine Recoil";
}
function rdRenderLayers() {
  const box = $("rdLayersBox");
  if (!rd.recoil) { box.hidden = true; return; }
  box.hidden = false;
  rdSyncTags();
  const tagLabel = { punch: "punch", shake: "shake" };
  const row = (ax, r, i) => {
    const tag = rd.tags[ax][i];
    const lock = tag === "fit" ? "" : "checked";
    return `<tr class="${tag !== "fit" ? "locked" : ""}"${tagLabel[tag] ? ` title="The ${tagLabel[tag]} layer (from its slider; Combine Recoil keeps it)"` : ""}><td class="rc-n">${tagLabel[tag] ? tagLabel[tag][0].toUpperCase() : i + 1}</td>${r.map((v, j) => `<td><input type="number" step="any" data-rdl="${ax}|${i}|${j}" value="${+(+v).toFixed(4)}"></td>`).join("")}
      <td><label class="rd-lock" title="${tagLabel[tag] ? `The ${tagLabel[tag]} layer (from the slider)` : "Lock: Combine Recoil keeps this layer as it is and fits the others around it"}"><input type="checkbox" data-rdlock="${ax}|${i}" ${lock} ${tagLabel[tag] ? "disabled" : ""}></label></td>
      <td><button class="iconbtn tiny" data-rdldel="${ax}|${i}" title="Remove this layer">×</button></td></tr>`;
  };
  const g = rdCam();
  box.innerHTML = `<h3>Camera layers <span class="hint">· edits show live</span></h3>
    <table class="rc-grid rd-grid"><thead><tr><th></th><th title="1 = no overshoot; lower bounces">Damp</th><th title="How fast the spring moves">Speed</th><th title="Average kick per shot">Kick</th><th title="Random part of the kick (kick ± this)">Var</th><th title="Recovery spring: damping once no shot has come for the delay">Rec d</th><th title="Recovery spring: speed">Rec s</th><th title="Locked layers are kept by Combine Recoil"><svg class="ic tiny-ic"><use href="#i-lock"/></svg></th><th></th></tr></thead><tbody>
    ${["x", "y"].map((ax) => `<tr class="rc-ax"><td colspan="9"><b>${ax}</b> <span class="hint">${ax === "x" ? "pitch: up / down" : "yaw: left / right"} · delay ${(rd.recoil[g + "Recovery"][ax] || {}).delay ?? rd.delay}s</span><button class="link" data-rdladd="${ax}">+ layer</button></td></tr>${rdRows(ax).map((r, i) => row(ax, r, i)).join("")}`).join("")}
    </tbody></table>
    <div class="rd-row"><button class="btn small" id="rdRefit" title="Keep these springs (damping, speed, recovery) and work out the best kicks again">Re-fit kicks</button><button class="btn small" id="rdFromGunCam" title="Put the gun's own camera layers back (all locked), to build on them">Gun's camera layers</button></div>`;
}
function rdRenderParts() {
  const host = $("rdParts");
  const guns = allWeapons().map((w) => `<option value="gun:${esc(w.name)}">${esc(w.displayname || w.name)}</option>`).join("");
  host.innerHTML = RD_PARTS.map((P) => {
    const g = rdG(P.g), axes = Object.keys(P.axes);
    const rows = (ax) => {
      const fire = rd.recoil[g][ax] || [], rl = (rd.recoil[g + "Recovery"][ax] || {}).layers || [];
      return fire.map((r, i) => { const rr = rl[i] || [r[0], r[1]]; return `<tr><td class="rc-n">${i + 1}</td>${[...r, ...rr].map((v, j) => `<td><input type="number" step="any" data-rdp="${P.g}|${ax}|${i}|${j}" value="${+(+v).toFixed(4)}"></td>`).join("")}<td><button class="iconbtn tiny" data-rdpdel="${P.g}|${ax}|${i}" title="Remove this layer">×</button></td></tr>`; }).join("")
        || `<tr><td></td><td colspan="7" class="hint">No layers</td></tr>`;
    };
    return `<section class="rd-sec rd-part">
      <h3>${P.label}<select class="rd-preset" data-rdpreset="${P.g}"><option value="">Presets…</option>${Object.entries(RD_PRESETS).map(([k, v]) => `<option value="${k}">${v.label}</option>`).join("")}<option value="own">This gun's own</option><optgroup label="Copy from">${guns}</optgroup></select></h3>
      <p class="hint">${P.hint}</p>
      <table class="rc-grid rd-grid"><thead><tr><th></th><th>Damp</th><th>Speed</th><th>Kick</th><th>Var</th><th title="Recovery damping">Rec d</th><th title="Recovery speed">Rec s</th><th></th></tr></thead><tbody>
      ${axes.map((ax) => `<tr class="rc-ax"><td colspan="8"><b>${ax}</b> <span class="hint">${P.axes[ax]}</span> <label class="rc-delay">delay <input type="number" step="0.01" min="0" data-rdpdelay="${P.g}|${ax}" value="${+((rd.recoil[g + "Recovery"][ax] || {}).delay ?? 0.1).toFixed(3)}">s</label><button class="link" data-rdpadd="${P.g}|${ax}">+ layer</button></td></tr>${rows(ax)}`).join("")}
      </tbody></table></section>`;
  }).join("");
}
function rdSelect(i, reveal = true) {
  rd.sel = Math.max(-1, Math.min(rd.n - 1, i));
  if (rd.sel >= 0 && reveal && rd.tab !== "shots") rdSetTab("shots");
  rdRenderShot(); rdDraw();
  if (rd.sel >= 0 && reveal) {
    const box = $("rdShotBox");
    box.scrollIntoView({ block: "nearest", behavior: "smooth" });
    box.classList.remove("flash"); void box.offsetWidth; box.classList.add("flash");
  }
}
function rdSetTab(v) {
  rd.tab = v; rd.setTab(v);
  document.querySelectorAll("[data-rdpane]").forEach((p) => p.classList.toggle("hidden", p.dataset.rdpane !== v));
  if (v === "camera") rdRenderLayers();
  if (v === "parts") rdRenderParts();
}

/* ------------------------------------------------------------------ open / sources */
async function rdLoadSource(src) {
  rd.source = src;
  rd.hideLive = false;
  let rec;
  if (src === "this:game") rec = await rcBase(rd.weapon);
  else if (src.startsWith("gun:")) rec = await rcBase(src.slice(4));
  else rec = await rcCurrent(rd.weapon);
  rd.recoil = clone(rec);
  rd.tags = { x: [], y: [] }; rdSyncTags();
  rd.fitInfo = null; rd.partsChanged = false;
}
function rdSourceOptions() {
  const cur = state.weaponInfo ? state.weaponInfo.displayname : state.weapon;
  $("rdSource").innerHTML = `<option value="this:edited">${esc(cur)} — as it is now</option><option value="this:game">${esc(cur)} — game values</option><optgroup label="Another gun's recoil">${allWeapons().filter((w) => w.name !== rd.weapon).map((w) => `<option value="gun:${esc(w.name)}">${esc(w.displayname || w.name)}</option>`).join("")}</optgroup>`;
  $("rdSource").value = rd.source;
}
function setRdFull(on) {
  $("rdModal").classList.toggle("full", on);
  $("rdFull").classList.toggle("on", on);
  $("rdFull").title = on ? "Exit full screen (F)" : "Full screen (F)";
  if (!$("rdModal").classList.contains("hidden")) { rdDraw(); rdDrawMotion(); }
}
function toggleRdFull() {
  prefs.rdFull = !$("rdModal").classList.contains("full");
  savePrefs();
  setRdFull(prefs.rdFull);
}
async function openDesigner() {
  setRdFull(!!prefs.rdFull);
  const fresh = rd.weapon !== state.weapon;
  rd.weapon = state.weapon;
  $("rdGun").textContent = `· ${state.weaponInfo ? state.weaponInfo.displayname : state.weapon}`;
  if (fresh) {
    rd.n = rd.cover = (state.stats && state.stats.magsize) || 30;
    rd.ctrl = []; rd.manual = {}; rd.weight = {}; rd.ring = {}; rd.sel = -1; rd.undo = []; rd.redo = [];
    rd.source = "this:edited"; rd.live = null; rd.scatter = null; rd.hideLive = false;
    $("rdDist").value = settings().distance;
    rd.stance = rc.stance;
  }
  rdSourceOptions();
  $("rdShots").value = rd.n; $("rdCover").value = rd.cover;
  rd.setStance(rd.stance);
  $("rdApply").textContent = `Use it on this gun (${rd.stance === "aim" ? "aimed" : "hip fire"})`;
  openModal("rdModal");
  rdFitButton();
  if (fresh || !rd.recoil) await rdLoadSource(rd.source);
  rdSetTab(rd.tab || "shots");
  rdRingInfo();
  await rdLive(true);
  if (fresh) rdFitView(); else rdDraw();
}
function rdHitShot(sx, sy, cv) {
  // a shot's target marker or its orange landing dot, whichever is nearest
  const dpr = devicePixelRatio || 1, shots = rdShotsList();
  let best = -1, bd = 12 * dpr;
  shots.forEach((sh, i) => {
    for (const p of [sh.x != null ? [sh.x, sh.y] : null, rdShown() && rd.live.path[i]]) {
      if (!p) continue;
      const [x, y] = rdToScreen(p[0], p[1], cv), d = Math.hypot(x - sx, y - sy);
      if (d < bd) { bd = d; best = i; }
    }
  });
  return best;
}
function rdHitCtrl(sx, sy, cv) {
  const dpr = devicePixelRatio || 1;
  for (let i = rd.ctrl.length - 1; i >= 1; i--) { const [x, y] = rdToScreen(rd.ctrl[i][0], rd.ctrl[i][1], cv); if (Math.hypot(x - sx, y - sy) < 9 * dpr) return i; }
  return -1;
}
function rdHitRing(sx, sy, cv) {
  if (rd.tool !== "move" || rd.sel < 1 || !$("rdRings").checked) return null;
  const dpr = devicePixelRatio || 1;
  for (const h of rdRingHandles(rd.sel)) { const [x, y] = rdToScreen(h.p[0], h.p[1], cv); if (Math.hypot(x - sx, y - sy) < 8 * dpr) return h.axis; }
  return null;
}
function rdSetRing(i, axis, v) {
  const cur = rdRingAt(i), r = cur ? [...cur.r] : [0.3, 0.3];
  v = Math.max(0, Math.round(v * 100) / 100);
  if (axis == null) { r[0] = v; r[1] = v; } else r[axis] = v;
  rd.ring[i] = r;
}

/* ------------------------------------------------------------------ fitting */
function rdPerShotLayers() {
  // punch (fast pitch kick) and side shake (fast random yaw) layers, kept as they are by the fit
  const out = { x: [], y: [] };
  if (rd.punch > 0) out.x.push({ row: [0.5, 70, rd.punch, +(rd.punch * 0.15).toFixed(3), 0.85, 15], tag: "punch" });
  if (rd.shake > 0) out.y.push({ row: [0.75, 25, 0, rd.shake, 0.65, 15], tag: "shake" });
  return out;
}
async function rdRunFit(refit) {
  const shots = rdShotsList();
  if (shots.filter((s) => s.w > 0).length < 2) { toast("Give at least two shots a place to land first."); return; }
  if (rd.busy) return;
  rd.busy = true; $("rdFit").disabled = true; rdFitButton();
  $("rdResult").innerHTML = `<p class="hint">Working out the recoil…</p>`;
  rdSyncTags();
  const extra = rdPerShotLayers(), locked = { x: [], y: [] }, newTags = { x: [], y: [] }, springs = { x: [], y: [] };
  for (const ax of ["x", "y"]) {
    rdRows(ax).forEach((r, i) => {
      const tag = rd.tags[ax][i];
      if (tag === "lock") { locked[ax].push(r); newTags[ax].push("lock"); }
      else if (tag === "fit") springs[ax].push([r[0], r[1], r[4], r[5]]);
    });
    for (const e of extra[ax]) { locked[ax].push(e.row); newTags[ax].push(e.tag); }
  }
  const keys = rdRingKeys();
  const spread = keys.length ? shots.map((sh, i) => { const rg = rdRingAt(i); return rg ? [rg.r[0] / 2, rg.r[1] / 2] : null; }) : null;
  try {
    const r = await api("/api/recoil/fit", rdSimReq({
      points: shots.map((s) => (s.x == null ? null : [s.x, s.y])), weights: shots.map((s) => s.w),
      layers: refit ? undefined : rd.layers, springs: refit ? springs : undefined, feel: rd.feel, variance: rd.variance, smooth: rd.smooth,
      recoil: rd.recoil, locked, spread,
      recovery: { damping: rd.recD, speed: rd.recS, delay: rd.delay, snap: rd.snapOn ? rd.snap : null },
    }), undefined, 180000);
    rd.recoil = r.recoil;
    for (const ax of ["x", "y"]) rd.tags[ax] = [...newTags[ax], ...Array((r.layers[ax].length - newTags[ax].length)).fill("fit")];
    rd.live = { path: r.path, sigma: r.sigma, track: r.track, settle: r.settle, times: r.times };
    rd.hideLive = false;
    rd.fitInfo = { rms: r.rms, spread: r.spread_fit };
    rd.scatter = null;
    rdRenderLayers(); rdAfterLive();
    if ($("rdSpread").checked) rdLive();
  } catch (e) { $("rdResult").innerHTML = `<p class="error">${esc(e.message)}</p>`; }
  finally { rd.busy = false; $("rdFit").disabled = false; rdFitButton(); }
}
/* the design's groups for its stance, put into a recoil table */
function rdMergeInto(rec) {
  for (const part of ["CameraBody", "Rotation", "Translation", "CameraHead"]) {
    const g = rdG(part);
    rec[g] = clone(rd.recoil[g]); rec[g + "Recovery"] = clone(rd.recoil[g + "Recovery"]);
  }
  return rec;
}
const rdTest = { prev: undefined, aiming: null, active: false };
async function rdStartTest() {
  const w = rd.weapon;
  if (w !== state.weapon) { toast("The range's gun changed — open the designer again."); return; }
  rdTest.prev = state.recoilEdits[w]; rdTest.aiming = state.aiming; rdTest.active = true;
  state.recoilEdits[w] = rdMergeInto(clone(await rcCurrent(w)));
  state.aiming = rd.stance === "aim"; setAimSeg(state.aiming ? "aim" : "hip");
  closeModal("rdModal");
  $("rdTestBar").classList.remove("hidden");
  onLoadoutChanged();
  setTimeout(() => fireMag(), 250);
}
function rdEndTest(keep) {
  if (!rdTest.active) return;
  rdTest.active = false;
  $("rdTestBar").classList.add("hidden");
  const w = rd.weapon;
  const design = state.recoilEdits[w];
  if (rdTest.prev === undefined) delete state.recoilEdits[w]; else state.recoilEdits[w] = rdTest.prev;
  state.aiming = rdTest.aiming; setAimSeg(state.aiming ? "aim" : "hip");
  if (keep) { rcEdit((r) => { Object.assign(r, clone(design)); }); toast("New recoil in use.", 2500); }
  else onLoadoutChanged();
}

/* ------------------------------------------------------------------ wiring */
function wireDesigner() {
  const cv = $("rdCanvas");
  $("rdLayers").innerHTML = [`<option value="auto">Auto</option>`, ...Array.from({ length: 16 }, (_, i) => `<option value="${i + 1}">${i + 1} per direction</option>`)].join("");
  $("rdLayers").addEventListener("change", () => { rd.layers = $("rdLayers").value === "auto" ? "auto" : +$("rdLayers").value; });
  rd.setTab = seg("rdTabs", (v) => rdSetTab(v));
  rd.setStance = seg("rdStance", async (v) => {
    rd.stance = v; rd.hideLive = false; $("rdApply").textContent = `Use it on this gun (${v === "aim" ? "aimed" : "hip fire"})`;
    rd.fitInfo = null; rdSyncTags(); rd.tags = { x: [], y: [] }; rdSyncTags();
    if (rd.tab === "camera") rdRenderLayers();
    if (rd.tab === "parts") rdRenderParts();
    await rdLive(true); rdChanged();
  });
  rd.setTool = seg("rdTool", (v) => { rd.tool = v; $("rdHelp").textContent = RD_HELP[v]; rdDraw(); });
  $("rdHelp").textContent = RD_HELP.line;
  rd.setAfter = seg("rdAfter", (v) => { rdPush(); rd.after = v; rdChanged(); });
  rd.setFeel = seg("rdFeel", (v) => { rd.feel = v; });
  const slider = (id, valId, fmt, fn) => { $(id).addEventListener("input", () => { paintRange($(id)); $(valId).textContent = fmt(+$(id).value); fn(+$(id).value); }); paintRange($(id)); };
  slider("rdVar", "rdVarVal", (v) => `${v}%`, (v) => { rd.variance = v / 100; });
  slider("rdCalm", "rdCalmVal", (v) => `${v}%`, (v) => { rd.smooth = v / 100; });
  slider("rdSnap", "rdSnapVal", (v) => `${v.toFixed(2)} s`, (v) => { rd.snap = v; });
  slider("rdPunch", "rdPunchVal", (v) => v.toFixed(2), (v) => { rd.punch = v; });
  slider("rdShake", "rdShakeVal", (v) => v.toFixed(2), (v) => { rd.shake = v; });
  $("rdSnapOn").addEventListener("change", () => { rd.snapOn = $("rdSnapOn").checked; $("rdSnap").disabled = !rd.snapOn; });
  const num = (id, key, lo, hi) => $(id).addEventListener("change", () => { const v = +$(id).value; rd[key] = Number.isFinite(v) ? Math.max(lo, Math.min(hi, v)) : rd[key]; $(id).value = rd[key]; });
  num("rdRecD", "recD", 0.3, 3); num("rdRecS", "recS", 3, 90); num("rdDelay", "delay", 0, 2);
  $("rdSource").addEventListener("change", async () => { await rdLoadSource($("rdSource").value); rdRenderLayers(); if (rd.tab === "parts") rdRenderParts(); await rdLive(true); toast("Starting from that recoil — Copy pattern puts its shots on the canvas.", 3000); });
  $("rdShots").addEventListener("change", async () => {
    rdPush();
    const was = rd.n;
    rd.n = Math.max(2, Math.min(300, Math.round(+$("rdShots").value || was)));
    if (rd.cover === was || rd.cover > rd.n) rd.cover = rd.n;
    $("rdShots").value = rd.n; $("rdCover").value = rd.cover;
    for (const o of [rd.manual, rd.ring, rd.weight]) for (const k of Object.keys(o)) if (+k >= rd.n) delete o[k];
    await rdLive(true); rdChanged();
  });
  $("rdCover").addEventListener("change", () => { rdPush(); rd.cover = Math.max(2, Math.min(rd.n, Math.round(+$("rdCover").value || rd.n))); $("rdCover").value = rd.cover; rdChanged(); });
  $("rdDist").addEventListener("change", async () => { await rdLive(true); rdChanged(); });
  $("rcDesign").addEventListener("click", openDesigner);
  $("rdClose").addEventListener("click", () => closeModal("rdModal"));
  $("rdFull").addEventListener("click", toggleRdFull);
  $("rdModal").addEventListener("mousedown", (e) => { if (e.target === $("rdModal")) closeModal("rdModal"); });
  $("rdUndo").addEventListener("click", () => { if (rd.undo.length) { rd.redo.push(rdSnap()); rdRestore(rd.undo.pop()); } });
  $("rdRedo").addEventListener("click", () => { if (rd.redo.length) { rd.undo.push(rdSnap()); rdRestore(rd.redo.pop()); } });
  $("rdClear").addEventListener("click", async () => {
    // the pattern, and the camera back to what the design started from (Gun & view edits stay)
    rdPush();
    rd.ctrl = []; rd.manual = {}; rd.weight = {}; rd.ring = {}; rd.sel = -1;
    const src = rd.source === "this:game" ? await rcBase(rd.weapon) : rd.source.startsWith("gun:") ? await rcBase(rd.source.slice(4)) : await rcCurrent(rd.weapon);
    const g = rdCam();
    for (const ax of ["x", "y"]) { rd.recoil[g][ax] = clone(src[g][ax] || []); rd.recoil[g + "Recovery"][ax] = clone(src[g + "Recovery"][ax] || { layers: [], delay: 0.1 }); }
    rd.tags = { x: [], y: [] }; rdSyncTags();
    rd.fitInfo = null; rd.scatter = null; $("rdSpread").checked = false;
    rd.hideLive = true;
    rdRenderLayers(); rdChanged(); rdDrawMotion(); rdLive();
  });
  $("rdReset").addEventListener("click", async () => {
    // everything back to how the designer opens for this gun
    rdPush();
    rd.ctrl = []; rd.manual = {}; rd.weight = {}; rd.ring = {}; rd.sel = -1;
    rd.n = rd.cover = (state.stats && state.stats.magsize) || 30;
    $("rdShots").value = rd.n; $("rdCover").value = rd.cover;
    rd.after = "settle"; rd.setAfter("settle");
    $("rdDist").value = settings().distance;
    // Camera tab settings
    Object.assign(rd, { feel: "game", layers: "auto", variance: 0.3, smooth: 0.3, snap: 0.6, snapOn: true, recD: 0.85, recS: 15, delay: 0.1, punch: 0, shake: 0 });
    rd.setFeel("game"); $("rdLayers").value = "auto";
    for (const [id, v] of [["rdVar", 30], ["rdCalm", 30], ["rdSnap", 0.6], ["rdPunch", 0], ["rdShake", 0]]) { $(id).value = v; $(id).dispatchEvent(new Event("input")); }
    $("rdSnapOn").checked = true; $("rdSnap").disabled = false;
    $("rdRecD").value = 0.85; $("rdRecS").value = 15; $("rdDelay").value = 0.1;
    // the recoil: every part back to the gun's as it is now
    rd.source = "this:edited"; $("rdSource").value = rd.source;
    rd.hideLive = false;
    await rdLoadSource(rd.source);
    rd.scatter = null; $("rdSpread").checked = false;
    rdRenderLayers(); if (rd.tab === "parts") rdRenderParts();
    rdChanged(); await rdLive(true); rdFitView();
    toast("Designer reset — Undo brings the pattern and recoil back.", 2500);
  });
  $("rdMirror").addEventListener("click", () => {
    rdPush();
    const fx = rdFirst()[0];
    rd.ctrl = rd.ctrl.map(([x, y]) => [2 * fx - x, y]);
    for (const k of Object.keys(rd.manual)) rd.manual[k] = [2 * fx - rd.manual[k][0], rd.manual[k][1]];
    rdChanged();
  });
  $("rdSmooth").addEventListener("click", () => {
    rdPush();
    const sm = (P) => P.map((p, i) => (i === 0 || i === P.length - 1 ? p : [(P[i - 1][0] + 2 * p[0] + P[i + 1][0]) / 4, (P[i - 1][1] + 2 * p[1] + P[i + 1][1]) / 4]));
    if (rd.ctrl.length > 2) rd.ctrl = sm(rd.ctrl);
    const keys = Object.keys(rd.manual).map(Number).sort((a, b) => a - b);
    if (keys.length > 2) { const sp = sm(keys.map((k) => rd.manual[k])); keys.forEach((k, i) => { rd.manual[k] = sp[i]; }); }
    rdChanged();
  });
  $("rdFromGun").addEventListener("click", () => {
    if (!rd.live) return;
    rdPush();
    rd.hideLive = false;
    rd.ctrl = []; rd.weight = {}; rd.manual = {}; rd.ring = {};
    rd.live.path.forEach((p, i) => {
      if (!i) return;
      rd.manual[i] = [+p[0].toFixed(3), +p[1].toFixed(3)];
      const sg = rd.live.sigma && rd.live.sigma[i];
      if (sg) rd.ring[i] = [+(2 * sg[0]).toFixed(3), +(2 * sg[1]).toFixed(3)];
    });
    rd.tool = "move"; rd.setTool("move"); $("rdHelp").textContent = RD_HELP.move;
    rdChanged(); rdFitView();
  });
  // spread rings for every shot
  $("rdRingSet").addEventListener("click", () => { const v = Math.max(0, +$("rdRingAll").value || 0); rdPush(); rd.ring = {}; for (let i = 1; i < rd.n; i++) rd.ring[i] = [v, v]; rdChanged(); });
  $("rdRingGrow").addEventListener("click", () => {
    const v = Math.max(0, +$("rdRingAll").value || 0); rdPush(); rd.ring = {};
    for (let i = 1; i < rd.n; i++) { const r = +(v * (0.2 + 0.8 * Math.sqrt((i - 1) / Math.max(1, rd.n - 2)))).toFixed(3); rd.ring[i] = [r, r]; }
    rdChanged();
  });
  $("rdRingClear").addEventListener("click", () => { rdPush(); rd.ring = {}; rdChanged(); });
  $("rdRings").addEventListener("change", () => rdDraw());
  $("rdSpread").addEventListener("change", () => { if ($("rdSpread").checked) rdLive(); else { rd.scatter = null; rdDraw(); } });
  $("rdZoomIn").addEventListener("click", () => { rd.view.scale *= 1.25; rdDraw(); });
  $("rdZoomOut").addEventListener("click", () => { rd.view.scale /= 1.25; rdDraw(); });
  $("rdZoomFit").addEventListener("click", rdFitView);
  $("rdLegend").addEventListener("click", (e) => { const b = e.target.closest("[data-mo]"); if (b) { rd.moShow[b.dataset.mo] = !rd.moShow[b.dataset.mo]; rdDrawMotion(); } });
  // canvas
  cv.addEventListener("contextmenu", (e) => e.preventDefault());
  const local = (e) => { const dpr = devicePixelRatio || 1, r = cv.getBoundingClientRect(); return [(e.clientX - r.left) * dpr, (e.clientY - r.top) * dpr]; };
  cv.addEventListener("mousedown", (e) => {
    cv.focus();
    const [sx, sy] = local(e);
    if (e.button === 2) {
      if (rd.tool === "line") { const h = rdHitCtrl(sx, sy, cv); if (h >= 1) { rdPush(); rd.ctrl.splice(h, 1); if (rd.ctrl.length < 2) rd.ctrl = []; rdChanged(); return; } }
      else { const h = rdHitShot(sx, sy, cv); if (h > 0) { rdPush(); delete rd.manual[h]; if (rd.tool === "move") rd.weight[h] = "free"; rdChanged(); return; } }
    }
    if (e.button === 1 || e.button === 2) { rd.drag = { pan: true, sx, sy, cx: rd.view.cx, cy: rd.view.cy }; return; }
    if (e.button !== 0) return;
    const w = rdToWorld(sx, sy, cv).map((v) => +v.toFixed(3));
    if (rd.tool === "line") {
      const h = rdHitCtrl(sx, sy, cv);
      rdPush();
      if (h >= 1) rd.drag = { ctrl: h };
      else {
        if (!rd.ctrl.length) rd.ctrl.push(rdFirst());
        rd.ctrl.push(w); rd.drag = { ctrl: rd.ctrl.length - 1 }; rdChanged();
      }
    } else if (rd.tool === "place") {
      const hit = rdHitShot(sx, sy, cv);
      if (hit >= 0 && (hit === 0 || rd.manual[hit])) { rdSelect(hit); if (hit > 0) { rdPush(); rd.drag = { shot: hit }; } return; }
      let i = 1;
      while (i < rd.n && rd.manual[i]) i++;
      if (i >= rd.n) { toast("Every shot of the magazine is placed — use Move shots to change them."); return; }
      rdPush(); rd.manual[i] = w; delete rd.weight[i]; rd.sel = i; rdChanged();
    } else {
      const ra = rdHitRing(sx, sy, cv);
      if (ra != null) { rdPush(); rd.drag = { ring: rd.sel, axis: ra }; return; }
      const h = rdHitShot(sx, sy, cv);
      rdSelect(h);
      if (h > 0) { rdPush(); rd.drag = { shot: h }; }
    }
  });
  window.addEventListener("mousemove", (e) => {
    if (!rd.drag) return;
    const [sx, sy] = local(e);
    if (rd.drag.pan) { rd.view.cx = rd.drag.cx - (sx - rd.drag.sx) / rd.view.scale; rd.view.cy = rd.drag.cy + (sy - rd.drag.sy) / rd.view.scale; rdDraw(); return; }
    const w = rdToWorld(sx, sy, cv).map((v) => +v.toFixed(3));
    if (rd.drag.ctrl != null) rd.ctrl[rd.drag.ctrl] = w;
    else if (rd.drag.shot != null) { rd.manual[rd.drag.shot] = w; if (rd.weight[rd.drag.shot] === "free") delete rd.weight[rd.drag.shot]; }
    else if (rd.drag.ring != null) { const sh = rdShotsList()[rd.drag.ring]; rdSetRing(rd.drag.ring, rd.drag.axis, rd.drag.axis === 0 ? Math.abs(w[0] - sh.x) : Math.abs(w[1] - sh.y)); }
    rd.drag.moved = true;
    rdChanged();
  });
  window.addEventListener("mouseup", () => { if (rd.drag && !rd.drag.pan && !rd.drag.moved && rd.undo.length) rd.undo.pop(); rd.drag = null; });
  cv.addEventListener("wheel", (e) => {
    e.preventDefault();
    if (e.shiftKey && rd.sel > 0) {
      const rg = rdRingAt(rd.sel), r = rg ? rg.r : [0.3, 0.3], f = e.deltaY < 0 ? 1.08 : 1 / 1.08;
      rd.ring[rd.sel] = [+(r[0] * f).toFixed(3), +(r[1] * f).toFixed(3)];
      rdChanged(); return;
    }
    const [sx, sy] = local(e), [wx, wy] = rdToWorld(sx, sy, cv);
    rd.view.scale = Math.max(2, Math.min(800, rd.view.scale * (e.deltaY < 0 ? 1.15 : 1 / 1.15)));
    const [nx, ny] = rdToWorld(sx, sy, cv);
    rd.view.cx += wx - nx; rd.view.cy += wy - ny;
    rdDraw();
  }, { passive: false });
  document.addEventListener("keydown", (e) => {
    if ($("rdModal").classList.contains("hidden")) return;
    if ((e.ctrlKey || e.metaKey) && e.key === "Enter") { e.preventDefault(); rdRunFit(false); return; }
    if (e.target.matches("input, select, textarea")) return;
    const k = e.key;
    if ((e.ctrlKey || e.metaKey) && k.toLowerCase() === "z") { e.preventDefault(); $("rdUndo").click(); return; }
    if ((e.ctrlKey || e.metaKey) && k.toLowerCase() === "y") { e.preventDefault(); $("rdRedo").click(); return; }
    const tool = { l: "line", p: "place", m: "move" }[k.toLowerCase()];
    if (tool && !e.ctrlKey && !e.metaKey) { rd.tool = tool; rd.setTool(tool); $("rdHelp").textContent = RD_HELP[tool]; rdDraw(); return; }
    if (k === "[" || k === "]") { rdSelect(rd.sel < 0 ? 0 : rd.sel + (k === "]" ? 1 : -1)); return; }
    if (rd.sel < 1) return;
    const sh = rdShotsList()[rd.sel];
    if (k.startsWith("Arrow") && sh) {
      e.preventDefault();
      const d = e.shiftKey ? 0.25 : 0.05, base = sh.x != null ? [sh.x, sh.y] : (rd.live && rd.live.path[rd.sel]) || [0, 0];
      rdPush();
      rd.manual[rd.sel] = [+(base[0] + (k === "ArrowRight" ? d : k === "ArrowLeft" ? -d : 0)).toFixed(3), +(base[1] + (k === "ArrowUp" ? d : k === "ArrowDown" ? -d : 0)).toFixed(3)];
      if (rd.weight[rd.sel] === "free") delete rd.weight[rd.sel];
      rdChanged();
    } else if (k === "Delete" || k === "Backspace") { rdPush(); delete rd.manual[rd.sel]; rd.weight[rd.sel] = "free"; rdChanged(); }
  });
  window.addEventListener("resize", () => { rdDraw(); rdDrawMotion(); });
  // the selected-shot panel
  $("rdShotBox").addEventListener("click", (e) => {
    const nav = e.target.closest("[data-rdnav]"), wb = e.target.closest("#rdW button"), un = e.target.closest("[data-rdunset]"), rc0 = e.target.closest("[data-rdringclr]");
    if (nav) rdSelect(rd.sel + +nav.dataset.rdnav);
    else if (wb) { rdPush(); rd.weight[rd.sel] = wb.dataset.v; rdChanged(); }
    else if (un) { rdPush(); delete rd.manual[rd.sel]; rdChanged(); }
    else if (rc0) { rdPush(); delete rd.ring[rd.sel]; rdChanged(); }
  });
  $("rdShotBox").addEventListener("change", (e) => {
    const inp = e.target.closest("[data-rdring]");
    if (!inp || rd.sel < 1) return;
    rdPush();
    if (inp.value === "") delete rd.ring[rd.sel];
    else rdSetRing(rd.sel, +inp.dataset.rdring, +inp.value);
    rdChanged();
  });
  $("rdShotBox").addEventListener("input", (e) => {
    if (e.target.id !== "rdRingSlider" || rd.sel < 1) return;
    rdSetRing(rd.sel, null, +e.target.value);
    rdDraw();
    const box = $("rdShotBox");
    box.querySelectorAll("[data-rdring]").forEach((x) => { x.value = (+e.target.value).toFixed(2); });
    paintRange(e.target);
  });
  $("rdShotBox").addEventListener("change", (e) => { if (e.target.id === "rdRingSlider") { rdPush(); rdChanged(); } });
  $("rdResult").addEventListener("click", (e) => { const g = e.target.closest("[data-rdgo]"); if (g) { rd.tool = "move"; rd.setTool("move"); $("rdHelp").textContent = RD_HELP.move; rdSetTab("shots"); rdSelect(+g.dataset.rdgo); } });
  // camera layers: edit live, lock, add / remove, re-fit the kicks
  $("rdLayersBox").addEventListener("change", (e) => {
    const inp = e.target.closest("[data-rdl]"), lk = e.target.closest("[data-rdlock]");
    if (lk) { const [ax, i] = lk.dataset.rdlock.split("|"); rdSyncTags(); rd.tags[ax][+i] = lk.checked ? (rd.tags[ax][+i] === "fit" ? "lock" : rd.tags[ax][+i]) : "fit"; rdRenderLayers(); return; }
    if (!inp) return;
    const [ax, i, j] = inp.dataset.rdl.split("|");
    const v = +inp.value;
    if (!Number.isFinite(v)) { rdRenderLayers(); return; }
    const rows = rdRows(ax);
    rows[+i][+j] = v;
    rdSetRows(ax, rows);
    if (rd.fitInfo) rd.fitInfo.stale = true;
    rd.hideLive = false;
    rdLive();
  });
  $("rdLayersBox").addEventListener("click", async (e) => {
    const add = e.target.closest("[data-rdladd]"), del = e.target.closest("[data-rdldel]");
    if (add) { const ax = add.dataset.rdladd, rows = rdRows(ax); rows.push(rows.length ? [...rows[rows.length - 1].slice(0, 2), 0, 0, ...rows[rows.length - 1].slice(4)] : [1, 20, 0, 0, rd.recD, rd.recS]); rdSetRows(ax, rows); rd.tags[ax].push("lock"); rdRenderLayers(); rdLive(); }
    else if (del) { const [ax, i] = del.dataset.rdldel.split("|"); const rows = rdRows(ax); rows.splice(+i, 1); rdSetRows(ax, rows); rd.tags[ax].splice(+i, 1); rdRenderLayers(); rdLive(); }
    else if (e.target.closest("#rdRefit")) rdRunFit(true);
    else if (e.target.closest("#rdFromGunCam")) {
      const base = await rcBase(rd.weapon), g = rdCam();
      rd.recoil[g].x = clone(base[g].x); rd.recoil[g].y = clone(base[g].y);
      rd.recoil[g + "Recovery"].x = clone(base[g + "Recovery"].x); rd.recoil[g + "Recovery"].y = clone(base[g + "Recovery"].y);
      rd.tags = { x: base[g].x.map(() => "lock"), y: base[g].y.map(() => "lock") };
      rdRenderLayers(); rdLive();
    }
  });
  // gun & view parts
  const partEdit = () => { rd.hideLive = false; rd.partsChanged = true; if (rd.fitInfo) rd.fitInfo.stale = true; rdLive(); };
  $("rdParts").addEventListener("change", async (e) => {
    const inp = e.target.closest("[data-rdp]"), dl = e.target.closest("[data-rdpdelay]"), pre = e.target.closest("[data-rdpreset]");
    if (inp) {
      const [part, ax, i, j] = inp.dataset.rdp.split("|"), g = rdG(part), v = +inp.value;
      if (!Number.isFinite(v)) { rdRenderParts(); return; }
      const fire = rd.recoil[g][ax], rec = rd.recoil[g + "Recovery"][ax] || (rd.recoil[g + "Recovery"][ax] = { layers: [], delay: 0.1 });
      while (rec.layers.length < fire.length) rec.layers.push(fire[rec.layers.length].slice(0, 2));
      if (+j < 4) fire[+i][+j] = v; else rec.layers[+i][+j - 4] = v;
      partEdit();
    } else if (dl) {
      const [part, ax] = dl.dataset.rdpdelay.split("|"), g = rdG(part);
      (rd.recoil[g + "Recovery"][ax] || (rd.recoil[g + "Recovery"][ax] = { layers: [], delay: 0.1 })).delay = Math.max(0, +dl.value || 0);
      partEdit();
    } else if (pre && pre.value) {
      const part = pre.dataset.rdpreset, g = rdG(part), v = pre.value;
      const P = RD_PARTS.find((p) => p.g === part), axes = Object.keys(P.axes);
      let src = null;
      if (v === "own") src = await rcBase(rd.weapon);
      else if (v.startsWith("gun:")) src = await rcBase(v.slice(4));
      for (const ax of axes) {
        let rows, rec, delay = 0.1;
        if (src) { rows = clone(src[g][ax] || []); rec = clone(((src[g + "Recovery"] || {})[ax] || {}).layers || []); delay = ((src[g + "Recovery"] || {})[ax] || {}).delay ?? 0.1; }
        else {
          const pr = RD_PRESETS[v], b = RD_PRESET_BASE[part][ax];
          rows = pr.rows || !b ? [] : [[+(Math.min(3, b[0] * (pr.damp ? pr.damp / 0.8 : 1))).toFixed(3), +(b[1] * (pr.fast || 1) * (pr.slow || 1)).toFixed(2), +(b[2] * pr.k).toFixed(3), +(b[3] * pr.k).toFixed(3)]];
          if (pr.damp && rows.length) rows[0][0] = pr.damp;
          rec = rows.map((r) => [0.85, Math.max(10, Math.min(30, r[1] * 0.8))].map((x) => +x.toFixed(2)));
        }
        while (rec.length < rows.length) rec.push(rows[rec.length].slice(0, 2));
        rd.recoil[g][ax] = rows;
        rd.recoil[g + "Recovery"][ax] = { layers: rec.slice(0, rows.length), delay };
      }
      rdRenderParts(); partEdit();
    }
  });
  $("rdParts").addEventListener("click", (e) => {
    const add = e.target.closest("[data-rdpadd]"), del = e.target.closest("[data-rdpdel]");
    if (add) {
      const [part, ax] = add.dataset.rdpadd.split("|"), g = rdG(part);
      const fire = rd.recoil[g][ax] || (rd.recoil[g][ax] = []), rec = rd.recoil[g + "Recovery"][ax] || (rd.recoil[g + "Recovery"][ax] = { layers: [], delay: 0.1 });
      while (rec.layers.length < fire.length) rec.layers.push(fire[rec.layers.length].slice(0, 2));
      const b = (RD_PRESET_BASE[part] || {})[ax] || [0.8, 20, 0, 0];
      fire.push(fire.length ? [...fire[fire.length - 1].slice(0, 2), 0, 0] : [b[0], b[1], 0, 0]);
      rec.layers.push([0.85, 15]);
      rdRenderParts(); partEdit();
    } else if (del) {
      const [part, ax, i] = del.dataset.rdpdel.split("|"), g = rdG(part);
      rd.recoil[g][ax].splice(+i, 1);
      const rec = rd.recoil[g + "Recovery"][ax];
      if (rec && rec.layers.length > +i) rec.layers.splice(+i, 1);
      rdRenderParts(); partEdit();
    }
  });
  $("rdFit").addEventListener("click", () => rdRunFit(false));
  $("rdApply").addEventListener("click", async () => {
    if (rd.weapon !== state.weapon) { toast("The range's gun changed — open the designer again."); return; }
    await rcEdit((r) => rdMergeInto(r));
    rc.stance = rd.stance; rc.setStance(rc.stance); rc.group = "CameraBody"; rc.setGroup(rc.group);
    closeModal("rdModal"); showTab("recoil"); renderRecoilTab();
    toast("New recoil in use — the range and the pattern use it now.", 3500);
  });
  $("rdTest").addEventListener("click", rdStartTest);
  $("rdTestAgain").addEventListener("click", () => fireMag());
  $("rdTestKeep").addEventListener("click", () => rdEndTest(true));
  $("rdTestBack").addEventListener("click", () => { rdEndTest(false); openDesigner(); });
}

;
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

;
/* RecoilSim front-end — the Diff window: a changelog prod -> test place, in the
   layout the community writes its test place changelogs in (the engine's diff.rs makes it). */
"use strict";

const diff = { data: null, text: "", mode: "diff", old: "" };

function diffDate(iso) {
  const d = iso ? new Date(iso) : null;
  return d && !Number.isNaN(+d) ? `${String(d.getUTCMonth() + 1).padStart(2, "0")}/${String(d.getUTCDate()).padStart(2, "0")}/${d.getUTCFullYear()}` : "unknown date";
}
function diffText(d, opt) {
  const keep = ([tag]) => !tag || (tag === "recoil" ? opt.recoil : opt.visual);
  const out = ["PHANTOM FORCES - TEST PLACE UPDATE", `\t(${diffDate(d.new.date)})`, "", "", "📢 DISCLAIMER: ❗",
    "This changelog is not made by the developers. RecoilSim generated it by comparing the game's data:",
    `prod from ${diffDate(d.old.date)} and the test place from ${diffDate(d.new.date)}. It only knows what's in that data, so changes to code,`,
    "maps or sounds aren't listed, and how strongly recoil changed comes from simulated sprays.",
    "Diff generated by RecoilSim: https://qrhrqiohj.github.io/PFRecoilSim/", "", "", "", "", "📝 CONTENT CHANGES 📝"];
  let n = 0;
  for (const s of d.sections) {
    const es = s.entries.map((e) => [e.name, e.lines.filter(keep).map((l) => l[1])]);
    // attachment headings whose every change is switched off go too
    for (const e of es) e[1] = e[1].filter((l, i, a) => !l.startsWith("⇒⇒⇒") || (a[i + 1] || "").startsWith("\t"));
    const shown = es.filter((e) => e[1].length);
    if (!shown.length) continue;
    out.push("", "", "", `======  ${s.title}  ======`, "");
    shown.forEach(([name, lines]) => { n++; out.push("", name, ...lines, ""); });
  }
  if (!n) out.push("", "", "No differences.");
  const misc = d.misc.filter(keep);
  if (misc.length) out.push("", "", "", "", "", "🐛 MISC. CHANGES & BUG FIXES 🐛", "", ...misc.map((l) => l[1]));
  return { text: `${out.join("\n")}\n`, n };
}
function drawDiff() {
  if (!diff.data) return;
  const opt = { recoil: $("diffRecoil").checked, visual: $("diffVisual").checked };
  $("ddPanel").hidden = diff.mode !== "input";
  $("diffText").hidden = diff.mode === "input";
  $("diffDD").classList.toggle("on", diff.mode !== "diff");
  $("diffDD").textContent = diff.mode === "diff" ? "Diff diff" : "Back to the diff";
  for (const id of ["diffCopy", "diffSave"]) $(id).disabled = diff.mode === "input";
  if (diff.mode === "input") { $("diffInfo").textContent = ""; return; }
  if (diff.mode === "result") {
    // the whole current changelog, then what the toggles say for both
    const now = diffText(diff.data, { recoil: true, visual: true }).text;
    const want = { recoil: opt.recoil, looks: opt.visual };
    let r;
    try { r = diffDiffText(diff.old, now, want); } catch (e) { diff.mode = "input"; drawDiff(); $("ddErr").textContent = e.message; return; }
    diff.text = r.text;
    $("diffText").textContent = r.text;
    $("diffInfo").textContent = `Diff diff · ${r.changed} changes · test ${r.was} → test ${r.now}`;
    return;
  }
  const { text, n } = diffText(diff.data, opt);
  diff.text = text;
  $("diffText").textContent = text;
  $("diffInfo").textContent = `${n} guns and attachments · prod ${diffDate(diff.data.old.date)} → test ${diffDate(diff.data.new.date)}`;
}
/* ------------------------------------------------------------------ diff diff
   An older changelog (pasted, or a .txt) against the current one: what this test place
   update changed compared with the one before. Both are read as text, so a changelog
   written by hand in the same layout works too. Each change line is matched by its gun,
   its attachment heading and what it's about (the stat), whatever its numbers say. */
const DD_MARKS = /^(🟢|🔴|⚪|⭐|\(ℹ️?\)|·)\s*/u;
const DD_TAGS = /(\s*(⭐NEW⭐|🔒SUPERTESTER ONLY🔒))+\s*$/u;  // a heading's tags
const DD_LOOKS = /^⚪ (Updated description|Updated model|Updated animations|Updated looks|Adjusted how|Adjusted model)/u;
function ddWidth(s) {
  let w = 0;
  for (const ch of s) {
    if (ch === "\t") w = (Math.floor(w / 8) + 1) * 8;
    else if (ch !== "️") w += "🟢🔴⚪⭐🔵📢❗".includes(ch) ? 2 : 1;
  }
  return w;
}
function ddLine(mark, text, detail, indent) {
  let s = "\t".repeat(indent) + (mark === "·" ? `· ${text}${detail ? `: ${detail}` : ""}` : `${mark} ${text}`);
  if (detail && detail.startsWith("[") && mark !== "·") return `${s} ${detail}`;
  if (detail && mark !== "·") {
    s += "\t";
    while (ddWidth(s) < 56) s += "\t";
    s += `(${detail})`;
  }
  return s;
}
function ddKey(mark, text) {
  if (mark === "·") return `· ${text.toLowerCase()}`;
  return text.toLowerCase().replace(/[!.]+/g, " ")
    // "Bullets now have random spread", "No longer adds random spread", "Increased spread": one stat
    .replace(/^\s*(bullets now have random|no longer has|no longer adds random|now adds random|adds random|removes) (spread|center spread)\b/, "$2")
    .replace(/\b(slightly|significantly|increased|decreased|increases|decreases|changed|changes|adjusted|adjusts|now|no longer)\b/g, " ")
    .replace(/\s+/g, " ").trim();
}
/* raw recoil, as diff.py names it: "aimCameraBodyRecovery" -> "aim camera recovery"; the
   numbers of a spring: damping, speed, mean (the climb), variance (the spread) */
const DD_COLS = ["damping", "speed", "mean", "variance"];
const DD_PARTS = { CameraBody: "camera", Rotation: "rotation", Translation: "translation", CameraHead: "head camera" };
function ddRecoilPart(g) {
  const rec = g.endsWith("Recovery"), base = rec ? g.slice(0, -8) : g, part = DD_PARTS[base.slice(3)];
  return /^(aim|hip)/.test(base) && part ? `${base.slice(0, 3)} ${part}${rec ? " recovery" : ""}` : null;
}
/* "aimCameraBody+hipCameraBody.x.1.3" (how changelogs before 4 December wrote an attachment's
   raw recoil) -> [["aim camera x1", "mean"], ["hip camera x1", "mean"]], or null */
function ddOldRecoilPath(t) {
  const segs = t.split(".");
  if (segs.length !== 4) return null;
  const [gs, axs, ls, cs] = segs.map((x) => x.split("+"));
  if (!gs.every(ddRecoilPart) || !axs.every((a) => /^[xyz]$/.test(a)) || !ls.every((l) => /^\d+$/.test(l)) || !cs.every((c) => DD_COLS[c - 1])) return null;
  return gs.flatMap((g) => axs.flatMap((a) => ls.flatMap((l) => cs.map((c) => [`${ddRecoilPart(g)} ${a}${l}`, DD_COLS[c - 1]]))));
}
function parseChangelog(text, opt) {
  const all = text.replace(/^﻿/, "").replace(/\r\n?/g, "\n").split("\n");
  const head = all.slice(0, 12).join("\n").match(/UPDATE\s*\n\s*\((\d{1,2}\/\d{1,2}\/\d{2,4})\)/);
  let i = all.findIndex((l) => l.includes("CONTENT CHANGES"));
  if (i < 0) i = all.findIndex((l) => /^\s*={3,}.+={3,}\s*$/.test(l));
  const out = { date: head ? head[1] : null, entries: new Map(), order: [], lines: 0, dots: false };
  let section = "", entry = null, block = "";
  const getEntry = (name) => {
    const k = `${section}\n${name}`.toUpperCase();
    if (!out.entries.has(k)) { out.entries.set(k, { section, name, lines: new Map(), dots: new Map(), dotParts: new Map(), blocks: new Set(), newBlocks: new Set(), superBlocks: new Set(), isNew: false, isSuper: false }); out.order.push(k); }
    return out.entries.get(k);
  };
  for (const raw of all.slice(Math.max(0, i + 1))) {
    const line = raw.replace(/\s+$/, ""), t = line.trim();
    if (!t) continue;
    let m = t.match(/^={3,}\s*(.+?)\s*={3,}$/);
    if (m) { section = m[1]; entry = null; block = ""; continue; }
    if (t.includes("MISC. CHANGES")) { section = "MISC"; entry = getEntry(""); block = ""; continue; }
    if (t.startsWith("⇒")) {
      block = t.replace(/^⇒+\s*🔵?\s*/u, "").split("\t")[0].replace(DD_TAGS, "").trim();
      if (!entry) entry = getEntry("");
      entry.blocks.add(block.toUpperCase());
      if (t.includes("⭐NEW⭐")) entry.newBlocks.add(block.toUpperCase());
      if (t.includes("SUPERTESTER ONLY")) entry.superBlocks.add(block.toUpperCase());
      continue;
    }
    m = t.match(DD_MARKS);
    if (!m) {
      entry = getEntry(t.split("\t")[0].replace(DD_TAGS, "").trim());
      if (t.includes("⭐NEW⭐")) entry.isNew = true;
      if (t.includes("SUPERTESTER ONLY")) entry.isSuper = true;
      block = "";
      continue;
    }
    if (!entry) entry = getEntry("");
    const mark = m[1].startsWith("(") ? "(ℹ️)" : m[1];
    let rest = t.slice(m[0].length), detail = "", sep = "", kind = "";
    const asIs = rest;
    // a new gun's stat sheet row ("⚪ Fire rate:<tabs>800 RPM"), an unlock line, a list
    // line: matched by what they're about, not by their numbers
    const sheet = mark === "⚪" && rest.match(/^([^:()\t]+:)(\t+)(.+)$/);
    const kills = mark === "⚪" && rest.match(/^([\d,]+) kill requirement!$/);
    const rank = mark === "⚪" && rest.match(/^Unlocks at rank (\d+)!$/);
    const listed = !sheet && rest.match(/^(.*?!)\s*(\[[^\]]*\])$/);  // "Updated animations! [a, b]"
    if (sheet) { rest = sheet[1]; sep = sheet[2]; detail = sheet[3].trim(); kind = "sheet"; }
    else if (kills) { rest = "kill requirement!"; detail = kills[1]; kind = "kills"; }
    else if (rank) { rest = "rank unlock!"; detail = rank[1]; kind = "rank"; }
    else if (listed) { rest = listed[1]; detail = listed[2]; }
    else if (mark === "·") { const k = rest.indexOf(":"); if (k > 0) { detail = rest.slice(k + 1).trim(); rest = rest.slice(0, k).trim(); } }
    else { const d = rest.match(/^(.*?)\s*\(([^()]*)\)\s*$/); if (d && (/->|%|\d/.test(d[2]) || /attachment!$/.test(d[1]))) { rest = d[1].trim(); detail = d[2].trim(); } }
    // the raw recoil numbers, kept even when they're not shown: they tell whether the
    // recoil itself changed
    if (mark === "·") {
      const old = ddOldRecoilPath(rest);
      if (old) {
        for (const [k, col] of old) {
          const dk = `${block.toUpperCase()}\n${k}`, parts = entry.dotParts.get(dk) || new Map();
          parts.set(col, detail);
          entry.dotParts.set(dk, parts);
          const det = DD_COLS.filter((c) => parts.has(c)).map((c) => `${c} ${parts.get(c)}`).join(", ");
          entry.dots.set(dk, det);
          out.dots = true;
          if (!opt.recoil) continue;
          const lk = `${block.toUpperCase()}\n${ddKey("·", k)}`, ex = entry.lines.get(lk);
          if (ex) { ex.detail = det; ex.raw = `${k}: ${det}`; } else { entry.lines.set(lk, { mark, text: k, detail: det, block, sep: "", kind: "", raw: `${k}: ${det}` }); out.lines++; }
        }
        continue;
      }
      entry.dots.set(`${block.toUpperCase()}\n${rest}`, detail);
      out.dots = true;
    }
    if (mark === "·" && !opt.recoil) continue;
    if (!opt.looks && DD_LOOKS.test(`${mark} ${rest}`)) continue;
    let key = `${block.toUpperCase()}\n${ddKey(mark, rest)}`, n = 1;
    while (entry.lines.has(key + (n > 1 ? `#${n}` : ""))) n++;
    if (n > 1) key += `#${n}`;
    entry.lines.set(key, { mark, text: rest, detail, block, sep, kind, raw: asIs });
    out.lines++;
  }
  return out;
}
const ddNum = (v) => { const m = String(v).replace(/,/g, "").match(/-?\d+(\.\d+)?/); return m ? +m[0] : null; };
const ddArrow = (d) => { const p = d.split(/\s*->\s*/); return p.length === 2 ? p : null; };
const ddFlipMark = (m) => (m === "🟢" ? "🔴" : m === "🔴" ? "🟢" : m);
const ddFlipText = (t) => t.replace(/\b(Increase|Decrease)(d|s)\b/g, (w, a, b) => (a === "Increase" ? "Decrease" : "Increase") + b)
  .replace(/\b(increase|decrease)(d|s)\b/g, (w, a, b) => (a === "increase" ? "decrease" : "increase") + b);
/* "72-55 dmg @ 40-180 studs" -> [[72, 40], [55, 180]] */
function ddProfile(s) {
  const m = String(s || "").match(/^([\d.]+(?:-[\d.]+)*) dmg @ ([\d.]+(?:-[\d.]+)*) studs$/);
  if (!m) return null;
  const d = m[1].split("-").map(Number), r = m[2].split("-").map(Number);
  return d.length === r.length ? d.map((v, i) => [v, r[i]]) : null;
}
/* how one damage profile became another, worded like the changelog's own damage lines
   (a port of diff.py damage_changes) */
function ddDamage(a, b, now) {
  const f = (v) => String(+(+v).toFixed(4)), V = (up) => (now ? (up ? "Increases" : "Decreases") : (up ? "Increased" : "Decreased"));
  if (a.length === b.length && a.every((p, i) => p[0] === b[i][0] && p[1] === b[i][1])) return [];
  const prof = (p) => `${p.map((q) => f(q[0])).join("-")} dmg @ ${p.map((q) => f(q[1])).join("-")} studs`;
  const rangeGood = (p, i) => {
    if (i + 1 < p.length && p[i + 1][0] !== p[i][0]) return p[i + 1][0] < p[i][0] ? 1 : -1;
    if (i > 0 && p[i - 1][0] !== p[i][0]) return p[i][0] < p[i - 1][0] ? 1 : -1;
    return 1;
  };
  const out = [];
  if (a.length !== b.length) {
    out.push(["⚪", `${now ? "Changes" : b.length < a.length ? "Simplified" : "Extended"} damage profile!`, `${prof(a)} -> ${prof(b)}`]);
    const falling = (p) => p.every((q, i) => i === 0 || p[i - 1][0] >= q[0]);
    if (a.length > 1 && b.length > 1 && falling(a) && falling(b)) {
      const A = a[a.length - 1], B = b[b.length - 1];
      for (const [nm, x, y] of [["damage0", a[0][0], b[0][0]], [b.length === 2 ? "damage1" : "minimum damage", A[0], B[0]],
        [b.length === 2 ? "range1" : "minimum damage range", A[1], B[1]]]) {
        if (x !== y) out.push([y > x ? "🟢" : "🔴", `${V(y > x)} ${nm}!`, `${f(x)} -> ${f(y)}`]);
      }
    }
    return out;
  }
  a.forEach((p, i) => { if (p[0] !== b[i][0]) out.push([b[i][0] > p[0] ? "🟢" : "🔴", `${V(b[i][0] > p[0])} damage${i}!`, `${f(p[0])} -> ${f(b[i][0])}`]); });
  const moved = a.map((_, i) => i).filter((i) => a[i][1] !== b[i][1]);
  const good = moved.map((i) => (b[i][1] > a[i][1] ? 1 : -1) * rangeGood(b, i));
  if (a.length > 2 && moved.length > 1 && new Set(good).size === 1 && new Set(moved.map((i) => b[i][1] > a[i][1])).size === 1) {
    const seq = (p) => (p[0][1] ? [[0, 0], ...p] : p).map((q) => f(q[1])).join("-");
    out.push([good[0] > 0 ? "🟢" : "🔴", `${V(b[moved[0]][1] > a[moved[0]][1])} ranges!`, `${seq(a)} -> ${seq(b)}`]);
  } else moved.forEach((i, j) => out.push([good[j] > 0 ? "🟢" : "🔴", `${V(b[i][1] > a[i][1])} range${i}!`, `${f(a[i][1])} -> ${f(b[i][1])}`]));
  return out;
}
const DD_DMG = /^(?:Now )?(Increased|Decreased|Increases|Decreases) (damage\d+|range\d+|minimum damage range|minimum damage|ranges)!$/i;
const DD_PROF = /^(Simplified|Extended|Changes|Changed) damage profile!$/i;
const ddBlockLines = (e, B, test) => (e ? [...e.lines].filter(([, l]) => l.block.toUpperCase() === B && l.mark !== "·" && !l.kind && test(l.text)) : []);
/* a test place's damage profile from one changelog's damage lines, given prod's */
function ddTestProfile(ls, prod) {
  const pl = ls.find(([, l]) => DD_PROF.test(l.text));
  if (pl) { const a = ddArrow(pl[1].detail); return a && ddProfile(a[1]); }
  if (!prod) return null;
  const p = prod.map((q) => [...q]);
  for (const [, l] of ls) {
    const what = l.text.match(DD_DMG)[2].toLowerCase(), a = ddArrow(l.detail);
    if (!a) return null;
    if (what === "ranges") {
      const s = a[1].split("-").map(Number), t = s.length === p.length + 1 ? s.slice(1) : s;
      if (t.length !== p.length || t.some(isNaN)) return null;
      t.forEach((r, i) => { p[i][1] = r; });
      continue;
    }
    const at = /^damage\d/.test(what) ? [+what.slice(6), 0] : /^range\d/.test(what) ? [+what.slice(5), 1]
      : [p.length - 1, what === "minimum damage" ? 0 : 1];
    if (!p[at[0]] || p[at[0]][at[1]] !== ddNum(a[0])) return null;  // doesn't fit prod's profile
    p[at[0]][at[1]] = ddNum(a[1]);
  }
  return p;
}
/* a block's damage changes, from test place profile to test place profile: needs a
   profile line in either changelog (that's where prod's profile comes from) */
function ddDamageBlock(o, n, B) {
  const a = ddBlockLines(o, B, (t) => DD_DMG.test(t) || DD_PROF.test(t)), b = ddBlockLines(n, B, (t) => DD_DMG.test(t) || DD_PROF.test(t));
  const pl = [...a, ...b].find(([, l]) => DD_PROF.test(l.text)), pa = pl && ddArrow(pl[1].detail), prod = pa && ddProfile(pa[0]);
  if (!prod) return null;
  const ta = ddTestProfile(a, prod), tb = ddTestProfile(b, prod);
  if (!ta || !tb) return null;
  const now = [...a, ...b].some(([, l]) => /^(Now |Increases|Decreases|Changes)/.test(l.text));
  return { keys: [...a, ...b].map(([k]) => k), lines: ddDamage(ta, tb, now) };
}
/* a block's recoil lines ("Increased recoil climb! (climb +36%)"), from test place to test
   place: the changelogs give each vs prod, so the new one over the old one. When both
   changelogs list the raw recoil numbers and they're the same, the recoil didn't change
   (the % moved with other stats, like fire rate) */
const DD_REC = /^(?:(?:Slightly|Significantly|Now|No longer) )?(increased|decreased|increases|decreases) (hipfire )?recoil(?: (climb|spread))?(?: (?:slightly |a lot )?(?:more|less))?!$/i;
const DD_RECADJ = /^(Adjusted|Adjusts) (hipfire |visual )?recoil( effects)?!$/i;  // "recoil effects": older changelogs' shared attachments
function ddRecoilBlock(o, n, B, dots) {
  const test = (t) => DD_REC.test(t) || DD_RECADJ.test(t), a = ddBlockLines(o, B, test), b = ddBlockLines(n, B, test);
  if (!a.length && !b.length && !(dots && B === "")) return null;
  const now = [...a, ...b].some(([, l]) => /^(?:(?:Slightly|Significantly) )?(Increases|Decreases|Adjusts)/i.test(l.text));
  const lines = [];
  let aimMoved = false;  // like the changelog: hipfire only gets a say when aimed recoil didn't change
  for (const mode of ["aim", "hip"]) {
    const mine = (ls) => ls.filter(([, l]) => /hipfire/i.test(l.text) === (mode === "hip"));
    const la = mine(a), lb = mine(b);
    if (!la.length && !lb.length && !(dots && B === "" && !aimMoved)) continue;
    const vals = (ls) => {
      const v = { climb: 0, spread: 0 };
      for (const [, l] of ls) for (const m of l.detail.matchAll(/(climb|spread) ([+-]?\d+(?:\.\d+)?)%/g)) v[m[1]] = +m[2] / 100;
      return v;
    };
    let moved = null, ra = new Map(), rb = new Map();  // the raw recoil numbers that changed (null: a changelog doesn't list them)
    if (dots) {
      const raw = (e) => new Map(e ? [...e.dots].filter(([k]) => k.startsWith(`${B}\n${mode}`) && /[ A-Z]/.test(k.charAt(B.length + 1 + mode.length))) : []);
      ra = raw(o); rb = raw(n);
      moved = [...new Set([...ra.keys(), ...rb.keys()])].filter((k) => ra.get(k) !== rb.get(k)).map((k) => k.split("\n")[1]);
      if (!moved.length) continue;
      if (mode === "aim") aimMoved = true;
    }
    const va = vals(la), vb = vals(lb), rel = {};
    for (const k of ["climb", "spread"]) {
      rel[k] = (1 + vb[k]) / (1 + va[k]) - 1;
      if (Math.abs(rel[k]) < 0.015) rel[k] = 0;
    }
    const pre = mode === "hip" ? "hipfire " : "";
    if (!rel.climb && !rel.spread) {
      // the spray didn't move: only the look of it (translation, head camera), or nothing
      // anyone would notice
      const txt = (ls) => ls.map(([, l]) => l.text).sort().join("\n");
      const pctOf = (k) => /%/.test(`${ra.get(`${B}\n${k}`) || ""} ${rb.get(`${B}\n${k}`) || ""}`);
      const shared = moved && moved.length && moved.every(pctOf) && ddSharedRecoil(moved, ra, rb, B);
      if (shared) lines.push(shared);
      else if (moved && moved.every((k) => / (translation|head camera) |^(aim|hip)(Translation|CameraHead)/.test(k))) lines.push(["⚪", `${now ? "Adjusts" : "Adjusted"} visual recoil!`, ""]);
      else if (txt(la) !== txt(lb) || (!la.length && !lb.length && moved)) lines.push(["⚪", `${now ? "Adjusts" : "Adjusted"} ${[...la, ...lb].every(([, l]) => /visual/i.test(l.text)) ? "visual " : pre}recoil!`, ""]);
      continue;
    }
    const say = (what, r) => {
      const size = Math.abs(r) < 0.12 ? "Slightly " : Math.abs(r) >= 0.35 ? "Significantly " : "";
      const v = now ? (r > 0 ? "Increases" : "Decreases") : (r > 0 ? "Increased" : "Decreased");
      const det = ["climb", "spread"].filter((k) => rel[k] && (what === "recoil" || what === `recoil ${k}`))
        .map((k) => `${k} ${rel[k] > 0 ? "+" : ""}${Math.round(rel[k] * 100)}%`).join(", ");
      return [r > 0 ? "🔴" : "🟢", `${size}${size ? v.toLowerCase() : v} ${pre}${what}!`, det];
    };
    const c = rel.climb, sp = rel.spread;
    if (c && sp && (c > 0) === (sp > 0)) lines.push(say("recoil", Math.abs(c) >= Math.abs(sp) ? c : sp));
    else for (const k of ["climb", "spread"]) if (rel[k]) lines.push(say(`recoil ${k}`, rel[k]));
  }
  return { keys: [...a, ...b].map(([k]) => k), lines };
}
/* an attachment several guns share: which way its raw recoil multipliers moved from test
   place to test place ("aim camera x1: mean -10.7% -> -16.7%"), worded like diff.py
   shared_recoil: the mean (3) is the climb, the variance (4) the spread, smaller is less */
function ddSharedRecoil(moved, ra, rb, B) {
  const pct = (v) => (v === "none" ? 0 : /^[+-]?[\d.]+%$/.test(v) ? parseFloat(v) / 100 : null);
  const ms = [], visual = (k) => / (translation|head camera) /.test(k);
  if (moved.every(visual)) return ["⚪", "Adjusts visual recoil!", ""];
  const pre = moved.some((k) => k.startsWith("aim") && !visual(k)) ? "" : "hipfire ";
  const adjusts = ["⚪", `Adjusts ${pre}recoil!`, ""];
  for (const k of moved) {
    if (visual(k)) continue;
    const A = ddFields(ra.get(`${B}\n${k}`)), Bf = ddFields(rb.get(`${B}\n${k}`));
    for (const c of new Set([...A.keys(), ...Bf.keys()])) {
      const a = A.get(c), b = Bf.get(c);
      const x = pct(a ? a[1] : b ? b[0] : "none"), y = pct(b ? b[1] : a ? a[0] : "none");
      if (x === null || y === null || 1 + x <= 0) return adjusts;
      if (Math.abs(y - x) < 1e-9) continue;
      // the climb (mean) and the spread (variance) of the spring; recovery and the rest: no way to tell
      if (/recovery/.test(k) || (c !== "mean" && c !== "variance")) return adjusts;
      ms.push([c === "mean" ? "climb" : "spread", 1 + x, 1 + y]);
    }
  }
  return ddRecoilWording(ms, pre);
}
/* diff.py recoil_wording: [climb / spread, before, now] multipliers (1 = none) -> a line said
   against what the attachment did before */
function ddRecoilWording(ms, pre) {
  const ups = ms.map(([, p, q]) => q / p - 1), V = (u) => (u ? "Increases" : "Decreases");
  if (!ups.length || (ups.some((v) => v > 0) && ups.some((v) => v < 0))) return ["⚪", `Adjusts ${pre}recoil!`, ""];
  const up = ups[0] > 0, kinds = [...new Set(ms.map(([k]) => k))], big = Math.max(...ups.map(Math.abs));
  const what = kinds.length > 1 ? `${pre}recoil` : `${pre}recoil ${kinds[0]}`, mark = up ? "🔴" : "🟢", one = (v) => Math.abs(v - 1) < 1e-9;
  if (ms.every(([, p]) => one(p))) return [mark, `Now ${V(up).toLowerCase()} ${what}!`, ""];
  if (ms.every(([, , q]) => one(q))) return [mark, `No longer ${V(!up).toLowerCase()} ${what}!`, ""];
  const sides = new Set(ms.map(([, p]) => p > 1));
  if (sides.size === 1 && ms.every(([, p, q]) => (p > 1) === (q > 1) && !one(p) && !one(q))) {
    const more = ms.every(([, p, q]) => Math.abs(q - 1) > Math.abs(p - 1)), less = ms.every(([, p, q]) => Math.abs(q - 1) < Math.abs(p - 1));
    const size = big < 0.12 ? "slightly " : big >= 0.35 ? "a lot " : "";
    if (more || less) return [mark, `${V([...sides][0])} ${what} ${size}${more ? "more" : "less"}!`, ""];
  }
  const size = big < 0.12 ? "Slightly " : big >= 0.35 ? "Significantly " : "";
  return [mark, `${size}${size ? V(up).toLowerCase() : V(up)} ${what}!`, ""];
}
/* the raw recoil numbers of a "·" line: "speed 28 -> 35, variance 1.05 -> 0.75" */
function ddFields(d) {
  const m = new Map([...String(d || "").matchAll(/(\w+) (\S+) -> ([^,\s]+)/g)].map((x) => [x[1], [x[2], x[3]]]));
  const a = !m.size && ddArrow(String(d || ""));
  if (a) m.set("", a);
  return m;
}
const ddField = (k, x, y) => `${k ? `${k} ` : ""}${x} -> ${y}`;
/* a stat sheet row, kill requirement or rank unlock that moved, as the changelog's own
   change lines: 🟢 better / 🔴 worse / ⚪ neither, the damage split per point */
const DD_SHEET = { "fire rate": 1, "reload time": -1, "penetration": 1, "suppression": 1, "muzzle velocity": 1,
  "spread": -1, "center spread": -1, "pellet count": 1, "walkspeed": 1, "aiming speed": 1, "unaiming speed": 1,
  "equip speed": 1, "unequip speed": 1, "sprint transition speed": 1, "unsprint transition speed": 1 };
function ddMove(label, a, b, better, x, y) {
  if (x === null || y === null || x === y || !better) return ["⚪", `Changed ${label}!`, `${a} -> ${b}`];
  const up = y > x;
  return [(up ? better : -better) > 0 ? "🟢" : "🔴", `${up ? "Increased" : "Decreased"} ${label}!`, `${a} -> ${b}`];
}
function ddKindChanges(l, a, b) {
  if (l.kind === "kills") return [ddMove("kill requirement", a, b, -1, ddNum(a), ddNum(b))];
  if (l.kind === "rank") return [ddMove("rank unlock", a, b, -1, ddNum(a), ddNum(b))];
  const label = l.text.replace(/:$/, "").trim().toLowerCase();
  if (label === "damage") {
    const pa = ddProfile(a), pb = ddProfile(b);
    if (pa && pb) return ddDamage(pa, pb, false);
    return [["⚪", "Changed damage profile!", `${a} -> ${b}`]];
  }
  if (label === "multipliers") {
    const parts = (s) => Object.fromEntries([...s.matchAll(/(\w+) x([\d.]+)/g)].map((m) => [m[1], m[2]]));
    const A = parts(a), B = parts(b), keys = Object.keys(B);
    if (keys.length && keys.every((k) => k in A)) {
      return keys.filter((k) => A[k] !== B[k]).map((k) => ddMove(`${k} multi`, `x${A[k]}`, `x${B[k]}`, 1, +A[k], +B[k]));
    }
  }
  if (label === "ammo") {
    const ma = a.match(/^(.*?),\s*(\d+)\s*\+\s*(\d+)$/), mb = b.match(/^(.*?),\s*(\d+)\s*\+\s*(\d+)$/);
    if (ma && mb) {
      const out = [];
      if (ma[1] !== mb[1]) out.push(["⚪", "Changed ammo type!", `${ma[1]} -> ${mb[1]}`]);
      if (ma[2] !== mb[2]) out.push(ddMove("magazine size", ma[2], mb[2], 1, +ma[2], +mb[2]));
      if (ma[3] !== mb[3]) out.push(ddMove("ammo reserve", ma[3], mb[3], 1, +ma[3], +mb[3]));
      return out;
    }
  }
  return [ddMove(label, a, b, DD_SHEET[label] || 0, ddNum(a), ddNum(b))];
}
/* one stat's change from the old update's value to the new one's (a list of lines when
   a damage profile moved: each point that changed, not the whole profile again) */
function ddChange(o, n) {
  if (n.mark === "·") {
    // per number: the old test place's value -> the new one's (prod's where a side doesn't list it)
    const A = ddFields(o.detail), B = ddFields(n.detail);
    if (!A.size || !B.size) return ["·", n.text, `was ${o.detail}, now ${n.detail}`];
    const parts = [];
    for (const k of new Set([...A.keys(), ...B.keys()])) {
      const x = A.has(k) ? A.get(k)[1] : B.get(k)[0], y = B.has(k) ? B.get(k)[1] : A.get(k)[0];
      if (x !== y) parts.push(ddField(k, x, y));
    }
    return parts.length ? ["·", n.text, parts.join(", ")] : null;
  }
  const ao = ddArrow(o.detail), an = ddArrow(n.detail);
  if (ao && an && ao[1] === an[1]) return null;  // the test place's value is the same (only what it's measured from moved)
  if (ao && an) {
    const pa = ddProfile(ao[1]), pb = ddProfile(an[1]);
    if (pa && pb) { const ls = ddDamage(pa, pb, false); if (ls.length) return ls; }
    const x = ddNum(ao[1]), y = ddNum(an[1]), lx = ddNum(an[0]);
    if (x !== null && y !== null && lx === null && x !== y) {
      // from nothing in prod ("Bullets now have random center spread! (none -> 0.01)"):
      // worded by the stat it's about
      const t = n.text.toLowerCase(), label = Object.keys(DD_SHEET).sort((p, q) => q.length - p.length).find((s) => t.includes(s));
      if (label) return ddMove(label, ao[1], an[1], DD_SHEET[label], x, y);
    }
    if (x !== null && y !== null && lx !== null && x !== y) {
      const same = (y > x) === (y > lx);  // still moving the way the line says (vs prod)
      return [same ? n.mark : ddFlipMark(n.mark), same ? n.text : ddFlipText(n.text), `${ao[1]} -> ${an[1]}`];
    }
    return [n.mark, n.text, `${ao[1]} -> ${an[1]}`];
  }
  // a list ("Updated animations! [a, b]"): what's new in it
  const lo = /^\[.*\]$/.test(o.detail) && o.detail.slice(1, -1).split(/,\s*/), ln = /^\[.*\]$/.test(n.detail) && n.detail.slice(1, -1).split(/,\s*/);
  if (lo && ln) {
    const added = ln.filter((x) => !lo.includes(x)), gone = lo.filter((x) => !ln.includes(x));
    if (!added.length && !gone.length) return null;
    return [n.mark, n.text, `[${added.join(", ")}]${gone.length ? ` (no longer: ${gone.join(", ")})` : ""}`];
  }
  if (/^Added .* attachment!$/.test(n.text) && (!o.detail || !n.detail)) return null;  // same thing, said with / without its slots
  if (o.text === n.text && !o.detail) return [n.mark, n.text, n.detail];
  if (o.text === n.text && !n.detail) return [n.mark, n.text, `was ${o.detail}`];
  if (o.text === n.text) return [n.mark, n.text, `was ${o.detail}, now ${n.detail}`];
  return [n.mark, n.text, n.detail ? `${n.detail}; before: ${o.text}${o.detail ? ` (${o.detail})` : ""}` : `before: ${o.text}`];
}
/* a change the old update had and this one doesn't: back to prod's */
function ddUndone(o) {
  if (o.mark === "·") {
    const A = ddFields(o.detail);
    return ["·", o.text, A.size ? `${[...A].map(([k, [x, y]]) => ddField(k, y, x)).join(", ")}, back to prod` : `back to prod's (was ${o.detail})`];
  }
  const a = ddArrow(o.detail);
  if (a && ddNum(a[0]) !== null && ddNum(a[1]) !== null) return [ddFlipMark(o.mark), ddFlipText(o.text), `${a[1]} -> ${a[0]}, back to prod`];
  return ["⚪", `Undone: ${o.text}`, a ? `${a[1]} -> ${a[0]}, back to prod` : o.detail];
}
/* lines are ordered like the changelog (diff.py ordered()): neutral, better, worse, then
   the raw recoil numbers; within each, in the order the changelogs list them (a line
   that changed colour moves to its new group, a split damage profile to its points') */
const ddGroup = (mark) => (mark === "🟢" ? 1 : mark === "🔴" ? 2 : mark === "·" ? 3 : 0);
/* the community's stat order (diff.py ORDER), to place a line the new changelog doesn't
   have ("back to prod") among the ones it has */
const DD_RANK = [[/recoil/, 0], [/minimum damage range|range\d|\branges\b/, 2], [/damage/, 1], [/head multi/, 3],
  [/torso multi/, 4], [/limb multi/, 5], [/pellet count/, 6], [/minimum fire rate/, 8], [/fire rate ramp/, 9],
  [/fire ?rate cap/, 10], [/burst fire rate/, 11], [/aimed fire rate/, 12], [/fire rate/, 7], [/penetration/, 13],
  [/muzzle velocity/, 14], [/reload/, 15], [/magazine size/, 16], [/ammo reserve/, 17], [/suppression/, 18],
  [/center spread/, 20], [/spread/, 19], [/aiming walkspeed/, 22], [/walkspeed/, 21], [/unequip speed/, 24],
  [/equip speed/, 23], [/unequip time/, 26], [/equip time/, 25], [/unaiming speed/, 28], [/aiming speed/, 27],
  [/unsprint/, 30], [/sprint transition/, 29]];
function ddRank(text) {
  const t = text.replace(/^Undone: /, "").toLowerCase();
  const d = t.match(/(?:damage|range)(\d)/), sub = d ? d[1] / 100 : /minimum damage/.test(t) ? 0.09 : 0;
  for (const [re, r] of DD_RANK) if (re.test(t)) return r + sub;
  return 99;
}
/* a heading with its tags, as the changelog writes them */
const ddTags = (name, isNew, sup) => {
  const t = [isNew && "⭐NEW⭐", sup && "🔒SUPERTESTER ONLY🔒"].filter(Boolean);
  return t.length ? `${name}\t\t\t${t.join(" ")}` : name;
};
function diffDiffText(oldText, newText, opt) {
  const A = parseChangelog(oldText, opt), B = parseChangelog(newText, opt), dots = A.dots && B.dots;
  if (!A.lines) throw new Error("No changelog lines found in that text. Paste a whole changelog, from its sections (====== ASSAULT RIFLES ======) on.");
  const byName = (P) => { const m = new Map(); for (const k of P.order) { const e = P.entries.get(k); m.set(e.name.toUpperCase(), e); } return m; };
  const oldBy = byName(A), newBy = byName(B), sections = new Map();
  const put = (sec, name, lines) => { if (!lines.length) return; if (!sections.has(sec)) sections.set(sec, []); sections.get(sec).push([name, lines]); };
  let changed = 0;
  const entryLines = (o, n) => {
    const out = [], blocks = new Map([["", []]]);
    const add = (block, l, at) => {
      if (!blocks.has(block)) blocks.set(block, []);
      const ls = blocks.get(block);
      if (ls.some((x) => x[0] === l[0] && x[1] === l[1] && x[2] === l[2])) return null;  // said already
      ls.push([...l, at]); changed++;
      return ls[ls.length - 1];
    };
    // damage and recoil % lines are worked out per block, from both changelogs together
    const done = new Set(), late = [], index = new Map([...(n ? n.lines.keys() : [])].map((k, j) => [k, j + 1]));
    const names = new Map();
    for (const e of [n, o]) if (e) for (const l of e.lines.values()) if (!names.has(l.block.toUpperCase())) names.set(l.block.toUpperCase(), l.block);
    for (const block of names.values()) if (!blocks.has(block)) blocks.set(block, []);
    for (const [B, block] of names) {
      for (const r of [ddRecoilBlock(o, n, B, dots), ddDamageBlock(o, n, B)]) {
        if (!r) continue;
        r.keys.forEach((k) => done.add(k));
        const at = Math.min(...r.keys.map((k) => index.get(k) || Infinity));
        for (const l of r.lines) { if (at < Infinity && l[0] === "⚪") add(block, l, at); else late.push([block, l]); }
      }
    }
    let i = 0;
    for (const [k, l] of (n ? n.lines : [])) {
      const p = o && o.lines.get(k);
      i++;
      if (done.has(k)) continue;
      if (!p) add(l.block, l.kind ? [l.mark, l.raw, ""] : [l.mark, l.text, l.detail], i);
      else if (l.kind && p.kind === l.kind) {
        // the gun / attachment was already new in the earlier changelog: its sheet
        // values that moved are ordinary changes now
        if (p.detail !== l.detail) for (const x of ddKindChanges(l, p.detail, l.detail)) add(l.block, x, i);
      }
      else if (p.text !== l.text || p.detail !== l.detail) {
        const r = ddChange(p, l);
        if (r) for (const x of Array.isArray(r[0]) ? r : [r]) { if (ddGroup(x[0]) === ddGroup(l.mark)) add(l.block, x, i); else late.push([l.block, x]); }
      }
    }
    // lines only the old changelog has go before the first line of their colour with a
    // later stat, or after the last one
    for (const [k, p] of (o ? o.lines : [])) if (!(n && n.lines.has(k)) && !done.has(k)) late.push([p.block, p.kind ? ["⚪", `Undone: ${p.raw}`, ""] : ddUndone(p)]);
    for (const [block, u] of late) {
      const ls = blocks.get(block) || [], r = ddRank(u[1]);
      const same = ls.filter((x) => !x.undone && ddGroup(x[0]) === ddGroup(u[0]));
      const after = same.filter((x) => ddRank(x[1]) > r).map((x) => x[3]);
      const x = add(block, u, after.length ? Math.min(...after) - 0.5 : Math.max(0, ...same.map((y) => y[3])) + 0.5);
      if (x) x.undone = true;
    }
    for (const [block, ls] of blocks) {
      if (!ls.length) continue;
      ls.sort((x, y) => ddGroup(x[0]) - ddGroup(y[0]) || x[3] - y[3]);
      // an attachment that's new in this update (not in the earlier changelog) keeps its tag
      const B = block.toUpperCase(), fresh = n && n.newBlocks.has(B) && !(o && o.blocks.has(B));
      if (block) out.push(ddTags(`⇒⇒⇒ 🔵 ${block}`, fresh, n && n.superBlocks.has(B)));
      for (const [mark, text, detail] of ls) out.push(ddLine(mark, text, detail, block ? 1 : 0));
    }
    return out;
  };
  for (const k of B.order) {
    const n = B.entries.get(k), o = oldBy.get(n.name.toUpperCase());
    const lines = entryLines(o, n);
    put(n.section, n.name ? ddTags(n.name, n.isNew && !o, n.isSuper) : n.name, lines);
  }
  for (const k of A.order) {
    const o = A.entries.get(k);
    if (newBy.has(o.name.toUpperCase())) continue;
    const lines = entryLines(o, null);
    if (lines.length && o.name && o.section !== "MISC") lines.unshift(ddLine("⚪", "No changes in this update any more: back to how it is in prod", "", 0));
    put(o.section, o.name, lines);
  }
  const was = A.date || "the previous one", now = B.date || "now";
  const out = ["PHANTOM FORCES - TEST PLACE UPDATE", `\t(${now})`, "", "", "📢 DISCLAIMER: ❗",
    "This changelog is not made by the developers. RecoilSim generated it by comparing two test place changelogs:",
    `what changed in the test place from ${was} to ${now}. Numbers are the old test place's -> the new one's;`,
    "\"back to prod\" means a change from the earlier test place was taken out again.",
    "Diff generated by RecoilSim: https://qrhrqiohj.github.io/PFRecoilSim/", "", "", "", "", "📝 CONTENT CHANGES 📝"];
  let misc = null;
  for (const [sec, entries] of sections) {
    if (sec === "MISC") { misc = entries; continue; }
    if (sec) out.push("", "", "", `======  ${sec}  ======`, "");
    for (const [name, lines] of entries) out.push("", ...(name ? [name] : []), ...lines, "");
  }
  if (misc) out.push("", "", "", "", "", "🐛 MISC. CHANGES & BUG FIXES 🐛", "", ...misc.flatMap(([, ls]) => ls));
  if (!changed) out.push("", "", "Nothing changed between the two.");
  return { text: `${out.join("\n")}\n`, changed, was, now };
}
function setDiffFull(on) {
  $("diffModal").classList.toggle("full", on);
  $("diffFull").classList.toggle("on", on);
  $("diffFull").title = on ? "Exit full screen (F)" : "Full screen (F)";
}
function toggleDiffFull() {
  prefs.diffFull = !$("diffModal").classList.contains("full");
  savePrefs();
  setDiffFull(prefs.diffFull);
}
async function openDiff() {
  setDiffFull(!!prefs.diffFull);
  openModal("diffModal");
  const ready = (on) => ["diffCopy", "diffSave"].forEach((id) => { $(id).disabled = !on; });
  if (diff.data) return;
  ready(false);
  $("diffInfo").textContent = "";
  $("diffText").textContent = "Comparing prod and the test place…";
  try {
    diff.data = await api("/api/diff", {}, undefined, 180000);
    ready(true);
    drawDiff();
  } catch (e) { $("diffText").textContent = `Couldn't make the changelog: ${e.message}`; }
}
function wireDiff() {
  $("diffOpen").addEventListener("click", openDiff);
  $("diffClose").addEventListener("click", () => closeModal("diffModal"));
  $("diffFull").addEventListener("click", toggleDiffFull);
  $("diffModal").addEventListener("mousedown", (e) => { if (e.target === $("diffModal")) closeModal("diffModal"); });
  for (const id of ["diffRecoil", "diffVisual"]) $(id).addEventListener("change", drawDiff);
  $("diffDD").addEventListener("click", () => {
    diff.mode = diff.mode === "diff" ? "input" : "diff";
    drawDiff();
    if (diff.mode === "input") { $("ddErr").textContent = ""; $("ddText").focus(); }
  });
  const compare = () => {
    if (!$("ddText").value.trim()) { $("ddErr").textContent = "Paste the older changelog first."; return; }
    diff.old = $("ddText").value;
    $("ddErr").textContent = "";
    diff.mode = "result";
    drawDiff();
  };
  $("ddCompare").addEventListener("click", compare);
  $("ddText").addEventListener("keydown", (e) => { if ((e.ctrlKey || e.metaKey) && e.key === "Enter") { e.preventDefault(); compare(); } });
  $("ddFileBtn").addEventListener("click", () => $("ddFile").click());
  $("ddFile").addEventListener("change", async () => {
    const f = $("ddFile").files[0];
    $("ddFile").value = "";
    if (!f) return;
    if (f.size > 5e6) { $("ddErr").textContent = "That file is too big to be a changelog."; return; }
    $("ddText").value = await f.text();
    compare();
  });
  $("diffCopy").addEventListener("click", async () => {
    try { await navigator.clipboard.writeText(diff.text); } catch (e) {
      const r = document.createRange();
      r.selectNodeContents($("diffText"));
      getSelection().removeAllRanges(); getSelection().addRange(r);
      document.execCommand("copy");
    }
    toast("Changelog copied.");
  });
  $("diffSave").addEventListener("click", () => {
    const a = document.createElement("a");
    a.href = URL.createObjectURL(new Blob(["﻿", diff.text], { type: "text/plain;charset=utf-8" }));
    const day = diffDate(diff.data.new.date).replace(/\//g, "-");
    a.download = diff.mode === "result" ? `Phantom Forces test place changes ${day}.txt` : `Phantom Forces changelog ${day}.txt`;
    document.body.appendChild(a); a.click(); a.remove();
  });
}

;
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

;
/* RecoilSim front-end — Best setup finder. Everything that affects the search
   is shown inside the finder itself: its own gun (the range's gun when it
   opens), its own scenario (copied from the range), and per-slot locks and
   exclusions, so nothing elsewhere on the page changes it silently. */
"use strict";

const GOAL_HINTS = {
  accuracy: "Every bullet is scored by how far it lands from where you aim. Lower is better.",
  ttk: "Average time until the target dies, using head / torso / limb damage per bullet.",
  damage: "Average damage a full magazine deals to the target.",
  dps: "Damage per mag divided by how long the mag takes to fire.",
  headshots: "Share of bullets that hit the head.",
  hits: "Share of bullets that hit any body part.",
  stk_torso: "First STK (shots to kill) range, aiming at the torso: the fewest shots that kill at the gun's best range, then how much range that holds over. Shotguns are ranked by how far it holds from point blank; every other gun by the total length of range (a 50–150 sweet spot counts 100; for damage that rises with range, like the KAC SRR, that means the closest start). Pellets count for the part they really hit (head, torso, limb or a miss), every shot. Equal ranges go to the average range, then handling, then recoil (setups that need more than one shot: recoil before handling). Picked automatically for guns that can one-shot the torso (on their own, or with the conversion equipped on the range or locked here), unless it's a single-bullet gun whose limbs take more damage.",
  stk_head: "First STK (shots to kill) range, aiming at the head: the fewest shots that kill at the gun's best range, then how much range that holds over. Shotguns are ranked by how far it holds from point blank; every other gun by the total length of range (a 50–150 sweet spot counts 100; for damage that rises with range, like the KAC SRR, that means the closest start). Pellets count for the part they really hit (head, torso, limb or a miss), every shot. Equal ranges go to the average range, then handling, then recoil (setups that need more than one shot: recoil before handling). Never picked automatically.",
  stk_limb: "First STK (shots to kill) range, aiming at the middle of the legs: the fewest shots that kill at the gun's best range, then how much range that holds over. Shotguns are ranked by how far it holds from point blank; every other gun by the total length of range (a 50–150 sweet spot counts 100; for damage that rises with range, like the KAC SRR, that means the closest start). Pellets count for the part they really hit (head, torso, limb or a miss), every shot. Equal ranges go to the average range, then handling, then recoil (setups that need more than one shot: recoil before handling). Picked automatically for a single-bullet gun that can one-shot and whose limbs take more damage than its torso.",
};
const GOAL_SHORT = { accuracy: "Dist. from aim", ttk: "Avg TTK", damage: "Dmg / mag", dps: "DPS", headshots: "Headshots", hits: "On target", stk_torso: "First STK (torso)", stk_head: "First STK (head)", stk_limb: "First STK (limb)" };
// the export's extra goal; both goal pickers show these when hovering an option
HINT_SETS.goal = Object.assign(GOAL_HINTS, {
  stk_auto: "First STK range on the limbs or the torso, picked per setup: each setup is scored aiming at both and keeps the better (fewer shots, then more range), so e.g. RIP slugs count on the limbs and .50 BMG slugs on the torso. Every gun is ranked this way, one-shot or not; the goal column names the part.",
});
const isStk = (m) => m === "stk_torso" || m === "stk_head" || m === "stk_limb" || m === "stk_auto";  // stk_auto: export only

const finder = { comp: 100, aiming: true, top: 10, metric: "accuracy", tab: "spread", weapon: null, info: null };
let optGroups = null;       // {slot: [{rep, members, no_effect}]} from the server
const optLocks = new Map(); // slot -> attachment locked for the search ("" = empty slot)
let optLocksWeapon = null;
let slotEdit = null;        // {slot, mode: "exclude" | "lock"} — the open slot editor
let setOStance, setOptAim, setOInput;

function finderScenarioState() {
  if (!finder.seeded) return null;
  const on = (id) => ((($(id).querySelector("button.on") || {}).dataset) || {}).v;
  return { distance: $("oDistance").value, aim_point: $("oAimPoint").value, stance: on("oStanceSeg"), input: on("oInputSeg"),
    shots: $("oShots").value, trigger: $("oTrigger").value, health: $("oHealth").value, fps: $("oFps").value, drop: $("oDrop").checked };
}
function finderUiState() {
  return { metric: $("metric").value, oneshotChance: $("oneshotChance").value, optComp: +$("optComp").value, optAiming: finder.aiming, optTop: finder.top, optTab: finder.tab,
    optScenario: finderScenarioState() };
}
function applyFinderUi(u) {
  if (!u) return;
  if (u.metric === "oneshot") u.metric = "stk_torso";  // older saved settings
  if (u.metric && [...$("metric").options].some((o) => o.value === u.metric)) $("metric").value = u.metric;
  if (u.oneshotChance) $("oneshotChance").value = u.oneshotChance;
  if (u.optComp != null) { setRange("optComp", u.optComp); $("optCompVal").textContent = `${u.optComp}%`; }
  if (u.optAiming != null) { finder.aiming = u.optAiming; setOptAim(u.optAiming ? "aim" : "hip"); }
  if (u.optTop != null) setFinderTop(u.optTop);
  if (u.optTab) finder.tab = u.optTab;
  const sc = u.optScenario;
  if (sc && typeof sc === "object") {
    // the finder's own scenario from last time (it no longer follows the range)
    $("oDistance").value = sc.distance || 50;
    if (sc.aim_point) $("oAimPoint").value = sc.aim_point;
    setOStance(sc.stance || "stand"); setOInput(sc.input || "kbm");
    $("oShots").value = sc.shots || ""; $("oTrigger").value = sc.trigger || "";
    $("oHealth").value = sc.health || 100; $("oFps").value = sc.fps || 60; $("oDrop").checked = !!sc.drop;
    finder.seeded = true;
  }
  updateMetricHint();
}
/* how many setups to list: a preset, "All" (0) or the user's own number */
function setFinderTop(n, custom = false) {
  finder.top = n;
  const preset = ["5", "10", "20", "50", "0"].includes(String(n)) && !custom;
  $("optTop").value = preset ? String(n) : "custom";
  $("optTopN").classList.toggle("hidden", preset);
  if (!preset) $("optTopN").value = n;
  updateTopHint();
}
function updateTopHint() {
  $("optTopHint").textContent = finder.top === 0 ? "All lists every distinct setup the search finds; re-running them all with many mags takes longer." : "";
}
function updateMetricHint() {
  finderTieGoal();
  // the description shows when hovering the goal (and each option in its list)
  $("metric").title = GOAL_HINTS[$("metric").value] || "";
  // "counts as a one-shot" only matters for pellets: a single bullet's first shot
  // lands where you aim, so it one-shots every time or never
  $("oneshotRow").classList.toggle("hidden", !isStk($("metric").value) || !finder.showChance);
}
/* The first STK range (torso) goal is picked automatically when the setup being
   searched can kill with one torso shot (shotguns, most snipers…): the bare gun
   with the finder's locks, or — for the gun on the range — what's equipped there
   plus the locks, so equipping or locking a conversion that adds a one-shot
   (slugs, a magnum conversion, a buckshot conversion) selects it; other guns get
   spread. A goal you pick yourself stays until the gun or that answer changes. */
function finderSetup(withEquipped) {
  const atts = withEquipped && finder.weapon === state.weapon ? { ...state.attachments } : {};
  for (const [slot, name] of optLocks) { if (name) atts[slot] = name; else delete atts[slot]; }
  return atts;
}
let goalSeq = 0;
async function refreshGoalOptions() {
  const info = finder.info;
  if (!info) return;
  const seq = ++goalSeq;
  const hp = +$("oHealth").value || 100;
  let lockedPellets = info.pellets || 1;
  // the part a one-shot is aimed at: single bullets go for the torso, or the limbs
  // when those take more damage; pellet guns always aim at the torso and only count
  // when every pellet there kills (their pellets spread onto the limbs anyway).
  // null when it can't be one-shot.
  const partOf = (d, pellets) => {
    if (!d) return null;
    if ((pellets || 1) > 1) return d.torso >= hp - 1e-9 ? "torso" : null;
    const part = d.limb > d.torso + 1e-9 ? "limb" : "torso";
    return d[part] >= hp - 1e-9 ? part : null;
  };
  const canOf = async (atts, locked) => {
    if (!Object.values(atts).some(Boolean)) return partOf(info.oneshot_damage, info.pellets);
    try {
      const r = await api("/api/oneshot_info", { weapon: finder.weapon, attachments: atts, settings: edits() });
      if (locked) lockedPellets = r.pellets;
      return partOf(r.oneshot_damage, r.pellets);
    } catch (e) { return null; }
  };
  const can = (await canOf(finderSetup(false), true)) || (await canOf(finderSetup(true), false));
  if (seq !== goalSeq) return;
  // pellets in the search: the gun with its locks fires pellets, or the search can
  // still pick an attachment that adds them (a buckshot conversion)
  finder.showChance = lockedPellets > 1 || (info.pellet_atts || []).some((a) => !optLocks.has(a.slot) && !exSet(a.slot).has(a.name));
  const m = $("metric");
  // the gun or its one-shot answer changed: pick the matching goal — first STK
  // range (torso) for guns that one-shot, spread otherwise (a goal you choose
  // afterwards stays until one of them changes again)
  const key = `${finder.weapon}|${can}`;
  if (finder.autoKey !== key) {
    finder.autoKey = key;
    m.value = can ? `stk_${can}` : "accuracy";
  }
  updateMetricHint();
}

/* attachment names of the finder's gun (which may not be the range's gun) */
function fLabel(slot, name) {
  const o = ((finder.info && finder.info.attachments[slot]) || []).find((x) => x.name === name);
  return o ? o.displayname : name;
}
/* hover text: the attachment's name with the kills it takes to unlock on this gun */
function fTip(slot, name) {
  if (!name) return "None";
  const o = ((finder.info && finder.info.attachments[slot]) || []).find((x) => x.name === name);
  return o ? `${o.displayname} — ${killLabel(o.kills, o.test)}` : name;
}

function initFinder() {
  for (const [k, m] of Object.entries(state.catalog.metrics)) $("metric").add(new Option(m.label, k));
  $("metric").value = "accuracy";
  for (const o of $("aimPoint").options) $("oAimPoint").add(new Option(o.text, o.value));
  setOStance = seg("oStanceSeg", () => {});
  setOInput = seg("oInputSeg", () => {});
  $("optRestricted").checked = skipRestricted();
  $("optRestricted").addEventListener("change", (e) => setSkipRestricted(e.target.checked));
  setOptAim = seg("optAimSeg", (v) => { finder.aiming = v === "aim"; saveSettings(); });
  updateMetricHint();
  $("metric").addEventListener("change", () => { updateMetricHint(); saveSettings(); });
  $("oneshotChance").addEventListener("change", () => saveSettings());
  $("oHealth").addEventListener("change", refreshGoalOptions);
  $("optComp").addEventListener("input", () => { paintRange($("optComp")); $("optCompVal").textContent = `${$("optComp").value}%`; });
  $("optComp").addEventListener("change", () => saveSettings());
  $("optTop").addEventListener("change", () => {
    const v = $("optTop").value;
    if (v === "custom") { $("optTopN").classList.remove("hidden"); $("optTopN").value = finder.top || 10; $("optTopN").focus(); finder.top = +$("optTopN").value; }
    else setFinderTop(+v);
    updateTopHint(); saveSettings();
  });
  $("optTopN").addEventListener("change", () => { setFinderTop(Math.max(1, Math.round(+$("optTopN").value || 1)), true); saveSettings(); });
  $("optSync").addEventListener("click", () => { syncScenario(true); finder.seeded = true; saveSettings(); toast("Scenario copied from the range."); });
  // the finder's scenario is remembered (session save)
  $("oDistance").closest(".group").addEventListener("change", () => saveSettings());
  $("oDistance").closest(".group").addEventListener("click", (e) => { if (e.target.closest(".seg button")) setTimeout(saveSettings, 0); });
  $("optDefaults").addEventListener("click", openDefaultsEditor);
  $("optOpen").addEventListener("click", () => openFinder());
  $("optGun").addEventListener("click", () => openWeaponPicker($("optGun"), { current: () => finder.weapon, pick: (n) => setFinderWeapon(n) }));
  $("optClose").addEventListener("click", () => closeModal("optModal"));
  $("optFull").addEventListener("click", toggleFinderFull);
  setFinderFull(!!prefs.finderFull);
  $("optModal").addEventListener("mousedown", (e) => { if (e.target === $("optModal")) closeModal("optModal"); });
  $("optBtn").addEventListener("click", runOptimizer);
  $("optStop").addEventListener("click", stopOptimizer);
  $("optSlots").addEventListener("click", onOptSlotClick);
  $("optReset").addEventListener("click", resetFinderSlots);
  paintRange($("optComp"));
}

/* setups with attachments the game doesn't allow together: one switch, in the finder and the export */
function skipRestricted() { return prefs.skipRestricted !== false; }
function setSkipRestricted(on) {
  prefs.skipRestricted = on;
  savePrefs();
  $("optRestricted").checked = on;
}
function setFinderFull(on) {
  $("optModal").classList.toggle("full", on);
  $("optFull").classList.toggle("on", on);
  $("optFull").title = on ? "Exit full screen (F)" : "Full screen (F)";
}
function toggleFinderFull() {
  prefs.finderFull = !$("optModal").classList.contains("full");
  savePrefs();
  setFinderFull(prefs.finderFull);
}
function openFinder() {
  // always starts on the gun that's on the range; change it inside the finder
  finder.weapon = state.weapon;
  finder.info = state.weaponInfo;
  showFinderWeapon();
  // the scenario starts from the range the first time only; after that it keeps
  // what you set here ("Copy from range" takes the range's values again)
  if (!finder.seeded) { syncScenario(); finder.seeded = true; saveSettings(); }
  else syncFireModes(true);
  refreshGoalOptions();
  openModal("optModal");
}
async function setFinderWeapon(name) {
  if (!name || name === finder.weapon) return;
  try {
    finder.info = name === state.weapon ? state.weaponInfo : await api("/api/weapon", { name, settings: edits() });
  } catch (e) { toast(`Couldn't load that gun: ${e.message}`, 3500); return; }
  finder.weapon = name;
  showFinderWeapon();
  refreshGoalOptions();
  syncFireModes(name === state.weapon);
}
function showFinderWeapon() {
  $("optGunName").textContent = finder.info ? finder.info.displayname : "—";
  $("optGunClass").textContent = finder.info ? titleCase(finder.info.class || "") : "";
  buildOptSlots();
  const r = state.optResults[finder.weapon];
  if (r) renderOptResults(r);
  else if (!optJobId) renderEmptyResults();
}
function onWeaponChangedFinder() { /* the finder keeps its own gun while it's open */ }

/* the finder's own scenario: copied from the range on open, edited here only */
function syncScenario(all = false) {
  // on open: range, aim point, stance, health, FPS, fire mode. "Copy from range"
  // also copies sight and recoil control (the finder's own defaults otherwise)
  const s = settings();
  if (all) {
    finder.aiming = s.aiming; setOptAim(s.aiming ? "aim" : "hip");
    setRange("optComp", s.compensation); $("optCompVal").textContent = `${s.compensation}%`;
    saveSettings();
  }
  $("oDistance").value = s.distance;
  $("oAimPoint").value = s.aim_point;
  setOStance(s.stance);
  setOInput(s.controller ? "pad" : "kbm");
  $("oShots").value = s.shots || "";
  $("oTrigger").value = s.trigger_rpm || "";
  $("oHealth").value = s.health;
  $("oFps").value = String(s.fps);
  syncFireModes(finder.weapon === state.weapon);
}
function syncFireModes(sameGun) {
  const modes = (finder.info && finder.info.firemodes) || ["AUTO"];
  $("oFiremode").innerHTML = modes.map((m, i) => `<option value="${i}">${esc(prettyMode(m))}</option>`).join("");
  const cur = sameGun ? modes.indexOf(currentModeLabel()) : -1;
  $("oFiremode").value = String(Math.max(0, cur));
}
function finderSettings() {
  const base = settings();
  const fmSel = $("oFiremode");
  const modes = (finder.info && finder.info.firemodes) || [];
  const stance = ($("oStanceSeg").querySelector("button.on") || {}).dataset;
  return {
    ...base,
    shots: +$("oShots").value > 0 ? Math.round(+$("oShots").value) : null,
    trigger_rpm: +$("oTrigger").value > 0 ? +$("oTrigger").value : null,
    controller: (($("oInputSeg").querySelector("button.on") || {}).dataset || {}).v === "pad",
    distance: +$("oDistance").value || base.distance,
    aim_point: $("oAimPoint").value || base.aim_point,
    stance: stance ? stance.v : base.stance,
    firemode_index: +fmSel.value || 0,
    firemode_label: modes[+fmSel.value || 0] || null,
    health: +$("oHealth").value || base.health,
    fps: clampFps($("oFps").value),
    drop: $("oDrop").checked,
    compensation: +$("optComp").value,
    aiming: finder.aiming,
    oneshot_chance: finder.showChance ? +$("oneshotChance").value || 80 : null,
  };
}

/* ------------------------------------------------------------------ slots: exclude / lock */
async function buildOptSlots() {
  if (optLocksWeapon !== finder.weapon) { optLocks.clear(); optLocksWeapon = finder.weapon; slotEdit = null; }
  $("optSlots").innerHTML = `<p class="hint">Loading attachments…</p>`;
  const w = finder.weapon;
  try {
    const g = await api("/api/attachment_groups", { weapon: w, settings: edits() });
    if (w !== finder.weapon) return;
    optGroups = g;
  } catch (e) { $("optSlots").innerHTML = `<p class="error">${esc(e.message)}</p>`; return; }
  renderOptSlots();
  renderSlotEditor();
}
/* exclusions: per gun; a gun nobody has edited uses the default list (joke /
   novelty attachments), the same list the every-gun export starts from */
function defaultExcludesFor(weapon, info) {
  const tokens = defaultTokenList();
  const names = new Set(tokens.filter((t) => !t.includes("::")).concat(tokens.filter((t) => t.startsWith(`${weapon}::`)).map((t) => t.slice(weapon.length + 2))));
  const out = {};
  const atts = (info || (weapon === finder.weapon ? finder.info : state.weaponInfo) || {}).attachments || {};
  for (const slot of SLOTS) {
    const l = (atts[slot] || []).map((o) => o.name).filter((n) => names.has(n));
    if (l.length) out[slot] = l;
  }
  return out;
}
function excludesFor(weapon) { return state.excludes[weapon] || defaultExcludesFor(weapon); }
function exSet(slot) { return new Set(excludesFor(finder.weapon)[slot] || []); }
function finderIsClear() {
  return !optLocks.size && !Object.values(excludesFor(finder.weapon)).some((l) => l.length);
}
function resetFinderSlots() {
  // first press: search everything (no exclusions, no locks); pressed again
  // when nothing is excluded: back to the default exclusions
  if (finderIsClear()) {
    delete state.excludes[finder.weapon];
    toast("Default exclusions are back.");
  } else {
    state.excludes[finder.weapon] = {};
    optLocks.clear();
    toast("Every attachment is searched. Press again for the default exclusions.");
  }
  slotEdit = null;
  store();
  renderOptSlots(); renderSlotEditor();
  refreshGoalOptions();
}
function exCount(slot) {
  const groups = (optGroups && optGroups[slot]) || [];
  const ex = exSet(slot);
  return groups.filter((g) => (g.rep === null ? ex.has("") : g.members.every((m) => ex.has(m)))).length;
}
function renderOptSlots() {
  $("optReset").textContent = finderIsClear() ? "Restore default exclusions" : "Reset all";
  $("optSlots").innerHTML = SLOTS.map((slot) => {
    const groups = (optGroups && optGroups[slot]) || [];
    const n = ((finder.info && finder.info.attachments[slot]) || []).length;
    const locked = optLocks.has(slot);
    const lock = optLocks.get(slot);
    const effect = groups.filter((g) => !g.no_effect).length;
    const exN = exCount(slot);
    const open = slotEdit && slotEdit.slot === slot ? slotEdit.mode : "";
    const status = !n ? "No attachments" : locked ? `Locked: <b>${lock ? esc(fLabel(slot, lock)) : "empty"}</b>`
      : `Searching ${effect} option${effect === 1 ? "" : "s"}`;
    return `<div class="oslot ${open ? "open" : ""} ${locked ? "kept" : ""}">
      <div class="oslot-top"><span class="nm">${slot}</span></div>
      <div class="oslot-sub">${status}</div>
      <div class="oslot-btns">
        <button class="btn small ${open === "exclude" ? "on" : ""} ${exN ? "has" : ""}" data-edit="exclude" data-slot="${slot}" ${n && !locked ? "" : "disabled"} title="Leave attachments out of this slot's search">${icon("x")}Exclude${exN ? ` (${exN})` : ""}</button>
        <button class="btn small ${open === "lock" ? "on" : ""} ${locked ? "lk" : ""}" data-edit="lock" data-slot="${slot}" ${n ? "" : "disabled"} title="Search with this slot fixed to one attachment">${icon("lock")}${locked ? "Locked" : "Lock"}</button>
      </div>
    </div>`;
  }).join("");
}
function onOptSlotClick(e) {
  const b = e.target.closest("[data-edit]");
  if (!b || b.disabled) return;
  const same = slotEdit && slotEdit.slot === b.dataset.slot && slotEdit.mode === b.dataset.edit;
  slotEdit = same ? null : { slot: b.dataset.slot, mode: b.dataset.edit };
  renderOptSlots(); renderSlotEditor();
}
function renderSlotEditor(filter = "") {
  const box = $("exEditor");
  if (!slotEdit || !optGroups) { box.classList.add("hidden"); return; }
  box.classList.remove("hidden");
  const { slot, mode } = slotEdit;
  const f = norm(filter);
  const done = () => { slotEdit = null; renderOptSlots(); renderSlotEditor(); };
  const rerender = () => { renderOptSlots(); renderSlotEditor($("exSearch").value); refreshGoalOptions(); };
  if (mode === "lock") {
    const opts = (finder.info.attachments[slot] || []).filter((o) => !f || norm(o.displayname).includes(f) || norm(o.category).includes(f));
    const cur = optLocks.has(slot) ? optLocks.get(slot) : null;
    const eq = finder.weapon === state.weapon ? state.attachments[slot] : undefined;
    box.className = "exeditor lockmode";
    box.innerHTML = `<div class="exhead"><h4>Lock the ${slot.toLowerCase()} slot <span class="hint">· the search keeps this attachment and tries everything else around it</span></h4>
        <input id="exSearch" placeholder="Filter…" value="${esc(filter)}"><button class="btn small primary" id="exClose">Done</button></div>
      <div class="chips">
        <span class="chip ${cur === null ? "on" : ""}" data-lockv="__search">Don't lock (search all)</span>
        <span class="chip empty ${cur === "" ? "lk" : ""}" data-lockv="">Empty slot</span>
        ${opts.map((o) => `<span class="chip ${cur === o.name ? "lk" : ""}" data-lockv="${esc(o.name)}" title="${esc(`${killLabel(o.kills, o.test)}${o.info ? ` · ${o.info}` : ""}`)}">${esc(o.displayname)}${o.name === eq ? ` <span class="sm">equipped</span>` : ""}</span>`).join("") || `<span class="hint">Nothing matches.</span>`}
      </div>`;
    box.querySelectorAll("[data-lockv]").forEach((c) => c.addEventListener("click", () => {
      if (c.dataset.lockv === "__search") optLocks.delete(slot); else optLocks.set(slot, c.dataset.lockv);
      rerender();
      refreshGoalOptions();
    }));
  } else {
    // game loadout order: empty slot first, then by the fewest kills any member needs
    // test-only attachments last (by kills), like everywhere else
    const kills = Object.fromEntries((finder.info.attachments[slot] || []).map((o) => [o.name, (o.test ? 1e7 : 0) + (o.kills || 0)]));
    const gk = (g) => (g.rep === null ? -1 : Math.min(...g.members.map((m) => (kills[m] == null ? 1e9 : kills[m]))));
    const groups = [...(optGroups[slot] || [])].sort((a, b) => gk(a) - gk(b));
    const ex = exSet(slot);
    const label = (g) => (g.rep === null ? "Empty slot" : fLabel(slot, g.rep));
    const isEx = (g) => (g.rep === null ? ex.has("") : g.members.every((m) => ex.has(m)));
    const shown = groups.filter((g) => !f || norm(label(g)).includes(f) || g.members.some((m) => norm(fLabel(slot, m)).includes(f)));
    box.className = "exeditor";
    box.innerHTML = `<div class="exhead"><h4>Exclude from the ${slot.toLowerCase()} search <span class="hint">· red = left out, click to toggle</span></h4>
        <input id="exSearch" placeholder="Filter…" value="${esc(filter)}">
        <button class="btn small" id="exNone">Include all</button><button class="btn small" id="exAll">Exclude all</button><button class="btn small primary" id="exClose">Done</button></div>
      <div class="chips">${shown.map((g) => {
        const same = g.rep === null ? [] : g.members.filter((m) => m !== g.rep);
        const tip = g.rep === null ? `Leaves the slot empty. Same result as: ${g.members.map((m) => fLabel(slot, m)).join(", ") || "nothing else"}` : [g.rep, ...same].map((m) => fLabel(slot, m)).join(", ");
        return `<span class="chip ${isEx(g) ? "x" : ""} ${g.rep === null ? "empty" : ""}" data-g="${groups.indexOf(g)}" title="${esc(tip)}">${esc(label(g))}${same.length ? ` <span class="sm">+${same.length} identical</span>` : ""}</span>`;
      }).join("") || `<span class="hint">Nothing matches.</span>`}</div>`;
    const setEx = (names, on) => {
      const e = state.excludes[finder.weapon] = state.excludes[finder.weapon] || JSON.parse(JSON.stringify(defaultExcludesFor(finder.weapon)));
      const set = new Set(e[slot] || []);
      for (const n of names) on ? set.add(n) : set.delete(n);
      e[slot] = [...set];
      store();
    };
    const namesOf = (g) => (g.rep === null ? ["", ...g.members] : g.members);
    box.querySelectorAll("[data-g]").forEach((c) => c.addEventListener("click", () => { const g = groups[+c.dataset.g]; setEx(namesOf(g), !isEx(g)); rerender(); }));
    $("exNone").addEventListener("click", () => { setEx(groups.flatMap(namesOf), false); rerender(); });
    $("exAll").addEventListener("click", () => { setEx(groups.filter((g) => g.rep !== null).flatMap(namesOf), true); rerender(); });
  }
  $("exSearch").addEventListener("input", (e) => { const v = e.target.value; renderSlotEditor(v); const i = $("exSearch"); i.focus(); i.setSelectionRange(v.length, v.length); });
  $("exClose").addEventListener("click", done);
}

/* ------------------------------------------------------------------ running the search */
let optTimer = null, optJobId = null;
async function runOptimizer() {
  const locked = {};
  for (const [slot, name] of optLocks) locked[slot] = name;
  const weapon = finder.weapon, info = finder.info;
  $("optBtn").disabled = true;
  $("optStop").hidden = false;
  const prog = $("optProgress");
  prog.classList.add("show");
  prog.querySelector(".bar").style.width = "0%";
  prog.querySelector(".label").textContent = "Starting…";
  $("optResults").innerHTML = "";
  clearTimeout(optTimer);
  const done = () => { $("optBtn").disabled = false; $("optStop").hidden = true; optJobId = null; };
  const scenario = finderSettings();
  try {
    const { id } = await api("/api/optimize", {
      weapon, metric: $("metric").value, settings: scenario, locked, exclude: excludesFor(weapon),
      top_n: finder.top, tiebreak: tiebreakList(), skip_restricted: skipRestricted(),
    });
    optJobId = id;
    const poll = async () => {
      if (optJobId !== id) return;
      let st;
      try { st = await api(`/api/job?id=${id}`); } catch (e) { optTimer = setTimeout(poll, 1000); return; }
      if (optJobId !== id) return;
      prog.querySelector(".bar").style.width = `${Math.round(st.progress * 100)}%`;
      // the step's own count (e.g. 120 / 243), then everything simulated so far in all steps
      const step = st.step_total > 1 ? ` (${st.step_done.toLocaleString()} / ${st.step_total.toLocaleString()})` : "";
      prog.querySelector(".label").textContent = `${Math.round(st.progress * 100)}% · ${st.stage}${step} · ${st.evaluated.toLocaleString()} simulated in total · ${st.elapsed}s`;
      if (st.done) {
        done();
        prog.classList.remove("show");
        if (st.error === "cancelled") { $("optResults").innerHTML = `<p class="hint">Search stopped.</p>`; return; }
        if (st.error) { $("optResults").innerHTML = `<p class="error">${esc(st.error)}</p>`; return; }
        st.result.weapon = weapon;
        st.result.scenario = scenario;
        st.result.gunName = info.displayname;
        st.result.labels = Object.fromEntries(SLOTS.map((sl) => [sl, Object.fromEntries((info.attachments[sl] || []).map((o) => [o.name, o.displayname]))]));
        state.lastOptWeapon = weapon;
        state.optResults[weapon] = st.result;
        storeResults();
        if (weapon === finder.weapon) renderOptResults(st.result);
        return;
      }
      optTimer = setTimeout(poll, 400);
    };
    poll();
  } catch (e) {
    $("optResults").innerHTML = `<p class="error">${esc(e.message)}</p>`;
    done();
  }
}
function stopOptimizer() {
  // stop for real: the server cancels the job and stops its worker processes
  const id = optJobId;
  optJobId = null;
  clearTimeout(optTimer);
  api("/api/optimize/cancel", { id }).catch(() => {});
  $("optBtn").disabled = false;
  $("optStop").hidden = true;
  $("optProgress").classList.remove("show");
  $("optResults").innerHTML = `<p class="hint">Search stopped.</p>`;
}

/* ------------------------------------------------------------------ results */
function renderEmptyResults() {
  $("optResults").innerHTML = `<div class="empty-state"><div>${icon("best")}<h4>Find the best attachments for ${esc(finder.info ? finder.info.displayname : "this gun")}</h4>
    <p>Pick a goal and scenario on the left, then press <b>Find best setup</b>. You get three rankings: lowest spread, lowest climb and best overall (your goal). To search around an attachment, use <b>Lock</b> on its slot above.</p></div></div>`;
}
// full-precision formatting (scores are compared exactly)
function metricScale(metric) {
  if (metric === "ttk") return { k: 1000, unit: "ms", d: 2 };
  if (metric === "accuracy") return { k: 1, unit: "st", d: 4 };
  if (metric === "hits" || metric === "headshots") return { k: 100, unit: "%", d: 3 };
  if (isStk(metric)) return { k: 1, unit: "st", d: 1 };
  return { k: 1, unit: "", d: 2 };
}
const STUDS = { metric: "accuracy", better: "lower" };
function valueCell(metric, v, err) {
  if (v == null) return "–";
  const m = metricScale(metric);
  return `${(v * m.k).toFixed(m.d)}<span class="u">${m.unit}</span>${err != null ? `<span class="pm">±${(err * m.k).toFixed(m.d)}</span>` : ""}`;
}
/* first STK scores are "range − 10000 × shots": split them back up */
const STK_STEP = 1e4;
function stkSplit(score) { const k = Math.max(1, Math.ceil(-score / STK_STEP - 1e-9)); return { k, val: score + STK_STEP * k }; }
function stkDiff(v) { const n = Math.round(-v / STK_STEP); return { shots: n, studs: v + STK_STEP * n }; }
function diffCell(ctx, v, err, real) {
  if (isStk(ctx.metric) && Math.abs(v) >= STK_STEP / 2) {
    const n = stkDiff(v).shots;  // takes more (or fewer) shots: that's the difference that counts
    return `<span class="${n > 0 ? "bad" : "good"}">${n > 0 ? "+" : "−"}${Math.abs(n)}<span class="u"> shot${Math.abs(n) === 1 ? "" : "s"}</span></span>`;
  }
  const m = metricScale(ctx.metric);
  const x = v * m.k;
  if (x === 0) return `<span class="same">±0</span>`;
  const good = ctx.better === "lower" ? x < 0 : x > 0;
  const cls = real === false ? "same" : good ? "good" : "bad";
  return `<span class="${cls}">${x > 0 ? "+" : "−"}${Math.abs(x).toFixed(m.d)}<span class="u">${m.unit === "%" ? " pt" : m.unit}</span></span>${err != null ? `<span class="pm">±${(err * m.k).toFixed(m.d)}</span>` : ""}`;
}
function studDelta(v) {
  if (v == null) return "";
  if (Math.abs(v) < 5e-5) return `<span class="same">±0</span>`;
  return `<span class="${v < 0 ? "good" : "bad"}">${v > 0 ? "+" : "−"}${Math.abs(v).toFixed(4)}</span>`;
}

function renderOptResults(r) {
  const lists = r.lists || { combined: r.results };
  if (isStk(r.metric) && !r.tabChosen) finder.tab = "combined";  // the first STK list is the point for these goals
  if (!lists[finder.tab]) finder.tab = lists.spread ? "spread" : "combined";
  const tab = finder.tab;
  const goal = GOAL_SHORT[r.metric] || r.metric_label;
  const cols = {
    spread: { label: "Spread", val: (x) => valueCell("accuracy", x.spread), ctx: STUDS },
    climb: { label: "Climb", val: (x) => valueCell("accuracy", x.climb), ctx: STUDS },
    combined: { label: goal, val: (x) => (isStk(r.metric) ? oneshotCell(x) : valueCell(r.metric, x.score, x.score_err)), ctx: r },
  };
  const main = cols[tab];
  const others = ["spread", "climb", "combined"].filter((k) => k !== tab).map((k) => cols[k]);
  if (isStk(r.metric)) {
    const sgn = (v) => (v == null ? "–" : `${v > 0 ? "+" : v < 0 ? "−" : "±"}${Math.abs(v * 100).toFixed(1)}<span class="u">%</span>`);
    others.push({ label: "Handling", val: (x) => sgn(x.handling) });
    others.push({ label: "Dist. from aim", val: (x) => valueCell("accuracy", x.summary.aim_error) });
    for (const [p, l] of [["head", "Avg 1-shot head"], ["torso", "Avg 1-shot torso"], ["limb", "Avg 1-shot limb"]]) {
      if (rowsAny(lists[tab], p)) others.push({ label: l, val: (x) => { const v = ((x.summary || {}).oneshot_avg || {})[p]; return v == null ? "–" : `${esc(v.text)}${/\d\+?$/.test(v.text) ? `<span class="u">st</span>` : ""}`; } });
    }
  }
  if (r.metric !== "ttk") others.push({ label: "Avg TTK", val: (x) => (x.summary.ttk_mean == null ? "–" : `${Math.round(x.summary.ttk_mean * 1000)}<span class="u">ms</span>`) });
  if (r.metric !== "hits") others.push({ label: "On target", val: (x) => pct(x.summary.hit_rate) });
  const rowsData = lists[tab];
  const cell = (slot, name, alts) => {
    if (!name) return `<td class="att none">—</td>`;
    const a = (alts && alts[slot]) || [];
    return `<td class="att" title="${esc([name, ...a].map((n) => fTip(slot, n)).join("\n"))}">${esc(fLabel(slot, name))}${a.length ? `<span class="alt">+${a.length} identical</span>` : ""}</td>`;
  };
  // Equip sits next to the rank so it's reachable without scrolling the wide table sideways
  const rows = rowsData.map((x, i) => `<tr class="${i === 0 ? "first" : ""}"><td class="pos">${i + 1}</td><td class="act"><button class="btn small" data-apply="${i}" title="Put this setup on the gun on the range">Equip</button></td>${SLOTS.map((s) => cell(s, x.attachments[s], x.alternatives)).join("")}
      <td class="num main">${main.val(x)}</td>
      <td class="num">${i === 0 ? `<span class="same">best</span>` : x.vs_best != null ? diffCell(main.ctx, x.vs_best, x.vs_best_err, x.vs_best_real) : ""}</td>
      ${others.map((c) => `<td class="num">${c.val(x)}</td>`).join("")}</tr>`).join("");
  const order = isStk(r.metric) ? [["combined", "Best overall"], ["spread", "Lowest spread"], ["climb", "Lowest climb"]]
    : [["spread", "Lowest spread"], ["climb", "Lowest climb"], ["combined", "Best overall"]];
  const tabs = order
    .filter(([k]) => lists[k]).map(([k, l]) => `<button data-v="${k}" class="${k === tab ? "on" : ""}">${l}</button>`).join("");
  const note = {
    spread: "Ranked by <b>spread</b> — the random scatter around the average pattern. Nobody can learn it away, so it matters most for good players.",
    climb: "Ranked by <b>climb</b> — how far the recoil drags the average pattern away from your aim before any recoil control: how much you have to pull against. Lower = easier to control.",
    combined: isStk(r.metric)
      ? `<b>Best overall</b> — ranked by the first STK range (${r.metric.slice(4)}): the fewest shots that kill at the gun's best range${(r.scenario || {}).oneshot_chance ? ` (a one-shot has to kill ${Math.round(r.scenario.oneshot_chance)}% of the time)` : ""}, then how far that holds; equal ranges go to the longer <b>average</b> range, then ${r.tiebreak ? `your tie-breakers: <b>${esc(tiebreakText(r.tiebreak))}</b>` : `better <b>handling</b> (aim, walk, sprint and equip speed vs the bare gun), then less recoil (distance from aim) — for a setup that needs more than one shot, less recoil comes before handling`}.`
      : `<b>Best overall</b> — ranked by your goal: <b>${esc(r.metric_label)}</b>${r.tiebreak ? `; ties go to <b>${esc(tiebreakText(r.tiebreak))}</b>` : ""}.`,
  }[tab];
  const sc = r.scenario || {};
  const base = r.baseline;
  $("optResults").innerHTML = `
    <div class="res-head"><div class="seg" id="optTabs">${tabs}</div>
      <span class="hint">${sc.distance ? `${sc.distance} st · ${sc.aiming === false ? "hip fire" : "aimed"} · ${sc.compensation}% control · ${esc(prettyMode(sc.firemode_label || ""))}` : ""}</span></div>
    <p class="res-note">${note} Differences to #1 are measured on the same simulated mags; grey means within noise.</p>
    <table class="rank"><thead><tr><th></th><th></th>${SLOTS.map((s) => `<th>${s}</th>`).join("")}<th class="num">${esc(main.label)}</th><th class="num">vs #1</th>${others.map((c) => `<th class="num">${esc(c.label)}</th>`).join("")}</tr></thead><tbody>${rows}</tbody></table>
    <section class="breakdown"><h3>Every attachment on its own <span class="hint">— sorted the same way, compared with an empty slot</span></h3>${breakdownHtml(r, tab, rowsData[0] ? rowsData[0].attachments : {})}</section>
    <p class="foot-meta">Without attachments${Object.keys(base.attachments).length ? " (kept slots only)" : ""}: ${esc(goal.toLowerCase())} ${isStk(r.metric) ? esc(((base.summary || {}).oneshot_band || "–")) + (/\d\+?$/.test((base.summary || {}).oneshot_band || "") ? " st" : "") : valueCell(r.metric, base.score).replace(/<[^>]+>/g, " ")}${base.climb != null ? ` · climb ${base.climb.toFixed(4)} st · spread ${base.spread.toFixed(4)} st` : ""}.
      ${r.searched.exhaustive ? `Tested all ${r.searched.combinations.toLocaleString()} distinct combinations` : `${r.searched.combinations.toLocaleString()} distinct combinations possible — tested the strongest and refined slot by slot`};
      ${r.searched.simulated.toLocaleString()} setups simulated with ${r.searched.runs_search} mags each${r.searched.skip_restricted ? ", leaving out attachments the game doesn't allow together" : ""}, top setups re-run with ${r.searched.runs_final.toLocaleString()}.</p>`;
  seg("optTabs", (v) => { finder.tab = v; r.tabChosen = true; saveSettings(); renderOptResults(r); });
  $("optResults").querySelectorAll("[data-apply]").forEach((b) => b.addEventListener("click", async () => {
    const atts = { ...rowsData[+b.dataset.apply].attachments };
    closeModal("optModal");
    if (r.weapon && r.weapon !== state.weapon) await selectWeapon(r.weapon, atts);
    else { state.attachments = atts; renderSlots(); onLoadoutChanged(); }
    toast(activeConflicts().length ? "Equipped, but the game doesn't allow some of these attachments together (see Setup)." : "Setup equipped on the range.", activeConflicts().length ? 4500 : 2200);
  }));
}
/* first STK range as the shots and where they kill: "1-shot: 95.7" (from point
   blank), "1-shot: 80.0–250.0" (a hump in the damage curve), "1-shot: 197.3+"
   (rising damage: from there on), "2-shot: any range" */
function oneshotCell(x) {
  const t = (x.summary || {}).oneshot_band || x.score.toFixed(1);
  return `${esc(t)}${/\d\+?$/.test(t) ? `<span class="u">st</span>` : ""}${x.score_err ? `<span class="pm">±${x.score_err.toFixed(1)}</span>` : ""}`;
}
function stkText(score) { const { k, val } = stkSplit(score); return `${k}-shot · ${val.toFixed(1)}<span class="u">st</span>`; }
function rowsAny(rows, part) { return (rows || []).some((x) => x.summary && x.summary.oneshot_avg && x.summary.oneshot_avg[part] != null); }
function breakdownHtml(r, tab, best) {
  const sign = r.better === "lower" ? 1 : -1;
  const key = (e) => (tab === "combined" ? sign * (e.delta || 0) : (e[`${tab}_delta`] ?? 0));
  return `<div class="ranks">${SLOTS.map((slot) => {
    const raw = (r.slot_rankings || {})[slot];
    if (!raw) return `<div class="rankcol"><h5>${slot}<span>kept</span></h5><p class="hint">Not searched.</p></div>`;
    const list = raw.map((e, i) => [e, i]).sort((a, b) => key(a[0]) - key(b[0]) || a[1] - b[1]).map((x) => x[0]);
    return `<div class="rankcol"><h5>${slot}</h5><ol>${list.map((e) => {
      const head = tab === "combined" || e.climb_delta == null ? (e.attachment ? (e.delta == null ? "" : diffCell(r, e.delta)) : `<span class="same">${isStk(r.metric) ? `${stkSplit(e.score).val.toFixed(1)}<span class="u">st</span>` : valueCell(r.metric, e.score).replace(/<span class="pm">.*$/, "")}</span>`)
        : studDelta(tab === "spread" ? e.spread_delta : e.climb_delta);
      // secondary numbers, one per line under the main one (label left, value right)
      const goalName = esc(GOAL_SHORT[r.metric].toLowerCase());
      const subs = !e.attachment ? [[isStk(r.metric) && e.score != null ? `baseline · ${stkSplit(e.score).k}-shot` : "baseline", ""]] : tab === "spread" ? [["climb", studDelta(e.climb_delta)], [goalName, diffCell(r, e.delta || 0)]]
        : tab === "climb" ? [["spread", studDelta(e.spread_delta)], [goalName, diffCell(r, e.delta || 0)]]
        : e.climb_delta == null ? [] : [["climb", studDelta(e.climb_delta)], ["spread", studDelta(e.spread_delta)]];
      const subHtml = subs.map(([k, v]) => `<span class="sub2"><em>${k}</em><span>${v.replace(/<span class="(pm|u)">[^<]*<\/span>/g, "")}</span></span>`).join("");
      const names = [fTip(slot, e.attachment), ...e.same.map((n) => fTip(slot, n))].join("\n");
      return `<li class="${(e.attachment || null) === (best[slot] || null) ? "chosen" : ""}" title="${esc(names)}"><span class="an">${e.attachment ? esc(fLabel(slot, e.attachment)) : "<i>None</i>"}${e.same.length ? ` <span class="hint">+${e.same.length}</span>` : ""}</span><span class="dv">${head}</span>${subHtml}</li>`;
    }).join("")}</ol></div>`;
  }).join("")}</div>
  <p class="hint">Highlighted: what #1 in this list uses. The best single attachment isn't always in the best setup, because attachments interact.</p>`;
}

/* the finder's tie-breaker box shows the built-in order for its goal */
function finderTieGoal() {
  const host = document.querySelector("#optModal .tiebox-host");
  if (host) host.dataset.goal = $("metric").value;
  renderTieboxes();
}

;
/* RecoilSim front-end — Export: builds tables (columns + rows) and hands them
   to Google Sheets (tab-separated, via the clipboard), Excel (.xlsx) or CSV. */
"use strict";

const EXPORT_KINDS = [
  { id: "allBest", icon: "best", title: "Best setups · your guns", sub: "Runs the setup finder on the guns you pick (all by default)." },
  { id: "gunBest", icon: "gun", title: "Best setups · one gun", sub: "The latest Best setup results (the range's gun, or the last gun you searched)." },
  { id: "allStats", icon: "export", title: "Gun stats · every gun", sub: "Fire rate, damage and shots to kill at your ranges, optionally simulated accuracy." },
  { id: "damage", icon: "target", title: "Damage by range", sub: "Where shots to kill change for the current setup, or damage every few studs." },
  { id: "results", icon: "bolt", title: "Simulation results", sub: "The current result next to your saved patterns." },
  { id: "imported", icon: "down", title: "Imported sheet", sub: "Open a CSV or Excel file exported before, to sort, copy or re-export it." },
];
const col = (name, type = "text", d = null) => ({ name, type, d });

const ex = {
  kind: "allBest",
  custom: {},           // count fields switched to "Custom…"
  table: null,          // what the buttons export right now
  jobs: {},             // running / finished every-gun jobs by kind
  o: {
    allBest: { classes: null, guns: null, metric: "accuracy", shotguns: "oneshot", oneshotChance: 80, lists: ["combined"], excl: null, locks: {}, perGun: 1, distance: 50, aim_point: "torso", stance: "stand", aiming: true, fire: "default", comp: 100, health: 100, fps: 60, drop: false },
    gunBest: { lists: ["combined"], top: 10, breakdown: true },
    allStats: { classes: null, distances: "0, 25, 50, 100, 200", health: 100, groups: ["basics", "firing", "damage", "ranges", "stk", "ballistics"], sim: false, distance: 50, aim_point: "torso", stance: "stand", aiming: true, fire: "default", comp: 100, runs: 300, fps: 60, drop: false },
    damage: { mode: "breaks", step: 5, max: 0, health: 100 },
    results: {},
    imported: {},
  },
  sort: null,           // {sig, col, dir}: the preview / export column sort
  imported: null,       // a sheet opened with "Import sheet"
  gunOpen: new Set(),   // classes expanded in the gun list
  gunFilter: "",
};

function initExport() {
  $("exKinds").innerHTML = EXPORT_KINDS.map((k) => `<button class="ex-kind" data-k="${k.id}">${icon(k.icon)}<div><b>${k.title}</b><span>${k.sub}</span></div></button>`).join("");
  $("exKinds").addEventListener("click", (e) => { const b = e.target.closest("[data-k]"); if (b) { ex.kind = b.dataset.k; renderExport(); } });
  $("exportOpen").addEventListener("click", openExport);
  $("exportClose").addEventListener("click", () => closeModal("exportModal"));
  $("exportFull").addEventListener("click", toggleExportFull);
  setExportFull(!!prefs.exportFull);
  $("exportModal").addEventListener("mousedown", (e) => { if (e.target === $("exportModal")) closeModal("exportModal"); });
  $("exCopy").addEventListener("click", copyTable);
  $("exXlsx").addEventListener("click", () => downloadTable("xlsx"));
  $("exCsv").addEventListener("click", () => downloadTable("csv"));
  $("exOptions").addEventListener("input", onExOption);
  $("exOptions").addEventListener("change", onExOption);
  $("exOptions").addEventListener("click", onExOptionClick);
  initDefaultsEditor();
}
function openExport() {
  // the scenario starts from the range the first time only: after that it keeps
  // what you set here ("Copy from range" takes the range's values again)
  if (!ex.seeded) {
    const s = settings();
    for (const k of ["allBest", "allStats"]) Object.assign(ex.o[k], { distance: s.distance, aim_point: s.aim_point, stance: s.stance, health: s.health, fps: s.fps });
    ex.o.damage.health = s.health;
    ex.seeded = true;
  }
  if (gunBestResult() && !ex.jobs.allBest) ex.kind = ex.kind === "allBest" ? "gunBest" : ex.kind;
  openModal("exportModal");
  renderExport();
}

/* ------------------------------------------------------------------ option widgets */
const classesOf = () => Object.keys(state.catalog.classes);
function optField(label, html, tip, wide) {
  return `<div class="field ${wide ? "wide" : ""}"><label>${label}${tip ? ` <span class="tip" data-tip="${esc(tip)}">?</span>` : ""}</label>${html}</div>`;
}
function optNumber(key, v, min, max, unit) {
  return unit ? `<span class="numbox"><input type="number" data-o="${key}" value="${v}" min="${min}" max="${max}"><i>${unit}</i></span>`
    : `<input type="number" data-o="${key}" value="${v}" min="${min}" max="${max}">`;
}
/* number with its unit inside the box, right-aligned (like range / fps) */
function optUnit(key, v, min, max, unit) {
  return `<span class="numbox unitbox"><input type="number" data-o="${key}" value="${v}" min="${min}" max="${max}"><i>${unit}</i></span>`;
}
function optSelect(key, v, options, hints) {
  return `<select data-o="${key}"${hints ? ` data-hints="${hints}"` : ""}>${options.map(([val, l]) => `<option value="${esc(val)}" ${String(val) === String(v) ? "selected" : ""}>${esc(l)}</option>`).join("")}</select>`;
}
function optCount(key, v, presets) {
  // a preset, "All" (0) or the user's own number
  const custom = ex.custom[key] || !presets.some(([p]) => p === v);
  return `<div class="countpick"><select data-ocount="${key}">${presets.map(([p, l]) => `<option value="${p}" ${!custom && p === v ? "selected" : ""}>${l}</option>`).join("")}<option value="custom" ${custom ? "selected" : ""}>Custom…</option></select>${custom ? `<input type="number" data-o="${key}" value="${v || 1}" min="1" max="2000">` : ""}</div>`;
}
function optChips(key, values, options) {
  const on = new Set(values || options.map((o) => o[0]));
  return `<div class="chips" data-chips="${key}">${options.map(([v, l]) => `<span class="chip ${on.has(v) ? "on" : ""}" data-v="${esc(v)}">${esc(l)}</span>`).join("")}</div>`;
}
function scenarioFields(o, withHealth = true) {
  const ap = [...$("aimPoint").options].map((x) => [x.value, x.text]);
  return `<div class="copyrow"><h2>Scenario</h2><button class="btn small" data-copyrange="1" title="Copy range, aim point, stance, sight, fire mode, recoil control, input, shots per mag, click rate, health and FPS from the Setup panel">Copy from range</button></div>`
    + optField("Range", `<span class="numbox fpsbox"><input type="number" data-o="distance" value="${o.distance}" min="1" max="2000" step="any" title="Type any range, or pick a common one with the arrow"><i>st</i>${presetButton(RANGE_PRESETS, "st", "Common ranges")}</span>`)
    + optField("Aim at", optSelect("aim_point", o.aim_point, ap))
    + optField("Stance", optSelect("stance", o.stance, [["stand", "Stand"], ["crouch", "Crouch"], ["prone", "Prone"]]))
    + optField("Sight", optSelect("aiming", o.aiming ? "1" : "0", [["1", "Aimed"], ["0", "Hip fire"]]))
    + optField("Fire mode", optSelect("fire", o.fire, [["default", "Gun's first mode"], ["auto", "Prefer auto"], ["semi", "Prefer semi"], ["burst", "Prefer burst"]]), "Every gun has different modes, so pick a preference; guns without that mode use their first one.")
    + optField("Recoil control", optNumber("comp", o.comp, 0, 100, "%"), "How well the shooter pulls against the average recoil. 100% leaves only random spread.")
    + optField("Input", optSelect("input", o.input || "kbm", [["kbm", "Mouse & keyboard"], ["pad", "Controller"]]), "Pure controller input: the game halves camera recoil (the view kick, which the gun and bullets follow). Gun recoil and spread are the same.")
    + optField("Click rate", `<span class="numbox"><input type="number" data-o="trigger" value="${o.trigger || ""}" min="30" max="3000" placeholder="Max"><i>rpm</i></span>`, "Trigger pulls per minute for semi / burst modes. Empty: the fastest clicking each gun allows.")
    + (withHealth ? optField("Shots per mag", `<span class="numbox"><input type="number" data-o="shots" value="${o.shots || ""}" min="1" max="500" placeholder="Full mag"></span>`, "Empty: every setup fires the bare gun's magazine (damage goals: each setup's own). A number: every setup fires that many.") : "")
    + (withHealth ? optField("Enemy health", optUnit("health", o.health, 1, 1000, "hp")) : "")
    + optField("Game FPS", `<span class="numbox fpsbox"><input type="number" data-o="fps" value="${o.fps}" min="1" max="1000" step="any" title="Type any frame rate, or pick a common one with the arrow"><i>fps</i>${presetButton(FPS_PRESETS, "fps", "Common frame rates")}</span>`)
    + optField("Bullet drop", `<label class="switch"><input type="checkbox" data-o="drop" ${o.drop ? "checked" : ""}><span></span><em>${o.drop ? "Counts" : "Held over"}</em></label>`, "Off (recommended): you aim for drop at this range, so drop never counts as recoil. On: bullets drop below where you aim.");
}
function copyRangeInto(o) {
  const s = settings();
  const mode = currentModeLabel();
  Object.assign(o, { distance: s.distance, aim_point: s.aim_point, stance: s.stance, aiming: s.aiming, comp: s.compensation, health: s.health, fps: s.fps,
    input: s.controller ? "pad" : "kbm", trigger: s.trigger_rpm || "",
    fire: mode === "AUTO" || mode === "SWITCH" ? "auto" : mode.startsWith("BURST") ? "burst" : "semi" });
}
function batchSettings(o) {
  return { distance: +o.distance || 50, aim_point: o.aim_point, stance: o.stance, aiming: !!o.aiming, compensation: +o.comp || 0, health: +o.health || 100, fps: +o.fps || 60, drop: !!o.drop, oneshot_chance: +o.oneshotChance || 80,
    controller: o.input === "pad", trigger_rpm: +o.trigger > 0 ? +o.trigger : null, shots: +o.shots > 0 ? Math.round(+o.shots) : null,
    ...edits() };
}

function onExOption(e) {
  if (e.target.id === "exExSearch") { ex.exEdit.filter = e.target.value; renderExclChips(); return; }
  if (e.target.matches("[data-gpfilter]")) {
    if (e.type !== "input") return;
    ex.gunFilter = e.target.value;
    refreshGunMenu();
    return;
  }
  const cnt = e.target.closest("[data-ocount]");
  if (cnt) {
    if (e.type !== "change") return;
    const key = cnt.dataset.ocount, o = ex.o[ex.kind];
    ex.custom[key] = cnt.value === "custom";
    if (!ex.custom[key]) o[key] = +cnt.value; else o[key] = o[key] || 10;
    renderExport();
    return;
  }
  if (e.target.matches("[data-restricted]")) {
    if (e.type === "change") { setSkipRestricted(e.target.checked); renderExport(); }
    return;
  }
  const el = e.target.closest("[data-o]");
  if (!el) return;
  const o = ex.o[ex.kind];
  const k = el.dataset.o;
  let v = el.type === "checkbox" ? el.checked : el.value;
  if (k === "aiming") v = v === "1";
  else if (el.type === "number") v = ["perGun", "top"].includes(k) ? Math.max(1, Math.round(+v || 1)) : +v;
  else if (["perGun", "top"].includes(k)) v = +v;
  if (k === "fps") v = clampFps(v);
  o[k] = v;
  saveExportOpts();
  if (k === "sim" || k === "mode" || k === "drop" || k === "metric" || k === "shotguns") renderExport();
  else if (e.type === "change") { renderExRun(); buildTable(); }
  else refreshExportSoon();
}
function onExOptionClick(e) {
  if (ex.kind === "allBest" && onGunPick(e)) return;
  const o2 = ex.o.allBest, E = ex.exEdit;
  if (e.target.closest("[data-copyrange]")) { copyRangeInto(ex.o[ex.kind]); renderExport(); toast("Scenario copied from the range."); return; }
  if (e.target.closest("[data-xact='defaults']")) { openDefaultsEditor(); return; }
  const tok = e.target.closest("[data-tok]");
  if (tok) { toggleExclusion(tok.dataset.tok); return; }
  const xl = e.target.closest("[data-xlock]");
  if (xl) {
    if (xl.dataset.xlock === "__search") delete o2.locks[E.slot]; else o2.locks[E.slot] = xl.dataset.xlock;
    renderExport();
    return;
  }
  const xe = e.target.closest("[data-xedit]");
  if (xe && !xe.disabled) {
    const same = E.slot === xe.dataset.slot && E.mode === xe.dataset.xedit;
    E.slot = same ? null : xe.dataset.slot; E.mode = xe.dataset.xedit; E.filter = "";
    renderExport();
    return;
  }
  const xa = e.target.closest("[data-xact]");
  if (xa) {
    const a = xa.dataset.xact;
    if (a === "done") E.slot = null;
    else if (a === "incl") { const drop = new Set(slotTokens(o2, E.slot)); o2.excl = exclTokens(o2).filter((t) => !drop.has(t)); }
    else if (a === "reset") {
      // first press: search everything; pressed again with nothing excluded: the defaults
      if (exportIsClear(o2)) { o2.excl = null; toast("Default exclusions are back."); }
      else { o2.excl = []; o2.locks = {}; toast("Every attachment is searched. Press again for the default exclusions."); }
      E.slot = null;
    }
    renderExport();
    return;
  }
  const chip = e.target.closest("[data-chips] .chip");
  if (chip) {
    const key = chip.parentElement.dataset.chips;
    const all = [...chip.parentElement.querySelectorAll(".chip")].map((c) => c.dataset.v);
    const o = ex.o[ex.kind];
    const cur = new Set(o[key] || all);
    cur.has(chip.dataset.v) ? cur.delete(chip.dataset.v) : cur.add(chip.dataset.v);
    o[key] = cur.size === all.length && key === "classes" ? null : all.filter((v) => cur.has(v));
    renderExport();
    return;
  }
  const b = e.target.closest("[data-all]");
  if (b) {
    const o = ex.o[ex.kind];
    o[b.dataset.all] = b.dataset.val === "none" ? [] : null;
    renderExport();
  }
}
const refreshExportSoon = debounce(() => buildTable(), 300);

/* ------------------------------------------------------------------ the five kinds */
/* the export options are part of the session save (offered again on the next start) */
const EXPORT_SAVED = ["allBest", "allStats", "damage", "gunBest"];
function saveExportOpts() {
  if (state.restoring) return;
  state.saved.exportOpts = JSON.parse(JSON.stringify(Object.fromEntries(EXPORT_SAVED.map((k) => [k, ex.o[k]]))));
  store();
}
function restoreExportOpts(saved) {
  if (!saved || typeof saved !== "object") return;
  for (const k of EXPORT_SAVED) if (saved[k] && typeof saved[k] === "object") Object.assign(ex.o[k], saved[k]);
  ex.seeded = true;
}
function renderExport() {
  saveExportOpts();
  document.querySelectorAll(".ex-kind").forEach((b) => b.classList.toggle("on", b.dataset.k === ex.kind));
  const o = ex.o[ex.kind];
  const classChips = (key) => optField("Classes", `<div>${optChips(key, o[key], classesOf().map((c) => [c, titleCase(c)]))}<div class="hint"><button class="link" data-all="${key}" data-val="all">All</button> · <button class="link" data-all="${key}" data-val="none">None</button></div></div>`, null, true);
  let html = "";
  if (ex.kind === "allBest") {
    // row 1: guns, lists · row 2: goal, one-shot guns, counts as a one-shot
    html = gunPickerField(o)
      + optField("Lists", optChips("lists", o.lists, [["spread", "Lowest spread"], ["climb", "Lowest climb"], ["combined", "Best overall"]]), "Which rankings to include. Fewer lists also search faster.").replace('class="field ', 'class="field span2 ')
      + `<div class="rowbreak"></div>`
      + optField("Goal", optSelect("metric", o.metric, [...Object.entries(state.catalog.metrics).map(([k, m]) => [k, m.label]), ["stk_auto", "First STK range (auto: limb or torso)"]], "goal"))
      + (!isStk(o.metric) ? optField("One-shot guns", optSelect("shotguns", o.shotguns || "oneshot", [["oneshot", "First STK range"], ["goal", "Use the goal to the left"]]), "Guns that can kill with one shot are ranked by their first STK range on the part they one-shot: the torso, or the limbs for a single-bullet gun whose limbs take more damage (pellet guns always the torso). Equal ranges go to better handling, then less recoil (setups that need more than one shot: less recoil first). The goal First STK range (auto) ranks every gun this way, one-shot or not.") : "")
      + ((isStk(o.metric) || (o.shotguns || "oneshot") === "oneshot") ? optField("Counts as a one-shot", optSelect("oneshotChance", o.oneshotChance || 80, [[50, "50% of shots"], [80, "80% of shots"], [95, "95% of shots"]]), "How reliably the first shot has to kill at a range for it to count.") : "")
      + exSlotsHtml(o)
      + optField("Setups per gun", optCount("perGun", o.perGun, [[1, "1"], [3, "3"], [5, "5"], [10, "10"], [0, "All"]]), "All lists every distinct setup the search finds for each gun (much slower).")
      + optField("Skip restricted", `<label class="switch"><input type="checkbox" data-restricted="1" ${skipRestricted() ? "checked" : ""}><span></span><em>${skipRestricted() ? "Skipped" : "Included"}</em></label>`, "Leaves out setups with attachments the game doesn't allow together on that gun. Two you lock yourself are kept. Shared with the Best setup finder.")
      + optField("Tie-breakers", `<div class="tiebox-host" data-goal="${esc(o.metric + (!isStk(o.metric) && (o.shotguns || "oneshot") === "oneshot" ? "+os" : ""))}">${tiebreakHtml(o.metric + (!isStk(o.metric) && (o.shotguns || "oneshot") === "oneshot" ? "+os" : ""))}</div>`, "What decides between setups that are equal on the goal (for First STK goals: the same range). Default keeps the built-in order; Custom lets you pick and order your own. Shared with the Best setup finder.")
      + scenarioFields(o);
  } else if (ex.kind === "gunBest") {
    const r = gunBestResult();
    html = r ? `<p class="hint wide">Results for <b>${esc(r.gunName || r.weapon)}</b>${r.scenario ? ` · ${r.scenario.distance} st · ${r.scenario.aiming === false ? "hip fire" : "aimed"} · ${esc(r.metric_label)}` : ""}.</p>`
      + optField("Lists", optChips("lists", o.lists, [["spread", "Lowest spread"], ["climb", "Lowest climb"], ["combined", "Best overall"]]), null, true)
      + optField("Setups per list", optCount("top", o.top, [[1, "1"], [3, "3"], [5, "5"], [10, "10"], [0, "All"]]))
      + optField("Extra sheet", `<label class="switch"><input type="checkbox" data-o="breakdown" ${o.breakdown ? "checked" : ""}><span></span><em>Each attachment on its own (Excel only)</em></label>`, null, true)
      : `<div class="wide empty-state" style="padding:24px 0"><div><h4>No results for ${esc(state.weaponInfo.displayname)} yet</h4><p>Run the Best setup finder for this gun first.</p><p style="margin-top:12px"><button class="btn primary" id="exGoFinder">${icon("best")}Open Best setup</button></p></div></div>`;
  } else if (ex.kind === "allStats") {
    html = classChips("classes")
      + optField("Ranges", `<input data-o="distances" value="${esc(o.distances)}" placeholder="0, 50, 100">`, "Comma-separated distances in studs for the damage and shots-to-kill columns.")
      + optField("Enemy health", optUnit("health", o.health, 1, 1000, "hp"))
      + optField("Columns", optChips("groups", o.groups, [["basics", "Basics"], ["firing", "Fire rates"], ["damage", "Damage & multipliers"], ["ranges", "Damage at ranges"], ["stk", "Shots to kill at ranges"], ["ballistics", "Bullet speed & penetration"], ["handling", "Handling"]]), null, true)
      + optField("Simulate", `<label class="switch"><input type="checkbox" data-o="sim" ${o.sim ? "checked" : ""}><span></span><em>Add simulated accuracy: hit rate, climb, spread, TTK (runs every gun)</em></label>`, null, true)
      + (o.sim ? optField("Mags per gun", optNumber("runs", o.runs, 20, 5000)) + scenarioFields(o, false) : "");
  } else if (ex.kind === "damage") {
    html = optField("Rows", optSelect("mode", o.mode, [["breaks", "Shots-to-kill breakpoints"], ["step", "Every few studs"]]), "Breakpoints: one row per range band where head / torso / limb shots to kill stay the same. Every few studs: damage at regular steps.")
      + (o.mode === "step" ? optField("Every", optNumber("step", o.step, 0.5, 100, "st")) : "")
      + optField("Up to", optNumber("max", o.max || autoMax(), 5, 5000, "st"))
      + optField("Enemy health", optUnit("health", o.health, 1, 1000, "hp"))
      + `<p class="hint wide">For ${esc(setupLabel())}.</p>`;
  } else if (ex.kind === "imported") {
    html = `<div class="wide importrow"><button class="btn primary" id="exImport">${icon("down")}Import sheet…</button>
      <span class="hint">${ex.imported ? `Showing <b>${esc(ex.imported.name)}</b> · ${ex.imported.rows.length.toLocaleString()} rows. Click a column header to sort.` : "CSV, TSV or Excel (.xlsx) files exported from here (or any sheet with a header row)."}</span>
      <input type="file" id="exImportFile" accept=".csv,.tsv,.txt,.xlsx" hidden></div>`;
  } else {
    html = `<p class="hint wide">${state.lastDump ? "The current result" : "No current result"}${state.snapshots.length ? ` and ${state.snapshots.length} saved pattern${state.snapshots.length === 1 ? "" : "s"}` : ""}. Simulate and save patterns on the Pattern tab to add rows.</p>`;
  }
  $("exOptions").innerHTML = html;
  if (ex.kind === "allBest") renderExclChips();
  const go = $("exGoFinder");
  if (go) go.addEventListener("click", () => { closeModal("exportModal"); openFinder(); });
  const imp = $("exImport");
  if (imp) {
    imp.addEventListener("click", () => $("exImportFile").click());
    $("exImportFile").addEventListener("change", (e) => importSheet(e.target.files[0]));
  }
  renderExRun();
  buildTable();
}
function autoMax() {
  const g = (state.stats && state.stats.damageGraph) || [];
  return Math.ceil(((g.length ? g[g.length - 1].distance : 200) * 1.3) / 10) * 10;
}

/* best setups for your guns: a toggle list of guns (all by default), grouped by
   class in unlock-rank order like the game's menu */
function allGuns() { return Object.values(state.catalog.classes).flat(); }
function gunOn(o) { return o.guns ? new Set(o.guns) : new Set(allGuns().map((w) => w.name)); }
function gunMenuHtml(o) {
  const on = gunOn(o), f = norm(ex.gunFilter);
  let lastSlot = null;
  const rows = Object.entries(state.catalog.classes).map(([cls, list]) => {
    const k = list.filter((w) => on.has(w.name)).length;
    const shown = list.filter((w) => !f || norm(w.displayname).includes(f) || norm(w.name).includes(f));
    if (f && !shown.length) return "";
    const open = f || ex.gunOpen.has(cls);
    const head = slotOfClass(cls) !== lastSlot ? `<div class="gm-slot">${(lastSlot = slotOfClass(cls))}</div>` : "";
    return `${head}<div class="gm-class">
        <div class="gm-row" data-gpc="${esc(cls)}"><span class="ck ${k === list.length ? "on" : k ? "part" : ""}"></span><b>${esc(titleCase(cls))}</b><span class="sm">${k}/${list.length}</span>
          <button class="gm-x ${open ? "open" : ""}" data-gpx="${esc(cls)}" title="${open ? "Hide guns" : "Pick single guns"}">${icon("chev")}</button></div>
        ${open ? shown.map((w) => `<div class="gm-row gm-gun" data-gpg="${esc(w.name)}"><span class="ck ${on.has(w.name) ? "on" : ""}"></span>${esc(w.displayname)}<span class="sm">${rankLabel(w.rank, w.test)}</span></div>`).join("") : ""}</div>`;
  }).join("") || `<p class="hint" style="padding:8px">No guns match.</p>`;
  return `<div class="gm-head"><input data-gpfilter placeholder="Find a gun…" value="${esc(ex.gunFilter)}">
      <button class="link" data-gpa="all">All</button><button class="link" data-gpa="none">None</button></div>
    <div class="gm-list">${rows}</div>`;
}
function gunDDHtml(o) {
  const n = gunOn(o).size, total = allGuns().length;
  return `<div class="gundd" id="gunDD"><button class="gundd-btn ${ex.gunMenuOpen ? "open" : ""}" data-gpopen="1">
      <span>${n === total ? "All guns" : n ? `${n} of ${total} guns` : "No guns"}</span>${icon("chev")}</button>
      ${ex.gunMenuOpen ? `<div class="gunmenu">${gunMenuHtml(o)}</div>` : ""}</div>`;
}
function gunPickerField(o) {
  return optField("Guns", gunDDHtml(o),
    "Which guns to run the finder on (all by default). Tick a class to toggle all of it, or open it with the arrow to pick single guns.");
}
/* re-draw just the dropdown, keeping its scroll position and the search box focus */
function refreshGunMenu() {
  const dd = $("gunDD");
  if (!dd) return;
  const list = dd.querySelector(".gm-list"), top = list ? list.scrollTop : 0;
  const focused = document.activeElement && document.activeElement.matches("[data-gpfilter]");
  dd.outerHTML = gunDDHtml(ex.o.allBest);
  const nl = $("gunDD") && $("gunDD").querySelector(".gm-list");
  if (nl) nl.scrollTop = top;
  if (focused) { const i = $("gunDD").querySelector("[data-gpfilter]"); if (i) { i.focus(); i.setSelectionRange(i.value.length, i.value.length); } }
  renderExRun();
}
function setGuns(o, set) {
  o.guns = set.size === allGuns().length ? null : allGuns().map((w) => w.name).filter((n) => set.has(n));
  refreshGunMenu();
}
function onGunPick(e) {
  const o = ex.o.allBest;
  if (e.target.closest("[data-gpopen]")) { ex.gunMenuOpen = !ex.gunMenuOpen; refreshGunMenu(); return true; }
  const x = e.target.closest("[data-gpx]");
  if (x) { ex.gunOpen.has(x.dataset.gpx) ? ex.gunOpen.delete(x.dataset.gpx) : ex.gunOpen.add(x.dataset.gpx); refreshGunMenu(); return true; }
  const c = e.target.closest("[data-gpc]");
  if (c) {
    const list = state.catalog.classes[c.dataset.gpc] || [];
    const on = gunOn(o), all = list.every((w) => on.has(w.name));
    for (const w of list) all ? on.delete(w.name) : on.add(w.name);
    setGuns(o, on); return true;
  }
  const g = e.target.closest("[data-gpg]");
  if (g) { const on = gunOn(o); on.has(g.dataset.gpg) ? on.delete(g.dataset.gpg) : on.add(g.dataset.gpg); setGuns(o, on); return true; }
  const a = e.target.closest("[data-gpa]");
  if (a) { o.guns = a.dataset.gpa === "all" ? null : []; refreshGunMenu(); return true; }
  if (e.target.closest(".gunmenu")) return true;
  return false;
}
// clicking anywhere else closes the gun dropdown
document.addEventListener("mousedown", (e) => {
  if (ex.gunMenuOpen && !e.target.closest("#gunDD")) { ex.gunMenuOpen = false; refreshGunMenu(); }
});

/* opening a sheet exported before (CSV / TSV / xlsx) */
async function importSheet(file) {
  if (!file) return;
  try {
    const r = await fetch(`/api/import_sheet?name=${encodeURIComponent(file.name)}`, { method: "POST", body: await file.arrayBuffer() });
    const t = await r.json();
    if (!r.ok) throw new Error(t.error || r.statusText);
    ex.imported = t;
    ex.kind = "imported";
    storeResults();
    toast(`Imported ${t.rows.length.toLocaleString()} rows from ${file.name}.`, 3000);
  } catch (e) { toast(e.message, 4500); }
  renderExport();
}

/* every-gun best setups: slot locks and exclusions (shared default list with the finder) */
ex.exEdit = { slot: null, mode: "exclude", filter: "" };
let allAtts = null;
async function loadAllAtts() {
  if (allAtts) return allAtts;
  allAtts = await api("/api/attachments_all");
  return allAtts;
}
function exclTokens(o) { return o.excl || defaultTokenList(); }
/* toggle an attachment on every gun (its gun-only entries go either way: on
   every gun covers them, off clears the attachment entirely) */
function toggleEverywhere(set, t) {
  const a = allAtts && Object.values(allAtts).flat().find((x) => x.name === t);
  const ids = ((a && a.gun_ids) || []).map(([w]) => w);
  const covered = ids.length > 0 && ids.every((w) => set.has(`${w}::${t}`));
  const on = !(set.has(t) || covered);
  for (const x of [...set]) if (x.endsWith(`::${t}`)) set.delete(x);
  on ? set.add(t) : set.delete(t);
  return set;
}
function toggleExclusion(t) {
  const o = ex.o.allBest;
  const set = new Set(exclTokens(o));
  if (t.includes("::")) set.has(t) ? set.delete(t) : set.add(t); else toggleEverywhere(set, t);
  o.excl = [...set];
  renderExport();
}
function exportIsClear(o) { return !exclTokens(o).length && !Object.keys(o.locks).length; }
function slotTokens(o, slot) {
  // excluded tokens that belong to this slot ("GUN::name" tokens count too)
  const names = new Set((allAtts[slot] || []).map((a) => a.name));
  return exclTokens(o).filter((t) => names.has(t.includes("::") ? t.split("::")[1] : t));
}
function attName(slot, name) { const a = (allAtts[slot] || []).find((x) => x.name === name); return a ? a.displayname : name; }
function exSlotsHtml(o) {
  if (!allAtts) { loadAllAtts().then(() => { if (ex.kind === "allBest") renderExport(); }).catch(() => {}); return optField("Slots", `<span class="hint">Loading attachments…</span>`, null, true); }
  const E = ex.exEdit;
  const cards = SLOTS.map((slot) => {
    const locked = slot in o.locks;
    const exN = slotTokens(o, slot).length;
    const open = E.slot === slot ? E.mode : "";
    const status = locked ? `Locked: <b>${o.locks[slot] ? esc(attName(slot, o.locks[slot])) : "empty"}</b>` : `Searching${exN ? ` · <span class="exn">${exN} excluded</span>` : " everything"}`;
    return `<div class="oslot ${open ? "open" : ""} ${locked ? "kept" : ""}">
      <div class="oslot-top"><span class="nm">${slot}</span></div><div class="oslot-sub">${status}</div>
      <div class="oslot-btns">
        <button class="btn small ${open === "exclude" ? "on" : ""} ${exN ? "has" : ""}" data-xedit="exclude" data-slot="${slot}" ${locked ? "disabled" : ""}>${icon("x")}Exclude${exN ? ` (${exN})` : ""}</button>
        <button class="btn small ${open === "lock" ? "on" : ""} ${locked ? "lk" : ""}" data-xedit="lock" data-slot="${slot}">${icon("lock")}${locked ? "Locked" : "Lock"}</button></div></div>`;
  }).join("");
  const editor = E.slot ? `<div class="exeditor ${E.mode === "lock" ? "lockmode" : ""}"><div class="exhead">
      <h4>${E.mode === "lock" ? `Lock the ${E.slot.toLowerCase()} slot for every gun that can use it <span class="hint">· other guns search it as usual</span>` : `Exclude from every gun's ${E.slot.toLowerCase()} search <span class="hint">· click = every gun (red) · right-click = pick guns (orange)</span>`}</h4>
      <input id="exExSearch" placeholder="Filter…" value="${esc(E.filter)}">
      ${E.mode === "exclude" ? `<button class="btn small" data-xact="incl">Include all</button>` : ""}<button class="btn small primary" data-xact="done">Done</button></div>
      <div class="chips" id="exExChips"></div></div>` : "";
  return optField("Slots", `<div><div class="optslots">${cards}</div>${editor}
      <div class="exsum"><span class="hint">${exclTokens(o).length} attachment${exclTokens(o).length === 1 ? "" : "s"} excluded${o.excl ? "" : " (the default list)"}${Object.keys(o.locks).length ? ` · ${Object.keys(o.locks).length} slot${Object.keys(o.locks).length === 1 ? "" : "s"} locked` : ""}</span>
      <button class="link" data-xact="defaults">Edit default list</button><button class="link" data-xact="reset">${exportIsClear(o) ? "Restore default exclusions" : "Reset all"}</button></div></div>`,
    "Exclude leaves attachments out of every gun's search. Lock fixes a slot to one attachment (or empty) for every gun that can use it.", true);
}
function renderExclChips() {
  const box = $("exExChips");
  if (!box || !allAtts) return;
  const o = ex.o.allBest, { slot, mode } = ex.exEdit, f = norm(ex.exEdit.filter);
  const list = (allAtts[slot] || []).filter((a) => !f || norm(a.displayname).includes(f) || norm(a.only || "").includes(f));
  const meta = (a) => ` <span class="sm">${a.only ? esc(a.only) : `${a.guns} guns`}</span>`;
  if (mode === "lock") {
    const cur = slot in o.locks ? o.locks[slot] : null;
    box.innerHTML = `<span class="chip ${cur === null ? "on" : ""}" data-xlock="__search">Don't lock (search all)</span><span class="chip empty ${cur === "" ? "lk" : ""}" data-xlock="">Empty slot</span>`
      + list.slice(0, 400).map((a) => `<span class="chip ${cur === a.name ? "lk" : ""}" data-xlock="${esc(a.name)}" ${a.only ? "" : `title="${esc(gunListTip(a))}"`}>${esc(a.displayname)}${meta(a)}</span>`).join("");
    return;
  }
  box.innerHTML = exclChipsHtml(slot, list, exclTokens(o));
}

/* One chip per attachment. Click: exclude it on every gun. Right-click: a list of
   the guns that can use it, to exclude it on some of them only ("GUN::name"
   entries). A chip with gun-only exclusions shows which guns. */
function exclChipsHtml(slot, list, tokens) {
  const set = new Set(tokens);
  const gunOnly = (name) => tokens.filter((t) => t.endsWith(`::${name}`)).map((t) => t.slice(0, -name.length - 2));
  const rows = list.map((a) => {
    const ids = (a.gun_ids || []).map(([w]) => w);
    // gun-only entries that cover every gun it's on are the same as "every gun"
    const glob = set.has(a.name) || (ids.length > 0 && ids.every((w) => set.has(`${w}::${a.name}`)));
    const guns = glob ? [] : gunOnly(a.name);
    const disp = (w) => ((a.gun_ids || []).find(([id]) => id === w) || [w, w])[1];
    const only = guns.length ? ` <span class="xg">${guns.length === 1 ? esc(disp(guns[0])) : `${guns.length} guns`} only</span>` : "";
    const meta = ` <span class="sm">${a.only ? esc(a.only) : `${a.guns} guns`}</span>`;
    const tip = `${a.only ? `${a.only} only` : gunListTip(a)}${guns.length ? `\nExcluded on: ${guns.map(disp).join(", ")}` : ""}\nClick: exclude on every gun · Right-click: pick guns`;
    return { rank: glob ? 0 : guns.length ? 1 : 2, html: `<span class="chip ${glob ? "x" : guns.length ? "xpart" : ""}" data-tok="${esc(a.name)}" data-slot="${esc(slot)}" title="${esc(tip)}">${esc(a.displayname)}${meta}${only}</span>` };
  });
  rows.sort((x, y) => x.rank - y.rank);
  return rows.slice(0, 500).map((r) => r.html).join("") || `<span class="hint">Nothing matches.</span>`;
}

/* right-click menu: exclude an attachment on chosen guns */
const gunX = { box: null, slot: null, name: null, filter: "" };
function exclTarget(box) {
  // whose list a chip edits: the default list (editor dialog) or the export's own
  return box === "defChips"
    ? { get: () => defaultTokenList(), set: (t) => { prefs.defExcl = t; savePrefs(); renderDefaults(); afterDefaultsChanged(); } }
    : { get: () => exclTokens(ex.o.allBest), set: (t) => { ex.o.allBest.excl = t; renderExport(); } };
}
function closeGunX() { const m = document.querySelector(".gunxmenu"); if (m) m.remove(); gunX.name = null; }
function renderGunX() {
  const m = document.querySelector(".gunxmenu");
  if (!m) return;
  const a = (allAtts[gunX.slot] || []).find((x) => x.name === gunX.name);
  if (!a) { closeGunX(); return; }
  const t = exclTarget(gunX.box).get(), set = new Set(t), glob = set.has(a.name), f = norm(gunX.filter);
  const ids = (a.gun_ids || []).filter(([, d]) => !f || norm(d).includes(f));
  const n = (a.gun_ids || []).filter(([w]) => set.has(`${w}::${a.name}`)).length;
  m.querySelector(".gx-body").innerHTML = `<label class="gx-row gx-all"><input type="checkbox" data-gx="*" ${glob ? "checked" : ""}><b>Every gun</b><span class="sm">${a.guns}</span></label>
    ${ids.map(([w, d]) => `<label class="gx-row ${glob ? "dim" : ""}"><input type="checkbox" data-gx="${esc(w)}" ${glob || set.has(`${w}::${a.name}`) ? "checked" : ""} ${glob ? "disabled" : ""}>${esc(d)}</label>`).join("")}`;
  m.querySelector(".gx-count").textContent = glob ? "Excluded on every gun" : n ? `Excluded on ${n} gun${n === 1 ? "" : "s"}` : "Not excluded";
}
function openGunX(ev, chip) {
  closeGunX();
  const a = (allAtts[chip.dataset.slot] || []).find((x) => x.name === chip.dataset.tok);
  if (!a) return;
  Object.assign(gunX, { box: chip.closest("#defChips") ? "defChips" : "exExChips", slot: chip.dataset.slot, name: a.name, filter: "" });
  const m = document.createElement("div");
  m.className = "gunxmenu";
  m.innerHTML = `<div class="gx-head"><b>${esc(a.displayname)}</b><span class="hint">exclude on…</span></div>
    ${(a.gun_ids || []).length > 10 ? `<input class="gx-filter" placeholder="Find a gun…">` : ""}
    <div class="gx-body"></div><div class="gx-foot"><span class="hint gx-count"></span><button class="btn small" data-gxdone>Done</button></div>`;
  document.body.appendChild(m);
  renderGunX();
  const w = m.offsetWidth, h = m.offsetHeight;
  m.style.left = `${Math.max(8, Math.min(ev.clientX, innerWidth - w - 8))}px`;
  m.style.top = `${Math.max(8, Math.min(ev.clientY, innerHeight - h - 8))}px`;
  const fi = m.querySelector(".gx-filter");
  if (fi) { fi.addEventListener("input", () => { gunX.filter = fi.value; renderGunX(); }); fi.focus(); }
  m.addEventListener("change", (e) => {
    const c = e.target.closest("[data-gx]");
    if (!c) return;
    const tgt = exclTarget(gunX.box), set = new Set(tgt.get()), name = gunX.name;
    if (c.dataset.gx === "*") {
      // every gun: one entry for all of them (gun-only entries for it are dropped)
      for (const x of [...set]) if (x.endsWith(`::${name}`)) set.delete(x);
      c.checked ? set.add(name) : set.delete(name);
    } else {
      const k = `${c.dataset.gx}::${name}`;
      c.checked ? set.add(k) : set.delete(k);
      // every gun that has it ticked one by one (e.g. the only gun it's on) is
      // simply "excluded on every gun"
      const a = (allAtts[gunX.slot] || []).find((x) => x.name === name);
      const ids = (a && a.gun_ids || []).map(([w]) => w);
      if (ids.length && ids.every((w) => set.has(`${w}::${name}`))) {
        for (const w of ids) set.delete(`${w}::${name}`);
        set.add(name);
      }
    }
    tgt.set([...set]);
    renderGunX();
  });
  m.querySelector("[data-gxdone]").addEventListener("click", closeGunX);
}
document.addEventListener("contextmenu", (e) => {
  const chip = e.target.closest("#defChips [data-tok], #exExChips [data-tok]");
  if (!chip || !allAtts || ex.exEdit.mode === "lock" && chip.closest("#exExChips")) return;
  e.preventDefault();
  openGunX(e, chip);
});
document.addEventListener("mousedown", (e) => { if (!e.target.closest(".gunxmenu")) closeGunX(); }, true);
document.addEventListener("keydown", (e) => { if (e.key === "Escape" && document.querySelector(".gunxmenu")) { closeGunX(); e.stopPropagation(); } }, true);

function gunListTip(a) { return a.gun_list ? `${a.guns} guns: ${a.gun_list.join(", ")}` : `${a.guns} guns`; }

/* ------------------------------------------------------------------ editing the default exclusion list */
const defEdit = { slot: "Barrel", filter: "" };
async function openDefaultsEditor() {
  closePopover();
  try { await loadAllAtts(); } catch (e) { toast(`Couldn't load attachments: ${e.message}`, 3500); return; }
  $("defSlots").innerHTML = SLOTS.map((sl) => `<button data-v="${sl}" class="${sl === defEdit.slot ? "on" : ""}">${sl}</button>`).join("");
  $("defSearch").value = defEdit.filter;
  openModal("defModal");
  renderDefaults();
}
function renderDefaults() {
  const tokens = defaultTokenList(), slot = defEdit.slot, f = norm(defEdit.filter);
  const list = (allAtts[slot] || []).filter((a) => !f || norm(a.displayname).includes(f) || norm(a.only || "").includes(f));
  $("defChips").innerHTML = exclChipsHtml(slot, list, tokens);
  const nGun = tokens.filter((t) => t.includes("::")).length, nAll = tokens.length - nGun;
  $("defCount").textContent = `${nAll} excluded on every gun · ${nGun} on single guns${prefs.defExcl ? " (your list)" : " (built-in list)"}`;
}
function afterDefaultsChanged() {
  // finder / export pick up the new defaults straight away
  if (!$("optModal").classList.contains("hidden")) { renderOptSlots(); renderSlotEditor(); }
  if (!$("exportModal").classList.contains("hidden")) renderExport();
}
function initDefaultsEditor() {
  $("defSlots").addEventListener("click", (e) => { const b = e.target.closest("button"); if (!b) return; defEdit.slot = b.dataset.v; $("defSlots").querySelectorAll("button").forEach((x) => x.classList.toggle("on", x === b)); renderDefaults(); });
  $("defSearch").addEventListener("input", (e) => { defEdit.filter = e.target.value; renderDefaults(); });
  $("defChips").addEventListener("click", (e) => {
    const c = e.target.closest("[data-tok]"); if (!c) return;
    const set = toggleEverywhere(new Set(defaultTokenList()), c.dataset.tok);
    prefs.defExcl = [...set]; savePrefs(); renderDefaults(); afterDefaultsChanged();
  });
  $("defBuiltin").addEventListener("click", () => { prefs.defExcl = null; savePrefs(); renderDefaults(); afterDefaultsChanged(); toast("Built-in default list restored."); });
  $("defDone").addEventListener("click", () => closeModal("defModal"));
  $("defModal").addEventListener("mousedown", (e) => { if (e.target === $("defModal")) closeModal("defModal"); });
}

/* every-gun jobs: start / stop / progress */
function needsJob() { return ex.kind === "allBest" || (ex.kind === "allStats" && ex.o.allStats.sim); }
function jobKey() { return ex.kind === "allBest" ? "allBest" : "allStatsSim"; }
function gunsSelected(classes, guns) {
  if (guns) return guns.length;
  return Object.entries(state.catalog.classes).filter(([c]) => !classes || classes.includes(c)).reduce((n, [, l]) => n + l.length, 0);
}
function renderExRun() {
  const box = $("exRun");
  if (!needsJob()) { box.innerHTML = ""; return; }
  const j = ex.jobs[jobKey()];
  const o = ex.o[ex.kind];
  const n = gunsSelected(o.classes, ex.kind === "allBest" ? o.guns : null);
  const running = j && !j.done;
  const pctDone = j ? Math.round((j.progress || 0) * 100) : 0;
  let label = `${n} gun${n === 1 ? "" : "s"} selected`;
  if (j) {
    const eta = j.progress > 0.02 && !j.done ? Math.max(0, (j.elapsed / j.progress) * (1 - j.progress)) : null;
    label = j.done ? `${j.error === "cancelled" ? "Stopped" : j.error ? `Failed: ${esc(j.error)}` : "Finished"} · ${j.rows} rows · ${j.guns_done}/${j.guns_total} guns · ${Math.round(j.elapsed)}s`
      : `${pctDone}% · ${esc(j.stage || "")}${eta != null ? ` · about ${eta > 90 ? `${Math.round(eta / 60)} min` : `${Math.round(eta)} s`} left` : ""}`;
  }
  const can = n && !(ex.kind === "allBest" && !(o.lists || []).length);
  box.innerHTML = `${running ? `<button class="btn" id="exStop" ${j.stopping ? "disabled" : ""}>${icon("stop")}${j.stopping ? "Stopping…" : "Stop"}</button>` : `<button class="btn primary" id="exStart" ${can ? "" : "disabled"}>${icon("bolt")}${j ? "Run again" : "Start"}</button>`}
    <div class="progress ${j ? "show" : ""}"><div class="bar" style="width:${j ? pctDone : 0}%"></div><span class="label">${label}</span></div>`;
  if (!j) box.querySelector(".progress").classList.add("show");
  const st = $("exStart"), sp = $("exStop");
  if (st) st.addEventListener("click", startExportJob);
  if (sp) sp.addEventListener("click", () => {
    const jj = ex.jobs[jobKey()];
    if (!jj) return;
    jj.stopping = true;
    renderExRun();
    api("/api/optimize/cancel", { id: jj.id }).catch(() => {});
  });
}
async function startExportJob() {
  const key = jobKey(), kind = ex.kind;
  const o = ex.o[kind];
  const body = kind === "allBest"
    ? { kind: "best", classes: null, weapons: o.guns, metric: o.metric, shotguns: o.shotguns || "oneshot", lists: o.lists, per_gun: o.perGun, settings: batchSettings(o), firemode_pref: o.fire,
      exclude_tokens: exclTokens(o), locks: o.locks, tiebreak: tiebreakList(), skip_restricted: skipRestricted() }
    : { kind: "stats", classes: o.classes, distances: parseDistances(o.distances), groups: o.groups, runs: o.runs, settings: batchSettings(o), firemode_pref: o.fire };
  try {
    const { id } = await api("/api/batch", body);
    ex.jobs[key] = { id, progress: 0, stage: "Starting", done: false, rows: 0, elapsed: 0, guns_done: 0, guns_total: gunsSelected(o.classes, kind === "allBest" ? o.guns : null) };
    renderExRun();
    pollExportJob(key);
  } catch (e) { toast(`Couldn't start: ${e.message}`, 4000); }
}
async function pollExportJob(key) {
  const j = ex.jobs[key];
  if (!j) return;
  let st;
  try { st = await api(`/api/job?id=${j.id}&table=1`); } catch (e) { setTimeout(() => pollExportJob(key), 2000); return; }
  Object.assign(j, st);
  if (!$("exportModal").classList.contains("hidden") && jobKey() === key && needsJob()) { renderExRun(); buildTable(); }
  if (!st.done) setTimeout(() => pollExportJob(key), 1500);
  else {
    storeResults();
    if (!st.error) toast(`Export table ready: ${st.rows} rows.`, 3000);
  }
}

function parseDistances(s) {
  const v = String(s).split(/[,;\s]+/).map(Number).filter((x) => Number.isFinite(x) && x >= 0);
  return [...new Set(v)].sort((a, b) => a - b).slice(0, 20);
}

/* ------------------------------------------------------------------ building the table */
let tableReq = 0;
async function buildTable() {
  const id = ++tableReq;
  let t = null;
  try {
    if (ex.kind === "allBest") t = (ex.jobs.allBest && ex.jobs.allBest.table) || null;
    else if (ex.kind === "gunBest") t = gunBestTable();
    else if (ex.kind === "allStats") {
      const o = ex.o.allStats;
      if (o.sim) t = (ex.jobs.allStatsSim && ex.jobs.allStatsSim.table) || null;
      else t = await api("/api/export/stats", { classes: o.classes, distances: parseDistances(o.distances), health: +o.health || 100, groups: o.groups, settings: edits() });
    } else if (ex.kind === "damage") t = damageTable();
    else if (ex.kind === "imported") t = ex.imported;
    else t = resultsTable();
  } catch (e) { t = null; $("exCount").textContent = e.message; }
  if (id !== tableReq) return;
  ex.table = t;
  renderPreview();
}
/* full-screen toggle (top right, or F), remembered like the finder's */
function setExportFull(on) {
  $("exportModal").classList.toggle("full", on);
  $("exportFull").classList.toggle("on", on);
  $("exportFull").title = on ? "Exit full screen (F)" : "Full screen (F)";
}
function toggleExportFull() {
  prefs.exportFull = !$("exportModal").classList.contains("full");
  savePrefs();
  setExportFull(prefs.exportFull);
}
function gunBestResult() {
  return state.optResults[state.weapon] || state.optResults[state.lastOptWeapon] || null;
}
function rLabel(r, slot, name) { return ((r.labels || {})[slot] || {})[name] || attLabel(slot, name); }
function gunBestTable() {
  const r = gunBestResult();
  if (!r) return null;
  const o = ex.o.gunBest;
  const goal = GOAL_SHORT[r.metric] || r.metric;
  const m = metricScale(r.metric);
  const stk = isStk(r.metric);
  // first STK: the shots and range as text; vs #1 in shots when that differs, else studs
  const stkVs = (v, k) => {
    if (k !== "combined") return v || 0;
    const d = stkDiff(v || 0);
    return d.shots ? `${d.shots > 0 ? "+" : "−"}${Math.abs(d.shots)} shot${Math.abs(d.shots) === 1 ? "" : "s"}` : `${d.studs > 0 ? "+" : d.studs < 0 ? "−" : "±"}${Math.abs(d.studs).toFixed(1)} st`;
  };
  const lab = { spread: "Lowest spread", climb: "Lowest climb", combined: "Best overall" };
  const lists = ["spread", "climb", "combined"].filter((k) => (o.lists || []).includes(k) && r.lists[k]);
  // "List" only with several lists, "#" only with several setups per list
  const showList = lists.length > 1, showPos = o.top !== 1;
  const columns = [...(showList ? [col("List")] : []), ...(showPos ? [col("#", "int")] : []), ...SLOTS.map((s) => col(s)), col("Spread (st)", "num", 4), col("Climb (st)", "num", 4),
    ...(stk ? [col(goal), col(`± ${goal} (st)`, "num", 1), col("vs #1 in list")]
      : [col(`${goal}${m.unit ? ` (${m.unit === "%" ? "%" : m.unit})` : ""}`, "num", m.d), col(`± ${goal}`, "num", m.d), col("vs #1 in list", "num", 4)]),
    col("Handling vs bare gun", "pct", 1),
    col("Avg distance from aim (st)", "num", 3), col("Avg TTK (ms)", "num", 0), col(`On target (${+((r.scenario || {}).distance ?? 50)} st)`, "pct", 1), col("Headshots", "pct", 1), col("Kills / mag", "pct", 0)];
  const rows = [];
  for (const k of lists) {
    r.lists[k].slice(0, o.top || undefined).forEach((x, i) => {
      const s = x.summary || {};
      rows.push([...(showList ? [lab[k]] : []), ...(showPos ? [i + 1] : []), ...SLOTS.map((sl) => (x.attachments[sl] ? rLabel(r, sl, x.attachments[sl]) : "")), x.spread, x.climb,
        ...(stk ? [s.oneshot_band || stkText(x.score).replace(/<[^>]+>/g, " ").trim(), x.score_err, i === 0 ? "best" : stkVs(x.vs_best, k)]
          : [x.score * m.k, x.score_err * m.k, i === 0 ? 0 : (x.vs_best || 0) * (k === "combined" ? m.k : 1)]),
        x.handling ?? null, s.aim_error, s.ttk_mean != null ? s.ttk_mean * 1000 : null, s.hit_rate, s.head_rate, s.kill_rate]);
    });
  }
  const sheets = [];
  if (o.breakdown && r.slot_rankings) {
    const bc = [col("Slot"), col("Attachment"), col("Identical to"), stk ? col(`${goal} vs empty`) : col(`${goal} vs empty`, "num", m.d), col("Climb vs empty (st)", "num", 4), col("Spread vs empty (st)", "num", 4)];
    const br = [];
    for (const slot of SLOTS) for (const e of (r.slot_rankings[slot] || [])) {
      br.push([slot, e.attachment ? rLabel(r, slot, e.attachment) : "None", e.same.map((n) => (n ? rLabel(r, slot, n) : "None")).join(", "),
        e.delta != null ? (stk ? stkVs(e.delta, "combined") : e.delta * m.k) : null, e.climb_delta, e.spread_delta]);
    }
    sheets.push({ name: "Each attachment", columns: bc, rows: br });
  }
  return { name: `${r.gunName || state.weaponInfo.displayname} best setups`, columns, rows, extra: sheets };
}
function damageTable() {
  const st = state.stats;
  if (!st || !(st.damageGraph || []).length) return null;
  const o = ex.o.damage;
  const hp = +o.health || 100;
  const p = st.pelletcount || 1;
  const mult = { Head: st.multhead, Torso: st.multtorso, Limb: st.multlimb };
  const stk = (d) => (d > 0 ? Math.ceil(hp / d - 1e-9) : null);
  const name = `${state.weaponInfo.displayname} damage`;
  if (o.mode !== "step") {
    // one row per band where shots to kill stays the same, for each body part
    const max = Math.max(1, +o.max || autoMax());
    const res = 0.01;
    const columns = [col("Body part"), col("Shots to kill", "int"), col("From (st)", "num", 2), col("To (st)", "num", 2),
      col(`Damage at start${p > 1 ? " (all pellets)" : ""}`, "num", 2), col(`Damage at end${p > 1 ? " (all pellets)" : ""}`, "num", 2)];
    const rows = [];
    for (const [part, m] of Object.entries(mult)) {
      let from = 0, k = stk(dmgAt(st.damageGraph, 0) * p * m);
      for (let d = res; d <= max + 1e-9; d += res) {
        const kk = stk(dmgAt(st.damageGraph, d) * p * m);
        if (kk !== k) {
          rows.push([part, k, from, +d.toFixed(2), dmgAt(st.damageGraph, from) * p * m, dmgAt(st.damageGraph, d - res) * p * m]);
          from = +d.toFixed(2); k = kk;
        }
      }
      rows.push([part, k, from, "inf", dmgAt(st.damageGraph, from) * p * m, dmgAt(st.damageGraph, max) * p * m]);
    }
    return { name, columns, rows };
  }
  const step = Math.max(0.5, +o.step || 5), max = Math.max(step, +o.max || autoMax());
  const columns = [col("Range (st)", "num", 1), col(`Damage${p > 1 ? " / pellet" : ""}`, "num", 2), col("Head", "num", 2), col("Torso", "num", 2), col("Limb", "num", 2),
    col("STK head", "int"), col("STK torso", "int"), col("STK limb", "int")];
  const rows = [];
  for (let d = 0; d <= max + 1e-9; d += step) {
    const b = dmgAt(st.damageGraph, d);
    rows.push([+d.toFixed(2), b, b * st.multhead, b * st.multtorso, b * st.multlimb, stk(b * p * st.multhead), stk(b * p * st.multtorso), stk(b * p * st.multlimb)]);
  }
  return { name, columns, rows };
}
function resultsTable() {
  // the range each result was simulated at: in the header when they all share it
  const dists = [...(state.lastDump ? [state.lastDump.distance] : []), ...state.snapshots.map((sn) => sn.distance)];
  const one = dists.length && dists.every((d) => d != null && d === dists[0]);
  const columns = [col("Pattern"), ...(one ? [] : [col("Range (st)", "num", 1)]), col("Avg distance from aim (st)", "num", 3), col(one ? `On target (${+dists[0]} st)` : "On target", "pct", 1), col("Headshots", "pct", 1), col("Torso", "pct", 1), col("Limbs", "pct", 1),
    col("Kills / mag", "pct", 0), col("Avg TTK (ms)", "num", 0), col("Shots to kill", "num", 2), col("Damage / mag", "num", 0), col("Climb (st)", "num", 3), col("Spread (st)", "num", 3)];
  const row = (name, s, d) => [name, ...(one ? [] : [d ?? null]), s.aim_error, s.hit_rate, s.head_rate, s.torso_rate, s.limb_rate, s.kill_rate, s.ttk_mean != null ? s.ttk_mean * 1000 : null, s.stk_mean, s.avg_mag_damage, s.final_climb, s.random_radius];
  const rows = [];
  if (state.lastDump) rows.push(row(`Now: ${state.lastDump.label || currentLabel()}`, state.lastDump.summary, state.lastDump.distance));
  state.snapshots.forEach((sn, i) => rows.push(row(`#${i + 1}: ${sn.name}`, sn.summary, sn.distance)));
  return rows.length ? { name: "Simulation results", columns, rows } : null;
}

/* ------------------------------------------------------------------ preview + output */
/* a value the row doesn't have (not that kind of gun, no result...) reads "N/A";
   an empty attachment slot ("") stays blank */
const NA = "N/A";
function cellText(c, v, forSheet) {
  if (v === null || v === undefined || (typeof v === "number" && !Number.isFinite(v))) return NA;
  if (c.type === "pct" && typeof v === "number") return `${(v * 100).toFixed(c.d ?? 1)}%`;
  if (typeof v === "number" && c.d != null) return v.toFixed(c.d);
  const s = String(v);
  return forSheet ? s.replace(/[\t\r\n]+/g, " ") : s;
}
/* click a column header to sort (again to reverse, a third time to undo); the
   copied / saved sheet keeps the order you see */
function tableSig(t) { return t ? `${t.name}|${t.columns.map((c) => c.name).join("|")}` : ""; }
/* One-shot range text ("98.0", "4.6–57.0", "197.4+", "0–20.0, 50.0–80.0",
   "any range"): how many studs it one-shots over, like the finder's coverage
   score ("+" runs to the 2000 st the bands are measured to). null: not a range. */
const ONESHOT_MAX = 2000;
function bandLength(s) {
  s = s.trim();
  if (s === "any range") return ONESHOT_MAX;
  const parts = s.split(/\s*,\s*/);
  let total = 0;
  for (const p of parts) {
    let m;
    if ((m = /^(\d+(?:\.\d+)?)$/.exec(p))) total += +m[1];                           // from point blank
    else if ((m = /^(\d+(?:\.\d+)?)\s*[–-]\s*(\d+(?:\.\d+)?)$/.exec(p))) total += Math.max(0, m[2] - m[1]);
    else if ((m = /^(\d+(?:\.\d+)?)\+$/.exec(p))) total += Math.max(0, ONESHOT_MAX - m[1]);
    else return null;
  }
  return total;
}
function sortValue(v) {
  if (v === null || v === undefined || v === "" || v === NA || v === "–") return null;
  if (typeof v === "number") return Number.isFinite(v) ? v : null;
  const s = String(v);
  // shots to kill ("2-shot: 87.9 (limb)"): fewer shots is better than any range,
  // then the longer the range the better, so higher = better like other numbers
  const stk = /^(\d+)-shot:\s*(.*?)(?:\s*\([^)]*\))?$/.exec(s.trim());
  if (stk) {
    const len = bandLength(stk[2]);
    return -(+stk[1]) * 1e6 + (len == null ? 0 : len);
  }
  const band = /[–+]|any range/.test(s) ? bandLength(s) : null;
  if (band != null) return band;
  const n = Number(s.replace(/[%,\s]/g, ""));
  return Number.isFinite(n) && /\d/.test(s) ? n : s;
}
function viewTable(t) {
  const so = ex.sort;
  if (!t || !so || so.sig !== tableSig(t)) return t;
  const k = so.col, dir = so.dir;
  const rows = t.rows.map((r, i) => [r, i]).sort((a, b) => {
    const x = sortValue(a[0][k]), y = sortValue(b[0][k]);
    if (x === null || y === null) return (x === null) - (y === null) || a[1] - b[1]; // blanks last
    const c = typeof x === "number" && typeof y === "number" ? x - y : String(x).localeCompare(String(y), undefined, { numeric: true, sensitivity: "base" });
    return c * dir || a[1] - b[1];
  }).map((x) => x[0]);
  return { ...t, rows };
}
function sortBy(k) {
  const sig = tableSig(ex.table);
  const so = ex.sort && ex.sort.sig === sig && ex.sort.col === k ? ex.sort : null;
  ex.sort = !so ? { sig, col: k, dir: 1 } : so.dir === 1 ? { sig, col: k, dir: -1 } : null;
  renderPreview();
}
function renderPreview() {
  const t = viewTable(ex.table);
  const has = !!(t && t.rows && t.rows.length);
  for (const id of ["exCopy", "exXlsx", "exCsv"]) $(id).disabled = !has;
  if (!t || !t.rows.length) {
    const msg = needsJob() ? (ex.jobs[jobKey()] ? "Rows appear here as guns finish." : "Press Start to build this table.") : ex.kind === "gunBest" ? "" : ex.kind === "imported" ? "Import a sheet to see it here." : "Nothing to export yet.";
    $("exPreview").innerHTML = msg ? `<div class="empty-state"><div><p>${msg}</p></div></div>` : "";
    $("exCount").textContent = "";
    return;
  }
  const max = 300;
  const so = ex.sort && ex.sort.sig === tableSig(ex.table) ? ex.sort : null;
  const head = `<tr><th class="rn"></th>${t.columns.map((c, k) => `<th class="sortable ${so && so.col === k ? (so.dir > 0 ? "asc" : "desc") : ""}" data-sort="${k}" title="Sort by ${esc(c.name)}">${esc(c.name)}</th>`).join("")}</tr>`;
  const body = t.rows.slice(0, max).map((r, i) => `<tr><td class="rn">${i + 1}</td>${t.columns.map((c, k) => `<td class="${c.type === "text" ? "" : "n"}">${esc(cellText(c, r[k]))}</td>`).join("")}</tr>`).join("");
  $("exPreview").innerHTML = `<table class="grid"><thead>${head}</thead><tbody>${body}</tbody></table>`;
  $("exPreview").querySelectorAll("[data-sort]").forEach((th) => th.addEventListener("click", () => sortBy(+th.dataset.sort)));
  $("exCount").textContent = `${t.rows.length.toLocaleString()} rows × ${t.columns.length} columns${t.rows.length > max ? ` · showing the first ${max}` : ""}`;
}
function tableTSV(t) {
  return [t.columns.map((c) => c.name).join("\t"), ...t.rows.map((r) => t.columns.map((c, k) => cellText(c, r[k], true)).join("\t"))].join("\n");
}
async function copyTable() {
  const t = viewTable(ex.table);
  if (!t) return;
  const text = tableTSV(t);
  try { await navigator.clipboard.writeText(text); }
  catch (e) {
    const ta = document.createElement("textarea");
    ta.value = text; document.body.appendChild(ta); ta.select();
    try { document.execCommand("copy"); } finally { ta.remove(); }
  }
  toast(`Copied ${t.rows.length.toLocaleString()} rows — click cell A1 in Google Sheets and paste.`, 3500);
}
function fileName(t) {
  const d = new Date();
  const stamp = `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
  return `RecoilSim ${t.name} ${stamp}`;
}
async function downloadTable(format) {
  const t = viewTable(ex.table);
  if (!t) return;
  const na = (rows) => rows.map((r) => r.map((v) => (v === null || v === undefined || (typeof v === "number" && !Number.isFinite(v)) ? NA : v)));
  const sheets = [{ name: t.name, columns: t.columns, rows: na(t.rows) }, ...(format === "xlsx" ? (t.extra || []).map((x) => ({ ...x, rows: na(x.rows) })) : [])];
  try {
    const r = await fetch("/api/export/file", { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify({ format, name: fileName(t), sheets }) });
    if (!r.ok) throw new Error(r.statusText);
    const blob = await r.blob();
    const a = document.createElement("a");
    a.href = URL.createObjectURL(blob);
    a.download = `${fileName(t)}.${format}`;
    document.body.appendChild(a); a.click(); a.remove();
    setTimeout(() => URL.revokeObjectURL(a.href), 5000);
    toast(format === "xlsx" ? "Excel file saved — in Google Sheets use File → Import to open it." : "CSV saved.", 3500);
  } catch (e) { toast(`Couldn't save the file: ${e.message}`, 4000); }
}

;
/* RecoilSim front-end — start-up, saving / restoring the session, and wiring
   every control to what it does. */
"use strict";

let setAimSeg, setStanceSeg, setViewSeg, setPatViewSeg, setInputSeg;

/* ------------------------------------------------------------------ what gets saved */
function uiState() {
  // everything about the page worth bringing back with "Load previous session"
  const tab = document.querySelector("#rightTabs [data-tab].on");
  return {
    dumps: +$("dumps").value || 500, autoRun: $("autoRun").checked, sound: state.sound, speed: $("speed").value,
    patternView: state.patternView, patternFit: state.patternFit, patternZoom: state.patternZoom,
    rightTab: tab ? tab.dataset.tab : "pattern", moreResults: !!state.showMoreResults,
    leftHidden: $("leftPanel").classList.contains("hidden"), rightHidden: $("rightPanel").classList.contains("hidden"),
    orbit: state.orbit, mouseAim: !!state.mouseAim, mouseSens: state.mouseSens || 1, ...finderUiState(),
  };
}
function applyUi(u) {
  if (!u) return;
  if (u.dumps) { $("dumps").value = u.dumps; clampDumps(); }
  if (u.autoRun != null) $("autoRun").checked = u.autoRun;
  if (u.sound != null) setSound(u.sound);
  if (u.speed) $("speed").value = u.speed;
  if (u.patternView) { state.patternView = u.patternView; setPatViewSeg(u.patternView); }
  if (u.patternFit) setFit(u.patternFit);
  if (u.rightTab) showTab(u.rightTab);
  if (u.moreResults != null) state.showMoreResults = u.moreResults;
  if (u.leftHidden) collapse("leftPanel", true);
  if (u.rightHidden) collapse("rightPanel", true);
  if (u.orbit) state.orbit = { ...state.orbit, ...u.orbit };
  if (u.mouseAim != null) setMouseAim(u.mouseAim);
  if (u.mouseSens) { state.mouseSens = u.mouseSens; setRange("mouseSens", u.mouseSens); $("mouseSensVal").textContent = `${(+u.mouseSens).toFixed(2)}×`; }
  if (u.patternZoom) setZoom(u.patternZoom);
  applyFinderUi(u);
}
function saveSettings() {
  state.saved.settings = settings();
  state.saved.ui = uiState();
  state.saved.view = state.view;
  state.saved.weapon = state.weapon;
  state.saved.attachments = state.saved.attachments || {};
  state.saved.attachments[state.weapon] = state.attachments;
  store();
}
const saveSoon = debounce(() => saveSettings(), 400);

function saveIsDefault(prev) {
  // nothing worth offering: same as what a fresh start looks like
  if ((prev.snapshots || []).length) return false;
  if (Object.values(prev.excludes || {}).some((slots) => Object.values(slots || {}).some((l) => (l || []).length))) return false;
  if (Object.values(prev.attachments || {}).some((a) => Object.values(a || {}).some(Boolean))) return false;
  if (prev.weapon && prev.weapon !== state.weapon) return false;
  if (prev.view && prev.view !== state.view) return false;
  if (prev.settings && stableJSON(prev.settings) !== stableJSON(settings())) return false;
  if (prev.ui && stableJSON(prev.ui) !== stableJSON(uiState())) return false;
  if (prev.recoilEdits && Object.keys(prev.recoilEdits).length) return false;
  if (prev.statEdits && Object.keys(prev.statEdits).length) return false;
  if (prev.statExtras && Object.keys(prev.statExtras).length) return false;
  if (prev.exportOpts && stableJSON(prev.exportOpts) !== stableJSON(Object.fromEntries(EXPORT_SAVED.map((k) => [k, ex.o[k]])))) return false;
  if (sessionPrefsChanged()) return false;
  if (settingsChanged()) return false;
  return true;
}
/* the Settings panel's display prefs (Restore defaults puts them back), and the game
   data version, the Prod / Test switch in the top bar (Start fresh resets both) */
const DISPLAY_PREFS = ["fov", "fovSet", "ghost", "tracers", "markers", "numbers", "heat", "vol", "glass"];
function onTestData() { return ((state.catalog || {}).source || "prod") !== "prod"; }
function settingsChanged() {
  // hosted: test data picked by the link they just opened isn't a changed setting
  return (onTestData() && !(window.HOSTED && window.HOSTED.asked)) || DISPLAY_PREFS.some((k) => prefs[k] !== PREF_DEFAULTS[k]);
}
async function resetSettings(dataToo = true) {
  for (const k of DISPLAY_PREFS) prefs[k] = PREF_DEFAULTS[k];
  savePrefs();
  applyPrefsToControls();
  drawPattern();
  const cat = state.catalog || {};
  if (dataToo && onTestData() && !cat.source_locked && ((cat.sources || {}).prod || {}).available) {
    try {
      toast("Back to prod data…", 4000);
      await api("/api/source", { source: "prod" });
      location.reload();
    } catch (err) {
      showError(err.message || String(err));
    }
  }
}
/* preferences that belong to the work, not to the Settings panel: Start fresh resets them */
const SESSION_PREFS = ["tiebreak", "defExcl", "exportFull", "finderFull", "killFull", "rdFull", "diffFull", "skipRestricted"];
function sessionPrefsChanged() {
  return (tbPrefs().custom) || prefs.defExcl != null || !!prefs.exportFull || !!prefs.finderFull || !!prefs.killFull || !!prefs.rdFull || !!prefs.diffFull || !skipRestricted();
}
function resetSessionPrefs() {
  for (const k of SESSION_PREFS) delete prefs[k];
  prefs.defExcl = null;
  savePrefs();
  renderTieboxes();
  if (typeof setExportFull === "function") setExportFull(false);
  if (typeof setFinderFull === "function") setFinderFull(false);
  setKillFull(false); setRdFull(false); setDiffFull(false);
  setSkipRestricted(true);
  if (typeof renderDefaults === "function" && $("exportModal") && !$("exportModal").classList.contains("hidden")) renderDefaults();
}
function offerPreviousSave() {
  // just switched game version (Settings): carry on without asking
  let switched = false;
  try { switched = sessionStorage.getItem(SWITCH_KEY) === "1"; sessionStorage.removeItem(SWITCH_KEY); } catch (e) { /* storage unavailable */ }
  // just imported someone's session (Settings): that one, results included, without asking
  let imported = false;
  try { imported = sessionStorage.getItem(IMPORT_KEY) === "1"; sessionStorage.removeItem(IMPORT_KEY); } catch (e) { /* storage unavailable */ }
  const prev = state.prevSave;
  if (!prev) {
    // no session to load, but the Settings panel (or the test place's data) isn't at
    // its defaults: still offer a fresh start
    if (switched || !settingsChanged()) return;
    $("loadInfo").innerHTML = `Last time you used ${onTestData() ? "the <b>test place's data</b>" : "your own settings"}. Starting fresh puts the Settings panel (field of view, sound, graphics) back to its defaults${onTestData() ? " and goes back to prod data" : ""}.`;
    openModal("loadModal");
    $("loadNo").onclick = () => { closeModal("loadModal"); resetSettings(); };
    $("loadYes").onclick = () => closeModal("loadModal");
    return;
  }
  if (!imported && saveIsDefault(prev)) {
    // the last session never changed anything: just start, no question
    state.prevSave = null;
    state.awaitingLoadChoice = false;
    return;
  }
  const w = prev.weapon ? findWeapon(prev.weapon) : null;
  const atts = w && prev.attachments && prev.attachments[prev.weapon] ? Object.values(prev.attachments[prev.weapon]).filter(Boolean).length : 0;
  const snaps = (prev.snapshots || []).length;
  const bits = [];
  if (prev.settings) bits.push(`${prev.settings.distance} st`, prev.settings.aiming === false ? "hip fire" : "aimed");
  if (snaps) bits.push(`${snaps} saved pattern${snaps === 1 ? "" : "s"}`);
  if (onTestData()) bits.push("test place data");
  $("loadInfo").innerHTML = `Last time you had ${w ? `the <b>${esc(w.displayname)}</b>${atts ? ` with ${atts} attachment${atts === 1 ? "" : "s"}` : ""}` : "your own settings"}${bits.length ? ` (${bits.join(", ")})` : ""}. Starting fresh replaces that save once you change something, and resets the tie-breakers, your default exclusion list, edited recoil and gun stats and the Settings panel (field of view, sound, graphics)${onTestData() ? ", and goes back to prod data" : ""}.`;
  if (!switched && !imported) openModal("loadModal");
  const close = () => { closeModal("loadModal"); state.awaitingLoadChoice = false; };
  $("loadNo").onclick = () => { close(); state.prevSave = null; clearResults(); resetSessionPrefs(); store(); resetSettings(); };
  $("loadYes").onclick = async () => {
    // work from a copy: restoring settings saves as it goes, and that must not
    // overwrite the values still to be restored (it used to reset the gun)
    const save = JSON.parse(JSON.stringify(prev));
    const name = save.weapon && findWeapon(save.weapon) ? save.weapon : state.weapon;
    state.saved = JSON.parse(JSON.stringify(prev));
    state.snapshots = Array.isArray(save.snapshots) ? save.snapshots : [];
    state.excludes = save.excludes || {};
    state.recoilEdits = save.recoilEdits && typeof save.recoilEdits === "object" ? save.recoilEdits : {};
    state.statEdits = save.statEdits && typeof save.statEdits === "object" ? save.statEdits : {};
    state.statExtras = save.statExtras && typeof save.statExtras === "object" ? save.statExtras : {};
    close();
    state.restoring = true;
    if (save.settings) applySavedSettings(save.settings);
    if (save.view) setView(save.view);
    restoreExportOpts(save.exportOpts);
    // results: the finder's lists, every-gun export tables, an imported sheet
    // (finder / export results belong to the game version they were made with)
    const res = switched ? null : loadResults();
    if (res) {
      Object.assign(state.optResults, res.optResults || {});
      if (res.lastOptWeapon) state.lastOptWeapon = res.lastOptWeapon;
      for (const [k, j] of Object.entries(res.jobs || {})) ex.jobs[k] = j;
      if (res.imported) ex.imported = res.imported;
    }
    applyUi(save.ui);
    renderSnapList();
    await selectWeapon(name, (save.attachments || {})[name] || {});
    if (save.settings) applySavedSettings(save.settings); // fire mode / click rate need the gun loaded
    state.restoring = false;
    saveSettings();
    onLoadoutChanged();
    drawPattern(); renderCompare(); renderResults(state.lastDump && state.lastDump.summary);
    if (save.dump) runDumps();  // the simulation result that was on screen
  };
  if (imported) {
    return $("loadYes").onclick().then(() => toast("Session imported."), (e) => {
      state.restoring = false;
      showError(`Part of the imported session couldn't be loaded: ${e.message}`);
    });
  }
  if (switched) return $("loadYes").onclick();
}

/* ------------------------------------------------------------------ reacting to changes */
const autoRun = debounce(() => { if ($("autoRun").checked) runDumps(); }, 350);
function onLoadoutChanged() {
  if (state.session && !state.session.holding) state.session = null;
  saveSettings();
  refreshStats();
  loadScene();
  drawPattern();
  autoRun();
}
function setAim(aim) { state.aiming = aim; setAimSeg(aim ? "aim" : "hip"); onLoadoutChanged(); }
const DUMPS_MAX = 100000;
// snaps the magazine count into range so the box always shows what will actually run:
// above the cap -> 100000, zero/negative -> 1, decimals -> nearest whole number
function clampDumps() {
  const el = $("dumps");
  const raw = String(el.value).trim();
  let n = raw === "" ? NaN : Number(raw);
  if (!Number.isFinite(n)) n = +el.dataset.last || 500;
  n = Math.min(DUMPS_MAX, Math.max(1, Math.round(n)));
  el.value = n;
  el.dataset.last = n;
  return n;
}
function setMouseAim(on) {
  state.mouseAim = on;
  $("mouseAim").checked = on;
  $("mouseSensRow").classList.toggle("hidden", !on);
  if (!on) resetUserAim();
}
function setView(v) { state.view = v; setViewSeg(v); saveSettings(); }
function setSound(on) {
  state.sound = on;
  const b = $("soundBtn");
  b.classList.toggle("on", on);
  b.querySelector("use").setAttribute("href", on ? "#i-vol" : "#i-mute");
  b.title = on ? "Sound on" : "Sound off";
}
function showTab(tab) {
  document.querySelectorAll("#rightTabs [data-tab]").forEach((x) => x.classList.toggle("on", x.dataset.tab === tab));
  document.querySelectorAll("#rightPanel .pane").forEach((p) => p.classList.toggle("on", p.dataset.pane === tab));
  setTimeout(() => (tab === "stats" ? drawDamageGraph() : (drawPattern(), drawPerShot())), 10);
  if (tab === "recoil") renderRecoilTab();
  if (tab === "stats") renderGunStats();
}

/* ------------------------------------------------------------------ preferences */
function applyPrefsToControls() {
  setRange("pFov", prefs.fov); $("pFovVal").textContent = `${prefs.fov}°`;
  setRange("pGhost", prefs.ghost); $("pGhostVal").textContent = `${prefs.ghost}%`;
  setRange("pVol", prefs.vol); $("pVolVal").textContent = `${prefs.vol}%`;
  $("pTracers").checked = prefs.tracers; $("pMarkers").checked = prefs.markers; $("pNumbers").checked = prefs.numbers;
  $("pHeat").value = prefs.heat;
  $("pGlass").checked = prefs.glass;
  document.body.classList.toggle("solid", !prefs.glass);
}
function wirePrefs() {
  const set = (k, v) => { prefs[k] = v; savePrefs(); applyPrefsToControls(); drawPattern(); };
  $("pFov").addEventListener("input", (e) => { prefs.fovSet = true; set("fov", +e.target.value); });
  $("pGhost").addEventListener("input", (e) => set("ghost", +e.target.value));
  $("pVol").addEventListener("input", (e) => set("vol", +e.target.value));
  $("pTracers").addEventListener("change", (e) => set("tracers", e.target.checked));
  $("pMarkers").addEventListener("change", (e) => set("markers", e.target.checked));
  $("pNumbers").addEventListener("change", (e) => set("numbers", e.target.checked));
  $("pHeat").addEventListener("change", (e) => set("heat", e.target.value));
  $("pGlass").addEventListener("change", (e) => set("glass", e.target.checked));
  wireSource();
  $("prefsReset").addEventListener("click", () => resetSettings(false));
  $("prefsOpen").addEventListener("click", () => (openPop && openPop.id === "prefsPop" ? closePopover() : showPopover("prefsPop", $("prefsOpen"), "below-right")));
  $("helpOpen").addEventListener("click", () => (openPop && openPop.id === "helpPop" ? closePopover() : showPopover("helpPop", $("helpOpen"), "below-right")));
  applyPrefsToControls();
}

/* ------------------------------------------------------------------ game data version */
/* Live game (data/) or test place (data/test/). The server keeps the choice;
   switching reloads the page and picks the session back up without asking. */
const SWITCH_KEY = "recoilsim.sourceSwitch";
function renderSource() {
  const when = (info) => (info.exportedAt ? new Date(info.exportedAt).toLocaleDateString(undefined, { year: "numeric", month: "short", day: "numeric" }) : null);
  const cat = state.catalog || {};
  const cur = cat.source || "prod";
  document.querySelectorAll("#sourceSeg button").forEach((b) => {
    const info = (cat.sources || {})[b.dataset.v] || {};
    b.classList.toggle("on", b.dataset.v === cur);
    b.disabled = !!cat.source_locked || (!info.available && b.dataset.v !== cur);
    const name = b.dataset.v === "test" ? "Test place" : "Prod", bat = `Update${b.dataset.v === "test" ? "Test" : "Prod"}.bat`;
    b.setAttribute("aria-pressed", b.dataset.v === cur);
    b.title = cat.source_locked ? "Started with --data: the version can't be changed here."
      : !info.available ? `No ${name.toLowerCase()} data yet: run ${bat}`
        : `${name}: guns and attachments from ${when(info) || "an unknown date"}.${window.HOSTED && !window.HOSTED.local ? "" : ` ${bat} refreshes them.`}${b.dataset.v === cur ? "" : "\nSwitching reloads the page and keeps your setup where the gun still exists."}`;
  });
  $("sourceSeg").dataset.on = cur;
  const v = (window.HOSTED && window.HOSTED.version) || cat.version, d = (k) => when((cat.sources || {})[k] || {});
  $("siteVersion").innerHTML = `<b>RecoilSim ${esc(v ? v.version : "")}</b>${v ? ` · build ${esc(v.build)}` : ""}${window.HOSTED && !window.HOSTED.local ? "" : " · on this computer"}<br>Prod data: ${esc(d("prod") || "none")} · Test place data: ${esc(d("test") || "none")}`;
  document.title = cur === "test" ? "RecoilSim (test place)" : "RecoilSim";
}
function wireSource() {
  $("sourceSeg").addEventListener("click", async (e) => {
    const b = e.target.closest("button");
    if (!b || b.disabled || b.dataset.v === (state.catalog || {}).source) return;
    renderSource();  // keep the current one lit until the server has switched
    try {
      toast(`Loading ${b.dataset.v === "test" ? "test place" : "prod"} data…`, 4000);
      await api("/api/source", { source: b.dataset.v });
      // still deciding about the last session: ask again after the reload
      if (!state.awaitingLoadChoice) { try { sessionStorage.setItem(SWITCH_KEY, "1"); } catch (err) { /* storage unavailable */ } }
      store();
      location.reload();
    } catch (err) {
      showError(err.message || String(err));
    }
  });
  renderSource();
}

/* ------------------------------------------------------------------ kill ranges */
/* kill.html runs on its own (its own game data choice); "Try" on a row opens that
   setup here, switching the game data first if it's from the other version. */
const TRY_KEY = "recoilsim.try";
function setKillFull(on) {
  $("killModal").classList.toggle("full", on);
  $("killFull").classList.toggle("on", on);
  $("killFull").title = on ? "Exit full screen (F)" : "Full screen (F)";
}
function toggleKillFull() {
  prefs.killFull = !$("killModal").classList.contains("full");
  savePrefs();
  setKillFull(prefs.killFull);
}
function openKill() {
  setKillFull(!!prefs.killFull);
  const f = $("killFrame");
  if (!f.getAttribute("src")) f.src = `kill.html#data=${(state.catalog || {}).source || "prod"}`;
  openModal("killModal");
  f.focus();
}
async function trySetup(p) {
  if (!p || typeof p.weapon !== "string") return false;
  const cat = state.catalog || {};
  if (p.src && p.src !== cat.source && !cat.source_locked && ((cat.sources || {})[p.src] || {}).available) {
    try { sessionStorage.setItem(TRY_KEY, JSON.stringify(p)); } catch (e) { return false; }
    await api("/api/source", { source: p.src });
    location.reload();
    return true;
  }
  if (!findWeapon(p.weapon)) { toast("That gun isn't in this game data."); return false; }
  const atts = {};
  for (const [sl, n] of Object.entries(p.atts || {})) if (typeof n === "string") atts[sl] = n;
  await selectWeapon(p.weapon, atts);
  saveSettings(); onLoadoutChanged();
  return true;
}
function pendingTry() {
  try { const p = JSON.parse(sessionStorage.getItem(TRY_KEY) || "null"); sessionStorage.removeItem(TRY_KEY); return p; } catch (e) { return null; }
}
function wireKill() {
  $("killOpen").addEventListener("click", openKill);
  $("killClose").addEventListener("click", () => closeModal("killModal"));
  $("killFull").addEventListener("click", toggleKillFull);
  $("killModal").addEventListener("mousedown", (e) => { if (e.target === $("killModal")) closeModal("killModal"); });
  window.addEventListener("message", (e) => {
    if (e.origin !== location.origin || e.source !== $("killFrame").contentWindow || !e.data) return;
    if (e.data.recoilsim === "close") { closeModal("killModal"); return; }
    if (e.data.recoilsim === "full") { toggleKillFull(); return; }
    if (e.data.recoilsim !== "try") return;
    closeModal("killModal");
    trySetup(e.data.setup).catch((err) => showError(err.message || String(err)));
  });
}

/* ------------------------------------------------------------------ start-up */
/* RecoilSim was updated while it was running: the page is new but the server
   still runs the old code until it's restarted (a server from before this
   check has no /api/stale at all, which says the same). */
let staleShown = false;
async function checkStale() {
  if (staleShown) return;
  try {
    const r = await fetch("/api/stale", { cache: "no-store" });
    const stale = r.status === 404 || (r.ok && (await r.json()).stale);
    if (stale) { staleShown = true; showError("RecoilSim was updated while it was running — close it and start it again to load the new version (until then some features won't work)."); }
  } catch (e) { /* server not reachable: other errors will say so */ }
}
async function init() {
  loadPrefs();
  loadStore();
  try { R = new RangeRenderer($("gl")); } catch (e) { showError(`3D view unavailable: ${e.message}`); }
  // if the graphics driver resets, rebuild the 3D view instead of freezing on the last frame
  $("gl").addEventListener("webglcontextlost", (e) => { e.preventDefault(); if (R) R.lost = true; showError("The graphics driver reset the 3D view — restoring it…"); });
  $("gl").addEventListener("webglcontextrestored", () => {
    try { R = new RangeRenderer($("gl")); buildTargetGeometry(); state.mountEye = null; state.lastSig = null; loadScene(); hideError(); } catch (e) { showError(`3D view lost: ${e.message}`); }
  });
  window.addEventListener("error", (e) => showError(`Error: ${e.message}`));
  window.addEventListener("unhandledrejection", (e) => showError(`Error: ${(e.reason && e.reason.message) || e.reason}`));
  bootMsg("Loading guns and attachments…");
  checkStale();
  window.addEventListener("focus", checkStale);
  const cat = await api("/api/catalog");
  state.catalog = cat;
  mergeNewDefaultExcludes();
  state.hitboxes = cat.hitboxes;
  state.aimPoints = cat.aim_points;
  const n = Object.values(cat.classes).reduce((a, l) => a + l.length, 0);
  $("weaponSearch").placeholder = `Search ${n} guns…`;
  const apLabels = { head: "Head", neck: "Neck", chest: "Upper chest", torso: "Torso centre", stomach: "Stomach", legs: "Legs" };
  for (const k of Object.keys(cat.aim_points)) $("aimPoint").add(new Option(apLabels[k] || k, k));
  $("aimPoint").value = "torso";
  initFinder();
  initExport();
  wireRecoilTab();
  wireKill();
  wireGunStats();
  wireDiff();
  wireSession();
  wirePrefs();
  if (innerWidth < 760) collapse("rightPanel", true);
  const first = findWeapon("AK47") ? "AK47" : allWeapons()[0].name;
  buildTargetGeometry();
  wireEvents();
  document.querySelectorAll('input[type="range"]').forEach(paintRange);
  bootMsg("Loading the gun model…");
  if (!R) bootDone();  // no 3D view: nothing to wait for
  setTimeout(bootDone, 20000);  // never keep the screen up forever
  await selectWeapon(first, {});
  bootMsg("Building the 3D range…");
  renderSnapList();
  renderResults(null);
  layoutDock();
  requestAnimationFrame(frame);
  await bootReady;
  const wantTry = pendingTry();
  if (wantTry) {
    // pick the last session back up without asking (so it isn't lost), then put the setup on
    try { sessionStorage.setItem(SWITCH_KEY, "1"); } catch (e) { /* storage unavailable */ }
    await offerPreviousSave();
    await trySetup(wantTry);
  } else offerPreviousSave();
  warmupRtt();
}

function wireEvents() {
  setAimSeg = seg("aimSeg", (v) => setAim(v === "aim"));
  setStanceSeg = seg("stanceSeg", (v) => { state.stance = v; onLoadoutChanged(); });
  setInputSeg = seg("inputSeg", (v) => { state.controller = v === "pad"; onLoadoutChanged(); });
  setViewSeg = seg("viewSeg", (v) => setView(v));
  setPatViewSeg = seg("patViewSeg", (v) => { state.patternView = v; drawPattern(); saveSettings(); });

  // gun + attachments
  $("weaponChip").addEventListener("click", () => openWeaponPicker());
  $("weaponSearch").addEventListener("input", renderWeaponList);
  $("weaponCats").addEventListener("click", (e) => { const b = e.target.closest("[data-c]"); if (!b) return; pickerClass = b.dataset.c; renderWeaponCats(); renderWeaponList(); $("weaponSearch").focus(); });
  $("weaponList").addEventListener("click", (e) => { const b = e.target.closest(".pk-item"); if (b) pickWeapon(b.dataset.v); });
  listNav($("weaponSearch"), $("weaponList"), pickWeapon);
  $("attachmentSlots").addEventListener("click", (e) => { const b = e.target.closest(".slot"); if (b && !b.disabled) openAttPicker(b.dataset.slot, b); });
  $("attSearch").addEventListener("input", renderAttList);
  $("attList").addEventListener("click", (e) => { const b = e.target.closest(".pk-item"); if (b) setAttachment(attSlot, b.dataset.v); });
  listNav($("attSearch"), $("attList"), (v) => setAttachment(attSlot, v));
  $("resetAtts").addEventListener("click", resetAttachments);
  $("confModal").addEventListener("mousedown", (e) => { if (e.target === $("confModal")) closeModal("confModal"); });

  // target + shooting
  for (const id of ["fps", "oFps"]) $(id).addEventListener("change", (e) => { e.target.value = clampFps(e.target.value); });
  for (const id of ["shots", "triggerRpm", "aimPoint", "gravity", "fps", "health"]) $(id).addEventListener("change", onLoadoutChanged);
  $("firemode").addEventListener("change", () => { renderFiremodeSeg(); onLoadoutChanged(); });
  $("firemodeSeg").addEventListener("click", (e) => {
    const b = e.target.closest("button");
    if (!b || b.disabled || b.dataset.v === $("firemode").value) return;
    $("firemode").value = b.dataset.v;
    renderFiremodeSeg();
    onLoadoutChanged();
  });
  $("comp").addEventListener("input", () => { paintRange($("comp")); $("compVal").textContent = `${$("comp").value}%`; });
  $("comp").addEventListener("change", onLoadoutChanged);
  $("distance").addEventListener("input", () => { paintRange($("distance")); $("distanceNum").value = $("distance").value; });
  $("distance").addEventListener("change", onLoadoutChanged);
  $("distanceNum").addEventListener("change", () => { setRange("distance", Math.min(600, +$("distanceNum").value)); onLoadoutChanged(); });
  $("mouseAim").addEventListener("change", (e) => { setMouseAim(e.target.checked); saveSettings(); });
  $("mouseSens").addEventListener("input", (e) => { state.mouseSens = +e.target.value; paintRange(e.target); $("mouseSensVal").textContent = `${state.mouseSens.toFixed(2)}×`; });
  $("mouseSens").addEventListener("change", () => saveSettings());

  // analysis panel
  $("rightTabs").addEventListener("click", (e) => { const b = e.target.closest("[data-tab]"); if (b) { showTab(b.dataset.tab); if (!state.restoring) saveSettings(); } });
  $("dumpBtn").addEventListener("click", runDumps);
  $("dumpClear").addEventListener("click", clearDumps);
  $("moreResults").addEventListener("click", () => { state.showMoreResults = !state.showMoreResults; renderResults(state.lastDump && state.lastDump.summary); saveSettings(); });
  $("zoomIn").addEventListener("click", () => setZoom(state.patternZoom * 1.25));
  $("zoomOut").addEventListener("click", () => setZoom(state.patternZoom / 1.25));
  $("zoomVal").addEventListener("click", () => setZoom(1));
  $("fitBtn").addEventListener("click", () => { setFit(state.patternFit === "all" ? "target" : "all"); saveSettings(); });
  $("patternCanvas").addEventListener("wheel", (e) => { e.preventDefault(); setZoom(state.patternZoom * (e.deltaY < 0 ? 1.15 : 1 / 1.15)); }, { passive: false });
  $("snapBtn").addEventListener("click", saveSnapshot);
  $("snapList").addEventListener("click", onSnapClick);
  $("dumps").addEventListener("change", clampDumps);
  for (const id of ["dumps", "speed", "autoRun"]) $(id).addEventListener("change", () => saveSettings());
  clampDumps();
  $("speed").addEventListener("change", () => { setPlaybackSpeed(+$("speed").value); $("speed").blur(); });
  wireDamageGraph();

  // dock
  $("fireBtn").addEventListener("click", fireMag);
  $("clearBtn").addEventListener("click", clearHoles);
  $("reloadBtn").addEventListener("click", reloadMag);
  $("soundBtn").addEventListener("click", () => { setSound(!state.sound); saveSettings(); });
  $("errBanner").querySelector("button").addEventListener("click", hideError);
  document.querySelectorAll("[data-collapse]").forEach((b) => b.addEventListener("click", () => collapse(b.dataset.collapse, true)));
  document.querySelectorAll("[data-reopen]").forEach((b) => b.addEventListener("click", () => collapse(b.dataset.reopen, false)));
  window.addEventListener("resize", debounce(() => { layoutDock(); drawPattern(); drawDamageGraph(); drawPerShot(); closePopover(); }, 80));

  // keyboard
  window.addEventListener("keydown", (e) => {
    if (e.key === "Escape") {
      if (openPop) { closePopover(); return; }
      const m = topModal();
      if (m && m.id !== "loadModal") closeModal(m.id);
      return;
    }
    if (e.target.matches("input:not([type=checkbox]):not([type=range]), select, textarea") || e.ctrlKey || e.metaKey || e.altKey) return;
    if (topModal() && topModal().id === "optModal" && e.key.toLowerCase() === "f") { toggleFinderFull(); return; }
    if (topModal() && topModal().id === "exportModal" && e.key.toLowerCase() === "f") { toggleExportFull(); return; }
    if (topModal() && topModal().id === "killModal" && e.key.toLowerCase() === "f") { toggleKillFull(); return; }
    if (topModal() && topModal().id === "rdModal" && e.key.toLowerCase() === "f") { toggleRdFull(); return; }
    if (topModal() && topModal().id === "diffModal" && e.key.toLowerCase() === "f") { toggleDiffFull(); return; }
    if (topModal()) return;
    const k = e.key.toLowerCase();
    if (k === "k") openKill();
    else if (k === "d") openDiff();
    else if (k === "f") fireMag();
    else if (k === "v") setView(state.view === "first" ? "third" : "first");
    else if (k === "c") clearHoles();
    else if (k === "x") clearDumps();
    else if (k === "r") reloadMag();
    else if (k === "h") setAim(!state.aiming);
    else if (k === "g") { e.preventDefault(); openWeaponPicker(); }
    else if (k === "b") openFinder();
    else if (k === "[") collapse("leftPanel", !$("leftPanel").classList.contains("hidden"));
    else if (k === "]") collapse("rightPanel", !$("rightPanel").classList.contains("hidden"));
    else if (k === "?") showPopover("helpPop", $("helpOpen"), "below-right");
  });

  // left mouse: hold to shoot. Right mouse: click toggles aim, drag orbits in 3rd person
  const gl = $("gl");
  // left: hold to shoot. Right: click toggles aimed / hip; held with Mouse aim on,
  // moving the mouse moves your aim; otherwise drag orbits in 3rd person.
  // Middle drag always orbits.
  let drag = null;
  // Mouse aim locks the pointer while the right button is held, so the hidden
  // cursor can't wander onto the panels and a click always goes to the range.
  const lockPointer = () => {
    try {
      const p = gl.requestPointerLock && gl.requestPointerLock();
      if (p && p.catch) p.catch(() => {});
    } catch (e) { /* not available: fall back to the free cursor */ }
  };
  const unlockPointer = () => { if (document.pointerLockElement === gl) document.exitPointerLock(); };
  const endDrag = () => { drag = null; document.body.classList.remove("aiming"); unlockPointer(); };
  gl.addEventListener("mousedown", (e) => {
    // clicking the range takes keyboard focus away from any box, so the shortcuts work
    if (document.activeElement && document.activeElement !== document.body) document.activeElement.blur();
    closePopover();
    if (e.button === 0) { e.preventDefault(); triggerDown(); }
    else if (e.button === 2 || e.button === 1) {
      e.preventDefault();
      drag = { x: e.clientX, y: e.clientY, moved: 0, btn: e.button, aim: e.button === 2 && !!state.mouseAim };
      document.body.classList.toggle("aiming", drag.aim);
      if (drag.aim) lockPointer();
    }
  });
  window.addEventListener("mouseup", (e) => {
    if (e.button === 0) triggerUp();
    if (drag && e.button === drag.btn) {
      if (drag.btn === 2 && drag.moved < 4) setAim(!state.aiming);
      endDrag();
    }
  });
  // Esc (or the browser) ending the lock also ends aiming
  document.addEventListener("pointerlockchange", () => { if (document.pointerLockElement !== gl && drag && drag.aim) endDrag(); });
  window.addEventListener("blur", () => { triggerUp(); endDrag(); });
  window.addEventListener("mousemove", (e) => {
    if (!drag) return;
    if (drag.aim) {
      // while locked clientX/Y stay put; only movementX/Y carry the motion
      const mx = e.movementX || 0, my = e.movementY || 0;
      if (Math.abs(mx) > 400 || Math.abs(my) > 400) return; // browsers sometimes report a bogus jump right after locking
      drag.moved += Math.abs(mx) + Math.abs(my);
      mouseAimMove(mx, my);
      return;
    }
    const dx = e.clientX - drag.x, dy = e.clientY - drag.y;
    drag.moved += Math.abs(dx) + Math.abs(dy);
    if (state.view === "third") {
      state.orbit.yaw -= dx * 0.006;
      state.orbit.pitch = Math.min(1.3, Math.max(-0.2, state.orbit.pitch + dy * 0.004));
    }
    drag.x = e.clientX; drag.y = e.clientY;
  });
  gl.addEventListener("wheel", (e) => { if (state.view === "third") { e.preventDefault(); state.orbit.dist = Math.min(40, Math.max(2.5, state.orbit.dist * (e.deltaY > 0 ? 1.1 : 0.9))); } }, { passive: false });
  gl.addEventListener("contextmenu", (e) => e.preventDefault());
}

init().catch((e) => { bootDone(); showError(`Failed to start: ${e.message}`); console.error(e); });
