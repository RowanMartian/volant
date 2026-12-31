'use strict';
/* Shared by Volant's own pages. Talks to the browser through a message handler
   that only pages on volant:// can use. */
/* The Volant mark (a V with a jet flying off it) and the wordmark, traced from
   the brand artwork. In the mark the V itself is centred; the jet runs right. */
const MARK_D = 'M246.7 399.7C246.3 399.2 243.7 394.8 241.1 389.8C236.3 381.1 226.1 362.6 209.6 332.6C207.5 328.8 203.9 322.2 201.5 317.9L197.2 310.1L203.4 304.2C222.2 285.9 247.1 269.2 278.8 253.6C301.8 242.3 323.3 234.4 347.6 228.3C361.9 224.6 362.8 224.8 352.1 229.0C347.0 230.9 341.0 233.3 338.8 234.2C295.3 252.6 255.4 278.2 248.9 291.8C247.6 294.5 247.5 295.4 247.5 298.9L247.5 303.0L252.7 312.6C255.5 318.0 258.1 322.3 258.3 322.4C258.7 322.4 267.9 305.2 275.3 290.7C279.2 283.1 282.5 279.2 289.4 274.1C297.0 268.5 311.6 260.3 320.5 256.6C321.6 256.2 324.0 255.1 326.0 254.3C335.1 250.6 354.8 243.6 355.3 244.1C355.6 244.4 348.2 258.5 338.6 275.7C337.5 277.6 334.3 283.5 331.4 288.7C328.6 294.0 324.8 301.0 322.9 304.4C318.2 313.0 311.0 325.9 297.0 351.4C290.5 363.4 284.9 373.4 284.7 373.7C284.5 373.9 281.2 379.9 277.3 387.0C273.5 394.0 270.1 399.9 269.8 400.1C269.5 400.3 264.4 400.5 258.3 400.5C248.5 400.5 247.3 400.4 246.7 399.7ZM185.6 289.1C184.4 286.8 182.5 283.5 181.5 281.6C180.5 279.8 178.2 275.5 176.3 272.1C171.1 262.9 158.8 240.6 152.9 229.9C150.0 224.7 145.4 216.2 142.6 211.2C139.8 206.1 136.2 199.7 134.8 196.9C133.3 194.2 130.3 188.7 128.1 184.8C126.0 180.9 122.5 174.6 120.4 170.8C118.3 167.0 116.0 162.9 115.3 161.6C112.8 157.0 98.6 131.2 92.6 120.3C91.2 117.7 89.5 114.6 88.9 113.5L87.7 111.5L127.5 111.5L167.3 111.5L169.0 115.0C170.0 116.8 171.8 120.2 173.0 122.4C174.2 124.6 176.6 129.1 178.3 132.4C180.0 135.7 182.0 139.4 182.7 140.7C183.4 142.0 185.4 145.8 187.2 149.2C189.0 152.6 191.1 156.7 191.9 158.3C192.8 159.8 194.6 163.3 196.1 166.1C213.0 198.1 229.4 229.0 229.7 229.4C229.9 229.7 232.0 233.7 234.4 238.4C236.8 243.1 239.1 247.3 239.4 247.7C240.0 248.3 240.3 248.2 241.9 247.5C242.9 247.0 247.4 245.0 252.0 243.0C274.5 233.0 296.1 226.3 316.5 223.1C332.4 220.6 334.5 220.5 328.1 222.6C308.3 229.1 299.3 232.3 286.8 237.2C260.0 247.9 231.5 262.6 210.9 276.3C207.5 278.6 196.2 286.9 189.1 292.4L188.0 293.3L185.6 289.1ZM362.1 254.5C362.1 254.4 362.9 252.0 364.0 249.2C367.8 239.5 372.6 227.0 373.9 223.5C374.7 221.5 376.2 217.7 377.2 214.9C379.3 209.6 379.4 208.8 378.6 208.8C378.3 208.8 373.1 210.1 366.9 211.7L355.7 214.5L347.9 214.0C343.5 213.8 335.4 213.3 329.8 213.1C313.3 212.3 309.9 212.0 309.9 211.7C309.9 211.0 324.3 204.3 326.4 204.0C333.0 202.9 354.4 199.2 355.5 199.0C356.2 198.9 356.8 198.6 356.8 198.4C356.8 198.0 355.4 195.7 344.2 178.3C341.2 173.7 338.8 169.7 338.8 169.5C338.8 169.2 339.3 168.9 339.9 168.8C340.5 168.7 343.4 168.0 346.3 167.3C349.3 166.6 352.2 166.1 352.7 166.1C353.3 166.1 362.5 169.0 373.2 172.5L392.6 178.9L399.8 174.2C429.8 154.7 434.3 153.6 458.2 160.1C465.5 162.1 466.0 162.2 469.6 161.8C479.0 160.8 505.7 161.7 510.9 163.2C512.1 163.6 511.8 163.8 505.8 166.7C488.7 175.0 469.7 182.2 440.1 191.8C436.5 193.0 432.6 194.2 431.5 194.5C430.2 194.9 429.0 195.7 427.7 197.0C425.6 199.4 409.6 216.2 400.7 225.4C397.3 228.9 392.3 234.1 389.5 237.0C378.0 249.1 379.6 247.8 372.3 250.8C364.1 254.1 362.1 254.8 362.1 254.5ZM295.7 206.3C296.4 205.2 297.6 203.0 298.5 201.4C299.3 199.9 301.5 195.9 303.3 192.7C309.2 182.1 313.4 174.6 319.8 163.1C323.2 156.9 326.4 151.1 326.9 150.3C327.4 149.4 329.5 145.6 331.7 141.6C333.8 137.7 337.0 132.0 338.8 128.8C340.6 125.7 343.4 120.5 345.2 117.3L348.4 111.5L386.3 111.5C421.1 111.5 424.3 111.6 424.0 112.3C423.4 113.9 397.4 159.0 392.1 167.6C391.4 168.8 390.6 169.9 390.3 169.9C390.1 169.9 387.8 169.3 385.3 168.5C382.8 167.7 376.3 165.8 370.8 164.2C365.4 162.6 359.2 160.7 357.1 160.1L353.3 158.9L339.8 162.3C332.3 164.2 326.2 165.7 326.1 165.8C325.9 166.0 327.7 171.1 331.7 182.1C333.3 186.6 334.5 190.6 334.4 190.9C334.3 191.2 331.2 192.5 327.5 193.7C320.1 196.2 314.6 198.6 303.3 204.4C299.0 206.5 295.3 208.3 295.1 208.3C294.8 208.3 295.1 207.4 295.7 206.3ZM422.1 172.5C424.4 172.1 427.6 171.5 429.2 171.3C438.2 169.7 459.7 165.3 460.2 164.8C460.6 164.5 459.9 164.2 454.6 162.8C436.7 158.2 428.7 160.1 417.8 171.7C416.2 173.5 416.3 173.5 422.1 172.5Z';
const WORD = { w: 546.9, v: 'M59.4 107.6C55.8 100.9 51.2 92.4 49.2 88.9C47.3 85.4 45.7 82.4 45.7 82.2C45.7 81.8 51.1 76.9 54.5 74.2C65.1 65.8 80.2 57.5 94.0 52.5C100.8 50.1 109.6 47.7 110.1 48.1C110.2 48.2 108.0 49.2 105.3 50.2C91.6 55.8 74.4 65.9 69.1 71.6C65.5 75.5 65.4 77.9 68.4 83.3C69.5 85.3 70.6 86.8 70.7 86.8C70.9 86.8 72.8 83.3 74.9 79.1C78.2 72.8 79.2 71.2 80.7 69.7C85.1 65.3 95.2 59.9 106.5 56.1C108.1 55.6 109.5 55.1 109.7 55.1C110.0 55.1 109.2 56.6 102.5 69.1C96.0 81.2 88.8 94.7 85.8 100.3C84.2 103.3 82.2 107.1 81.3 108.7C80.5 110.4 78.8 113.6 77.6 115.9L75.5 120.0L70.8 120.0L66.1 120.0L59.4 107.6ZM40.4 72.9C39.7 71.7 38.3 69.1 37.1 67.1C36.0 65.0 31.5 57.1 27.2 49.4C22.9 41.7 17.8 32.7 15.8 29.2C13.8 25.8 11.3 21.5 10.3 19.7C9.2 17.8 6.4 13.2 4.2 9.4C1.9 5.6 0.0 2.3 0.0 2.1C0.0 1.7 7.8 1.6 31.5 1.5L34.7 1.5L37.9 7.6C39.6 10.9 43.7 18.8 47.0 25.2C50.2 31.6 53.6 38.2 54.5 39.8C55.3 41.5 57.6 45.9 59.5 49.7C61.5 53.6 63.1 56.5 63.4 56.5C63.7 56.5 64.8 56.0 65.9 55.4C69.0 53.9 77.3 50.7 81.7 49.3C85.9 48.0 94.5 46.2 97.6 46.0C98.6 45.9 99.5 45.9 99.4 45.9C99.3 46.0 96.8 46.9 93.8 47.9C75.8 54.0 58.3 62.9 45.8 72.2C43.7 73.7 41.9 75.0 41.8 75.0C41.6 75.0 41.0 74.0 40.4 72.9ZM112.6 59.3C112.6 59.2 113.4 57.1 114.3 54.7C115.8 50.8 116.8 48.1 118.9 42.4C119.2 41.6 119.3 40.9 119.3 40.8C119.2 40.7 117.4 41.1 115.3 41.7C113.2 42.3 110.7 42.8 109.7 42.9C108.0 43.1 90.4 42.2 90.2 41.9C90.1 41.8 91.4 41.0 93.1 40.2C96.0 38.9 97.0 38.6 102.9 37.7C106.5 37.1 109.5 36.5 109.6 36.4C109.8 36.2 108.8 34.6 105.1 29.4C103.3 26.9 101.8 24.7 101.8 24.5C101.8 24.4 103.2 24.0 104.8 23.6L107.8 22.9L112.5 24.4C115.0 25.2 118.9 26.4 121.1 27.1L125.0 28.3L129.1 25.6C134.1 22.4 136.7 20.9 139.2 19.8C140.8 19.1 141.5 19.0 144.7 19.0C147.9 19.0 148.9 19.2 152.2 20.1C155.9 21.2 156.1 21.2 160.3 21.0C164.5 20.8 173.8 21.3 175.3 21.8C175.9 22.1 175.7 22.2 174.3 22.9C169.9 25.2 154.6 31.2 149.9 32.5C149.3 32.7 147.0 33.4 144.8 34.1L140.8 35.3L134.4 41.9C118.5 58.2 120.1 56.8 116.5 58.2C113.4 59.5 112.6 59.7 112.6 59.3ZM83.4 40.1C83.8 39.1 86.7 33.7 90.2 27.3C92.5 23.1 96.0 16.5 98.1 12.6C100.2 8.7 102.7 4.3 103.5 2.9L105.1 0.2L121.3 0.1C132.1 -0.0 137.5 0.1 137.5 0.3C137.5 0.5 136.7 2.0 135.8 3.6C134.8 5.2 131.9 10.4 129.2 15.1C126.5 19.8 124.1 23.9 123.9 24.1C123.5 24.5 121.9 24.1 110.6 20.7L107.8 19.9L103.9 20.8C101.8 21.3 99.2 22.0 98.2 22.2C97.1 22.4 96.5 22.8 96.5 23.1C96.5 23.3 97.3 25.6 98.3 28.1C99.3 30.7 100.2 32.9 100.2 33.1C100.2 33.4 99.1 33.9 97.7 34.3C95.1 35.1 90.4 37.0 86.8 38.8C84.0 40.1 83.3 40.4 83.4 40.1ZM138.9 25.6C147.1 24.1 152.2 23.0 152.9 22.7C153.7 22.3 153.7 22.2 151.9 21.7C146.9 20.2 143.3 20.2 140.4 21.7C138.6 22.5 135.5 25.0 135.5 25.6C135.5 26.0 136.6 26.0 138.9 25.6Z', letters: 'M144.7 107.3C136.4 106.2 130.8 101.3 129.2 93.9C128.5 90.6 128.5 63.8 129.2 60.4C130.0 56.9 131.2 54.6 133.4 52.5C135.7 50.2 137.7 49.1 141.7 47.8L144.7 46.9L171.8 46.8C191.0 46.7 199.5 46.8 201.3 47.1C209.1 48.3 213.6 51.6 216.2 58.0C217.0 60.0 217.0 60.0 217.1 75.7C217.1 85.0 217.0 92.1 216.9 93.2C215.8 99.1 212.8 102.9 207.2 105.6C203.1 107.5 202.6 107.6 172.8 107.5C157.9 107.5 145.3 107.4 144.7 107.3ZM224.4 107.3C224.3 107.2 224.2 93.5 224.2 76.9L224.2 46.7L234.1 46.7L244.0 46.7L244.0 69.8L244.0 92.8L267.9 92.7C284.9 92.6 291.8 92.7 291.7 93.0C291.6 93.2 289.6 96.5 287.3 100.4L282.9 107.6L253.8 107.6C237.8 107.6 224.5 107.5 224.4 107.3ZM291.3 107.1C291.9 106.1 302.2 89.6 312.1 73.8C325.3 52.6 325.6 52.1 327.4 49.2L328.9 46.7L337.4 46.7L345.8 46.7L352.3 57.2C356.0 63.0 361.4 71.8 364.5 76.8C367.6 81.8 372.9 90.3 376.2 95.6C379.5 101.0 382.5 105.7 382.7 106.1C383.0 106.5 383.2 107.0 383.2 107.2C383.2 107.4 379.7 107.6 372.7 107.6L362.2 107.6L360.5 104.6C358.5 101.0 357.1 98.6 350.7 87.9C347.9 83.3 343.8 76.4 341.5 72.5C339.3 68.7 337.3 65.6 337.2 65.6C337.0 65.6 334.0 70.6 325.6 84.9C323.2 88.9 320.5 93.5 319.7 95.0C318.8 96.4 316.8 99.8 315.2 102.5L312.4 107.4L301.7 107.5C293.2 107.6 291.1 107.5 291.3 107.1ZM388.1 107.3C388.0 107.2 387.9 93.4 387.9 76.6L387.9 46.1L396.0 46.1L404.1 46.1L405.5 47.3C406.3 48.0 408.6 49.9 410.6 51.6C414.8 55.1 425.7 64.3 430.9 68.7C434.7 72.0 435.9 73.0 443.2 79.1L447.9 83.1L448.0 64.6L448.1 46.1L457.5 46.1L466.9 46.1L466.9 76.8L466.9 107.6L458.9 107.6L450.9 107.6L445.7 103.1C436.8 95.5 418.8 80.2 411.8 74.3L406.9 70.1L406.7 88.8L406.6 107.4L397.5 107.5C392.5 107.5 388.3 107.5 388.1 107.3ZM499.8 107.4C499.7 107.3 499.6 97.1 499.7 84.8C499.8 72.4 499.7 61.9 499.6 61.4L499.4 60.5L485.9 60.5L472.3 60.5L472.3 53.3L472.3 46.0L509.5 46.1L546.7 46.2L546.8 51.9C546.9 55.1 546.8 58.3 546.7 59.1L546.5 60.5L532.8 60.5L519.0 60.5L519.0 84.0L519.0 107.6L509.5 107.6C504.2 107.6 499.9 107.5 499.8 107.4ZM196.1 92.3C197.6 91.6 197.6 90.9 197.6 77.2C197.6 69.4 197.5 63.9 197.3 63.4C196.6 61.5 196.7 61.5 172.3 61.6L149.9 61.7L149.2 62.4L148.4 63.2L148.3 76.6C148.2 91.4 148.3 91.9 150.2 92.3C150.7 92.4 151.2 92.5 151.4 92.6C152.3 92.8 195.5 92.6 196.1 92.3Z' };
function logo(color = 'var(--brand)') {
  return `<svg viewBox="0 0 512 512" aria-hidden="true"><path fill="${color}" fill-rule="evenodd" d="${MARK_D}"/></svg>`;
}
/* The letters follow the page's text colour, so it reads on light and dark. */
function wordmark() {
  return `<svg viewBox="0 0 ${WORD.w} 120" role="img" aria-label="Volant"><path fill="var(--brand)" fill-rule="evenodd" d="${WORD.v}"/><path fill="var(--text)" fill-rule="evenodd" d="${WORD.letters}"/></svg>`;
}

