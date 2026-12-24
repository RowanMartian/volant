/* Connects ahead. When the pointer settles on a link to another site (or
   presses one), the engine looks the site up and opens the connection, so the
   click finds it ready. Nothing is requested from the site, and nothing about
   the page is sent: it's the same handshake the click would have started. */
(function () {
  'use strict';
  const SETTLE = 65; // ms on a link before it counts: passing over doesn't
  const MOST = 12; // a page can't have us open more than this many
  const done = new Set([location.origin]);
  let timer = 0;
  const target = (e) => {
    const a = e.target instanceof Element && e.target.closest('a[href]');
    return a && a.protocol === 'https:' && !done.has(a.origin) ? a.origin : null;
  };
  const connect = (origin) => {
    if (!origin || done.has(origin) || done.size > MOST) return;
    done.add(origin);
    const link = document.createElement('link');
    link.rel = 'preconnect';
    link.href = origin;
    document.head?.append(link);
    setTimeout(() => link.remove(), 2000);
  };
  const quiet = { capture: true, passive: true };
  addEventListener('pointerover', (e) => {
    clearTimeout(timer);
    const origin = target(e);
    if (origin) timer = setTimeout(connect, SETTLE, origin);
  }, quiet);
  addEventListener('pointerdown', (e) => connect(target(e)), quiet);
})();
