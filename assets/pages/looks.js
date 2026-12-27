'use strict';
/* Where the tabs go, to choose from two small windows. With the pointer on one its
   tabs go there from the other's places, as they do in the real one. */
function looks(box, top) {
  const small = '<span class="small-window" aria-hidden="true"><i class="leaf"></i><i class="ad"></i><i class="t lit"></i><i class="t"></i><i class="t"></i></span>';
  box.className = 'looks';
  box.innerHTML = [['side', 'At the side', 'Long titles, room for dozens'], ['top', 'Along the top', 'The whole width for the page']]
    .map(([v, name, note]) => `<button class="look" data-v="${v}">${small}<b>${name}</b><small>${note}</small></button>`).join('');
  const cards = $$('.look', box);
  const mark = (top) => cards.forEach((c) => { const on = (c.dataset.v === 'top') === top; c.classList.toggle('on', on); c.setAttribute('aria-pressed', on); });
  for (const c of cards) {
    const w = $('.small-window', c), top = c.dataset.v === 'top', own = top ? 'at-top' : 'at-side', other = top ? 'at-side' : 'at-top';
    w.classList.add(own);
    c.onclick = () => { if (!c.classList.contains('on')) { mark(top); volant.send('set', 'tabs=' + c.dataset.v); } };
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
  mark(!!top);
  water(box, { round: 14, over: '.look', on: '.look.on' });
  window.volantTabs = mark;
}