/* The wordmark with a slow glitter drifting through "OLANT". Each glint is
   placed on a letter (tested against the letters' shape) and clipped to them,
   so it only ever shows on the type. Pure CSS opacity/transform animation:
   the compositor runs it, with no script per frame. */
let glitterId = 0;
const GLINT = 'M0-1C.12-.12.12-.12 1 0 .12.12.12.12 0 1-.12.12-.12.12-1 0-.12-.12-.12-.12 0-1Z';
function mountWordmark(el, count = 14) {
  const id = 'olant' + (++glitterId);
  el.innerHTML = `<svg class="wordmark-live" viewBox="0 0 ${WORD.w} 120" role="img" aria-label="Volant">` +
    `<defs><clipPath id="${id}"><path d="${WORD.letters}"/></clipPath></defs>` +
    `<path fill="var(--brand)" fill-rule="evenodd" d="${WORD.v}"/>` +
    `<path class="letters" fill="var(--text)" fill-rule="evenodd" d="${WORD.letters}"/>` +
    `<g class="glitter" clip-path="url(#${id})" aria-hidden="true"></g></svg>`;
  const svg = el.firstElementChild;
  const letters = svg.querySelector('.letters');
  const box = letters.getBBox();
  // Seeded, so the pattern is the same calm one on every new tab.
  let seed = 11;
  const rnd = () => ((seed = (seed * 16807) % 2147483647) / 2147483647);
  const pt = svg.createSVGPoint();
  let glints = '';
  for (let i = 0, tries = 0; i < count && tries < 2000; tries++) {
    pt.x = box.x + rnd() * box.width;
    pt.y = box.y + rnd() * box.height;
    if (letters.isPointInFill && !letters.isPointInFill(pt)) continue;
    const style = `--s:${(3.6 + rnd() * 4).toFixed(2)};--o:${(0.5 + rnd() * 0.35).toFixed(2)};--dx:${(2 + rnd() * 5).toFixed(1)}px;` +
      `animation-duration:${(5.5 + rnd() * 5).toFixed(1)}s;animation-delay:-${(rnd() * 10).toFixed(1)}s`;
    glints += `<g transform="translate(${pt.x.toFixed(1)} ${pt.y.toFixed(1)})"><path class="glint" style="${style}" d="${GLINT}"/></g>`;
    i++;
  }
  svg.querySelector('.glitter').innerHTML = glints;
}

