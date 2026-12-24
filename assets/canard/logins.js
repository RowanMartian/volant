/* Notices sign-in forms, beside the page and in its main frame only. Says when
   there's one to fill, and what was entered as it's sent, so Volant can offer
   to keep it in the system's own password store. Nothing is filled in until
   the person asks for it. */
(function () {
  'use strict';
  const post = (kind, ...rest) => { try { webkit.messageHandlers.canardLogins.postMessage([kind, location.origin, ...rest].join('\n')); } catch {} };
  const shown = (el) => el.getClientRects().length > 0 && !el.disabled;
  const secrets = (root) => [...root.querySelectorAll('input[type=password]')];
  // The name that goes with a password: the field marked as such, or the last one before it.
  const nameFor = (secret) => {
    const root = secret.form || document;
    const fields = [...root.querySelectorAll('input')].filter((i) => /^(text|email|tel|)$/.test(i.getAttribute('type') || ''));
    const before = fields.filter((i) => shown(i) && i.compareDocumentPosition(secret) & 4);
    return fields.find((i) => /username|email/.test(i.autocomplete)) || before.pop() || null;
  };
  let known = false, last = '';
  const look = () => {
    const now = secrets(document).some(shown);
    if (now !== known) { known = now; post(now ? 'form' : 'none'); }
  };
  const sent = (root) => {
    const filled = secrets(root).filter((s) => s.value);
    if (!filled.length) return;
    // A new password, where one's being chosen; else the one that was asked for.
    const secret = filled.find((s) => /new-password/.test(s.autocomplete)) || (filled.length > 2 ? filled[1] : filled[0]);
    const name = nameFor(secret)?.value.trim() || '';
    if (/\n/.test(name + secret.value) || last === name + '\n' + secret.value) return;
    last = name + '\n' + secret.value;
    post('sent', name, secret.value);
  };
  const quiet = { capture: true, passive: true };
  addEventListener('submit', (e) => { if (e.isTrusted) sent(e.target); }, quiet);
  // Many pages sign in without a form being sent.
  addEventListener('keydown', (e) => { if (e.isTrusted && e.key === 'Enter' && e.target?.type === 'password') sent(e.target.form || document); }, quiet);
  addEventListener('click', (e) => {
    const b = e.isTrusted && e.target instanceof Element && e.target.closest('button,input[type=submit],[role=button]');
    if (b && known) sent(b.form || document);
  }, quiet);
  let due = 0;
  const soon = () => { due ||= setTimeout(() => { due = 0; look(); }, 250); };
  const start = () => { look(); new MutationObserver(soon).observe(document.documentElement, { childList: true, subtree: true, attributes: true, attributeFilter: ['type', 'style', 'class', 'hidden'] }); };
  if (document.readyState === 'loading') addEventListener('DOMContentLoaded', start, { once: true }); else start();
  // Back to a page the engine kept as it was: it speaks up again.
  addEventListener('pageshow', (e) => { if (e.persisted) { known = false; last = ''; look(); } });
  window.canardFill = (origin, name, secret) => {
    if (location.origin !== origin) return 'elsewhere';
    const at = secrets(document).filter(shown);
    if (!at.length) return 'none';
    const put = (el, value) => {
      if (!el || !value) return;
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(el, value);
      for (const kind of ['input', 'change']) el.dispatchEvent(new Event(kind, { bubbles: true }));
    };
    put(nameFor(at[0]), name);
    put(at[0], secret);
    at[0].focus();
    return 'filled';
  };
})();
