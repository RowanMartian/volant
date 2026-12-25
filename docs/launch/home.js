/* The home page: its scenes, the film's player and everything that moves.
   The jet is drawn by flight.js. Nothing runs while it's off the screen. */
'use strict';
(() => {
  const root = document.documentElement, STILL = matchMedia('(prefers-reduced-motion: reduce)').matches;
  root.classList.toggle('still', STILL);
  const $ = (s, el = document) => el.querySelector(s), $$ = (s, el = document) => [...el.querySelectorAll(s)];
  const F = window.Flight;
  const clamp = (v, a = 0, b = 1) => Math.max(a, Math.min(b, v)), lerp = (a, b, p) => a + (b - a) * p;
  const soft = (p) => p * p * (3 - 2 * p), io = (p) => (p < 0.5 ? 8 * p ** 4 : 1 - (-2 * p + 2) ** 4 / 2), out = (p) => 1 - (1 - p) ** 4;
  const at = (t, a, b, e = io) => e(clamp((t - a) / (b - a)));
  const commas = (n) => Math.round(n).toString().replace(/\B(?=(\d{3})+$)/g, ',');
  const BLUE = '#0088fe';
  /** Sets a number that changes, each digit in a place of its own so nothing shakes. */
  function digits(el, text) {
    if (el.shown === text) return; el.shown = text; el.dataset.digits = '';
    const want = [...text], have = el.childNodes;
    if (have.length !== want.length || [...have].some((n, i) => (n.nodeName === 'I') !== /\d/.test(want[i]))) el.replaceChildren(...want.map((c) => { const n = /\d/.test(c) ? document.createElement('i') : new Text(c); n.textContent = c; return n; }));
    else want.forEach((c, i) => { if (have[i].textContent !== c) have[i].textContent = c; });
  }

  // ---- the right download first
  const nav = navigator, linux = /Linux|X11/.test(nav.userAgent) && !/Android/.test(nav.userAgent);
  if (linux) for (const a of $$('[data-get]')) { a.href = $('#get a[href$=".gz"]').href; $('span', a).textContent = 'Download for Linux'; }

  // ---- one clock for every scene that's on the screen
  const running = new Set(); let ticking = 0, last = 0;
  function tick(now) {
    const dt = Math.min(0.05, (now - last) / 1000 || 0.016); last = now;
    for (const s of running) s.step(dt, now / 1000);
    ticking = running.size ? requestAnimationFrame(tick) : 0;
  }
  const wake = () => { if (!ticking && running.size) { last = performance.now(); ticking = requestAnimationFrame(tick); } };
  function whileSeen(el, on, off, margin = '10%') {
    new IntersectionObserver((e) => (e[e.length - 1].isIntersecting ? on() : off()), { rootMargin: margin }).observe(el);
  }

  // ---- canvases
  const scenes = {};
  function stage(canvas) {
    const make = scenes[canvas.dataset.scene]; if (!make || !F) return;
    const ctx = canvas.getContext('2d'), pin = canvas.closest('.pin'), scene = { canvas, w: 0, h: 0, p: 0, want: 0 };
    const size = () => {
      const r = canvas.getBoundingClientRect(), d = Math.min(devicePixelRatio || 1, 2, 2600 / Math.max(r.width, 1));
      scene.w = r.width; scene.h = r.height; scene.d = d; canvas.width = Math.round(r.width * d); canvas.height = Math.round(r.height * d);
    };
    const draw = make(ctx, scene);
    scene.step = (dt, now) => {
      if (!scene.w) return;
      if (pin && !STILL) {
        const r = pin.getBoundingClientRect(); scene.want = clamp(-r.top / (r.height - innerHeight));
        scene.p += (scene.want - scene.p) * (1 - Math.exp(-dt * 9));
        if (Math.abs(scene.want - scene.p) < 0.0004) scene.p = scene.want;
      }
      ctx.setTransform(scene.d, 0, 0, scene.d, 0, 0); ctx.clearRect(0, 0, scene.w, scene.h);
      draw(scene.p, dt, now);
    };
    new ResizeObserver(() => { size(); scene.step(0, performance.now() / 1000); }).observe(canvas);
    if (STILL) { scene.p = draw.still ?? 0; return; }
    whileSeen(canvas, () => { running.add(scene); wake(); }, () => running.delete(scene));
  }

  /** The jet taken apart by so much, remembered: a new shape takes a few milliseconds. */
  const shapes = new Map();
  function jet(apart = 0, canard = 0, bare = false) {
    const k = `${Math.round(apart * 48)},${Math.round(canard * 24)},${bare}`;
    if (!shapes.has(k)) { if (shapes.size > 160) shapes.clear(); shapes.set(k, F.jet({ apart: Math.round(apart * 48) / 48, canard: Math.round(canard * 24) / 24, bare })); }
    return shapes.get(k);
  }
  /** Further back when the window is narrow, so the jet still fits. */
  const back = (s, like = 1.6) => Math.max(1, like / (s.w / s.h));

  const mouse = { x: 0, y: 0 };
  addEventListener('pointermove', (e) => { if (e.pointerType !== 'touch') { mouse.x = (e.clientX / innerWidth) * 2 - 1; mouse.y = (e.clientY / innerHeight) * 2 - 1; } }, { passive: true });

  scenes.hero = (ctx, s) => {
    // The air goes on a canvas of its own, behind the words; the jet flies in front of them.
    let t = 0, x = 0, y = 0; const sky = $('[data-behind]'), air = sky.getContext('2d');
    return (_, dt) => {
      t += dt; const e = 1 - Math.exp(-dt * 3.2); x += (mouse.x - x) * e; y += (mouse.y - y) * e;
      const go = clamp(scrollY / (s.h * 0.9)), come = STILL ? 1 : at(t, 0, 2.2, out), leave = go * go;
      const far = lerp(9, 18.5, come) * back(s, 1.5), ang = lerp(-0.2, -1.12, come) + x * 0.2 - go * 0.35, up = lerp(1, 4.4, come) - y * 1.6;
      const narrow = s.w / s.h < 1, c = F.camera({ eye: [Math.cos(ang) * far, Math.sin(ang) * far, up], look: [lerp(3, 0, come), 0, 0], fov: 33, w: s.w, h: s.h, cy: s.h * (narrow ? 0.56 : 0.655), cx: s.w * 0.5, tilt: lerp(-0.2, 0.05, come) });
      const place = F.pose({ roll: 0.09 * Math.sin(t * 1.5) - x * 0.55 - go * 0.9, pitch: 0.03 * Math.sin(t * 1.1) - y * 0.1 + go * 0.25, yaw: -x * 0.1, at: [lerp(-14, 0, come) + leave * 38, 0, 0.09 * Math.sin(t * 1.3) + leave * 7] });
      if (sky.width !== s.canvas.width || sky.height !== s.canvas.height) { sky.width = s.canvas.width; sky.height = s.canvas.height; }
      air.setTransform(s.d, 0, 0, s.d, 0, 0); air.clearRect(0, 0, s.w, s.h);
      F.air(air, c, { t, speed: 46, n: 130, colour: '#24232c', size: 1.4, long: 2.2, spread: 15 });
      F.air(air, c, { t, speed: 60, n: 46, colour: '#3a3945', size: 1.5, long: 2.4, spread: 9, back: false });
      F.trail(ctx, c, { place, colour: BLUE, long: 9 + Math.sin(t * 30) * 0.4 + go * 20, wide: 0.24 });
      F.draw(ctx, jet(0, 0.18 * Math.sin(t * 1.7) + y * 0.2), c, { place });
    };
  };

  scenes.weight = (ctx, s) => {
    const sizes = [['Chrome', 756, '#d5d7de'], ['Firefox', 530, '#d5d7de'], ['Safari', 29, '#b7bac5'], ['Volant', 7, BLUE]], el = s.canvas.parentElement, under = $('.under', el);
    const text = (t, x, y, px, wide, weight, colour, align = 'left') => { ctx.font = `${weight} ${px}px "Mona Sans"`; ctx.fontStretch = wide ? 'expanded' : 'normal'; ctx.letterSpacing = `${-px * 0.03}px`; ctx.textAlign = align; ctx.fillStyle = colour; ctx.fillText(t, x, y); };
    const draw = (p) => {
      const inset = parseFloat(getComputedStyle(el).getPropertyValue('padding-left')) || Math.max(18, Math.min(88, s.w * 0.05)), wide = s.w - 2 * inset, gap = Math.max(10, s.w * 0.018), side0 = s.w > s.h, low = s.h * (side0 ? 0.93 : 0.66);
      const u = Math.min((wide - gap * 2 - Math.max(40, s.w * 0.05)) / (Math.sqrt(756) + Math.sqrt(530) + Math.sqrt(29)), (s.h * (side0 ? 0.62 : 0.56)) / Math.sqrt(756)), side = sizes.map(([, mb]) => Math.sqrt(mb) * u);
      const tail = Math.max(side[2], s.w * 0.055), left = side0 ? s.w - inset - side[0] - side[1] - tail - gap * 2 : inset, x = [left, left + side[0] + gap, left + side[0] + side[1] + gap * 2]; x.push(x[2]);
      const free = left - inset - 40, aside = free > 210; el.style.setProperty('--free', aside ? `${Math.min(free, 380)}px` : `${wide}px`); el.style.setProperty('--low', `${aside ? s.h - low : side0 ? 14 : s.h - low - 84}px`); under.classList.toggle('side', aside);
      const vy = low - side[2] - Math.max(70, side[0] * 0.3) - side[3], cx = x[3] + side[3] / 2, cy = vy + side[3] / 2;
      const zoom = 0.1 * at(p, 0.5, 0.66, soft) + 0.9 * at(p, 0.62, 0.93), S = Math.exp(zoom * Math.log((Math.hypot(s.w, s.h) * 1.3) / side[3]));
      el.style.setProperty('--say', (1 - at(p, 0.52, 0.62, soft)).toFixed(3));
      ctx.save(); ctx.translate(lerp(cx, s.w / 2, zoom), lerp(cy, s.h / 2, zoom)); ctx.scale(S, S); ctx.translate(-cx, -cy);
      sizes.forEach(([name, mb, colour], i) => {
        const from = [0.02, 0.13, 0.26, 0.38][i], d = at(p, from, from + 0.12, i < 3 ? (v) => v ** 2.4 : out), a = side[i], y = i < 3 ? low - a - (1 - d) * s.h * 1.1 : vy;
        if (p < from && !STILL) return;
        const k = i === 3 ? d : 1; ctx.fillStyle = colour; ctx.beginPath(); ctx.roundRect(x[i] + (a * (1 - k)) / 2, y + (a * (1 - k)) / 2, a * k, a * k, Math.min(28, a * 0.13)); ctx.fill();
        ctx.globalAlpha = (STILL ? 1 : at(p, from + 0.1, from + 0.15, soft)) * (i === 3 ? 1 - at(p, 0.7, 0.76, soft) : 1);
        const small = Math.max(14, Math.min(24, s.w * 0.016));
        if (i < 2) { text(name, x[i] + a * 0.06, y + a * 0.06 + small, small * 1.15, false, 600, '#15141a'); text(`${mb} MB`, x[i] + a * 0.055, y + a * 0.94, a * 0.19, true, 900, '#15141a'); }
        else if (i === 2) { text(name, x[i], y - small * 1.75, small, false, 650, '#15141a'); text(`${mb} MB`, x[i], y - small * 0.55, small, false, 650, '#15141a'); }
        else { text(name, x[i], y - small * 0.7, small, false, 750, BLUE); text(`${mb} MB`, x[i] + a + small * 0.5, y + a / 2 + small * 0.36, small, false, 750, BLUE); }
        ctx.globalAlpha = 1;
      });
      ctx.restore();
    };
    draw.still = 0.5; return draw;
  };

  scenes.engine = (ctx, s) => {
    const steps = $$('.step', s.canvas.parentElement); let t = 0;
    const draw = (p, dt) => {
      t += dt;
      const now = p < 0.17 ? 0 : p < 0.25 ? -1 : p < 0.47 ? 1 : p < 0.54 ? -1 : p < 0.8 ? 2 : p < 0.86 ? -1 : 3;
      if (!STILL) steps.forEach((el, i) => el.classList.toggle('now', i === now));
      const come = STILL ? 1 : at(p, 0.1, 0.26, out), apart = at(p, 0.2, 0.36) * (1 - at(p, 0.8, 0.92)), focus = at(p, 0.26, 0.38) * (1 - at(p, 0.46, 0.6)), front = STILL ? 1 : at(p, 0.46, 0.6) * (1 - at(p, 0.8, 0.94)), fit = back(s, 1.75);
      const look = [lerp(lerp(0, -4, focus), 1.6, front), 0, 0.1], ang = -1.15 - Math.sin(t * 0.25) * 0.08 - focus * 0.75 + front * 0.36, far = lerp(22, 16, Math.max(focus, front)) * fit, tall = s.w / s.h < 1 ? 0.06 : 0;
      const c = F.camera({ eye: [look[0] + Math.cos(ang) * far, Math.sin(ang) * far, lerp(8, 5.4, focus) * fit], look, fov: 33, w: s.w, h: s.h, cx: s.w * (0.5 - focus * 0.02 + front * 0.09), cy: s.h * (STILL ? 0.5 : 0.47 - 0.09 * focus - 0.04 * front - tall) });
      const place = F.pose({ at: [(1 - come) * -46 + (STILL ? 0 : at(p, 0.95, 1.04, (v) => v * v) * 30), 0, 0], roll: 0.06 * Math.sin(t) });
      F.air(ctx, c, { t, speed: 34, n: 90, colour: '#2a9bff', size: 1.6, long: 2.4, spread: 15 });
      if (apart < 0.06) F.trail(ctx, c, { place, colour: '#ffffff', long: 10, wide: 0.24 });
      F.draw(ctx, jet(apart * 0.9, 0.3 * Math.sin(t * 2.2) * front), c, { place, paint: F.PAINT.sky });
      F.air(ctx, c, { t, speed: 40, n: 34, colour: '#66b8ff', size: 1.6, long: 2.4, spread: 8, back: false });
    };
    draw.still = 0.7; return draw;
  };

  const ALL = 1842, PASS = 990;
  scenes.requests = (ctx, s) => {
    const order = [...Array(ALL).keys()].sort((a, b) => F.noise(a + 7000) - F.noise(b + 7000)), good = new Uint8Array(ALL);
    for (const i of order.slice(0, PASS)) good[i] = 1;
    const made = $('[data-made]'), through = $('[data-through]'), note = $('[data-through-note]'), button = $('[data-canard]');
    let on = true, t = STILL ? 99 : -0.4, rest = 0, slot = new Int32Array(ALL);
    const lay = () => { let n = 0; for (let i = 0; i < ALL; i++) slot[i] = !on || good[i] ? n++ : -1; };
    lay();
    button.addEventListener('click', () => {
      on = !on; button.setAttribute('aria-checked', on); note.textContent = on ? 'sent, with Canard in front' : 'sent, without it'; t = STILL ? 99 : 0; rest = 0; lay();
      if (STILL) s.step(0, 0);
    });
    const buckets = new Map();
    const dot = (x, y, colour) => { let b = buckets.get(colour); if (!b) buckets.set(colour, (b = [])); b.push(x, y); };
    const paint = (R) => { for (const [colour, b] of buckets) { ctx.fillStyle = colour; ctx.beginPath(); for (let i = 0; i < b.length; i += 2) { ctx.moveTo(b[i] + R, b[i + 1]); ctx.arc(b[i], b[i + 1], R, 0, 7); } ctx.fill(); b.length = 0; } };
    return (_, dt) => {
      t += dt; const last = 6.4, slim = s.w < 720, k = s.w / 1920, R = Math.max(1.7, 4.6 * k), jx = s.w * (slim ? 0.4 : 0.485), jy = s.h * (slim ? 0.52 : 0.55);
      const fly = slim ? s.w / 1150 : k, c = F.camera({ eye: [0, 0, 30], look: [0, 0, 0], up: [0, 1, 0], fov: 27, w: 1920 * fly, h: 1080 * fly, cx: jx, cy: jy }), unit = (0.95 * c.k) / 30, place = F.pose({ yaw: Math.PI, size: 0.95, roll: on ? 0 : 0.04 * Math.sin(t) });
      const nose = jx - 2.1 * unit, rows = slim ? 44 : 33, gap = Math.max(slim ? 4.2 : 4.4, 13.6 * k), cols = Math.ceil(ALL / rows), gx = Math.min(s.w - (slim ? 14 : s.w * 0.04) - (on ? Math.ceil(PASS / rows) : cols) * gap, jx + 5.1 * unit + 30 * k);
      let m = 0, n = 0;
      const late = [];
      for (let i = 0; i < ALL; i++) {
        const u = t - (i / ALL) * last; if (u < 0) break; m++;
        const lane = (F.noise(i) - 0.5) * 2, y0 = jy + lane * s.h * 0.3, by = jy + lane * 1.75 * unit, reach = 0.7;
        if (u < reach) { const q = u / reach; dot(lerp(-20, nose, q), lerp(y0, by, soft(q)), '#8b8d98'); continue; }
        const v = u - reach;
        if (slot[i] < 0) { if (v < 0.9) late.push([nose + 190 * k * v * v * F.noise(i + 40), by + (Math.sign(lane) || 1) * (90 * v + 560 * v * v) * Math.max(k, 0.5), ['#77777f', '#5b5b64', '#403f49', '#292831'][Math.floor((v / 0.9) * 4)]]); continue; }
        n++; const q = clamp(v / 0.85), col = Math.floor(slot[i] / rows), row = slot[i] % rows;
        dot(lerp(nose, gx + col * gap, io(q)), lerp(by, jy + (row - (rows - 1) / 2) * gap, soft(clamp((q - 0.35) / 0.65))), on ? BLUE : good[i] ? '#8b8d98' : '#ff7a45');
      }
      paint(R); F.draw(ctx, jet(0, 0, !on), c, { place, light: F.unit([-0.4, 0.5, 0.8]) });
      for (const d of late) dot(...d); paint(R);
      digits(made, commas(m)); digits(through, commas(n)); through.style.color = on ? '' : '#ff7a45';
      if (t > last + 2.2 && !STILL) { rest += dt; if (rest > 7) { rest = 0; t = 0; } }
    };
  };

  scenes.climb = (ctx, s) => {
    let t = 0;
    const draw = (p, dt) => {
      t += dt; const fit = back(s, 1), a = 1.5 + 0.45 * Math.sin(t * 0.6) + (p - 0.5) * 1.4, c = F.camera({ eye: [0, -26 * fit, 0], look: [0, 0, 0], fov: 50, w: s.w, h: s.h }), z = STILL ? 5 : lerp(-19, 6, soft(clamp(p * 1.7))) * fit + at(p, 0.62, 1, (v) => v ** 3) * 40 + 0.2 * Math.sin(t * 1.4), base = F.pose({ pitch: Math.PI / 2 - 0.0001, at: [0, 0, z] }), m = base.m.slice(), [cos, sin] = [Math.cos(a), Math.sin(a)];
      for (let i = 0; i < 3; i++) { m[i] = cos * base.m[i] - sin * base.m[3 + i]; m[3 + i] = sin * base.m[i] + cos * base.m[3 + i]; }
      const place = { m, at: base.at };
      ctx.fillStyle = '#2a9bff';
      for (let i = 0; i < 60; i++) { const x = F.noise(i) * s.w, l = 60 + 180 * F.noise(i + 90), y = ((F.noise(i + 50) * 1.4 + t * (0.5 + F.noise(i + 7) * 0.7)) % 1.4) * s.h - l; ctx.fillRect(x, y, 1.5 + 2 * F.noise(i + 3), l); }
      F.trail(ctx, c, { place, colour: '#66b8ff', long: 80, wide: 0.5 }); F.draw(ctx, jet(0), c, { place, paint: F.PAINT.sky });
    };
    draw.still = 0.4; return draw;
  };
  for (const c of $$('canvas[data-scene]')) stage(c);

  // ---- things that arrive as you reach them
  const rise = $$('.top > *, .race, .compare, .duo > *, .cards, .gb, .reel, .both > *, .scroll, .facts > *');
  const seen = new IntersectionObserver((es) => { for (const e of es) if (e.isIntersecting) { e.target.classList.add('in'); seen.unobserve(e.target); setTimeout(() => e.target.classList.remove('rise', 'in'), 1400); } }, { rootMargin: '0px 0px -8%' });
  if (!STILL) for (const el of rise) { el.classList.add('rise'); seen.observe(el); }

  // ---- the race
  const race = $('[data-race]');
  if (race) {
    const clock = $('[data-clock]', race), lanes = $$('.lane', race).map((el) => ({ el, bar: $('i', el), s: +el.dataset.s })), end = 2.66;
    const show = (t) => { digits(clock, Math.min(t, end).toFixed(2)); for (const l of lanes) { l.bar.style.width = `${(Math.min(t, l.s) / end) * 100}%`; l.el.classList.toggle('wait-b', t < l.s); } };
    const run = { t: 0, step(dt) { run.t += dt; show(Math.max(0, run.t)); if (run.t >= end) running.delete(run); } };
    const go = () => { run.t = -0.5; show(0); running.add(run); wake(); };
    $('[data-again]', race).addEventListener('click', () => (STILL ? show(end) : go()));
    if (!STILL) { let done = false; new IntersectionObserver(([e]) => { if (e.isIntersecting && !done) { done = true; go(); } }, { threshold: 0.55 }).observe(race); show(0); }
  }

  // ---- tabs that sleep, and wake when pointed at
  const hold = $('[data-hold]');
  if (hold) {
    const gb = $('[data-gb]', hold), tabs = $$('.tab', hold);
    if (STILL) hold.classList.add('asleep');
    else {
      digits(gb, '3.4'); let done = false;
      const drop = { t: 0, step(dt) { drop.t += dt; digits(gb, lerp(3.4, 0.9, soft(clamp(drop.t / 1.5))).toFixed(1)); if (drop.t > 1.5) running.delete(drop); } };
      tabs.forEach((el, i) => { el.style.transitionDelay = `${[0, 0.4, 0.2, 0.6, 0, 0.8][i]}s`; });
      new IntersectionObserver(([e]) => { if (e.isIntersecting && !done) { done = true; setTimeout(() => { hold.classList.add('asleep'); running.add(drop); wake(); setTimeout(() => tabs.forEach((el) => { el.style.transitionDelay = '0s'; }), 1600); }, 900); } }, { threshold: 0.5 }).observe($('.hold-row', hold));
      for (const el of tabs) { el.addEventListener('pointerenter', () => el.classList.add('woken')); el.addEventListener('pointerleave', () => setTimeout(() => el.classList.remove('woken'), 900)); }
    }
  }

  // ---- the page with and without
  for (const el of $$('[data-compare]')) $('input', el).addEventListener('input', (e) => el.style.setProperty('--x', `${e.target.value}%`));

  // ---- clips: fetched when they're close, played while they're seen
  const load = (v, name) => { if (v.src) return; v.src = `launch/clip-${name}.${v.canPlayType('video/webm; codecs="av01.0.08M.08"') ? 'webm' : 'mp4'}`; };
  const play = (v) => { v.play().catch(() => {}); };
  for (const v of $$('video[data-clip]')) { if (STILL) { v.controls = true; load(v, v.dataset.clip); } else whileSeen(v, () => { load(v, v.dataset.clip); play(v); }, () => v.pause(), '0px'); }
  const reel = $('[data-show]');
  if (reel) {
    const vids = $$('video[data-reel]', reel), picks = $$('[data-pick]', reel); let now = 0, visible = false;
    const pick = (i) => {
      now = i; vids.forEach((v, j) => { v.classList.toggle('on', j === i); if (j !== i) v.pause(); }); picks.forEach((b, j) => { b.setAttribute('aria-pressed', j === i); b.style.setProperty('--f', 0); });
      if (visible) { load(vids[i], vids[i].dataset.reel); vids[i].currentTime = 0; if (!STILL) play(vids[i]); }
    };
    const bar = { step() { const v = vids[now]; if (v.duration) picks[now].style.setProperty('--f', (v.currentTime / v.duration).toFixed(4)); } };
    picks.forEach((b, i) => b.addEventListener('click', () => { visible = true; pick(i); if (STILL) vids[i].controls = true; }));
    vids.forEach((v, i) => v.addEventListener('ended', () => pick((i + 1) % vids.length)));
    pick(0);
    whileSeen($('.reel', reel), () => { visible = true; if (STILL) return; load(vids[now], vids[now].dataset.reel); play(vids[now]); running.add(bar); wake(); }, () => { visible = false; vids[now].pause(); running.delete(bar); }, '0px');
  }

  // ---- the film
  const player = $('[data-player]');
  if (player) {
    const v = $('video', player), bar = $('.bar', player), track = $('.track', player), clock = $('output', player), marks = $$('.chapters button'), LONG = 88;
    const from = marks.map((b) => +b.dataset.at), parts = from.map((a, i) => { const el = document.createElement('i'); el.style.flex = (from[i + 1] ?? LONG) - a; track.append(el); return el; });
    const say = (s) => `${Math.floor(s / 60)}:${String(Math.floor(s % 60)).padStart(2, '0')}`;
    let quiet = 0;
    const stir = () => { player.classList.remove('quiet'); clearTimeout(quiet); quiet = setTimeout(() => { if (!v.paused) player.classList.add('quiet'); }, 2200); };
    const show = () => {
      const t = v.currentTime; clock.textContent = say(t); track.setAttribute('aria-valuenow', Math.round(t)); track.setAttribute('aria-valuetext', say(t));
      parts.forEach((el, i) => el.style.setProperty('--f', clamp((t - from[i]) / ((from[i + 1] ?? LONG) - from[i])).toFixed(4)));
      const i = from.findLastIndex((a) => t >= a - 0.05); marks.forEach((b, j) => (j === i && player.classList.contains('on') ? b.setAttribute('aria-current', 'true') : b.removeAttribute('aria-current')));
    };
    const watch = { step: show };
    const start = (t) => { player.classList.add('on'); bar.hidden = false; if (t !== undefined) seek(t); play(v); stir(); };
    const seek = (t) => { const set = () => { v.currentTime = clamp(t, 0, LONG - 0.05); show(); }; if (v.readyState) set(); else v.addEventListener('loadedmetadata', set, { once: true }); };
    const toggle = () => (v.paused ? start() : v.pause()), bPlay = $('[data-do=play]', bar), bMute = $('[data-do=mute]', bar), bFull = $('[data-do=full]', bar);
    $('.big', player).addEventListener('click', () => { start(); bPlay.focus({ preventScroll: true }); });
    v.addEventListener('click', toggle); bPlay.addEventListener('click', toggle);
    bMute.addEventListener('click', () => { v.muted = !v.muted; bMute.classList.toggle('alt', v.muted); bMute.setAttribute('aria-label', v.muted ? 'Unmute' : 'Mute'); });
    bFull.addEventListener('click', () => { if (document.fullscreenElement) document.exitFullscreen(); else if (player.requestFullscreen) player.requestFullscreen(); else if (v.webkitEnterFullscreen) v.webkitEnterFullscreen(); });
    for (const e of ['play', 'pause']) v.addEventListener(e, () => { bPlay.classList.toggle('alt', v.paused); bPlay.setAttribute('aria-label', v.paused ? 'Play' : 'Pause'); if (v.paused) { running.delete(watch); player.classList.remove('quiet'); show(); } else { running.add(watch); wake(); } });
    v.addEventListener('ended', () => { player.classList.remove('on'); bar.hidden = true; v.currentTime = 0; v.load(); if (document.fullscreenElement) document.exitFullscreen(); show(); });
    player.addEventListener('pointermove', stir); player.addEventListener('keydown', stir);
    const point = (e) => { const r = track.getBoundingClientRect(); seek(clamp((e.clientX - r.left) / r.width) * LONG); };
    track.addEventListener('pointerdown', (e) => { track.setPointerCapture(e.pointerId); point(e); });
    track.addEventListener('pointermove', (e) => { if (track.hasPointerCapture(e.pointerId)) point(e); });
    track.addEventListener('keydown', (e) => { const by = { ArrowRight: 5, ArrowLeft: -5 }[e.key]; if (by) { e.preventDefault(); seek(v.currentTime + by); } });
    player.addEventListener('keydown', (e) => { if (e.key === ' ' && e.target === track) { e.preventDefault(); toggle(); } if (e.key === 'f') bFull.click(); if (e.key === 'm') bMute.click(); });
    marks.forEach((b, i) => b.addEventListener('click', () => { start(from[i]); player.scrollIntoView({ block: 'center', behavior: STILL ? 'auto' : 'smooth' }); }));
    for (const a of $$('[data-film]')) a.addEventListener('click', (e) => { e.preventDefault(); player.scrollIntoView({ block: 'center', behavior: STILL ? 'auto' : 'smooth' }); start(0); });
    if (!STILL) whileSeen(player, () => {}, () => { if (!document.fullscreenElement) v.pause(); }, '0px');
    show();
  }
})();