const $ = (s, el = document) => el.querySelector(s);
const $$ = (s, el = document) => [...el.querySelectorAll(s)];
const esc = (s) => String(s ?? '').replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));

/* Data the browser filled in when it served this page. Opened as a plain file
   (while designing), the page falls back to sample data. */
const V = (() => {
  try { return JSON.parse(document.getElementById('volant-data').textContent); } catch { return window.VOLANT_SAMPLE || {}; }
})();

const volant = {
  live: !!(window.webkit && window.webkit.messageHandlers && window.webkit.messageHandlers.volant),
  send(cmd, value = '') {
    if (this.live) window.webkit.messageHandlers.volant.postMessage(cmd + '\n' + value);
    else console.log('[volant]', cmd, value);
  },
};

/* With a mouse, macOS keeps scroll bars in view, on a white strip: these are flat. */
{
  const t = document.createElement('div');
  t.style.cssText = 'position:absolute;visibility:hidden;overflow:scroll;width:60px;height:60px';
  document.documentElement.append(t);
  document.documentElement.classList.toggle('bars', t.offsetWidth > t.clientWidth);
  t.remove();
}

/* Settings' "Animate the window" was switched. */
window.volantMotion = (on) => document.documentElement.classList.toggle('still', !on);

/* The Mac's own look, or Volant's; and the accent that's chosen in System Settings. */
window.volantGlass = (on, accent, slider) => {
  /* (Read again: only now can it have the glass that WebKit gives.) */
  const sheet = $('link[rel=stylesheet]');
  if (on && sheet && volant.live) { const again = sheet.cloneNode(); again.onload = () => sheet.remove(); sheet.after(again); }
  document.documentElement.classList.toggle('glass', on);
  const at = document.documentElement.style;
  ['--accent', '--accent-hover', '--accent-soft'].forEach((k, i) => { at.setProperty(k, accent.split(';')[i]?.split(':')[1] || ''); });
  volantSlider(slider);
  window.volantStyle?.(on);
  own();
  // (What's behind things is as round as they are.)
  $$('.wet').forEach((x) => x.pool?.stir());
};

