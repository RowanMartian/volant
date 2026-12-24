'use strict';
/* What Mail, Notes and the Vault share: the lock in front of them, icons,
   menus and questions. */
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
};
const svg = (n) => `<svg viewBox="0 0 16 16" aria-hidden="true"><path d="${ICONS[n]}"/></svg>`;
const icon = (n, cls = '') => `<span class="i ${cls}">${svg(n)}</span>`;
const el = (html) => { const t = document.createElement('template'); t.innerHTML = html.trim(); return t.content.firstElementChild; };
/* The empty icon buttons in a page get their picture. */
const draw = (root = document) => $$('[data-i]', root).forEach((b) => { b.innerHTML = svg(b.dataset.i); if (b.title) b.setAttribute('aria-label', b.title); });

/* When something was: the time today, the day this year, or the month. */
const time = new Intl.DateTimeFormat(undefined, { hour: 'numeric', minute: '2-digit' });
const dayName = new Intl.DateTimeFormat(undefined, { month: 'short', day: 'numeric' });
const monthName = new Intl.DateTimeFormat(undefined, { month: 'short', year: 'numeric' });
const whole = new Intl.DateTimeFormat(undefined, { weekday: 'long', month: 'long', day: 'numeric', year: 'numeric', hour: 'numeric', minute: '2-digit' });
function when(t) {
  const d = new Date(t * 1000), n = new Date();
  return (d.toDateString() === n.toDateString() ? time : d.getFullYear() === n.getFullYear() ? dayName : monthName).format(d);
}
const allOf = (t) => whole.format(new Date(t * 1000));
function bytes(n) {
  if (n < 1000) return `${n} bytes`;
  const u = ['KB', 'MB', 'GB', 'TB'];
  let i = -1;
  do { n /= 1000; i++; } while (n >= 999.5 && i < 3);
  return `${n < 9.95 && i > 0 ? n.toFixed(1) : Math.round(n)} ${u[i]}`;
}

/* A menu under a button: [words, what it does, whether it has a tick]; null is a gap. */
function menu(at, items) {
  $('.menu')?.remove();
  const m = el('<div class="menu" role="menu"></div>');
  const ticks = items.some((i) => i && i[2] !== undefined);
  for (const i of items) {
    if (!i) { m.append(el('<hr>')); continue; }
    const b = el(`<button role="menuitem">${ticks ? `<span class="tick">${i[2] ? svg('check') : ''}</span>` : ''}<span>${esc(i[0])}</span></button>`);
    $$('svg', b).forEach((s) => { s.style.cssText = 'width:13px;fill:none;stroke:currentColor;stroke-width:1.8'; });
    b.onclick = () => { m.remove(); i[1](); };
    m.append(b);
  }
  document.body.append(m);
  const r = at.getBoundingClientRect(), w = m.offsetWidth, h = m.offsetHeight;
  m.style.left = Math.max(8, Math.min(r.left, innerWidth - w - 8)) + 'px';
  m.style.top = (r.bottom + h + 12 > innerHeight ? Math.max(8, r.top - h - 6) : r.bottom + 6) + 'px';
  const shut = (e) => { if (!m.contains(e.target)) { m.remove(); removeEventListener('pointerdown', shut, true); } };
  setTimeout(() => addEventListener('pointerdown', shut, true));
  m.onkeydown = (e) => {
    const all = $$('button', m), n = all.indexOf(document.activeElement);
    if (e.key === 'ArrowDown') all[(n + 1) % all.length].focus();
    else if (e.key === 'ArrowUp') all[(n - 1 + all.length) % all.length].focus();
    else if (e.key === 'Escape') { m.remove(); at.focus(); }
    else return;
    e.preventDefault(); e.stopPropagation();
  };
  $('button', m).focus({ focusVisible: false });
}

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

