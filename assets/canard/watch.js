/* Remembers which rich editors have been written in. What's typed in ordinary
   fields survives a tab's sleep; what's in these wouldn't, so a tab with some
   stays awake. Nothing written is read here or kept. */
(function () {
  'use strict';
  const written = (window.canardWritten = new Set());
  addEventListener('input', (e) => {
    const t = e.composedPath()[0];
    if (t instanceof HTMLElement && t.isContentEditable) written.add(t);
  }, { capture: true, passive: true });
})();