/* The slider for Liquid Glass in System Settings, from clear at 0 to tinted at 1. */
window.volantSlider = (at) => {
  const { classList, style } = document.documentElement;
  classList.toggle('clearer', at < 0.5);
  classList.toggle('tinted', at > 0.5);
  style.setProperty('--slider', at);
};

/* What's only in Volant's own look can't be set in the Mac's. */
const own = () => $$('[data-own]').forEach((x) => { x.disabled = document.documentElement.classList.contains('glass'); });
addEventListener('DOMContentLoaded', own);

/* What's at the top of a page comes into place, one thing after another. */
function arrive(els, from = 0) {
  els.forEach((el, i) => {
    if (i > 14) return;
    el.style.setProperty('--n', from + i);
    el.classList.add('arrive');
  });
}

/* Letter tile used where a site has no icon. Colour comes from the host name. */
const TILE_COLORS = ['#0088fe', '#7b5cf5', '#e0457b', '#f26b3a', '#e2a400', '#23a559', '#0fa5a5', '#5b6b82'];
function tileColor(host) {
  let h = 0;
  for (const c of host) h = (h * 31 + c.charCodeAt(0)) >>> 0;
  return TILE_COLORS[h % TILE_COLORS.length];
}
/* A site's icon: the sharp one Volant saved for it (volant://<page>/site-icon/<host>),
   else the site's own favicon.ico, else the letter tile. */