/* How hard a pass is to guess, roughly. (As in seal.rs.) */
function strength(p) {
  const room = [[/\p{Ll}/u, 26], [/\p{Lu}/u, 26], [/\p{N}/u, 10], [/[^\p{L}\p{N}]/u, 30]].reduce((n, [r, k]) => n + (r.test(p) ? k : 0), 0);
  let last = 0, worth = 0;
  // A character that follows from the one before adds little.
  for (const c of p) { const n = c.codePointAt(0); worth += Math.abs(n - last) <= 1 ? 0.3 : 1; last = n; }
  const bits = worth * Math.log2(Math.max(room, 1));
  return bits < 28 ? 'Easy to guess' : bits < 45 ? 'Fair' : bits < 65 ? 'Good' : 'Strong';
}
function askPass(what) {
  const now = 'The pass you have now';
  const fresh = (n, a, o = 'x') => !n ? ['At least 6 characters. A few words are easier to remember, and harder to guess.', false]
    : [...n].length < 6 ? ['At least 6 characters', false] : a && !n.startsWith(a) ? ['These two aren’t the same', false] : [strength(n), n === a && !!o];
  if (what === 'set') ask({ title: 'Set a Pass', text: 'Everything in Mail, Notes and the Vault is encrypted with it. If you forget it, nobody can open them again, Volant included.', ok: 'Set Pass',
    fields: [['New pass', 'password'], ['New pass, once more', 'password']], look: ([n, a]) => fresh(n, a), done: (n) => volant.send('lockerSet', '\n' + n) });
  else if (what === 'change') ask({ title: 'Change the Pass', text: 'If you forget the new one, nobody can open your private folder again, Volant included.', ok: 'Change',
    fields: [[now, 'password'], ['New pass', 'password'], ['New pass, once more', 'password']], look: ([o, n, a]) => fresh(n, a, o), done: (o, n) => volant.send('lockerSet', o + '\n' + n) });
  else ask({ title: 'Remove the Pass', text: 'Everything in the private folder is decrypted, and anyone who uses this computer as you can open it.', ok: 'Remove', danger: true,
    fields: [[now, 'password']], look: ([o]) => ['', !!o], done: (o) => volant.send('lockerClear', o) });
}

/* The lock in front of a private page, and the top of it. `name`: mail, notes or vault. */
function guard(name) {
  let was = null;
  const head = $('.head');
  const lock = el('<button class="ico" title="Lock Now"></button>'), set = el('<button class="ico" title="Set a Pass…"></button>');
  lock.innerHTML = svg('lock'); set.innerHTML = svg('open');
  lock.onclick = () => volant.send('lockerLock');
  set.onclick = () => askPass('set');
  head.append(lock, set);
  const offer = el(`<div class="offer" hidden>${icon('lock')}<p>Mail, Notes and the Vault share one private folder. Give it a pass, and everything in it is encrypted.</p>
    <button class="btn primary">Set a Pass…</button><button class="ico" title="Not Now">${svg('close')}</button></div>`);
  $('.btn', offer).onclick = () => askPass('set');
  $('.ico', offer).onclick = () => { volant.send('set', 'pass_offered=1'); offer.hidden = true; };
  head.after(offer);
  const gate = el(`<div class="lock" hidden><form><div class="big">${svg('lock')}</div><h2>Your Private Folder Is Locked</h2>
    <input class="field" type="password" placeholder="Pass" autocomplete="off" aria-label="Pass"><button class="btn primary">Unlock</button><p role="status"></p></form></div>`);
  const pass = $('input', gate);
  $('form', gate).onsubmit = (e) => { e.preventDefault(); if (pass.value) volant.send('lockerUnlock', pass.value); };
  document.body.append(gate);
  window.volantLocker = (s, note) => {
    // What was read of it isn't left lying in the page.
    if (was && was.open && !s.open) return location.reload();
    lock.hidden = !s.pass; set.hidden = s.pass;
    lock.disabled = s.converting;
    lock.title = s.converting ? 'One moment: everything is being encrypted' : 'Lock Now';
    offer.hidden = s.pass || s.offered || !s.open;
    gate.hidden = !s.locked;
    if (s.locked) {
      $('p', gate).textContent = s.busy ? 'Opening…' : note;
      pass.disabled = $('.btn', gate).disabled = s.busy;
      if (!s.busy) {
        if (note) { pass.value = ''; pass.classList.remove('shake'); void pass.offsetWidth; pass.classList.add('shake'); }
        pass.focus({ focusVisible: false });
      }
    } else pass.value = '';
    was = s;
  };
  // Someone's here: it isn't to lock for now.
  let last = 0;
  const here = () => { const n = Date.now(); if (n - last > 20000) { last = n; volant.send('lockerTouch'); } };
  for (const e of ['pointermove', 'keydown', 'wheel']) addEventListener(e, here, { passive: true });
  volant.send('lockerEnter', name);
  // (Drawn from samples while designing.)
  if (!volant.live && window.VOLANT_SAMPLE) setTimeout(() => volantLocker(VOLANT_SAMPLE.locker || { open: true }, ''));
}
const typing = (e) => /^(INPUT|TEXTAREA|SELECT)$/.test(e.target.tagName) || !!$('.veil,.menu,.lock:not([hidden])');
