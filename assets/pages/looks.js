'use strict';
/* How Volant looks, to choose from small windows. */
const smallWindow = (cls = '') => `<span class="small-window ${cls}" aria-hidden="true"><i class="leaf"></i><i class="ad"></i><i class="t lit"></i><i class="t"></i><i class="t"></i></span>`;

/* Cards beside each other, one of them chosen. Gives back what says which. */
function cards(box, all, now, chosen) {
  box.className = 'looks n' + all.length;
  box.innerHTML = all.map(([v, name, note, picture]) => `<button class="look" data-v="${v}">${picture}<b>${name}</b><small>${note}</small></button>`).join('');
  const each = $$('.look', box);
  const mark = (v) => each.forEach((c) => { const on = c.dataset.v === v; c.classList.toggle('on', on); c.setAttribute('aria-pressed', on); });
  for (const c of each) c.onclick = () => { if (!c.classList.contains('on')) { mark(c.dataset.v); chosen(c.dataset.v); } };
  mark(now);
  water(box, { round: 14, over: '.look', on: '.look.on' });
  return mark;
}

/* Where the tabs go. With the pointer on one, its tabs go there from the other's places,
   as they do in the real one. `then` hears about it whenever they're somewhere else. */
function looks(box, top, then = () => {}) {
  const mark = cards(box, [['side', 'At the side', 'Long titles, room for dozens', smallWindow('at-side')], ['top', 'Along the top', 'The whole width for the page', smallWindow('at-top')]],
    top ? 'top' : 'side', (v) => { volant.send('set', 'tabs=' + v); then(v === 'top'); });
  for (const c of $$('.look', box)) {
    const w = $('.small-window', c), [own, other] = c.dataset.v === 'top' ? ['at-top', 'at-side'] : ['at-side', 'at-top'];
    c.onpointerenter = () => {
      if (w.getAnimations({ subtree: true }).length) return;
      // There at once, in the other's places; and then on its way.
      w.classList.add('jump');
      w.classList.replace(own, other);
      w.offsetWidth;
      w.classList.remove('jump');
      w.classList.replace(other, own);
    };
  }
  window.volantTabs = (top) => { mark(top ? 'top' : 'side'); then(top); };
}

/* What Volant's made of: its own, or the Mac's (only that has the choice). */
function styles(box, glass, liquid) {
  const at = 'at-side', mac = liquid ? 'Liquid Glass, as in Safari' : 'Blur, and round corners';
  window.volantStyle = ((mark) => (on) => mark(on ? '1' : '0'))(cards(box, [['0', 'Volant', 'Flat and quiet', smallWindow(at)], ['1', 'macOS', mac, smallWindow('mac ' + at)]],
    glass ? '1' : '0', (v) => volant.send('set', 'glass=' + v)));
}

/* Light, dark, or as the system is: half of each. The small windows have their tabs where
   the real one has. Gives back what puts them there. */
function shades(box, now, top) {
  const at = top ? 'at-top' : 'at-side';
  window.volantLook = cards(box, [['system', 'Auto', 'As your system is', `<span class="halves">${smallWindow('light ' + at)}${smallWindow('dark ' + at)}</span>`],
    ['light', 'Light', 'Always', smallWindow('light ' + at)], ['dark', 'Dark', 'Always', smallWindow('dark ' + at)]], now, (v) => volant.send('set', 'appearance=' + v));
  return (top) => $$('.small-window', box).forEach((w) => { w.classList.toggle('at-top', top); w.classList.toggle('at-side', !top); });
}