let iconRev = 0;
function siteIcon(host, url, size = 40) {
  const key = host.replace(/^www\./, '').toLowerCase();
  const letter = esc((key[0] || '•').toUpperCase());
  let origin = '';
  try { origin = new URL(url).origin; } catch {}
  if (!origin || origin === 'null') return `<span class="site-ic" style="--c:${tileColor(key)};--s:${size}px"><b>${letter}</b></span>`;
  const saved = `${location.protocol}//${location.host}/site-icon/${encodeURIComponent(key)}?${iconRev}`;
  return `<span class="site-ic" data-icon="${esc(key)}" style="--c:${tileColor(key)};--s:${size}px"><b>${letter}</b>` +
    `<img src="${esc(saved)}" data-fallback="${esc(origin)}/favicon.ico" alt="" onload="iconLoaded(this)" onerror="iconFailed(this)"></span>`;
}
function iconFailed(img) {
  const next = img.dataset.fallback;
  if (next) { delete img.dataset.fallback; img.src = next; } else img.remove();
}
/* A big icon with an opaque square background (an apple-touch-icon) fills its tile;
   anything else sits inside it. */
function iconLoaded(img) {
  const tile = img.parentNode;
  tile.classList.add('has-img');
  let full = false, pale = false;
  if (img.naturalWidth >= 100 && Math.abs(img.naturalWidth - img.naturalHeight) <= 2) {
    try {
      const c = document.createElement('canvas');
      c.width = c.height = 16;
      const g = c.getContext('2d');
      g.drawImage(img, 0, 0, 16, 16);
      const d = g.getImageData(0, 0, 16, 16).data;
      const corners = [0, 15, 240, 255].map((p) => d.slice(p * 4, p * 4 + 4));
      full = corners.every((px) => px[3] > 250);
      // A white square would vanish on a light page: it takes the tile's grey instead.
      pale = full && corners.every((px) => px[0] > 235 && px[1] > 235 && px[2] > 235);
    } catch {}
  }
  tile.classList.toggle('full', full);
  tile.classList.toggle('pale', pale);
}
/* Volant saved a sharper icon for `key`: swap it in wherever it's shown. */
window.volantIconReady = (key) => {
  iconRev++;
  document.querySelectorAll(`.site-ic[data-icon="${CSS.escape(key)}"]`).forEach((tile) => {
    const img = new Image();
    img.alt = '';
    img.onload = () => { tile.querySelectorAll('img').forEach((o) => o.remove()); tile.appendChild(img); iconLoaded(img); };
    img.src = `${location.protocol}//${location.host}/site-icon/${encodeURIComponent(key)}?${iconRev}`;
  });
};

function shortcutKeys(s) {
  return s.split(' ').map((k) => `<kbd>${esc(k)}</kbd>`).join('');
}
