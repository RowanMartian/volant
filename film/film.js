/* Volant's launch film: what's on screen at any moment, drawn on a plain
   canvas. draw(ctx, t) gives the same picture for the same t, so frames can be
   made in any order, and several times within one for motion blur.

   Everything is laid out on 1920×1080 and scaled. The numbers are the
   measured ones in README.md. */
'use strict';
const F = require('../docs/launch/flight.js');

const W = 1920, H = 1080, LENGTH = 88;
const C = { night: '#0d0c11', panel: '#1d1c24', dim: '#2c2b34', mute: '#6e6e78', soft: '#a1a1aa', white: '#f5f5f7', paper: '#f3f4f7', ink: '#15141a', blue: '#0088fe', pale: '#4aa6ff', stone: '#c9cbd3', slate: '#8b8d98' };

const clamp = (v, a = 0, b = 1) => Math.max(a, Math.min(b, v));
const lerp = F.lerp;
const Ease = {
  line: (p) => p,
  out: (p) => 1 - (1 - p) ** 4,
  far: (p) => (p >= 1 ? 1 : 1 - 2 ** (-11 * p)),
  in: (p) => p ** 3,
  io: (p) => (p < 0.5 ? 8 * p ** 4 : 1 - (-2 * p + 2) ** 4 / 2),
  soft: (p) => p * p * (3 - 2 * p),
  back: (p) => 1 + 2.4 * (p - 1) ** 3 + 1.4 * (p - 1) ** 2,
};
/** How far along t is from a to b, 0 to 1. */
const at = (t, a, b, ease = 'out') => Ease[ease](clamp((t - a) / (b - a)));
/** 0, up to 1 at the start, back to 0 at the end. */
const during = (t, a, b, inn = 0.5, out = 0.4) => Math.min(at(t, a, a + inn), 1 - at(t, b - out, b, 'in'));

