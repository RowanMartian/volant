/* Takes the parts of an address that only say who's clicking and where they
   came from off: from the page's own address before its scripts see it, and
   from links as they're used. */
(function () {
  'use strict';
  const NAMES = new Set(__NAMES__), SITES = __SITES__;
  // As links::clean, in Rust: nothing else about the address changes.
  const clean = (url) => {
    const [, base, query, hash] = /^(https?:[^?#]*)\?([^#]*)(#.*)?$/i.exec(url) || [];
    if (!query || /unsubscribe/i.test(base)) return url;
    const host = '.' + base.split('/')[2].toLowerCase();
    const here = SITES.filter(([site]) => host.endsWith('.' + site)).map(([, name]) => name);
    const keep = query.split('&').filter((part) => {
      const name = part.split('=')[0].toLowerCase();
      return !(name.startsWith('utm_') || NAMES.has(name) || here.includes(name));
    });
    return keep.length === query.split('&').length ? url : base + (keep.length ? '?' + keep.join('&') : '') + (hash || '');
  };
  const at = clean(location.href);
  if (at !== location.href) try { history.replaceState(history.state, '', at); } catch {}
  const used = (e) => {
    const a = e.target instanceof Element && e.target.closest('a[href]');
    if (!a || !/^https?:$/.test(a.protocol)) return;
    const to = clean(a.href);
    if (to !== a.href) a.href = to;
  };
  for (const kind of ['pointerdown', 'click', 'auxclick', 'contextmenu', 'dragstart']) addEventListener(kind, used, { capture: true, passive: true });
})();
