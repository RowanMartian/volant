'use strict';
/* What Mail, Notes and the Vault share: the lock in front of them, and how
   times and sizes are said. (Icons, menus and questions are in water.js.) */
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
