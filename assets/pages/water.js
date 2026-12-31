'use strict';
/* How things flow in Volant's own pages: as in its window (core/src/water.rs has
   the whole story). A drop goes along behind what's chosen, or pointed at; a menu
   is a pond that pours out of what was pressed. Drawn as SVG paths, frame by frame
   and only while something moves. */

(() => {
/* The Mac's own look: Apple's springs, and corners as round as glass.rs has them. */
const apple = () => document.documentElement.classList.contains('glass');
const rounder = (r) => (!apple() ? r : r < 10 ? 99 : r * 1.4);
const still = () => document.documentElement.classList.contains('still') || matchMedia('(prefers-reduced-motion: reduce)').matches;

/* Something on a spring; `w` is how hard it pulls and `z` how soon it's quiet. */
const spring = (at) => ({ at, to: at, v: 0 });
function pull(s, dt, w, z) {
  const off = s.at - s.to, d = w * Math.sqrt(Math.max(1 - z * z, 1e-6)), k = (s.v + z * w * off) / d;
  const e = Math.exp(-z * w * dt), sin = Math.sin(d * dt), cos = Math.cos(d * dt), at = e * (off * cos + k * sin);
  s.v = e * d * (k * cos - off * sin) - z * w * at;
  s.at = s.to + at;
}
const quiet = (s, near) => Math.abs(s.at - s.to) < near && Math.abs(s.v) < near * 30;
const ROUND = 0.5523;
const n1 = (n) => Math.round(n * 100) / 100;
const curves = (p) => `M${p[0].map(n1)}` + Array.from({ length: 8 }, (_, i) => `C${p.slice(1 + i * 3, 4 + i * 3).map((q) => q.map(n1).join(' ')).join(' ')}`).join('') + 'Z';

class Drop {
  /* Its middle, across and down, and its size. */
  e = [0, 0, 0, 0].map(spring);
  tail = [0, 0].map(spring);
  seen = spring(0);
  stays = 0;
  /* `light`: it goes along with the pointer, and stays a little when that's on nothing. */
  constructor(light = false) { this.light = light; }
  static body = ([x, y, w, h]) => [x + w / 2, y + h / 2, w, h];
  put(to) { this.e = Drop.body(to).map(spring); this.tail = Drop.body(to).slice(0, 2).map(spring); this.seen = spring(1); this.stays = 0; }
  flow(to) {
    if (!this.seen.to && this.seen.at < 0.05) { this.put(to); this.seen.at = 0; return; }
    /* (On a Mac what's pointed at is lit at once: no light goes there.) */
    if (this.light && apple()) { this.put(to); return; }
    this.seen.to = 1; this.stays = 0;
    Drop.body(to).forEach((n, i) => { this.e[i].to = n; if (i < 2) this.tail[i].to = n; });
  }
  dry() { if (this.light && this.seen.to) this.stays = 0.09; this.seen.to = 0; }
  settle() { this.stays = 0; for (const s of [...this.e, ...this.tail, this.seen]) Object.assign(s, spring(s.to)); }
  step(dt) {
    const [all, after] = apple() ? (this.light ? [31, 29] : [22, 18.5]) : this.light ? [40, 26] : [30, 19];
    for (const s of this.e) pull(s, dt, all, 0.999);
    for (const s of this.tail) pull(s, dt, after, 0.999);
    this.stays -= dt;
    if (this.stays <= 0) pull(this.seen, dt, 26, 0.999);
    const done = this.stays <= 0 && [...this.e, ...this.tail].every((s) => quiet(s, 0.12)) && quiet(this.seen, 0.01);
    if (done) this.settle();
    return !done;
  }
  /* All of it goes together, drawn out by a tail that comes after. It never has a waist, and never goes too far. */
  path(r) {
    const [cx, cy, w0, h0] = this.e.map((s) => s.at), most = [w0, h0].map((n) => Math.min(Math.max(n, 1) * 0.5, 24));
    const more = most.map((m, i) => Math.max(-m, Math.min(m, this.tail[i].at - this.e[i].at))), [sx, sy] = more.map((n, i) => Math.abs(n) / most[i]);
    const thin = (n, on) => (n > on ? 0 : Math.min(n * 0.12, 5));
    const w = Math.max(w0 + Math.abs(more[0]) - thin(w0, h0) * sy, 1), h = Math.max(h0 + Math.abs(more[1]) - thin(h0, w0) * sx, 1), upright = sy > sx;
    const [on, across, long, high, tail] = upright ? [cy, cx, h, w, more[1]] : [cx, cy, w, h, more[0]], mid = on + tail / 2, x0 = mid - long / 2, x1 = mid + long / 2;
    const s = Math.abs(sx - sy), front = high / 2, back = front - (long < high ? 0 : Math.min(high * 0.09, 3) * s), [a, c] = tail < 0 ? [back, front] : [front, back];
    const round = (n) => Math.max(0, Math.min(r * (1 + 0.7 * s), n, long / 2));
    const ra = round(a), rb = round(c), i = x0 + ra, j = x1 - rb, k = 1 - ROUND, d = (j - i) / 3, m = (a - c) / 3;
    const p = [[i, -a], [i + d, -a + m], [j - d, -c - m], [j, -c], [j + rb * ROUND, -c], [x1, -c + rb * k], [x1, -c + rb],
      [x1, -c + rb], [x1, c - rb], [x1, c - rb], [x1, c - rb * k], [j + rb * ROUND, c], [j, c],
      [j - d, c + m], [i + d, a - m], [i, a], [i - ra * ROUND, a], [x0, a - ra * k], [x0, a - ra],
      [x0, a - ra], [x0, -a + ra], [x0, -a + ra], [x0, -a + ra * k], [i - ra * ROUND, -a], [i, -a]].map(([x, y]) => [x, y + across]);
    return curves(upright ? p.map(([x, y]) => [y, x]) : p);
  }
}

/* The most an edge of a pond goes over. */
const BANK = 14;
class Pond {
  e = [0, 0, 0, 0].map(spring);
  put([x, y, w, h]) { this.e = [x, x + w, y, y + h].map(spring); }
  flow([x, y, w, h]) { [x, x + w, y, y + h].forEach((to, i) => { this.e[i].to = to; }); }
  settle() { this.e = this.e.map((s) => spring(s.to)); }
  step(dt) {
    this.e.forEach((s, i) => (apple() ? pull(s, dt, i < 2 ? 20 : 17, 0.85) : i < 2 ? pull(s, dt, 25, 0.78) : pull(s, dt, 21, 0.7)));
    const done = this.e.every((s) => quiet(s, 0.12));
    if (done) this.settle();
    return !done;
  }
  get at() { return this.e.map((s) => s.at); }
  path(r) {
    const [l, rt, t, b] = this.at, w = Math.max(rt - l, 1), h = Math.max(b - t, 1);
    const [bl, br, bt, bb] = this.e.map((s, i) => {
      if (apple()) return 0;
      const out = i % 2 ? 1 : -1, long = i < 2 ? h : w, most = Math.min(0.16 * long, 0.2 * Math.max(long - 2 * r, 0)), past = Math.max((s.at - s.to) * out, 0);
      const ahead = Math.min(Math.max(-9, Math.min(9, s.v * 0.011)) * out, Math.max(BANK - 2 - past, 0));
      return Math.max(-most, Math.min(most, ahead)) * out * 4 / 3;
    });
    r = Math.min(r, w / 2, h / 2);
    const sx = Math.max((w - r * 2) * 0.3, 0.1), sy = Math.max((h - r * 2) * 0.3, 0.1);
    const lean = (s, bow) => { const long = Math.hypot(s, bow); return [r * ROUND * s / long, r * ROUND * bow / long]; };
    const [tx, ty] = lean(sx, bt), [bx, by] = lean(sx, bb), [lx, ly] = lean(sy, bl), [rx, ry] = lean(sy, br);
    return curves([[l + r, t], [l + r + sx, t + bt], [rt - r - sx, t + bt], [rt - r, t], [rt - r + tx, t - ty], [rt - ry, t + r - rx], [rt, t + r],
      [rt + br, t + r + sy], [rt + br, b - r - sy], [rt, b - r], [rt - ry, b - r + rx], [rt - r + bx, b - by], [rt - r, b],
      [rt - r - sx, b + bb], [l + r + sx, b + bb], [l + r, b], [l + r - bx, b - by], [l - ly, b - r + lx], [l, b - r],
      [l + bl, b - r - sy], [l + bl, t + r + sy], [l, t + r], [l - ly, t + r - lx], [l + r - tx, t - ty], [l + r, t]]);
  }
}

/* What moves now; there are no frames when nothing does. */
const moving = new Set();
let lastFrame = 0;
function frame(now) {
  const dt = Math.min(0.05, Math.max(0, (now - lastFrame) / 1000));
  lastFrame = now;
  for (const m of moving) if (!m(dt)) moving.delete(m);
  if (moving.size) requestAnimationFrame(frame);
}
function move(m) {
  if (!moving.size) { lastFrame = performance.now(); requestAnimationFrame(frame); }
  moving.add(m);
}
const sheetOf = (cls) => {
  const s = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
  s.setAttribute('class', cls); s.setAttribute('aria-hidden', 'true');
  return s;
};
let masks = 0;
const svgEl = (name, box) => { const e = document.createElementNS('http://www.w3.org/2000/svg', name); box.append(e); return e; };
const pathIn = (s, cls) => { const p = svgEl('path', s); p.setAttribute('class', cls); return p; };

/* Puts `box` over water: a drop's behind the one of its things that's `on`, and what
   matches `over` is lit a little when it's pointed at: that light goes along with the
   pointer, under the drop where they meet. */
function water(box, { round = 7, over = ':scope > button', on = ':scope > .on' } = {}) {
  if (box.pool) return box.pool;
  box.classList.add('wet');
  const s = sheetOf('water'), hover = pathIn(s, 'hover'), plate = pathIn(s, 'plate'), drops = [[new Drop(), plate], [new Drop(true), hover]];
  /* (Where the drop is the light isn't: what's half clear would be darker there.) */
  const mask = svgEl('mask', s), all = svgEl('rect', mask), hole = svgEl('path', mask);
  mask.id = 'where' + ++masks;
  for (const [k, v] of Object.entries({ x: -9999, y: -9999, width: 99999, height: 99999, fill: '#fff' })) all.setAttribute(k, v);
  let near = null;
  const place = (x) => {
    if (!x || !x.isConnected || !x.offsetWidth) return null;
    let l = 0, t = 0;
    for (let e = x; e && e !== box; e = e.offsetParent) { l += e.offsetLeft; t += e.offsetTop; }
    return [l, t, x.offsetWidth, x.offsetHeight];
  };
  const show = () => drops.forEach(([d, p]) => { p.setAttribute('d', d.seen.at > 0.01 ? d.path(rounder(round)) : ''); p.style.opacity = Math.max(0, Math.min(1, d.seen.at)); if (p === plate) { const there = d.seen.at > 0.5; hole.setAttribute('d', there ? d.path(rounder(round)) : ''); if (there) hover.setAttribute('mask', `url(#${mask.id})`); else hover.removeAttribute('mask'); } });
  const flow = (dt) => {
    let more = false;
    for (const [d] of drops) more = d.step(dt) || more;
    show();
    return more;
  };
  const stir = () => {
    if (!s.isConnected) box.prepend(s);
    const chosen = $(on, box);
    [chosen, near].map(place).forEach((to, i) => { if (to) drops[i][0].flow(to); else drops[i][0].dry(); });
    if (still()) { drops.forEach(([d]) => d.settle()); show(); } else move(flow);
  };
  if (over) {
    box.addEventListener('pointerover', (e) => { const x = e.target.closest?.('button,.item,[role]'); const n = x && x.matches(over) || $$(over, box).includes(x) ? x : null; if (n !== near) { near = n; stir(); } });
    box.addEventListener('pointerleave', () => { near = null; stir(); });
  }
  new MutationObserver((all) => { if (all.some((m) => m.target !== s && !s.contains(m.target))) stir(); }).observe(box, { childList: true, subtree: true, attributes: true, attributeFilter: ['class', 'hidden'] });
  new ResizeObserver(() => { const to = place($(on, box)); if (to) { drops[0][0].put(to); show(); } }).observe(box);
  stir();
  drops.forEach(([d]) => d.settle());
  show();
  return (box.pool = { stir, mark: (x) => { near = x; stir(); } });
}

/* Has `box` pour out of its edge: `x` along it, `w` wide, at its foot if it's `up`.
   What's in it is in one element, `inner`; it flows to that one's size when it changes. */
function pour(box, inner, { x = 0, w = 60, up = false, round = 15 } = {}) {
  $(':scope > .paper', box)?.remove();
  const s = sheetOf('paper' + (up ? ' up' : '')), p = pathIn(s, ''), pond = new Pond();
  box.prepend(s);
  const size = () => { const h = inner.offsetHeight; return [0, up ? -h : 0, inner.offsetWidth, h]; };
  const show = (done) => {
    const corner = rounder(round);
    p.setAttribute('d', pond.path(corner));
    const [l, r, t, b] = pond.at, [, y, wide, high] = size();
    inner.style.clipPath = done ? '' : `inset(${n1(t - y)}px ${n1(wide - r)}px ${n1(y + high - b)}px ${n1(l)}px round ${corner}px)`;
  };
  const flow = (dt) => { const more = pond.step(dt); show(!more); return more; };
  const to = size(), from = Math.max(0, Math.min(x, to[2] - w));
  pond.put([from, up ? -12 : 0, Math.min(w, to[2]), 12]);
  const go = () => { pond.flow(size()); if (still()) { pond.settle(); show(true); } else { show(false); move(flow); } };
  go();
  new ResizeObserver(go).observe(inner);
}

/* ---------- pictures */
const ICONS = {
  lock: 'M4 7.5h8a1 1 0 0 1 1 1v4a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1v-4a1 1 0 0 1 1-1ZM5.3 7.5V5.2a2.7 2.7 0 0 1 5.4 0v2.3',
  open: 'M4 7.5h8a1 1 0 0 1 1 1v4a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1v-4a1 1 0 0 1 1-1ZM5.3 7.5V5.2a2.7 2.7 0 0 1 5.2-1',
  plus: 'M8 3v10M3 8h10', minus: 'M3 8h10', close: 'M4 4l8 8M12 4l-8 8', back: 'M10 3L5 8l5 5', next: 'M6 3l5 5-5 5', down: 'M4 6l4 4 4-4',
  more: 'M3.5 8h.01M8 8h.01M12.5 8h.01', check: 'M3 8.5l3.2 3.2L13 5', refresh: 'M13 8a5 5 0 1 1-1.6-3.7M13 2.6v2.9h-2.9',
  star: 'M8 2l1.8 3.8 4.2.5-3.1 2.9.8 4.1L8 11.3l-3.7 2 .8-4.1L2 6.3l4.2-.5z', trash: 'M3 4.5h10M6.2 4.5V3h3.6v1.5M4.2 4.5l.6 8.5h6.4l.6-8.5',
  archive: 'M2.5 3h11v3h-11zM3.5 6v7h9V6M6.5 8.7h3', mail: 'M3 4h10a1 1 0 0 1 1 1v6a1 1 0 0 1-1 1H3a1 1 0 0 1-1-1V5a1 1 0 0 1 1-1ZM2.3 5L8 9l5.7-4',
  unread: 'M8 4H3a1 1 0 0 0-1 1v6a1 1 0 0 0 1 1h10a1 1 0 0 0 1-1V8M2.3 5L8 9l2.5-1.8M12.8 3.6h.01', clip: 'M12.5 7.5l-4.7 4.7a2.7 2.7 0 0 1-3.9-3.9l5.2-5.1a1.8 1.8 0 0 1 2.6 2.6L6.6 10.8a.9.9 0 0 1-1.3-1.3L9.6 5.3',
  pin: 'M6 2.5h4l-.5 4 2 2.5h-7l2-2.5zM8 9v4.5', copy: 'M6 6h7v7H6zM10 6V3H3v7h3', undo: 'M5.5 3L2.5 6l3 3M2.5 6H10a3.5 3.5 0 0 1 0 7H6', redo: 'M10.5 3l3 3-3 3M13.5 6H6a3.5 3.5 0 0 0 0 7h4',
  text: 'M3 4V3h10v1M8 3v10M6.2 13h3.6', pen: 'M2.5 13.5L3.4 10L11.2 2.2A1.4 1.4 0 0 1 13.8 4.8L6 12.6ZM9.8 3.6L12.4 6.2', marker: 'M5.5 9.5L11 2.5L14 5L8 11.2ZM5.5 9.5L4 12L5.6 13L8 11.2M2.5 14H8',
  eraser: 'M6 13.5L2.6 10.1A1 1 0 0 1 2.6 8.7L8.7 2.6A1 1 0 0 1 10.1 2.6L13.4 5.9A1 1 0 0 1 13.4 7.3L7.2 13.5ZM5.6 5.7L10.3 10.4M6 13.5H13.5',
  photo: 'M3 3h10a1 1 0 0 1 1 1v8a1 1 0 0 1-1 1H3a1 1 0 0 1-1-1V4a1 1 0 0 1 1-1ZM2.3 11.5L6 8l2.5 2.4L10.5 8.6l3.2 3M10.6 5.8h.01', video: 'M3 4h7v8H3zM10 7l4-2v6l-4-2', audio: 'M6 12V4l7-1.5v8M6 12a1.7 1.7 0 1 1-3.4 0A1.7 1.7 0 0 1 6 12ZM13 10.5a1.7 1.7 0 1 1-3.4 0 1.7 1.7 0 0 1 3.4 0Z',
  file: 'M4 2h5l3 3v9H4zM9 2v3h3', text2: 'M4 2h5l3 3v9H4zM9 2v3h3M6 8h4M6 10.5h4', sort: 'M3 4h10M3 8h7M3 12h4', play: 'M5 3l8 5-8 5z', pause: 'M5.5 3.5v9M10.5 3.5v9',
  person: 'M8 8a2.7 2.7 0 1 0 0-5.4A2.7 2.7 0 0 0 8 8ZM3 13.4a5 5 0 0 1 10 0', people: 'M6 8a2.4 2.4 0 1 0 0-4.8A2.4 2.4 0 0 0 6 8ZM1.8 13a4.3 4.3 0 0 1 8.4 0M10.4 3.4a2.4 2.4 0 0 1 0 4.4M12 9.4a4.3 4.3 0 0 1 2.2 3.4',
  tray: 'M2.5 9l1.8-5.5h7.4L13.5 9v3.5h-11zM2.5 9H6l.8 1.6h2.4L10 9h3.5', send: 'M13.5 2.5L2.5 7l4.3 2.2L9 13.5zM13.5 2.5L6.8 9.2', junk: 'M8 2.5l5.5 5.5L8 13.5 2.5 8zM8 5.6v3M8 10.6h.01',
  save: 'M8 2.5v7M5 6.8L8 9.8l3-3M3 13h10', name: 'M3 12.5L6.3 4h.6l3.3 8.5M4.2 9.6h4.8M11.5 8.2c2.5-1.2 2.5 4.3 0 4.3-2.4 0-2-2.6.9-2.4', big: 'M3 3h6v6H3zM11.5 11.5h1.5v1.5h-1.5zM11 5h2M5 11v2', full: 'M9.5 3H13v3.5M13 3L9 7M6.5 13H3V9.5M3 13l4-4',
  brush: 'M13.4 2.6L7.4 8.8M5.3 9.2a2 2 0 0 1 1.9 2.1c0 1.6-1.6 2.4-4.7 2.2 1-.6.8-1.3.9-2.2a2 2 0 0 1 1.9-2.1Z', sliders: 'M2.5 5h6M12.5 5h1M2.5 11h1M7.5 11h6M10.5 3.2v3.6M5.5 9.2v3.6',
  layers: 'M3.5 2.5h6a1 1 0 0 1 1 1v6a1 1 0 0 1-1 1h-6a1 1 0 0 1-1-1v-6a1 1 0 0 1 1-1ZM13.5 6v6.5a1 1 0 0 1-1 1H6', shield: 'M8 2l5 1.8v4c0 3-2 5-5 6.2-3-1.2-5-3.2-5-6.2v-4z',
  bolt: 'M9 2L3.5 9H8l-1 5 5.5-7H8z', info: 'M8 13.5a5.5 5.5 0 1 0 0-11 5.5 5.5 0 0 0 0 11ZM8 7.5v3.3M8 5.2h.01', note: 'M7 3H4a1 1 0 0 0-1 1v8a1 1 0 0 0 1 1h8a1 1 0 0 0 1-1V9M12.8 3.2a1.1 1.1 0 0 0-1.6 0L6.8 7.6 6.3 9.7l2.1-.5 4.4-4.4a1.1 1.1 0 0 0 0-1.6Z',
  vault: 'M4 7.5h8a1 1 0 0 1 1 1v4a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1v-4a1 1 0 0 1 1-1ZM5.3 7.5V5.2a2.7 2.7 0 0 1 5.4 0v2.3M8 9.8v1.4',
  clock: 'M8 13.5a5.5 5.5 0 1 0 0-11 5.5 5.5 0 0 0 0 11ZM8 5v3.2l2.2 1.3',
};
const svg = (n) => `<svg viewBox="0 0 16 16" aria-hidden="true"><path d="${ICONS[n]}"/></svg>`;
const icon = (n, cls = '') => `<span class="i ${cls}">${svg(n)}</span>`;
const el = (html) => { const t = document.createElement('template'); t.innerHTML = html.trim(); return t.content.firstElementChild; };

/* ---------- menus */
/* A menu out of what was pressed. Each thing in it is { words, act, icon, tick, note, danger },
   { row: [such things] } for those used most, beside each other, or null for a gap. */
let shutMenu = null;
function menu(at, items, { title = '', sub = '' } = {}) {
  const again = shutMenu && shutMenu.at === at;
  shutMenu?.();
  if (again) return;
  items = items.filter((i, n) => i || (n > 0 && items[n - 1]));
  const m = el('<div class="menu" role="menu"><div class="inner"></div></div>'), inner = $('.inner', m);
  const thing = (i, cls) => {
    const b = el(`<button role="menuitem${i.tick === undefined ? '' : 'radio'}" class="${cls}${i.danger ? ' danger' : ''}${i.tick ? ' chosen' : ''}"${i.tick === undefined ? '' : ` aria-checked="${!!i.tick}"`}>
      ${i.icon ? icon(i.icon) : ''}<span class="w">${esc(i.words)}</span>${i.note ? `<span class="note">${esc(i.note)}</span>` : ''}${i.tick !== undefined && cls === 'l' ? `<span class="i tick">${i.tick ? svg('check') : ''}</span>` : ''}</button>`);
    b.onclick = () => { shut(); i.act(); };
    return b;
  };
  if (title) inner.append(el(`<div class="whom"><b>${esc(title)}</b>${sub ? `<small>${esc(sub)}</small>` : ''}</div>`));
  for (const i of items) {
    if (!i) inner.append(el('<hr>'));
    else if (i.row) { const r = el('<div class="tiles"></div>'); i.row.forEach((x) => r.append(thing(x, 't'))); inner.append(r); }
    else inner.append(thing(i, 'l'));
  }
  [...inner.children].forEach((x, n) => x.style.setProperty('--n', Math.min(n, 12)));
  document.body.append(m);
  const r = at.getBoundingClientRect(), w = m.offsetWidth, h = m.offsetHeight;
  const left = Math.max(8, Math.min(r.left, innerWidth - w - 8)), up = r.bottom + h + 12 > innerHeight && r.top - h > 8;
  m.style.left = left + 'px';
  m.style.top = (up ? r.top - h - 6 : Math.max(8, Math.min(r.bottom + 6, innerHeight - h - 8))) + 'px';
  m.classList.toggle('up', up);
  const pool = water(inner, { round: 9, over: 'button', on: '.none' });
  pour(m, inner, { x: r.left - left, w: Math.min(r.width, 150), up });
  const outside = (e) => { if (!m.contains(e.target) && !at.contains(e.target)) shut(); };
  function shut() {
    if (shutMenu !== shut) return;
    shutMenu = null;
    removeEventListener('pointerdown', outside, true);
    removeEventListener('blur', shut);
    // It isn't one any more, only the last of it.
    m.className = 'leaving';
    setTimeout(() => m.remove(), still() ? 0 : 110);
  }
  shut.at = at;
  shutMenu = shut;
  addEventListener('pointerdown', outside, true);
  addEventListener('blur', shut);
  const all = $$('button', m), go = (n) => { const b = all[(n + all.length) % all.length]; b.focus({ focusVisible: false }); pool.mark(b); };
  m.onkeydown = (e) => {
    const n = all.indexOf(document.activeElement), beside = (d) => n >= 0 && all[n].className.startsWith('t') && all[n + d]?.className.startsWith('t');
    if (e.key === 'ArrowDown') { let to = n + 1; while (n >= 0 && all[n].className.startsWith('t') && all[to]?.className.startsWith('t')) to++; go(to); }
    else if (e.key === 'ArrowUp') go(n < 0 ? -1 : n - 1);
    else if (e.key === 'ArrowRight' && beside(1)) go(n + 1);
    else if (e.key === 'ArrowLeft' && beside(-1)) go(n - 1);
    else if (e.key === 'Home') go(0);
    else if (e.key === 'End') go(-1);
    else if (e.key === 'Escape' || e.key === 'Tab') { shut(); at.focus({ focusVisible: false }); }
    else if (e.key.length === 1 && e.key !== ' ') { const from = n + 1, hit = all.map((_, i) => (from + i) % all.length).find((i) => $('.w', all[i]).textContent.toLowerCase().startsWith(e.key.toLowerCase())); if (hit !== undefined) go(hit); }
    else return;
    e.preventDefault(); e.stopPropagation();
  };
  m.tabIndex = -1;
  m.focus({ focusVisible: false });
}

/* ---------- choosing */
/* A list to choose from gets a menu like all the others. The page goes on using the
   <select>: it's still there, and says so when it changes. */
function pickers(root = document) {
  $$('.select > select', root).forEach((s) => {
    if (s.hidden) return;
    const b = el('<button type="button" class="btn picker"><span></span></button>');
    const says = () => { $('span', b).textContent = s.selectedOptions[0]?.textContent || ''; };
    b.append(el(icon('down', 's')));
    b.onclick = () => menu(b, [...s.options].map((o) => ({ words: o.textContent, tick: o.selected, act: () => { if (!o.selected) { s.value = o.value; s.dispatchEvent(new Event('change', { bubbles: true })); } } })));
    s.addEventListener('change', says);
    s.hidden = true;
    s.parentNode.classList.add('own');
    s.after(b);
    says();
  });
}

/* A page of several parts: what's chosen in `bar` slides in, from the side it's on (or
   from above or below, where they're one under another).
   `volant://…#part` opens one of them. */
function panes(bar, parts) {
  const all = $$('button', bar);
  const upright = () => getComputedStyle(bar).flexDirection === 'column';
  const go = (b, slide = true) => {
    const was = all.findIndex((x) => x.classList.contains('on')), n = all.indexOf(b);
    all.forEach((x) => { x.classList.toggle('on', x === b); x.setAttribute('aria-selected', x === b); });
    parts.forEach((p) => {
      p.classList.toggle('on', (p.dataset.part || p.id) === b.dataset.pane);
      const from = slide && was >= 0 && was !== n ? (n > was ? 1 : -1) : 0;
      p.style.setProperty('--from', upright() ? '0px' : from * 46 + 'px');
      p.style.setProperty('--down', upright() ? from * 22 + 'px' : '0px');
    });
    b.scrollIntoView({ block: 'nearest', inline: 'nearest' });
  };
  bar.setAttribute('role', 'tablist');
  all.forEach((b, i) => {
    b.setAttribute('role', 'tab');
    b.onclick = () => go(b);
    b.onkeydown = (e) => { const to = all[i + (['ArrowRight', 'ArrowDown'].includes(e.key) ? 1 : ['ArrowLeft', 'ArrowUp'].includes(e.key) ? -1 : 0)]; if (to && to !== b) { e.preventDefault(); to.focus(); go(to); } };
  });
  const asked = () => { const b = all.find((x) => '#' + x.dataset.pane === location.hash); if (b) go(b); };
  go(all.find((b) => '#' + b.dataset.pane === location.hash) || all[0], false);
  addEventListener('hashchange', asked);
  return go;
}

/* ---------- questions */
/* A question. `fields`: [placeholder, type, value]. `look(values)` says what's to be
   said under them, and whether it's fine: [words, fine]. */
function ask({ title, text = '', fields = [], ok = 'OK', danger = false, look, done }) {
  const v = el(`<div class="veil"><form class="ask" role="dialog" aria-label="${esc(title)}"><h2>${esc(title)}</h2>${text ? `<p>${esc(text)}</p>` : ''}
    ${fields.map((f) => `<input class="field" type="${f[1] || 'text'}" placeholder="${esc(f[0])}" value="${esc(f[2] || '')}" autocomplete="off" spellcheck="false">`).join('')}
    ${look ? '<div class="note"></div>' : ''}
    <div class="ends"><button type="button" class="btn no">Cancel</button><button class="btn ${danger ? 'danger' : 'primary'}">${esc(ok)}</button></div></form></div>`);
  const form = $('form', v), inputs = $$('input', v), values = () => inputs.map((i) => i.value);
  const from = document.activeElement;
  const shut = () => { v.remove(); from && from.focus && from.focus({ focusVisible: false }); };
  const check = () => {
    if (!look) return;
    const [says, fine] = look(values());
    $('.note', v).textContent = says;
    $('.btn:not(.no)', v).disabled = !fine;
  };
  form.oninput = check;
  form.onsubmit = (e) => { e.preventDefault(); const t = values(); shut(); done(...t); };
  $('.no', v).onclick = shut;
  v.onpointerdown = (e) => { if (e.target === v) shut(); };
  v.onkeydown = (e) => { e.stopPropagation(); if (e.key === 'Escape') { e.preventDefault(); shut(); } };
  document.body.append(v);
  check();
  (inputs[0] || $('.btn:not(.no)', v)).focus({ focusVisible: false });
  // (A name without its ending.)
  if (fields[0]?.[2]) inputs[0].setSelectionRange(0, fields[0][2].lastIndexOf('.') > 0 ? fields[0][2].lastIndexOf('.') : fields[0][2].length);
}

Object.assign(window, { still, water, pour, ICONS, svg, icon, el, menu, pickers, panes, ask });

/* ---------- all of it, once the page has set itself up */
document.addEventListener('DOMContentLoaded', () => {
  $$('.seg, .hold, .tabs').forEach((b) => water(b, { round: b.classList.contains('tabs') ? 8 : 7 }));
  pickers();
});
/* A switch's knob goes over as a drop does. */
document.addEventListener('change', (e) => {
  const s = e.target.closest?.('.switch');
  if (!s) return;
  const again = s.classList.contains('flip');
  s.classList.toggle('flip', !again);
  s.classList.toggle('flop', again);
});
})();
