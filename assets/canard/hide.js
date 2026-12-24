/* Hides the elements the filters name on this site. An adopted style sheet is
   in force before anything is drawn and isn't refused by a page's own content
   policy; a <style> element would be. One rule per selector, so a selector the
   engine can't read only loses itself. */
(function (hide) {
  'use strict';
  const css = hide.map((s) => s + '{display:none!important}').join('\n');
  let put;
  try {
    const sheet = new CSSStyleSheet();
    sheet.replaceSync(css);
    put = () => {
      if (!document.adoptedStyleSheets.includes(sheet)) document.adoptedStyleSheets = [...document.adoptedStyleSheets, sheet];
    };
    put();
  } catch {
    // Engines before 2023 can't adopt a sheet made by a script.
    const style = document.createElement('style');
    style.textContent = css;
    put = () => { if (!style.isConnected) document.documentElement?.append(style); };
    if (document.documentElement) put();
  }
  // A page that sets its own list drops ours: put it back.
  document.addEventListener('DOMContentLoaded', put, { once: true });
  addEventListener('load', put, { once: true });
})
