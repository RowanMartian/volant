/* Draws the film's frames.
     node render.js sheet OUT.png t1 t2 …           a contact sheet, to look at
     node render.js clip NAME OUT.png t1 t2 …       the same, of one of clips.js
     node render.js clipraw NAME WIDTH FPS          raw frames of all of it
     node render.js raw FROM TO WIDTH FPS [BLUR]     raw RGBA frames FROM..TO (frame numbers) on stdout
   Needs @napi-rs/canvas; NODE_PATH says where it is. */
'use strict';
const fs = require('fs');
const { createCanvas, loadImage, GlobalFonts, Path2D } = require('@napi-rs/canvas');
for (const f of fs.readdirSync(__dirname + '/fonts').filter((f) => f.endsWith('.ttf'))) GlobalFonts.registerFromPath(`${__dirname}/fonts/${f}`, 'Mona ' + f.slice(0, -4));

(async () => {
  const images = {};
  for (const f of fs.readdirSync(__dirname + '/shots')) images[f.slice(0, -5)] = await loadImage(`${__dirname}/shots/${f}`);
  const film = require('./film.js')(images, Path2D);
  const [mode, ...args] = process.argv.slice(2);
  if (mode === 'sheet') {
    const [out, ...times] = args, w = +(process.env.W || 640), h = (w * 9) / 16, cols = +(process.env.COLS || 3);
    const sheet = createCanvas(cols * (w + 6), Math.ceil(times.length / cols) * (h + 6)), sx = sheet.getContext('2d'), c = createCanvas(w, h), x = c.getContext('2d');
    times.forEach((t, i) => { film.draw(x, +t, w / film.W); sx.drawImage(c, (i % cols) * (w + 6), Math.floor(i / cols) * (h + 6)); });
    fs.writeFileSync(out, sheet.toBuffer('image/png'));
    return;
  }
  if (mode === 'clip' || mode === 'clipraw') {
    const clips = require('./clips.js')(images), name = args[0], w = mode === 'clip' ? 640 : +args[1], h = Math.round((w * clips.H) / clips.W / 2) * 2, c = createCanvas(w, h), x = c.getContext('2d', { willReadFrequently: true });
    if (mode === 'clip') {
      const times = args.slice(2), sheet = createCanvas(4 * (w + 6), Math.ceil(times.length / 4) * (h + 6)), sx = sheet.getContext('2d');
      times.forEach((t, i) => { clips.draw(name, x, +t, Math.max(w / clips.W, h / clips.H)); sx.drawImage(c, (i % 4) * (w + 6), Math.floor(i / 4) * (h + 6)); });
      return fs.writeFileSync(args[1], sheet.toBuffer('image/png'));
    }
    for (let n = 0; n < clips.all[name].length * +args[2]; n++) { clips.draw(name, x, n / +args[2], Math.max(w / clips.W, h / clips.H)); if (!process.stdout.write(Buffer.from(c.data()))) await new Promise((r) => process.stdout.once('drain', r)); }
    return;
  }
  const [from, to, w, fps, most = 99] = args.map(Number), h = (w * 9) / 16, c = createCanvas(w, h), x = c.getContext('2d', { willReadFrequently: true });
  const sum = new Uint16Array(w * h * 4), one = Buffer.alloc(w * h * 4);
  for (let n = from; n < to; n++) {
    const t = n / fps, k = Math.min(most, film.blur(t));
    if (k <= 1) { film.draw(x, t, w / film.W); one.set(c.data()); }
    else {
      sum.fill(0);
      // The shutter is open for half a frame.
      for (let i = 0; i < k; i++) { film.draw(x, t + (i / k) * (0.5 / fps), w / film.W); const d = c.data(); for (let j = 0; j < sum.length; j++) sum[j] += d[j]; }
      for (let j = 0; j < sum.length; j++) one[j] = (sum[j] / k + 0.5) | 0;
    }
    if (!process.stdout.write(one)) await new Promise((r) => process.stdout.once('drain', r));
  }
})();
