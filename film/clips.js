/* Short loops of the app at work: captures of the real one, with a pointer and
   a camera. Each begins and ends on the same picture. */
'use strict';
const clamp = (v, a = 0, b = 1) => Math.max(a, Math.min(b, v)), lerp = (a, b, p) => a + (b - a) * p;
const io = (p) => (p < 0.5 ? 8 * p ** 4 : 1 - (-2 * p + 2) ** 4 / 2), out = (p) => 1 - (1 - p) ** 4, soft = (p) => p * p * (3 - 2 * p);
const at = (t, a, b, e = io) => e(clamp((t - a) / (b - a)));
const W = 2620, H = 1700;

module.exports = function clips(images) {
  let ctx;
  const shot = (name, a = 1) => { if (a <= 0) return; ctx.globalAlpha = a; ctx.drawImage(images[name], 0, 0, W, H); ctx.globalAlpha = 1; };
  /** Follows [time, x, y] stops, in the app's own points. */
  function along(t, stops, take = 0.8) {
    let [, x, y] = stops[0];
    for (const [from, nx, ny] of stops.slice(1)) { const p = at(t, from, from + take); x = lerp(x, nx, p); y = lerp(y, ny, p); }
    return [x * 2 - 10, y * 2 - 10];
  }
  const press = (t, times) => Math.max(...times.map((c) => Math.min(at(t, c - 0.1, c, soft), 1 - at(t, c, c + 0.18, soft))), 0);
  function pointer([x, y], down) {
    ctx.save(); ctx.translate(x, y); const k = 3 * (1 - 0.15 * down); ctx.scale(k, k);
    ctx.beginPath(); [[0, 0], [0, 17], [4.1, 13.4], [6.9, 19.6], [9.7, 18.4], [7, 12.4], [12.4, 12.2]].forEach((p, i) => (i ? ctx.lineTo(...p) : ctx.moveTo(...p))); ctx.closePath();
    ctx.lineJoin = 'round'; ctx.strokeStyle = '#ffffff'; ctx.lineWidth = 2.6; ctx.stroke(); ctx.fillStyle = '#0d0c11'; ctx.fill(); ctx.restore();
  }
  /** Moves in on a point: in at a..b, back out at c..d. */
  function camera(t, x, y, zoom, a, b, c, d) {
    const p = at(t, a, b) * (1 - at(t, c, d)), z = lerp(1, zoom, p), px = clamp(x * 2 - 10, W / 2 / zoom, W - W / 2 / zoom), py = clamp(y * 2 - 10, H / 2 / zoom, H - H / 2 / zoom);
    const cx = lerp(W / 2, px, p), cy = lerp(H / 2, py, p);
    ctx.translate(W / 2, H / 2); ctx.scale(z, z); ctx.translate(-clamp(cx, W / 2 / z, W - W / 2 / z), -clamp(cy, H / 2 / z, H - H / 2 / z));
  }
  /** One picture swept over another by a slanted blue edge. */
  function sweep(from, to, p) {
    shot(from); if (p <= 0) return; if (p >= 1) return shot(to);
    const e = -60 + (W + 760) * p, slant = 620;
    const slice = (a, b) => { ctx.beginPath(); ctx.moveTo(a, 0); ctx.lineTo(b, 0); ctx.lineTo(b - slant, H); ctx.lineTo(a - slant, H); ctx.closePath(); };
    ctx.save(); slice(-W, e); ctx.clip(); shot(to); ctx.restore(); ctx.fillStyle = '#0088fe'; slice(e, e + 70); ctx.fill();
  }
  const all = {
    blocking: { length: 8, draw(t) {
      camera(t, 330, 230, 1.55, 0.3, 1.7, 2.5, 3.6);
      const p = at(t, 2.0, 2.9), q = at(t, 6.4, 7.3);
      if (q > 0) sweep('clean', 'ads', q); else sweep('ads', 'clean', p);
      pointer(along(t, [[0, 760, 640], [0.8, 212, 70], [3.4, 700, 560], [5.3, 212, 70], [7.0, 760, 640]]), press(t, [1.95, 6.35]));
    } },
    reader: { length: 9, draw(t) {
      camera(t, 330, 200, 1.4, 0.2, 1.3, 1.9, 2.9);
      const p = at(t, 1.6, 2.0, soft) * (1 - at(t, 7.6, 8.0, soft)), y = 900 * at(t, 2.9, 5.2) * (1 - at(t, 5.8, 7.2));
      if (p < 1) shot('clean');
      if (p > 0) {
        shot('reader', p); ctx.drawImage(images.clean, 0, 190, 522, 62, 0, 190, 522, 62); ctx.save(); ctx.globalAlpha = p; ctx.beginPath(); ctx.roundRect(522, 16, 2064, 1660, 24); ctx.clip();
        ctx.drawImage(images['reader-tall'], 522, 16 + y, 2064, 1660, 522, 16, 2064, 1660); ctx.restore();
      }
      pointer(along(t, [[0, 700, 520], [0.6, 240, 70], [2.3, 930, 560], [6.5, 240, 70], [8.0, 700, 520]]), press(t, [1.55, 7.55]));
    } },
    command: { length: 8, draw(t) {
      camera(t, 660, 330, 1.45, 0.5, 1.6, 3.3, 4.4);
      const open = at(t, 0.9, 1.1, soft), name = t < 1.9 ? 'bar0' : t < 2.35 ? 'bar1' : 'bar2';
      if (t < 3.2) { shot('tabs'); shot(name, open); if (name !== 'bar0' && open < 1) shot('bar0', 1); }
      else if (t < 6.6) { shot('tabs'); shot('fjord', at(t, 3.2, 3.32, soft)); }
      else { shot('fjord'); shot('tabs', at(t, 6.6, 6.75, soft)); }
      if (t > 4.4) { const a = Math.min(at(t, 4.4, 4.7, soft), 1 - at(t, 7.4, 7.9, soft)); ctx.globalAlpha = a; pointer(along(t, [[0, 700, 760], [5.4, 171, 35], [6.9, 420, 420]]), press(t, [6.5])); ctx.globalAlpha = 1; }
    } },
    spaces: { length: 10, draw(t) {
      camera(t, 330, 260, 1.7, 0.2, 1.3, 3.9, 4.9);
      // The switcher's own movement: the page and the tabs, which come in from the side that was gone to.
      const list = [16, 332, 500, 1250], go = (from, to, when, way) => {
        const p = at(t, when, when + 0.24, out), [x, y, w, h] = list;
        shot(to, at(t, when, when + 0.06, soft));
        if (p <= 0 || p >= 1) return;
        ctx.fillStyle = to === 'private' ? '#2a2440' : '#ebebeb'; ctx.fillRect(x, y, w, h); ctx.save(); ctx.beginPath(); ctx.rect(0, y, 522, h); ctx.clip();
        ctx.globalAlpha = p; ctx.drawImage(images[to], x, y, w, h, x + way * 72 * (1 - p), y, w, h); ctx.restore();
      };
      shot('personal'); go('personal', 'spaces', 1.7, 1);
      if (t > 3.4) go('spaces', 'private', 3.4, 1);
      if (t > 7.0) go('private', 'personal-back', 7.0, -1);
      shot('personal', at(t, 9.2, 9.7, soft));
      pointer(along(t, [[0, 700, 520], [0.7, 124, 112], [2.4, 183, 112], [4.2, 700, 600], [6.1, 60, 112], [8.0, 700, 520]]), press(t, [1.65, 3.35, 6.95]));
    } },
  };
  return { W, H, all, draw(name, context, t, scale) { ctx = context; ctx.setTransform(scale, 0, 0, scale, 0, 0); ctx.globalAlpha = 1; ctx.imageSmoothingQuality = 'high'; all[name].draw(t); } };
};
