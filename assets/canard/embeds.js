/* Click-to-load embeds. The engine's rules stop players, maps and posts from
   other sites before they're asked for (canard::embeds); this puts a card in
   each one's place that loads it when it's pressed. The frame itself stays as
   the page made it, so whatever the page does with it still works. */
(function () {
  'use strict';
  const KINDS = __KINDS__.map(([name, own, ...at]) => ({ name, own, at: at.map((a) => new RegExp(a, 'i')) }));
  const MARK = '__MARK__';
  const top = (location.ancestorOrigins?.length ? new URL(location.ancestorOrigins[location.ancestorOrigins.length - 1]) : location).hostname;
  const kind = (src) => src.includes(MARK) ? null : KINDS.find((k) => k.at.some((a) => a.test(src)) && !k.own.some((o) => ('.' + top).endsWith('.' + o)));
  const held = new WeakSet();

  const load = (f, pressed) => {
    held.delete(f);
    let src = f.src;
    const add = (word) => { src = src.replace(/(#|$)/, (src.includes('?') ? '&' : '?') + word + '$1'); };
    add(MARK);
    if (pressed && /youtube|vimeo|dailymotion/i.test(src) && !/[?&]autoplay=/.test(src)) {
      // It was just asked to play.
      f.allow = [f.allow, 'autoplay'].filter(Boolean).join('; ');
      add('autoplay=1');
    }
    // Going on inside the frame adds no step to Back. A frame with no card to
    // go on from starts afresh.
    if (f.hasAttribute('srcdoc') && f.contentDocument) f.contentWindow.location.replace(src);
    else { f.removeAttribute('srcdoc'); f.src = src; }
  };

  const card = (f, k) => {
    const doc = f.contentDocument;
    if (!doc?.body) return load(f); // Shut off from the page: no card can go in.
    const { width, height } = f.getBoundingClientRect();
    // One nobody can see is a part of something the page does; a background isn't missed.
    if (/[?&]background=1/.test(f.src) || (/[?&]autoplay=1/.test(f.src) && /[?&]controls=0/.test(f.src))) return;
    if (width < 60 || height < 30) return load(f);
    const make = (tag, style, text) => { const e = doc.createElement(tag); Object.assign(e.style, style); if (text) e.textContent = text; return e; };
    const dark = matchMedia('(prefers-color-scheme: dark)').matches, small = height < 130;
    const ink = dark ? '#f2f2f4' : '#1c1c20', soft = dark ? '#a2a2aa' : '#66666e';
    const all = make('button', {
      position: 'fixed', inset: 0, width: '100%', height: '100%', border: 0, margin: 0, padding: '10px', boxSizing: 'border-box', cursor: 'pointer', borderRadius: '10px',
      background: dark ? '#26262b' : '#eeeef1', color: ink, font: '500 14px/1.4 -apple-system, system-ui, sans-serif', textAlign: 'center', overflow: 'hidden',
      display: 'flex', flexDirection: small ? 'row' : 'column', alignItems: 'center', justifyContent: 'center', gap: small ? '10px' : '12px',
    });
    const go = make('span', { background: ink, color: dark ? '#26262b' : '#eeeef1', borderRadius: '9px', padding: small ? '4px 12px' : '8px 18px', fontWeight: 600, whiteSpace: 'nowrap' }, `Load ${k.name}`);
    const words = make('span', { maxWidth: '90%', overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap', order: small ? 1 : -1 }, f.title && !/^(youtube|vimeo) (video )?player$/i.test(f.title) ? f.title : '');
    all.append(...(words.textContent ? [words, go] : [go]));
    if (!small) all.append(make('span', { fontSize: '12px', fontWeight: 400, color: soft, order: 2 }, `Nothing is sent to ${k.name} until you press it.`));
    all.addEventListener('click', (e) => { if (e.isTrusted) load(f, true); });
    doc.body.style.cssText = 'margin:0;background:none';
    doc.body.append(all);
  };

  const look = (f) => {
    const k = kind(f.src);
    if (!k) { if (held.has(f)) { held.delete(f); f.removeAttribute('srcdoc'); } return; }
    if (held.has(f) || f.hasAttribute('srcdoc')) return;
    // The person just pressed the page's own picture of it: that was the click.
    if (navigator.userActivation?.isActive) return load(f, true);
    held.add(f);
    f.addEventListener('load', () => { if (held.has(f)) card(f, k); });
    f.srcdoc = '<!doctype html><title>' + k.name + '</title><body>';
  };
  const all = (n) => { if (n instanceof HTMLIFrameElement) look(n); else if (n.firstElementChild) for (const f of n.getElementsByTagName('iframe')) look(f); };
  new MutationObserver((list) => {
    for (const m of list) {
      if (m.type === 'attributes') { if (m.target instanceof HTMLIFrameElement) look(m.target); } else for (const n of m.addedNodes) if (n.nodeType === 1) all(n);
    }
  }).observe(document, { childList: true, subtree: true, attributes: true, attributeFilter: ['src'] });
})();