module.exports = function film(images, Path2D) {
  const paths = require('./mark.js');
  const mark = { v: new Path2D(paths.WORD.v), rest: new Path2D(paths.WORD.letters), w: paths.WORD.w };
  const JET = F.jet();
  let ctx;

  // ---------------------------------------------------------------- words

  const font = (face, size) => `${size}px "Mona ${face}"`;
  function set(face, size, track = 0) { ctx.font = font(face, size); ctx.letterSpacing = `${(track * size).toFixed(2)}px`; }
  function wide(text, face, size, track) { set(face, size, track); return ctx.measureText(text).width; }

  /** Words that rise into place one after another, and leave the same way. */
  function say(t, text, { x = W / 2, y, size = 120, face = 'ExtBlack', colour = C.white, from, to = 1e9, align = 'center', track = -0.035, step = 0.07, take = 0.75, hues = {} }) {
    if (t < from || t > to + 0.6) return;
    set(face, size, track);
    const words = text.split(' '), gap = ctx.measureText(' ').width, w = words.map((s) => ctx.measureText(s).width);
    let left = x - (align === 'center' ? 0.5 : align === 'right' ? 1 : 0) * (w.reduce((a, b) => a + b, 0) + gap * (words.length - 1));
    ctx.textAlign = 'left'; ctx.textBaseline = 'alphabetic';
    words.forEach((s, i) => {
      const up = at(t, from + i * step, from + i * step + take, 'far'), away = at(t, to + i * step * 0.4, to + i * step * 0.4 + 0.4, 'in');
      ctx.save();
      ctx.beginPath(); ctx.rect(left - size * 0.15, y - size * 0.98, w[i] + size * 0.3, size * 1.24); ctx.clip();
      ctx.fillStyle = hues[i] || colour;
      ctx.fillText(s, left, y + (1 - up) * size * 1.15 - away * size * 1.2);
      ctx.restore();
      left += w[i] + gap;
    });
  }

  /** Quieter lines, which come up as they fade in. */
  function note(t, text, { x = W / 2, y, size = 34, face = 'Med', colour = C.soft, from, to = 1e9, align = 'center', track = -0.01 }) {
    const a = Math.min(at(t, from, from + 0.6), 1 - at(t, to, to + 0.35, 'in'));
    if (a <= 0) return;
    ctx.save(); ctx.globalAlpha *= a; set(face, size, track); ctx.textAlign = align; ctx.textBaseline = 'alphabetic'; ctx.fillStyle = colour;
    ctx.fillText(text, x, y + (1 - at(t, from, from + 0.8, 'far')) * size * 0.7); ctx.restore();
  }

  /** Digits that keep their places as they count. */
  function number(text, { x, y, size, face = 'ExtBlack', colour, align = 'left' }) {
    set(face, size, 0);
    const d = ctx.measureText('0').width * 0.965, wd = [...text].map((c, i) => (c === '1' && i === 0 ? d * 0.78 : /\d/.test(c) ? d : ctx.measureText(c).width));
    let l = x - (align === 'right' ? 1 : align === 'center' ? 0.5 : 0) * wd.reduce((a, b) => a + b, 0);
    ctx.fillStyle = colour; ctx.textAlign = 'center'; ctx.textBaseline = 'alphabetic';
    [...text].forEach((c, i) => { ctx.fillText(c, l + wd[i] / 2, y); l += wd[i]; });
    return l;
  }
  const commas = (n) => Math.round(n).toString().replace(/\B(?=(\d{3})+$)/g, ',');

  function fill(c) { ctx.fillStyle = c; ctx.fillRect(0, 0, W, H); }
  function round(x, y, w, h, r, c) { ctx.fillStyle = c; ctx.beginPath(); ctx.roundRect(x, y, w, h, r); ctx.fill(); }

  function wordmark(x, y, w, v, rest, partV = 1, partRest = 1) {
    const k = w / mark.w;
    ctx.save(); ctx.translate(x, y); ctx.scale(k, k);
    if (partV > 0) { ctx.save(); ctx.beginPath(); ctx.rect(-20, -10, 260 * partV, 150); ctx.clip(); ctx.fillStyle = v; ctx.fill(mark.v, 'evenodd'); ctx.restore(); }
    if (partRest > 0) { ctx.save(); ctx.beginPath(); ctx.rect(100, -10, (mark.w - 80) * partRest, 150); ctx.clip(); ctx.fillStyle = rest; ctx.fill(mark.rest, 'evenodd'); ctx.restore(); }
    ctx.restore();
  }

  /** The app's window: a capture of the real one. */
  function app(name, { x = W / 2, y = H / 2, w = 1300, a = 1, turn = 0, scroll = null }) {
    const img = images[name]; if (!img || a <= 0) return;
    const [iw, ih] = scroll === null ? [img.width, img.height] : [2620, 1700], h = (w * ih) / iw, k = w / iw;
    ctx.save(); ctx.globalAlpha *= a; ctx.translate(x, y); ctx.rotate(turn);
    ctx.beginPath(); ctx.roundRect(-w / 2, -h / 2, w, h, name.startsWith('mac') ? 11 * (w / 1024) : 26 * k); ctx.clip();
    ctx.imageSmoothingEnabled = true; ctx.imageSmoothingQuality = 'high';
    if (scroll === null) ctx.drawImage(img, -w / 2, -h / 2, w, h);
    else {
      // The sidebar stays, and the page goes by under its rounded corners.
      ctx.drawImage(images[name.replace('-tall', '')], -w / 2, -h / 2, w, h);
      ctx.beginPath(); ctx.roundRect(-w / 2 + 522 * k, -h / 2 + 16 * k, 2064 * k, 1660 * k, 24 * k); ctx.clip();
      ctx.drawImage(img, 522, 16 + scroll, 2064, 1660, -w / 2 + 522 * k, -h / 2 + 16 * k, 2064 * k, 1660 * k);
    }
    ctx.restore();
    return { left: x - w / 2, top: y - h / 2, k };
  }

  function pointer(x, y, press = 0, size = 1.9) {
    ctx.save(); ctx.translate(x, y); ctx.scale(size * (1 - 0.14 * press), size * (1 - 0.14 * press));
    ctx.beginPath(); [[0, 0], [0, 17], [4.1, 13.4], [6.9, 19.6], [9.7, 18.4], [7, 12.4], [12.4, 12.2]].forEach((p, i) => (i ? ctx.lineTo(...p) : ctx.moveTo(...p))); ctx.closePath();
    ctx.lineJoin = 'round'; ctx.strokeStyle = '#ffffff'; ctx.lineWidth = 2.6; ctx.stroke(); ctx.fillStyle = '#0d0c11'; ctx.fill(); ctx.restore();
  }

  const cam = (o) => F.camera({ w: W, h: H, ...o });

  // ---------------------------------------------------------------- 0–8 the thought, and the jet

  function opening(t) {
    fill(C.night);
    say(t, 'The fastest thing', { y: 500, size: 132, from: 0.5, to: 3.0 });
    say(t, 'a browser can do', { y: 650, size: 132, from: 0.85, to: 3.05 });
    if (t >= 3 && t < 6) {
      const p = at(t, 3.4, 3.62, 'back'), grow = 1 + 0.05 * (t - 3.4);
      if (t > 3.4) { ctx.save(); ctx.translate(W / 2, H / 2); ctx.scale(lerp(1.5, 1, p) * grow, lerp(1.5, 1, p) * grow); ctx.globalAlpha = clamp((t - 3.4) / 0.08); set('ExtBlack', 400, -0.045); ctx.textAlign = 'center'; ctx.fillStyle = C.blue; ctx.fillText('is less.', 0, 130); ctx.restore(); }
    }
    // It comes past the camera, and takes the words with it.
    if (t > 4.7 && t < 6.2) {
      const p = (t - 4.7) / 1.3, x = lerp(-46, 62, p);
      const c = cam({ eye: [6, -17, 1.2], look: [6, 0, 0.6], fov: 46 }), place = F.pose({ at: [x, 0, 0], roll: -0.5 + p * 0.8, pitch: 0.06 });
      const tail = c.see([x - 5, 0, 0]);
      ctx.fillStyle = C.night; ctx.fillRect(0, 0, clamp(tail[0], 0, W), H);
      F.trail(ctx, c, { place, colour: C.blue, long: 60, wide: 0.42 });
      F.draw(ctx, JET, c, { place });
    }
  }

  function title(t) {
    // 6–12: round the jet, with the name behind it.
    fill(C.night);
    const u = t - 6, p = at(t, 6, 9.4, 'out'), q = clamp(u / 6);
    const ang = lerp(-0.25, -1.02, p) - q * 0.16, far = lerp(7.5, 18.5, p) + q * 1.0, up = lerp(0.9, 4.6, p);
    const c = cam({ eye: [Math.cos(ang) * far, Math.sin(ang) * far, up], look: [lerp(3.0, 0.2, p), 0, lerp(0.2, 0.0, p)], fov: 33, tilt: lerp(-0.18, 0.05, p), cy: lerp(H / 2, H * 0.63, p) });
    const sway = Math.sin(u * 1.6), place = F.pose({ roll: 0.1 * sway, pitch: 0.03 * Math.sin(u * 1.1), at: [0, 0, 0.08 * Math.sin(u * 1.3)] });
    F.air(ctx, c, { t: u, speed: 46, n: 150, colour: '#24232c', size: 1.4, long: 2.2, spread: 15 });
    const show = at(t, 7.5, 9, 'far'), go = at(t, 11.5, 12, 'in');
    if (t > 7.5) wordmark(W / 2 - 740 - 40 * (1 - show), 120 - go * 700, 1480, C.blue, C.white, show, show);
    F.trail(ctx, c, { place, colour: C.blue, long: 9 + Math.sin(u * 30) * 0.4, wide: 0.24 });
    F.draw(ctx, F.jet({ canard: 0.16 * Math.sin(u * 1.9) }), c, { place });
    F.air(ctx, c, { t: u, speed: 60, n: 60, colour: '#3a3945', size: 1.5, long: 2.4, spread: 9, back: false });
    note(t, 'A browser for Mac and Linux, written in Rust.', { y: 980, size: 42, colour: C.white, from: 9.0, to: 11.5 });
  }

  // ---------------------------------------------------------------- the four parts have one heading style

  function chapter(t, from, word, colour, sub) {
    say(t, 'Less', { x: W / 2, y: 500, size: 210, from, to: from + 1.35, colour });
    say(t, word, { x: W / 2, y: 690, size: 210, from: from + 0.12, to: from + 1.4, colour: sub });
  }

  // ---------------------------------------------------------------- 12–24 less to ship

  function ship(t) {
    fill(C.paper);
    chapter(t, 12, 'to ship.', C.ink, C.blue);
    if (t < 13.6) return;
    // Areas to scale: 756, 530, 29 and 6 MB.
    const k = 30, side = (mb) => Math.sqrt(mb) * k; // Chrome's side: 825
    const base = 960, xs = { chrome: 150, firefox: 1010, safari: 1735, volant: 1735 };
    const zoom = 0.13 * at(t, 18.5, 20.6, 'soft') + 0.87 * at(t, 20.2, 22.0, 'io'), v = side(6), vx = 1735 + v / 2, vy = 470 + v / 2;
    const s = Math.exp(lerp(0, Math.log(30), zoom));
    ctx.save();
    ctx.translate(lerp(0, W / 2 - vx * 1, zoom), lerp(0, H / 2 - vy, zoom)); ctx.translate(vx, vy); ctx.scale(s, s); ctx.translate(-vx, -vy);
    const drop = (from) => at(t, from, from + 0.42, 'in') , land = (from) => (t > from + 0.42 ? Math.exp(-(t - from - 0.42) * 9) * Math.sin((t - from - 0.42) * 30) : 0);
    const block = (x, mb, from, name, colour, on, bottom = base) => {
      if (t < from) return;
      const a = side(mb), y = bottom - a - (1 - drop(from)) * 1200, squash = 1 - 0.02 * land(from);
      round(x, y + a * (1 - squash), a, a * squash, Math.min(28, a * 0.12), colour);
      if (on && t > from + 0.45) {
        const p = at(t, from + 0.45, from + 1.1, 'far');
        ctx.save(); ctx.globalAlpha = p; ctx.textAlign = 'left';
        set('Semi', 40, -0.01); ctx.fillStyle = on; ctx.fillText(name, x + 40, y + 74);
        number(`${Math.round(mb * p)}`, { x: x + 34, y: y + a - 44, size: a * 0.2, colour: on }); set('ExtBold', a * 0.075, -0.02); ctx.textAlign = 'left'; ctx.fillText('MB', x + 40 + wide('000', 'ExtBlack', a * 0.2, 0) * 0.965 + 14, y + a - 44);
        ctx.restore();
      }
    };
    block(xs.chrome, 756, 14.0, 'Chrome', '#d5d7de', C.ink);
    block(xs.firefox, 530, 15.0, 'Firefox', '#d5d7de', C.ink);
    block(xs.safari, 29, 16.0, 'Safari', '#b7bac5', null);
    if (t > 16.4) { ctx.save(); ctx.globalAlpha = at(t, 16.4, 16.9); set('Semi', 30, -0.01); ctx.fillStyle = C.ink; ctx.textAlign = 'left'; ctx.fillText('Safari', 1735, 742); ctx.fillText('29 MB', 1735, 778); ctx.restore(); }
    if (t > 18) {
      const p = at(t, 18, 18.35, 'back'), a = v * p;
      round(1735 + (v - a) / 2, 470 + (v - a) / 2, a, a, 10 * p, C.blue);
      ctx.save(); ctx.globalAlpha = at(t, 18.3, 18.8) * (1 - at(t, 20.2, 20.6)); set('Bold', 34, -0.02); ctx.textAlign = 'left'; ctx.fillStyle = C.blue; ctx.fillText('Volant', 1735, 440); ctx.textAlign = 'left'; ctx.fillText('6 MB', 1735 + v + 16, 470 + v / 2 + 12); ctx.restore();
    }
    ctx.restore();
    note(t, 'Apps on disk, drawn to scale.', { x: 150, y: 1034, size: 28, align: 'left', colour: C.mute, from: 14.6, to: 18.3 });
    if (t > 21.9) fill(C.blue);
  }

  // ---------------------------------------------------------------- 22–36 why: the engine was there already

  function engine(t) {
    if (t < 22) return;
    fill(C.blue);
    say(t, 'Your computer', { y: 500, size: 150, from: 22.0, to: 24.0 });
    say(t, 'already has an engine.', { y: 660, size: 150, from: 22.25, to: 24.05 });
    if (t < 24) return;
    const come = at(t, 24, 25.6, 'far'), apart = at(t, 25.0, 27.2, 'io') * (1 - at(t, 32.6, 34.2, 'io')), u = t - 24;
    const focus = at(t, 26.0, 28.0, 'io') * (1 - at(t, 28.8, 30.6, 'io')), front = at(t, 28.8, 30.6, 'io') * (1 - at(t, 32.8, 34.4, 'io'));
    const look = [lerp(lerp(0, -4.2, focus), 1.9, front), 0, 0.1], ang = -1.12 - u * 0.035 + focus * -0.75 + front * 0.36, far = lerp(23, 15, Math.max(focus, front));
    const c = cam({ eye: [look[0] + Math.cos(ang) * far, Math.sin(ang) * far, lerp(8, 5, focus) + front * 0.6], look, fov: 33, cy: H * (0.5 - 0.13 * focus - 0.09 * front), cx: W * lerp(lerp(0.5, 0.47, focus), 0.6, front) });
    const place = F.pose({ at: [(1 - come) * -40, 0, 0], roll: 0.06 * Math.sin(u) });
    F.air(ctx, c, { t: u, speed: 34, n: 110, colour: '#2a9bff', size: 1.6, long: 2.4, spread: 15 });
    if (apart < 0.05) F.trail(ctx, c, { place, colour: '#ffffff', long: 10, wide: 0.24 });
    F.draw(ctx, F.jet({ apart: apart * 0.9, canard: 0.3 * Math.sin((t - 30) * 3) * front }), c, { place, paint: F.PAINT.sky });
    F.air(ctx, c, { t: u, speed: 40, n: 40, colour: '#66b8ff', size: 1.6, long: 2.4, spread: 8, back: false });
    // The two that matter.
    say(t, 'WebKit.', { x: 130, y: 800, size: 128, align: 'left', from: 26.9, to: 29 });
    note(t, 'The engine your system already has.', { x: 134, y: 880, size: 40, align: 'left', colour: '#ffffff', from: 27.2, to: 29 });
    note(t, 'So Volant doesn’t ship another one.', { x: 134, y: 936, size: 40, align: 'left', colour: '#ffffff', from: 27.5, to: 29 });
    say(t, 'Canard.', { x: 130, y: 800, size: 128, align: 'left', from: 30.0, to: 33.2, colour: C.night });
    note(t, 'On an aircraft, the small wing in front.', { x: 134, y: 880, size: 40, align: 'left', colour: '#ffffff', from: 30.3, to: 33.2 });
    note(t, 'In Volant, the engine that meets every page first.', { x: 134, y: 936, size: 40, face: 'Semi', align: 'left', colour: '#ffffff', from: 31.2, to: 33.2 });
    say(t, 'It gives WebKit less to do.', { y: 970, size: 92, from: 34.1, to: 35.6 });
  }

  // ---------------------------------------------------------------- 36–50 less to load

  const ALL = 1842, PASS = 990;
  const passes = (() => { // which of them get through, spread evenly among the others
    const order = [...Array(ALL).keys()].sort((a, b) => F.noise(a + 7000) - F.noise(b + 7000)), set = new Int32Array(ALL).fill(-1);
    order.slice(0, PASS).sort((a, b) => a - b).forEach((i, n) => { set[i] = n; });
    return set;
  })();
  function requests(t) {
    fill(C.night);
    chapter(t, 36, 'to load.', C.white, C.blue);
    if (t < 37.5) return;
    const top = at(t, 37.5, 38.6, 'far'), leave = at(t, 45.5, 46, 'in');
    ctx.save(); ctx.translate(0, leave * -1300);
    const jx = 930, jy = 610 + (1 - top) * 900, size = 0.95;
    // Seen from above, flying left into the requests.
    const c = cam({ eye: [0, 0, 30], look: [0, 0, 0], up: [0, 1, 0], fov: 27, cx: jx, cy: jy }), place = F.pose({ yaw: Math.PI, size });
    const X = (x) => jx - x * size * (c.k / 30), Y = (y) => jy + y * size * (c.k / 30);
    const start = 38.4, last = 43.6, R = 4.9;
    let made = 0, through = 0;
    const back = [], over = [];
    for (let i = 0; i < ALL; i++) {
      const born = start + (i / ALL) * (last - start), u = t - born;
      if (u < 0) { continue; }
      made++;
      const lane = (F.noise(i) - 0.5) * 2, y0 = jy + lane * 285, near = Y(lane * 1.75);
      const reach = 0.62, px = lerp(-30, X(2.1), clamp(u / reach)), bend = Ease.soft(clamp(u / reach));
      if (u < reach) { back.push([px, lerp(y0, near, bend), '#8b8d98']); continue; }
      const v = u - reach;
      if (passes[i] < 0) {
        // Turned away at the canard.
        const side = Math.sign(lane) || 1, p = v / 0.9;
        if (p < 1) over.push([X(2.1) + 190 * p * p * F.noise(i + 40), near + side * (90 * p + 560 * p * p), '#77777f', 1 - p]);
        continue;
      }
      through++;
      const n = passes[i], col = Math.floor(n / 33), rowy = n % 33, gx = 1420 + col * 13.6, gy = jy - 16 * 13.6 + rowy * 13.6;
      const p = clamp(v / 0.8), e = Ease.io(p);
      back.push([lerp(X(2.1), gx, e), lerp(near, gy, Ease.soft(clamp((p - 0.35) / 0.65))), C.blue]);
    }
    const dots = (list) => { // one path for each shade, so there's one fill and not a thousand
      const shades = new Map();
      for (const [x, y, colour, a = 1] of list) { const k = colour + Math.round(a * 12); if (!shades.has(k)) shades.set(k, [colour, Math.round(a * 12) / 12, []]); shades.get(k)[2].push(x, y); }
      for (const [colour, a, p] of shades.values()) { ctx.globalAlpha = a; ctx.fillStyle = colour; ctx.beginPath(); for (let i = 0; i < p.length; i += 2) { ctx.moveTo(p[i] + R, p[i + 1]); ctx.arc(p[i], p[i + 1], R, 0, 7); } ctx.fill('nonzero'); }
      ctx.globalAlpha = 1;
    };
    dots(back);
    F.draw(ctx, JET, c, { place, light: F.unit([-0.4, 0.5, 0.8]) });
    dots(over);
    const seen = during(t, 38.0, 60, 0.5);
    ctx.globalAlpha = seen;
    number(commas(made), { x: 130, y: 232, size: 118, colour: C.white });
    set('Med', 34, -0.01); ctx.textAlign = 'left'; ctx.fillStyle = C.soft; ctx.fillText('requests eight real front pages make', 134, 288);
    ctx.globalAlpha = at(t, 39.4, 39.9);
    number(commas(through), { x: 1812, y: 232, size: 118, colour: C.blue, align: 'right' });
    set('Med', 34, -0.01); ctx.textAlign = 'right'; ctx.fillStyle = C.soft; ctx.fillText('with Canard in front', 1812, 288);
    ctx.globalAlpha = 1;
    note(t, 'Every dot is one request.', { x: 134, y: 968, size: 34, align: 'left', from: 39.0, to: 42 });
    note(t, '132,682 uBlock rules, compiled into the engine. No extension.', { x: 134, y: 968, size: 34, align: 'left', from: 42.4, colour: C.white });
    ctx.restore();
  }

  function blocked(t) { // 45.6–50: the real thing
    if (t < 45.6) return;
    const p = at(t, 45.6, 46.6, 'far'), grow = 1 + 0.012 * (t - 46);
    ctx.save(); ctx.translate(0, (1 - p) * 1200);
    const w = 1420 * grow, box = app('ads', { y: H / 2, w }), press = during(t, 47.4, 47.62, 0.08, 0.12);
    const X = (v) => box.left + (v * 2 - 10) * box.k, Y = (v) => box.top + (v * 2 - 10) * box.k;
    const wipe = at(t, 47.55, 48.15, 'io');
    if (wipe > 0) {
      const h = w * (1700 / 2620);
      ctx.save(); ctx.beginPath(); const e = box.left + (w + 500) * wipe; ctx.moveTo(box.left, box.top); ctx.lineTo(e, box.top); ctx.lineTo(e - 420, box.top + h); ctx.lineTo(box.left, box.top + h); ctx.clip();
      app('clean', { y: H / 2, w });
      ctx.restore();
      if (wipe < 1) { ctx.save(); ctx.beginPath(); ctx.roundRect(box.left, box.top, w, h, 26 * box.k); ctx.clip(); ctx.fillStyle = C.blue; ctx.beginPath(); ctx.moveTo(e, box.top); ctx.lineTo(e + 46, box.top); ctx.lineTo(e - 374, box.top + h); ctx.lineTo(e - 420, box.top + h); ctx.fill(); ctx.restore(); }
    }
    const m = at(t, 46.5, 47.35, 'io');
    pointer(lerp(X(720), X(212), m), lerp(Y(620), Y(70), m), press);
    ctx.restore();
  }

  // ---------------------------------------------------------------- 50–62 less to wait for

  const RACE = [['Volant', 0.33], ['Chrome', 0.87], ['Firefox', 1.81], ['Safari', 2.66]];
  function race(t) {
    fill(C.paper);
    chapter(t, 50, 'to wait for.', C.ink, C.blue);
    if (t < 51.6) return;
    const go = 52.5, u = Math.max(0, t - go), leave = at(t, 56.0, 56.45, 'in');
    ctx.save(); ctx.translate(-leave * W, 0);
    const clock = Math.min(u, 2.66);
    ctx.globalAlpha = at(t, 51.6, 52.1);
    const gone = number(clock.toFixed(2), { x: 130, y: 238, size: 150, colour: C.ink });
    set('ExtBold', 60, -0.02); ctx.textAlign = 'left'; ctx.fillText('s', gone + 14, 238);
    set('Med', 34, -0.01); ctx.textAlign = 'right'; ctx.fillStyle = C.mute; ctx.fillText('Click to window on screen, in real time', 1790, 180);
    ctx.fillText('Median of eight builds, Apple M1', 1790, 228);
    ctx.globalAlpha = 1;
    RACE.forEach(([who, s], i) => {
      const y = 330 + i * 168, a = at(t, 51.7 + i * 0.07, 52.3 + i * 0.07, 'far'), us = i === 0, p = clamp(u / s), done = u >= s;
      ctx.save(); ctx.globalAlpha = a; ctx.translate((1 - a) * 160, 0);
      set('Bold', 46, -0.025); ctx.textAlign = 'left'; ctx.fillStyle = us ? C.blue : C.ink; ctx.fillText(who, 130, y + 77);
      const x0 = 420, full = 1370, w = full * (s / 2.66) * p;
      round(x0, y, full, 122, 26, '#e6e8ed');
      if (w > 1) { ctx.save(); ctx.beginPath(); ctx.roundRect(x0, y, full, 122, 26); ctx.clip(); round(x0 - 40, y, w + 40, 122, 26, us ? C.blue : '#b7bac5'); ctx.restore(); }
      if (done) {
        const pop = at(u, s, s + 0.28, 'back'), out = x0 + w + 26, fits = out + 200 < 1800;
        ctx.save(); ctx.translate(fits ? out : x0 + w - 190, y + 61); ctx.scale(pop, pop); number(s.toFixed(2), { x: 0, y: 22, size: 60, colour: us ? C.blue : C.ink, face: 'ExtBold' }); ctx.restore();
      }
      ctx.restore();
    });
    ctx.restore();
  }

  function instant(t) { // 56–62: from Return to the page, slowed down
    if (t < 56) return;
    const enter = at(t, 56.05, 56.6, 'far');
    ctx.save(); ctx.translate((1 - enter) * W, 0); ctx.fillStyle = C.night; ctx.fillRect(0, 0, W * 2, H);
    say(t, 'Loaded before you press Return.', { y: 170, size: 82, from: 56.5, to: 61.5 });
    const w = 850, h = 560, y = 540, xa = W / 2 - w / 2 - 20, xb = W / 2 + w / 2 + 20, key = 58.0, ms = Math.max(0, ((t - key) / 12) * 1000);
    const typed = t < 57.1 ? 'bar0' : t < 57.5 ? 'bar1' : t < key ? 'bar2' : 'tabs', bit = 2230;
    const view = (name, x, a = 1) => {
      ctx.save(); ctx.globalAlpha *= a; ctx.beginPath(); ctx.roundRect(x - w / 2, y - h / 2, w, h, 24); ctx.clip();
      ctx.imageSmoothingQuality = 'high'; ctx.drawImage(images[name], 0, 0, bit, (bit * h) / w, x - w / 2, y - h / 2, w, h); ctx.restore();
    };
    for (const [x, wait, name, colour] of [[xa, 220, 'WebKitGTK alone', C.soft], [xb, 120, 'With Canard', C.blue]]) {
      const there = at(ms, wait, wait + 22);
      if (there < 1) view(typed, x);
      if (there > 0) view('fjord', x, there);
      set('Semi', 38, -0.01); ctx.textAlign = 'left'; ctx.fillStyle = colour; ctx.fillText(name, x - w / 2 + 4, y + h / 2 + 66);
      const shade = there > 0 ? (colour === C.blue ? C.blue : C.white) : C.mute;
      set('ExtBold', 38, -0.02); ctx.textAlign = 'right'; ctx.fillStyle = shade; ctx.fillText('ms', x + w / 2 - 4, y + h / 2 + 78);
      number(`${Math.round(Math.min(ms, wait))}`, { x: x + w / 2 - 78, y: y + h / 2 + 78, size: 84, colour: shade, align: 'right' });
    }
    const down = during(t, key - 0.12, key + 0.22, 0.1, 0.16), cap = at(t, 57.3, 57.8, 'far');
    ctx.save(); ctx.globalAlpha *= cap; ctx.translate(W / 2, 985 + (1 - cap) * 60 + down * 8); ctx.scale(1 - 0.05 * down, 1 - 0.05 * down);
    round(-120, -40, 240, 80, 20, F.css(F.mix(C.dim, C.blue, down))); set('Semi', 32, -0.01); ctx.textAlign = 'center'; ctx.fillStyle = C.white; ctx.fillText('Return', 0, 11); ctx.restore();
    note(t, 'Slowed 12 times. The server answers in 0.2 s.', { x: 1788, y: 996, size: 26, align: 'right', colour: C.mute, from: 58.2, to: 61.5 });
    ctx.restore();
  }

  // ---------------------------------------------------------------- 62–70 less to hold

  const CARDS = [['#0a8f4d', 'Atlas'], ['#7a1fe0', 'Studio'], ['#0a7ea4', 'Fjord'], ['#b45309', 'Ledger'], ['#e04a2f', 'Meridian'], ['#be185d', 'Radio']], AWAKE = 4;
  function hold(t) {
    fill(C.blue);
    chapter(t, 62, 'to hold.', C.white, C.night);
    if (t < 63.5) return;
    const leave = at(t, 69.55, 70, 'in'), sleepAt = (i) => 65.2 + [0, 2, 1, 3, 0, 4][i] * 0.3;
    ctx.save(); ctx.translate(0, leave * 1200);
    CARDS.forEach(([c, name], i) => {
      const a = at(t, 63.5 + i * 0.06, 64.3 + i * 0.06, 'far'), s = i === AWAKE ? 0 : at(t, sleepAt(i), sleepAt(i) + 0.5, 'io');
      const wake = i === 2 ? at(t, 68.2, 68.5, 'back') : 0, z = s * (1 - wake), w = 533, h = 268, x = 130 + (i % 3) * 563.5 + w / 2, y = 392 + Math.floor(i / 3) * 298 + h / 2 + (1 - a) * 700, k = 1 - 0.16 * z;
      ctx.save(); ctx.translate(x, y); ctx.scale(k, k);
      round(-w / 2, -h / 2, w, h, 24, F.css(F.mix('#ffffff', '#1a93ff', z)));
      ctx.globalAlpha = 1 - 0.62 * z;
      round(-w / 2 + 26, -h / 2 + 26, 44, 44, 12, F.css(F.mix(c, '#ffffff', z)));
      set('Bold', 30, -0.02); ctx.textAlign = 'left'; ctx.fillStyle = F.css(F.mix(C.ink, '#ffffff', z)); ctx.fillText(name, -w / 2 + 88, -h / 2 + 58);
      for (const [j, l] of [430, 480, 340].entries()) round(-w / 2 + 26, -h / 2 + 110 + j * 36, l, 16, 8, F.css(F.mix('#dfe1e8', '#ffffff', z)));
      ctx.restore();
    });
    const drop = at(t, 65.2, 66.9, 'soft'), gb = lerp(3.4, 0.9, drop);
    ctx.globalAlpha = at(t, 63.7, 64.2);
    const gone = number(gb.toFixed(1), { x: 126, y: 262, size: 190, colour: C.white });
    set('ExtBold', 74, -0.02); ctx.textAlign = 'left'; ctx.fillStyle = C.white; ctx.fillText('GB', gone + 18, 262);
    ctx.globalAlpha = 1;
    note(t, 'Six heavy pages, open in tabs.', { x: 1790, y: 190, size: 40, align: 'right', colour: C.white, from: 63.9, to: 65.4 });
    note(t, 'The ones you’d miss least go to sleep.', { x: 1790, y: 190, size: 40, align: 'right', colour: C.white, from: 65.8, to: 67.7 });
    note(t, 'And wake with their place, and your half-written text.', { x: 1790, y: 190, size: 40, align: 'right', colour: C.white, from: 68.1 });
    ctx.restore();
  }

  // ---------------------------------------------------------------- 70–80 the browser

  function real(t) {
    const beat = [
      [70, C.night, 'mac-7-home', 'Native on Mac.', C.white], [72, '#dadde5', 'tabs', 'Native on GNOME.', C.ink],
      [74, '#43357a', 'private', 'Private tabs.', C.white], [75, C.blue, 'spaces', 'Spaces.', C.white],
      [76, C.night, 'reader-tall-dark', 'Just the words.', C.white], [78, C.blue, 'tabs-dark', 'No account. No tracking.', C.white],
    ];
    const i = beat.findLastIndex((b) => t >= b[0]);
    const show = (n, move) => {
      const [from, bg, shot, words, ink] = beat[n], u = t - from, end = (beat[n + 1] || [80])[0] - from;
      ctx.save(); ctx.translate(move * W, 0); ctx.fillStyle = bg; ctx.fillRect(0, 0, W + 2, H);
      const mac = shot.startsWith('mac'), w = (mac ? 1130 : 1240) * (1 + 0.018 * u), flip = n % 2 ? 1 : -1;
      say(t, words, { x: W / 2, y: 178, size: 104, colour: ink, from: from + 0.05 });
      const scroll = shot.includes('tall') ? 560 * Ease.io(clamp((u - 0.35) / (end - 0.5))) : null;
      app(shot, { x: W / 2 + flip * (1 - at(u, 0, 0.9, 'far')) * 260, y: 640, w, scroll });
      ctx.restore();
    };
    const into = i > 0 ? at(t, beat[i][0] - 0, beat[i][0] + 0.34, 'far') : 1;
    if (into < 1) show(i - 1, -0.35 * into);
    show(i, 1 - into);
  }

  // ---------------------------------------------------------------- 80–88 the end

  function end(t) {
    fill(C.night);
    const u = t - 80;
    // Straight up, past us, and away.
    if (t < 83.2) {
      const p = clamp(u / 2.6), z = lerp(-34, 74, Ease.soft(p) * 0.55 + p * 0.45), c = cam({ eye: [0, -24, 0], look: [0, 0, 0], fov: 50 });
      const place = F.pose({ pitch: Math.PI / 2 - 0.0001, yaw: 0, roll: 0, at: [0, 0, z] });
      const turned = { m: spin(place.m, u * 1.5), at: place.at };
      F.trail(ctx, c, { place: turned, colour: C.blue, long: 90, wide: 0.5 * (1 - at(t, 81.5, 82.9, 'soft')) });
      F.draw(ctx, JET, c, { place: turned });
    }
    const show = at(t, 81.7, 83.0, 'far'), w = 1180, lift = at(t, 83.2, 84.2, 'io') * 90;
    if (t > 81.7) wordmark(W / 2 - w / 2, 420 - lift, w, C.blue, C.white, show, show);
    say(t, 'Less browser. More web.', { y: 730, size: 74, face: 'ExtBold', from: 83.4 });
    note(t, 'Free and open source. 4.1 MB for Mac, 0.9 MB for Linux.', { y: 815, size: 36, from: 84.2 });
    note(t, 'rowanmartian.github.io/volant', { y: 985, size: 34, face: 'Semi', colour: C.pale, from: 85.0 });
    const out = at(t, 87.3, 88, 'soft'); if (out > 0) { ctx.globalAlpha = out; fill(C.night); ctx.globalAlpha = 1; }
  }
  /** Turns a pose about the way up. */
  function spin(m, a) { const [c, s] = [Math.cos(a), Math.sin(a)]; const o = m.slice(); for (let i = 0; i < 3; i++) { o[i] = c * m[i] - s * m[3 + i]; o[3 + i] = s * m[i] + c * m[3 + i]; } return o; }

  // ---------------------------------------------------------------- all of it

  function draw(context, t, scale) {
    ctx = context;
    ctx.setTransform(scale, 0, 0, scale, 0, 0); ctx.globalAlpha = 1;
    if (t < 6) opening(t);
    else if (t < 12) title(t);
    else if (t < 36) { if (t < 22) ship(t); engine(t); }
    else if (t < 50) { requests(t); blocked(t); }
    else if (t < 62) { race(t); instant(t); }
    else if (t < 70) hold(t);
    else if (t < 80) real(t);
    else end(t);
  }
  /** How many moments a frame is mixed from: more where things move fast. */
  function blur(t) {
    const fast = [[4.6, 6.6], [20.2, 22], [11.4, 12], [80, 83]];
    return fast.some(([a, b]) => t >= a && t < b) ? 12 : 5;
  }
  return { draw, blur, W, H, LENGTH };
};
