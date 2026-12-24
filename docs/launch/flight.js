/* Volant's jet, and the small 3D engine that draws it: flat facets on a plain
   canvas, no library. The website and the film (film/) both use it.

   Parts are sorted by a BSP tree, so facets that cut through each other are
   drawn right from any side. x points to the nose, y to the left wing, z up. */
(function (root) {
  'use strict';
  const sub = (a, b) => [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
  const add = (a, b) => [a[0] + b[0], a[1] + b[1], a[2] + b[2]];
  const mul = (a, k) => [a[0] * k, a[1] * k, a[2] * k];
  const dot = (a, b) => a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
  const cross = (a, b) => [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
  const unit = (a) => mul(a, 1 / (Math.hypot(a[0], a[1], a[2]) || 1));
  const lerp = (a, b, t) => a + (b - a) * t;
  const lerp3 = (a, b, t) => [lerp(a[0], b[0], t), lerp(a[1], b[1], t), lerp(a[2], b[2], t)];

  const rgb = (h) => [1, 3, 5].map((i) => parseInt(h.slice(i, i + 2), 16));
  const css = (c, a = 1) => (a >= 1 ? `rgb(${c.map(Math.round).join()})` : `rgba(${c.map(Math.round).join()},${a})`);
  const mix = (a, b, t) => lerp3(rgb(a), rgb(b), t);

  // ------------------------------------------------------------ turning things

  /** A 3×4 matrix: roll about x, pitch about y (nose up), yaw about z, then move. */
  function pose({ roll = 0, pitch = 0, yaw = 0, at = [0, 0, 0], size = 1 } = {}) {
    const [cr, sr, cp, sp, cy, sy] = [Math.cos(roll), Math.sin(roll), Math.cos(-pitch), Math.sin(-pitch), Math.cos(yaw), Math.sin(yaw)];
    const m = [
      cy * cp, cy * sp * sr - sy * cr, cy * sp * cr + sy * sr,
      sy * cp, sy * sp * sr + cy * cr, sy * sp * cr - cy * sr,
      -sp, cp * sr, cp * cr,
    ].map((v) => v * size);
    return { m, at };
  }
  const turn = ({ m, at }, v) => [
    m[0] * v[0] + m[1] * v[1] + m[2] * v[2] + at[0],
    m[3] * v[0] + m[4] * v[1] + m[5] * v[2] + at[1],
    m[6] * v[0] + m[7] * v[1] + m[8] * v[2] + at[2],
  ];

  // ------------------------------------------------------------ facets and their order

  function facet(v, mat) {
    // Newell's way: right for any flat polygon, and near enough for one that isn't quite.
    const n = [0, 0, 0];
    for (let i = 0; i < v.length; i++) {
      const a = v[i], b = v[(i + 1) % v.length];
      n[0] += (a[1] - b[1]) * (a[2] + b[2]);
      n[1] += (a[2] - b[2]) * (a[0] + b[0]);
      n[2] += (a[0] - b[0]) * (a[1] + b[1]);
    }
    const u = unit(n);
    return { v, mat, n: u, d: dot(u, v[0]) };
  }

  const EPS = 1e-4;
  function split(p, by) {
    const s = p.v.map((v) => dot(by.n, v) - by.d);
    const front = s.some((d) => d > EPS), back = s.some((d) => d < -EPS);
    if (!front && !back) return [null, null, p];
    if (!back) return [p, null, null];
    if (!front) return [null, p, null];
    const f = [], b = [];
    for (let i = 0; i < p.v.length; i++) {
      const j = (i + 1) % p.v.length, [a, c, da, dc] = [p.v[i], p.v[j], s[i], s[j]];
      if (da >= -EPS) f.push(a);
      if (da <= EPS) b.push(a);
      if ((da > EPS && dc < -EPS) || (da < -EPS && dc > EPS)) {
        const m = lerp3(a, c, da / (da - dc));
        f.push(m); b.push(m);
      }
    }
    const keep = (v) => (v.length > 2 ? { v, mat: p.mat, n: p.n, d: p.d } : null);
    return [keep(f), keep(b), null];
  }

  function tree(list) {
    if (!list.length) return null;
    // The facet that cuts the fewest others, of a few tried.
    let best = 0, least = Infinity;
    const tries = Math.min(list.length, 7);
    for (let k = 0; k < tries; k++) {
      const i = Math.floor((k * list.length) / tries), by = list[i];
      let cuts = 0, f = 0, b = 0;
      for (const p of list) {
        let pf = false, pb = false;
        for (const v of p.v) { const d = dot(by.n, v) - by.d; if (d > EPS) pf = true; else if (d < -EPS) pb = true; }
        if (pf && pb) cuts++; else if (pf) f++; else if (pb) b++;
      }
      const cost = cuts * 5 + Math.abs(f - b);
      if (cost < least) { least = cost; best = i; }
    }
    const by = list[best], here = [by], front = [], back = [];
    list.forEach((p, i) => {
      if (i === best) return;
      const [f, b, same] = split(p, by);
      if (same) here.push(same);
      if (f) front.push(f);
      if (b) back.push(b);
    });
    return { by, here, front: tree(front), back: tree(back) };
  }

  /** Calls `f` with every facet, farthest first, as seen from `eye`. */
  function walk(node, eye, f) {
    if (!node) return;
    const ahead = dot(node.by.n, eye) - node.by.d > 0;
    walk(ahead ? node.back : node.front, eye, f);
    node.here.forEach(f);
    walk(ahead ? node.front : node.back, eye, f);
  }

  // ------------------------------------------------------------ the camera

  function camera({ eye, look = [0, 0, 0], up = [0, 0, 1], fov = 32, w, h, cx = w / 2, cy = h / 2, tilt = 0 }) {
    const f = unit(sub(look, eye));
    let r = unit(cross(f, up)), u = cross(r, f);
    if (tilt) { const [c, s] = [Math.cos(tilt), Math.sin(tilt)]; [r, u] = [add(mul(r, c), mul(u, s)), add(mul(u, c), mul(r, -s))]; }
    const k = h / 2 / Math.tan((fov * Math.PI) / 360);
    return {
      eye, f, r, u, k,
      see(v) { const d = sub(v, eye), z = dot(d, f); return [cx + (dot(d, r) * k) / z, cy - (dot(d, u) * k) / z, z]; },
    };
  }

  const NEAR = 0.05;
  function inFront(v, cam) {
    const z = v.map((p) => dot(sub(p, cam.eye), cam.f) - NEAR);
    if (z.every((d) => d > 0)) return v;
    const out = [];
    v.forEach((a, i) => {
      const j = (i + 1) % v.length;
      if (z[i] > 0) out.push(a);
      if (z[i] > 0 !== z[j] > 0) out.push(lerp3(a, v[j], z[i] / (z[i] - z[j])));
    });
    return out;
  }

  // ------------------------------------------------------------ the jet

  function loft(rings, mat, out, { cap = null } = {}) {
    for (let i = 0; i + 1 < rings.length; i++) {
      const [a, b] = [rings[i], rings[i + 1]], n = Math.max(a.length, b.length);
      for (let k = 0; k < n; k++) {
        const l = (k + 1) % n, at = (r, q) => r[r.length === 1 ? 0 : q];
        const m = typeof mat === 'function' ? mat(i, k, n) : mat;
        const [p, q, r, s] = [at(a, k), at(a, l), at(b, l), at(b, k)];
        if (a.length === 1) out.push(facet([p, r, s], m));
        else if (b.length === 1) out.push(facet([p, q, r], m));
        else { out.push(facet([p, q, r], m)); out.push(facet([p, r, s], m)); }
      }
    }
    if (cap) out.push(facet(rings[rings.length - 1], cap));
  }

  const SIDES = 12;
  /** A ring round the body at x: how wide, how far up and down, and how square. */
  function ring(x, zc, w, up, down, sq = 2.3) {
    const r = [];
    for (let i = 0; i < SIDES; i++) {
      const a = ((i + 0.5) / SIDES) * 2 * Math.PI, [c, s] = [Math.cos(a), Math.sin(a)];
      const p = (v) => Math.sign(v) * Math.pow(Math.abs(v), 2 / sq);
      r.push([x, p(c) * w, zc + p(s) * (s > 0 ? up : down)]);
    }
    return r;
  }

  /** A wing: a thin wedge between root and tip chords, thickest along a line `at` of the way back. */
  function wing({ root, tip, thick = [0.1, 0.03], at = 0.38, flap = 0 }, mats, out) {
    const [rl, rt] = root, [tl, tt] = tip;
    const line = (a, b, t, h) => { const p = lerp3(a, b, t); return [p[0], p[1], p[2] + h]; };
    const flip = rl[1] > tl[1];
    const put = (v, m) => out.push(facet(flip ? v.slice().reverse() : v, m));
    for (const s of [1, -1]) {
      const rm = line(rl, rt, at, (s * thick[0]) / 2), tm = line(tl, tt, at, (s * thick[1]) / 2);
      const rf = line(rl, rt, 1 - flap, (s * thick[0] * flap) / 1.3), tf = line(tl, tt, 1 - flap, (s * thick[1] * flap) / 1.3);
      const go = (v, m) => put(s > 0 ? v : v.slice().reverse(), m);
      go([rl, rm, tm, tl], mats.lead || mats.skin);
      if (flap) { go([rm, rf, tf, tm], mats.skin); go([rf, rt, tt, tf], mats.flap || mats.skin); }
      else go([rm, rt, tt, tm], mats.skin);
    }
    const tu = line(tl, tt, at, thick[1] / 2), td = line(tl, tt, at, -thick[1] / 2);
    put([tl, tu, tt, td], mats.tip || mats.skin);
  }

  function box([x0, x1], [y0, y1], [z0, z1], mat, out, faces = {}) {
    const c = (x, y, z) => [x, y, z];
    const m = (k) => faces[k] || mat;
    out.push(facet([c(x1, y0, z0), c(x1, y1, z0), c(x1, y1, z1), c(x1, y0, z1)], m('front')));
    out.push(facet([c(x0, y1, z0), c(x0, y0, z0), c(x0, y0, z1), c(x0, y1, z1)], m('back')));
    out.push(facet([c(x0, y1, z0), c(x0, y1, z1), c(x1, y1, z1), c(x1, y1, z0)], m('left')));
    out.push(facet([c(x0, y0, z1), c(x0, y0, z0), c(x1, y0, z0), c(x1, y0, z1)], m('right')));
    out.push(facet([c(x0, y0, z1), c(x1, y0, z1), c(x1, y1, z1), c(x0, y1, z1)], m('top')));
    out.push(facet([c(x0, y1, z0), c(x1, y1, z0), c(x1, y0, z0), c(x0, y0, z0)], m('under')));
  }

  /** The jet's parts. `canard`: how far the small wings are turned; `apart`: 0 whole, 1 taken apart; `bare`: without the canard. */
  function jet({ canard = 0, apart = 0, bare = false } = {}) {
    const all = [], shift = (list, by, spin, hinge) => list.forEach((p) => {
      const v = p.v.map((q) => {
        if (spin) {
          const [c, s] = [Math.cos(spin), Math.sin(spin)], [x, z] = [q[0] - hinge[0], q[2] - hinge[1]];
          q = [hinge[0] + x * c - z * s, q[1], hinge[1] + x * s + z * c];
        }
        return add(q, by);
      });
      all.push(facet(v, p.mat));
    });

    const body = [];
    loft([
      [[5.75, 0, -0.1]],
      ring(5.0, -0.09, 0.13, 0.12, 0.12), ring(4.0, -0.05, 0.29, 0.27, 0.25), ring(2.9, 0, 0.42, 0.42, 0.35),
      ring(1.7, 0, 0.55, 0.5, 0.43, 2.7), ring(0.2, 0, 0.7, 0.53, 0.46, 3.1), ring(-1.7, 0, 0.72, 0.52, 0.45, 3),
      ring(-3.3, 0.02, 0.6, 0.49, 0.42, 2.5), ring(-4.45, 0.04, 0.45, 0.42, 0.38, 2.1),
    ], (i, k) => (i === 0 ? 'nose' : k >= SIDES / 2 ? 'belly' : 'skin'), body);
    // The air intakes, either side.
    for (const s of [1, -1]) {
      const y = s > 0 ? [0.42, 0.86] : [-0.86, -0.42];
      const front = [[1.62, y[0], -0.36], [1.62, y[1], -0.36], [1.32, y[1], 0.2], [1.32, y[0], 0.2]];
      const back = [[-1.5, y[0], -0.36], [-1.5, y[1] * (s > 0 ? 0.86 : 1), -0.36], [-1.5, y[1] * (s > 0 ? 0.86 : 1), 0.2], [-1.5, y[0] * (s > 0 ? 1 : 0.86), 0.2]];
      if (s < 0) { back[0][1] = y[0] * 0.86; back[1][1] = y[1]; back[2][1] = y[1]; }
      body.push(facet(front, 'dark'));
      for (let i = 0; i < 4; i++) {
        const j = (i + 1) % 4;
        body.push(facet([front[j], front[i], back[i]], i === 0 ? 'belly' : 'skin'));
        body.push(facet([front[j], back[i], back[j]], i === 0 ? 'belly' : 'skin'));
      }
    }
    shift(body, [0, 0, 0]);

    // The cockpit.
    const glass = [], dome = (x, w, z, h) => [[x, -w, z], [x, -w * 0.72, z + h * 0.72], [x, 0, z + h], [x, w * 0.72, z + h * 0.72], [x, w, z]].reverse();
    const hoops = [[[4.05, 0, 0.17]], dome(3.45, 0.2, 0.26, 0.24), dome(2.75, 0.27, 0.32, 0.4), dome(2.0, 0.25, 0.4, 0.33), [[1.1, 0, 0.5]]];
    for (let i = 0; i < 4; i++) for (let k = 0; k < 4; k++) {
      const [a, b] = [hoops[i], hoops[i + 1]];
      if (a.length === 1) glass.push(facet([a[0], b[k + 1], b[k]], 'glass'));
      else if (b.length === 1) glass.push(facet([a[k], a[k + 1], b[0]], 'glass'));
      else { glass.push(facet([a[k], a[k + 1], b[k + 1]], 'glass')); glass.push(facet([a[k], b[k + 1], b[k]], 'glass')); }
    }
    shift(glass, [0.3 * apart, 0, 1.0 * apart]);

    // The engine: the part that was there already.
    const engine = [];
    loft([ring(-4.3, 0.04, 0.4, 0.38, 0.35, 2), ring(-4.95, 0.04, 0.42, 0.42, 0.38, 2), ring(-5.35, 0.04, 0.33, 0.33, 0.3, 2)], 'metal', engine);
    loft([ring(-5.35, 0.04, 0.28, 0.28, 0.25, 2), ring(-4.9, 0.04, 0.2, 0.2, 0.18, 2)], 'dark', engine, { cap: 'fire' });
    if (apart > 0.02) loft([ring(-4.3, 0.04, 0.4, 0.38, 0.35, 2), ring(-3.2, 0.04, 0.34, 0.32, 0.3, 2), ring(-1.9, 0.04, 0.4, 0.38, 0.35, 2)].reverse(), 'metal', engine);
    shift(engine, [-2.9 * apart, 0, 0]);

    for (const s of [1, -1]) {
      const w = [], y = (v) => v * s;
      wing({ root: [[0.9, y(0.62), -0.12], [-3.75, y(0.62), -0.12]], tip: [[-2.75, y(3.75), -0.2], [-3.7, y(3.75), -0.2]], thick: [0.17, 0.05], flap: 0.16 }, { skin: 'wing', lead: 'lead', flap: 'flap', tip: 'lead' }, w);
      box([-3.95, -1.95], s > 0 ? [3.72, 3.8] : [-3.8, -3.72], [-0.24, -0.16], 'dark', w);
      shift(w, [-0.4 * apart, y(1.35 * apart), -0.1 * apart]);

      // The canard: the small wing in front.
      const c = [];
      if (!bare) wing({ root: [[2.75, y(0.4), 0.2], [1.5, y(0.46), 0.2]], tip: [[1.45, y(1.92), 0.34], [1.0, y(1.92), 0.34]], thick: [0.11, 0.03] }, { skin: 'canard', lead: 'canard' }, c);
      shift(c, [0.9 * apart, y(0.95 * apart), 0.28 * apart], canard, [2.0, 0.22]);
    }

    // The fin.
    const fin = [], f = (x, z, t) => [x, t, z];
    const [lo, hi, ba, bt] = [[-1.9, 0.42], [-3.95, 2.15], [-4.2, 0.4], [-4.55, 2.15]];
    const cut = (t) => [[lerp(lo[0], hi[0], t), lerp(lo[1], hi[1], t)], [lerp(ba[0], bt[0], t), lerp(ba[1], bt[1], t)]];
    for (const [t0, t1, mat] of [[0, 0.74, 'fin'], [0.74, 1, 'mark']]) {
      const [[a, b], [c, d]] = [cut(t0), cut(t1)];
      for (const s of [1, -1]) {
        const h = (p, q, t) => [lerp(p[0], q[0], 0.4), s * lerp(0.07, 0.025, t), lerp(p[1], q[1], 0.4)];
        const [m0, m1] = [h(a, b, t0), h(c, d, t1)], put = (v) => fin.push(facet(s > 0 ? v.slice().reverse() : v, mat));
        put([f(...a, 0), m0, m1, f(...c, 0)]);
        put([m0, f(...b, 0), f(...d, 0), m1]);
      }
    }
    shift(fin, [-0.5 * apart, 0, 0.85 * apart]);
    return tree(all);
  }

  // Dark and lit colours for each part. `night` is for dark grounds, `day` for light ones, `sky` for the blue.
  const PAINT = {
    night: { skin: ['#4b4d59', '#ffffff'], belly: ['#2e2f38', '#c9ccd6'], nose: ['#3a3b46', '#e6e8ee'], wing: ['#43454f', '#f1f2f6'], lead: ['#565863', '#ffffff'], flap: ['#3a3c46', '#d3d6df'], fin: ['#4b4d59', '#ffffff'], mark: ['#0062c4', '#1f95ff'], canard: ['#0059b3', '#1f95ff'], glass: ['#0b1626', '#3d6fa3'], metal: ['#2a2b33', '#7d808c'], dark: ['#0a0a0e', '#1c1c24'], fire: ['#4aa6ff', '#9ccfff'] },
    day: { skin: ['#202129', '#5a5c69'], belly: ['#15161c', '#3c3d48'], nose: ['#15161c', '#484a56'], wing: ['#1c1d25', '#50525e'], lead: ['#262731', '#666876'], flap: ['#15161c', '#3f414c'], fin: ['#202129', '#5a5c69'], mark: ['#0062c4', '#1f95ff'], canard: ['#0062c4', '#1f95ff'], glass: ['#3d6fa3', '#a9d3fb'], metal: ['#3a3b46', '#8a8d99'], dark: ['#050507', '#15161c'], fire: ['#0088fe', '#4aa6ff'] },
    sky: { skin: ['#a9d3ff', '#ffffff'], belly: ['#5fb0ff', '#d3e9ff'], nose: ['#8cc5ff', '#f2f9ff'], wing: ['#9ccdff', '#ffffff'], lead: ['#b9dcff', '#ffffff'], flap: ['#7dbeff', '#dceeff'], fin: ['#a9d3ff', '#ffffff'], mark: ['#0d0c11', '#24232c'], canard: ['#0d0c11', '#2c2b34'], glass: ['#003f7a', '#0b5cab'], metal: ['#0a4b8c', '#5fb0ff'], dark: ['#00325f', '#00407a'], fire: ['#ffffff', '#ffffff'] },
  };
  const LIGHT = unit([0.35, -0.45, 0.9]);

  /** Draws a tree of facets. `only` leaves out all but the parts it returns true for (or gives how clear each is). */
  function draw(ctx, node, cam, { place = pose(), paint = PAINT.night, light = LIGHT, ghost = null } = {}) {
    // The order is worked out where the parts are, so take the eye there.
    const { m, at } = place, k2 = m[0] ** 2 + m[3] ** 2 + m[6] ** 2, e = sub(cam.eye, at);
    const eye = [m[0] * e[0] + m[3] * e[1] + m[6] * e[2], m[1] * e[0] + m[4] * e[1] + m[7] * e[2], m[2] * e[0] + m[5] * e[1] + m[8] * e[2]].map((v) => v / k2);
    ctx.lineJoin = 'round';
    walk(node, eye, (p) => {
      if (dot(p.n, eye) - p.d <= 0) return;
      const see = ghost ? ghost(p.mat) : 1;
      if (!see) return;
      const v = inFront(p.v.map((q) => turn(place, q)), cam);
      if (v.length < 3) return;
      const n = unit([m[0] * p.n[0] + m[1] * p.n[1] + m[2] * p.n[2], m[3] * p.n[0] + m[4] * p.n[1] + m[5] * p.n[2], m[6] * p.n[0] + m[7] * p.n[1] + m[8] * p.n[2]]);
      const lit = Math.max(0, Math.min(1, 0.42 + 0.62 * dot(n, light)));
      const c = css(mix(paint[p.mat][0], paint[p.mat][1], lit), see);
      ctx.beginPath();
      v.forEach((q, i) => { const s = cam.see(q); if (i) ctx.lineTo(s[0], s[1]); else ctx.moveTo(s[0], s[1]); });
      ctx.closePath();
      ctx.fillStyle = c;
      ctx.fill();
      // Closes the hairline between neighbours.
      if (see >= 1) { ctx.strokeStyle = c; ctx.lineWidth = Math.max(1, cam.k / 900); ctx.stroke(); }
    });
  }

  // ------------------------------------------------------------ air

  /** Always the same "random" numbers, so a frame can be drawn again. */
  const noise = (n) => { const x = Math.sin(n * 127.1 + 311.7) * 43758.5453; return x - Math.floor(x); };

  /** Streaks of air going by along -x. `back`: those behind the jet, or those in front. */
  function air(ctx, cam, { t, speed = 30, n = 90, colour = '#2c2b34', size = 1, far = 40, spread = 16, centre = [0, 0, 0], back = true, long = 1, clear = 2.2 }) {
    ctx.fillStyle = colour;
    for (let i = 0; i < n; i++) {
      const [a, b, c, d] = [noise(i), noise(i + 500), noise(i + 900), noise(i + 1400)];
      const ang = a * 2 * Math.PI, r = clear + Math.sqrt(b) * spread;
      const y = centre[1] + Math.cos(ang) * r, z = centre[2] + Math.sin(ang) * r * 0.8;
      const go = speed * (0.6 + 0.8 * d), x = centre[0] + far - ((c * far * 2 + t * go) % (far * 2));
      const len = (0.6 + d * 1.8) * long * (speed / 30);
      const ends = inFront([[x, y, z], [x - len, y, z]], cam);
      if (ends.length < 2) continue;
      const [p, q] = [cam.see(ends[0]), cam.see(ends[1])];
      if (back !== (p[2] + q[2]) / 2 > Math.hypot(...sub(cam.eye, centre))) continue;
      // Thin out near the ends of the run, so none pops in.
      const edge = Math.min(1, (far - Math.abs(x - centre[0])) / (far * 0.25));
      const [wp, wq] = [p, q].map((s) => Math.min(6 * (cam.k / 1200), (0.018 * size * edge * cam.k) / s[2]));
      const l = Math.hypot(q[0] - p[0], q[1] - p[1]) || 1, [nx, ny] = [-(q[1] - p[1]) / l, (q[0] - p[0]) / l];
      ctx.beginPath();
      ctx.moveTo(p[0] + nx * wp, p[1] + ny * wp);
      ctx.lineTo(q[0] + nx * wq * 0.1, q[1] + ny * wq * 0.1);
      ctx.lineTo(q[0] - nx * wq * 0.1, q[1] - ny * wq * 0.1);
      ctx.lineTo(p[0] - nx * wp, p[1] - ny * wp);
      ctx.fill();
    }
  }

  /** What an engine leaves: a flat ribbon from `from` back along -x, thinning out. */
  function trail(ctx, cam, { place, from = [-5.3, 0, 0.04], long = 6, wide = 0.24, colour = '#0088fe', flicker = 0 }) {
    const up = [], down = [], n = 14;
    for (let i = 0; i <= n; i++) {
      const t = i / n, w = wide * (1 - t) ** 0.8 * (1 + flicker * Math.sin(i * 2.4)), c = [from[0] - long * t, from[1], from[2]];
      const p = turn(place, c), q = turn(place, [c[0] - 0.1, c[1], c[2]]);
      if (dot(sub(p, cam.eye), cam.f) < NEAR || dot(sub(q, cam.eye), cam.f) < NEAR) continue;
      const [a, b] = [cam.see(p), cam.see(q)], l = Math.hypot(b[0] - a[0], b[1] - a[1]) || 1;
      const r = (w * Math.hypot(place.m[0], place.m[3], place.m[6]) * cam.k) / a[2];
      up.push([a[0] - ((b[1] - a[1]) / l) * r, a[1] + ((b[0] - a[0]) / l) * r]);
      down.unshift([a[0] + ((b[1] - a[1]) / l) * r, a[1] - ((b[0] - a[0]) / l) * r]);
    }
    if (up.length < 2) return;
    ctx.fillStyle = colour;
    ctx.beginPath();
    up.concat(down).forEach((p, i) => (i ? ctx.lineTo(...p) : ctx.moveTo(...p)));
    ctx.fill();
  }

  const Flight = { jet, tree, facet, box, draw, camera, pose, turn, air, trail, noise, mix, css, rgb, lerp, lerp3, PAINT, unit, add, mul, dot, sub };
  if (typeof module !== 'undefined') module.exports = Flight; else root.Flight = Flight;
})(typeof window === 'undefined' ? globalThis : window);
