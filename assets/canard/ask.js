/* What Canard asks a page before its tab goes to sleep. Four lines: whether
   it's busy, how far down it is, its origin, its session storage. */
(function () {
  const all = (s) => [...document.querySelectorAll(s)];
  const busy =
    all('audio,video').some((m) => !m.paused && !m.muted) ||
    !!document.pictureInPictureElement ||
    !!document.fullscreenElement ||
    // A chosen file, or something written in a rich editor, can't be put back.
    all('input[type=file]').some((i) => i.files.length) ||
    [...(window.canardWritten || [])].some((e) => e.isConnected && e.textContent.trim());
  let kept = [];
  try { kept = Object.entries(sessionStorage); } catch {}
  return [busy ? 'busy' : 'free', Math.max(0, Math.round(scrollY)), location.origin, JSON.stringify(kept)].join('\n');
})()
