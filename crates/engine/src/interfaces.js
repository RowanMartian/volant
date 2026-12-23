// The rest of the DOM's interfaces, after prelude.js: form validation, SVG's
// geometry objects, navigator's and window's smaller parts, and members that
// scripts look for on prototypes (consent managers and error reporters save
// the originals with getOwnPropertyDescriptor before pages can change them).
;(function (g) {
  'use strict'
  const noop = () => {}
  const doc = g.document
  const P = n => g[n] && g[n].prototype
  // The original's value wins: only what's missing is added.
  const get = (o, k, get, set) => { if (o && !Object.prototype.hasOwnProperty.call(o, k)) Object.defineProperty(o, k, { get, set, configurable: true, enumerable: true }) }
  const put = (o, k, get, set) => { if (o) Object.defineProperty(o, k, { get, set, configurable: true, enumerable: true }) }
  const methods = (o, m) => { if (o) for (const k of Object.keys(m)) Object.defineProperty(o, k, { value: m[k], writable: true, configurable: true, enumerable: true }) }
  const consts = (C, m) => { for (const k in m) for (const o of [C, C.prototype]) if (!(k in o)) Object.defineProperty(o, k, { value: m[k], enumerable: true }) }
  const illegal = () => { throw new TypeError('Illegal constructor') }
  const tag = C => { Object.defineProperty(C.prototype, Symbol.toStringTag, { value: C.name, configurable: true }); Object.defineProperty(g, C.name, { value: C, writable: true, configurable: true, enumerable: false }); return C }
  // An interface scripts can name but not construct.
  const named = (name, parent) => {
    if (g[name]) return g[name]
    const C = { [name]: function () { illegal() } }[name]
    C.prototype = Object.create(parent ? parent.prototype : Object.prototype, { constructor: { value: C, writable: true, configurable: true } })
    if (parent) Object.setPrototypeOf(C, parent)
    return tag(C)
  }
  const err = (m, n) => new DOMException(m, n)
  const refuse = (m, n) => Promise.reject(err(m, n || 'NotAllowedError'))
  // State per object, kept out of scripts' sight.
  const slots = new WeakMap()
  const of = o => { let s = slots.get(o); if (!s) slots.set(o, (s = {})); return s }

  // ------------------------------------------------- members kept on instances
  // Fields an object holds itself, also there on its prototype: reading one
  // through the prototype's getter gives the object's own.
  const mirror = (C, keys) => {
    if (!C) return
    for (const k of keys.split(' ')) {
      if (Object.prototype.hasOwnProperty.call(C.prototype, k)) continue
      Object.defineProperty(C.prototype, k, {
        get() { const d = this == null ? undefined : Object.getOwnPropertyDescriptor(this, k); return d ? ('value' in d ? d.value : d.get.call(this)) : undefined },
        // (That's how the objects are filled in.)
        set(v) { Object.defineProperty(this, k, { value: v, writable: true, enumerable: true, configurable: true }) },
        configurable: true, enumerable: true,
      })
    }
  }
  mirror(g.NodeList, 'length')
  mirror(g.IntersectionObserverEntry, 'time rootBounds boundingClientRect intersectionRect isIntersecting isVisible intersectionRatio target')
  mirror(g.IntersectionObserver, 'root rootMargin thresholds')
  mirror(g.MutationRecord, 'type target addedNodes removedNodes previousSibling nextSibling attributeName attributeNamespace oldValue')
  mirror(g.ResizeObserverEntry, 'target contentRect contentBoxSize borderBoxSize devicePixelContentBoxSize')
  mirror(g.ResizeObserverSize, 'inlineSize blockSize')
  mirror(g.History, 'length scrollRestoration state')
  mirror(g.Screen, 'availWidth availHeight width height colorDepth pixelDepth')
  if (g.IntersectionObserver) get(P('IntersectionObserver'), 'scrollMargin', () => '0px 0px 0px 0px')
  // NodeList's own iteration (the engine's lists are arrays underneath).
  for (const k of ['entries', 'keys', 'values', 'forEach']) methods(P('NodeList'), { [k]: Array.prototype[k] })
  // Mixins: the parent and child members on every interface that has them.
  const copy = (from, to, keys) => {
    if (!from || !to) return
    for (const k of keys.split(' ')) {
      if (Object.prototype.hasOwnProperty.call(to, k)) continue
      let o = from, d
      while (o && !(d = Object.getOwnPropertyDescriptor(o, k))) o = Object.getPrototypeOf(o)
      if (d) Object.defineProperty(to, k, Object.assign(d, { configurable: true }))
    }
  }
  copy(P('Element'), P('DocumentFragment'), 'children firstElementChild lastElementChild childElementCount append prepend replaceChildren querySelector querySelectorAll')
  copy(P('Document'), P('DocumentFragment'), 'getElementById')
  copy(P('Element'), P('CharacterData'), 'after before remove replaceWith nextElementSibling previousElementSibling')
  copy(P('Element'), P('DocumentType'), 'after before remove replaceWith')
  get(P('Node'), 'baseURI', function () { return (this.nodeType === 9 ? this : this.ownerDocument || doc).baseURI })
  put(P('Node'), 'baseURI', Object.getOwnPropertyDescriptor(P('Node'), 'baseURI').get)
  // What SVG and MathML elements share with HTML's.
  for (const n of ['SVGElement', 'MathMLElement']) copy(P('HTMLElement'), P(n), 'dataset autofocus nonce tabIndex focus blur style')
  // Described as getters, as in browsers (Object.getOwnPropertyDescriptor looks here).
  for (const k of ['document', 'window', 'top', 'location']) if (k in g) {
    const d = Object.getOwnPropertyDescriptor({ get [k]() { return g[k] }, set [k](v) { g[k] = v } }, k)
    Object.defineProperty(g, '\0get:' + k, { value: d.get })
    if (k === 'location') Object.defineProperty(g, '\0set:' + k, { value: d.set })
  }
  // The window's own flags are getters, as in browsers.
  for (const [k, v] of [['closed', false], ['length', 0]]) if (Object.getOwnPropertyDescriptor(g, k)?.value === v) {
    let now = v
    Object.defineProperty(g, k, { get() { return now }, set: k === 'closed' ? undefined : x => { now = x }, configurable: true, enumerable: true })
  }

  // ---------------------------------------------------------------- events
  const M = P('MouseEvent')
  if (M) {
    get(M, 'x', function () { return this.clientX }); get(M, 'y', function () { return this.clientY })
    get(M, 'fromElement', function () { return this.type === 'mouseout' || this.type === 'mouseleave' ? this.target : this.relatedTarget })
    get(M, 'toElement', function () { return this.type === 'mouseout' || this.type === 'mouseleave' ? this.relatedTarget : this.target })
    methods(P('PointerEvent'), { getCoalescedEvents() { return [] }, getPredictedEvents() { return [] } })
    get(P('WheelEvent'), 'wheelDeltaX', function () { return Math.round(-3 * this.deltaX) })
    get(P('WheelEvent'), 'wheelDeltaY', function () { return Math.round(-3 * this.deltaY) })
    get(P('WheelEvent'), 'wheelDelta', function () { return this.wheelDeltaY || this.wheelDeltaX })
    consts(g.WheelEvent, { DOM_DELTA_PIXEL: 0, DOM_DELTA_LINE: 1, DOM_DELTA_PAGE: 2 })
    consts(g.KeyboardEvent, { DOM_KEY_LOCATION_STANDARD: 0, DOM_KEY_LOCATION_LEFT: 1, DOM_KEY_LOCATION_RIGHT: 2, DOM_KEY_LOCATION_NUMPAD: 3 })
  }
  // <body> and <frameset> hand the window's own handlers on to the window.
  for (const b of [P('HTMLBodyElement'), P('HTMLFrameSetElement')]) if (b) {
    for (const e of 'afterprint beforeprint beforeunload hashchange languagechange message messageerror offline online pagehide pageshow popstate rejectionhandled storage unhandledrejection unload'.split(' ')) {
      put(b, 'on' + e, function () { return this.ownerDocument === doc ? g['on' + e] ?? null : null }, function (f) { if (this.ownerDocument === doc) g['on' + e] = typeof f === 'function' ? f : null })
    }
  }

  // ------------------------------------------------------- elements
  const E = P('Element'), H = P('HTMLElement')
  const str = (o, k, a, dflt = '') => get(o, k, function () { return this.getAttribute(a) ?? dflt }, function (v) { this.setAttribute(a, String(v)) })
  methods(E, {
    checkVisibility(o) {
      o = o || {}
      if (!this.isConnected) return false
      const seen = o.checkOpacity || o.opacityProperty
      for (let e = this; e && e.nodeType === 1; e = e.parentElement) {
        const s = getComputedStyle(e)
        if (s.display === 'none' || (e === this && s.display === 'contents')) return false
        if (seen && s.opacity === '0') return false
        if (e === this && (o.checkVisibilityCSS || o.visibilityProperty) && s.visibility !== 'visible') return false
      }
      return true
    },
    scrollIntoViewIfNeeded(center) {
      const r = this.getBoundingClientRect()
      if (r.top < 0 || r.bottom > g.innerHeight) this.scrollIntoView({ block: center === false ? 'nearest' : 'center' })
    },
    requestPointerLock() { setTimeout(() => doc.dispatchEvent(new Event('pointerlockerror', { bubbles: true })), 0); return refuse('Pointer lock is not available.', 'NotSupportedError') },
    hasPointerCapture() { return false },
  })
  get(E, 'currentCSSZoom', () => 1)
  get(E, 'part', function () { return __tokenList(this, 'part') }, function (v) { this.setAttribute('part', String(v)) })
  const three = (k, a, on, off) => get(H, k, function () {
    for (let e = this; e && e.nodeType === 1; e = e.parentElement) { const v = (e.getAttribute(a) ?? '-').toLowerCase(); if (v === '' || v === on) return true; if (v === off) return false }
    return true
  }, function (v) { this.setAttribute(a, v ? on : off) })
  three('translate', 'translate', 'yes', 'no')
  three('spellcheck', 'spellcheck', 'true', 'false')
  put(H, 'contentEditable', function () { const v = this.getAttribute('contenteditable'); return v === null ? 'inherit' : v === '' ? 'true' : /^(true|false|plaintext-only)$/i.test(v) ? v.toLowerCase() : 'inherit' },
    function (v) {
      v = String(v).toLowerCase()
      if (v === 'inherit') this.removeAttribute('contenteditable')
      else if (v === 'true' || v === 'false' || v === 'plaintext-only') this.setAttribute('contenteditable', v)
      else throw err("The value provided ('" + v + "') is not one of 'true', 'false', 'plaintext-only', or 'inherit'.", 'SyntaxError')
    })
  get(H, 'autocapitalize', function () { const v = (this.getAttribute('autocapitalize') || '').toLowerCase(); return v === 'off' ? 'none' : v === 'on' ? 'sentences' : /^(none|sentences|words|characters)$/.test(v) ? v : v ? 'sentences' : '' }, function (v) { this.setAttribute('autocapitalize', String(v)) })
  for (const n of ['HTMLImageElement', 'HTMLLinkElement', 'HTMLScriptElement']) get(P(n), 'fetchPriority', function () { const v = (this.getAttribute('fetchpriority') || '').toLowerCase(); return v === 'high' || v === 'low' ? v : 'auto' }, function (v) { this.setAttribute('fetchpriority', String(v)) })
  // An image's address in use: its src, or what its srcset names first.
  get(P('HTMLImageElement'), 'currentSrc', function () {
    if (this.hasAttribute('src')) return this.src
    const s = /^[\s,]*(\S+?),?(?:\s|$)/.exec(this.getAttribute('srcset') || '')
    return s ? __resolve(s[1]) : ''
  })
  get(P('HTMLImageElement'), 'x', function () { return Math.round(this.getBoundingClientRect().left + g.scrollX) })
  get(P('HTMLImageElement'), 'y', function () { return Math.round(this.getBoundingClientRect().top + g.scrollY) })
  const D = P('HTMLDialogElement')
  if (D) {
    get(D, 'returnValue', function () { return of(this).answer || '' }, function (v) { of(this).answer = String(v) })
    get(D, 'closedBy', function () { const v = (this.getAttribute('closedby') || '').toLowerCase(); return /^(any|closerequest|none)$/.test(v) ? v : 'none' }, function (v) { this.setAttribute('closedby', String(v)) })
    const close = D.close
    if (typeof close === 'function') methods(D, {
      close(v) { if (v !== undefined && this.hasAttribute('open')) of(this).answer = String(v); return close.call(this) },
      requestClose(v) { if (this.hasAttribute('open') && this.dispatchEvent(new Event('cancel', { cancelable: true }))) this.close(v) },
    })
  }
  for (const n of ['HTMLFrameElement', 'HTMLObjectElement']) { get(P(n), 'contentDocument', () => null); get(P(n), 'contentWindow', () => null) }
  for (const n of ['HTMLIFrameElement', 'HTMLEmbedElement', 'HTMLObjectElement']) if (P(n) && !P(n).getSVGDocument) methods(P(n), { getSVGDocument() { return null } })

  // ------------------------------------------------------------------ forms
  {
    const LISTED = 'button, fieldset, input, object, output, select, textarea'
    class ValidityState {
      constructor(el) { of(this).el = el }
      get valueMissing() { return flaws(of(this).el).valueMissing }
      get typeMismatch() { return flaws(of(this).el).typeMismatch }
      get patternMismatch() { return flaws(of(this).el).patternMismatch }
      get tooLong() { return flaws(of(this).el).tooLong }
      get tooShort() { return flaws(of(this).el).tooShort }
      get rangeUnderflow() { return flaws(of(this).el).rangeUnderflow }
      get rangeOverflow() { return flaws(of(this).el).rangeOverflow }
      get stepMismatch() { return flaws(of(this).el).stepMismatch }
      get badInput() { return false }
      get customError() { return flaws(of(this).el).customError }
      get valid() { const f = flaws(of(this).el); for (const k in f) if (f[k]) return false; return true }
    }
    for (const k of Object.getOwnPropertyNames(ValidityState.prototype)) if (k !== 'constructor') Object.defineProperty(ValidityState.prototype, k, { enumerable: true })
    tag(ValidityState)
    const EMAIL = /^[a-zA-Z0-9.!#$%&'*+\/=?^_`{|}~-]+@[a-zA-Z0-9](?:[a-zA-Z0-9-]{0,61}[a-zA-Z0-9])?(?:\.[a-zA-Z0-9](?:[a-zA-Z0-9-]{0,61}[a-zA-Z0-9])?)*$/
    const DAY = 86400000
    // A value of a numeric or date type as a number (null if it isn't one).
    const number = (type, v) => {
      let m
      switch (type) {
        case 'number': case 'range': return /^-?(\d+(\.\d+)?|\.\d+)(e[-+]?\d+)?$/i.test(v) && isFinite(v) ? +v : null
        case 'date': m = /^(\d{4,})-(\d\d)-(\d\d)$/.exec(v); return m && whole(+m[1], +m[2], +m[3]) ? Date.UTC(+m[1], m[2] - 1, +m[3]) : null
        case 'month': m = /^(\d{4,})-(\d\d)$/.exec(v); return m && m[2] >= 1 && m[2] <= 12 ? (m[1] - 1970) * 12 + (m[2] - 1) : null
        case 'week': {
          m = /^(\d{4,})-W(\d\d)$/.exec(v)
          if (!m || m[2] < 1 || m[2] > 53) return null
          const jan4 = Date.UTC(+m[1], 0, 4)
          return jan4 - ((new Date(jan4).getUTCDay() + 6) % 7) * DAY + (m[2] - 1) * 7 * DAY
        }
        case 'time': m = /^(\d\d):(\d\d)(?::(\d\d)(?:\.(\d{1,3}))?)?$/.exec(v); return m && m[1] < 24 && m[2] < 60 && (m[3] || 0) < 60 ? ((+m[1] * 60 + +m[2]) * 60 + +(m[3] || 0)) * 1000 + +((m[4] || '').padEnd(3, '0')) : null
        case 'datetime-local': { const [d, t] = v.split(/[T ]/); if (!t) return null; const a = number('date', d), b = number('time', t); return a === null || b === null ? null : a + b }
      }
      return null
    }
    const whole = (y, m, d) => m >= 1 && m <= 12 && d >= 1 && d <= new Date(Date.UTC(y, m, 0)).getUTCDate()
    const pad = (n, w = 2) => String(n).padStart(w, '0')
    const written = (type, n) => {
      const d = new Date(n)
      switch (type) {
        case 'date': return pad(d.getUTCFullYear(), 4) + '-' + pad(d.getUTCMonth() + 1) + '-' + pad(d.getUTCDate())
        case 'month': return pad(1970 + Math.floor(n / 12), 4) + '-' + pad(((n % 12) + 12) % 12 + 1)
        case 'week': { const th = new Date(n + 3 * DAY), y = th.getUTCFullYear(); return pad(y, 4) + '-W' + pad(Math.floor((th - Date.UTC(y, 0, 1)) / DAY / 7) + 1) }
        case 'time': return pad(d.getUTCHours()) + ':' + pad(d.getUTCMinutes()) + (d.getUTCSeconds() || d.getUTCMilliseconds() ? ':' + pad(d.getUTCSeconds()) + (d.getUTCMilliseconds() ? '.' + pad(d.getUTCMilliseconds(), 3) : '') : '')
        case 'datetime-local': return written('date', n) + 'T' + written('time', n)
      }
      return String(+n.toPrecision(15))
    }
    // How far one step goes, and the step a type takes when none is given.
    const STEP = { number: [1, 1], range: [1, 1], date: [DAY, 1], month: [1, 1], week: [7 * DAY, 1], time: [1000, 60], 'datetime-local': [1000, 60] }
    const stepOf = el => {
      const [scale, dflt] = STEP[el.type], s = el.getAttribute('step')
      if (s !== null && s.trim().toLowerCase() === 'any') return null
      const n = s === null ? NaN : parseFloat(s)
      return (n > 0 ? n : dflt) * scale
    }
    const limit = (el, k) => { const v = el.getAttribute(k); const n = v === null ? null : number(el.type, v); return n === null && el.type === 'range' ? (k === 'min' ? 0 : 100) : n }
    const baseOf = el => limit(el, 'min') ?? number(el.type, el.getAttribute('value') || '') ?? (el.type === 'week' ? -259200000 : 0)
    const willValidate = el => {
      const t = el.localName
      if (t === 'fieldset' || t === 'output' || t === 'object') return false
      if (t === 'button' && el.type !== 'submit') return false
      if (t === 'input' && /^(hidden|reset|button)$/.test(el.type)) return false
      if ((t === 'input' || t === 'textarea') && el.readOnly) return false
      return !disabled(el) && !el.closest('datalist')
    }
    const disabled = el => {
      if (el.hasAttribute('disabled')) return true
      for (let f = el.parentElement; f; f = f.parentElement) {
        if (f.localName !== 'fieldset' || !f.hasAttribute('disabled')) continue
        const l = Array.prototype.find.call(f.children, c => c.localName === 'legend')
        if (!l || !l.contains(el)) return true
      }
      return false
    }
    const group = el => {
      const name = el.getAttribute('name')
      if (!name) return [el]
      const root = el.form || el.getRootNode()
      return Array.prototype.filter.call(root.querySelectorAll('input[type=radio i]'), r => r.getAttribute('name') === name && r.form === el.form)
    }
    const flaws = el => {
      const f = { valueMissing: false, typeMismatch: false, patternMismatch: false, tooLong: false, tooShort: false, rangeUnderflow: false, rangeOverflow: false, stepMismatch: false, customError: !!of(el).message }
      const t = el.localName
      if (t === 'select') {
        if (el.required) {
          const o = el.options[el.selectedIndex]
          // (A placeholder: the first option of a one-line list, with no value.)
          f.valueMissing = el.multiple ? !Array.prototype.some.call(el.options, x => x.selected && !x.disabled) : !o || (o === el.options[0] && o.value === '' && o.parentNode === el && !(el.size > 1))
        }
        return f
      }
      if (t !== 'input' && t !== 'textarea') return f
      const type = t === 'input' ? el.type : 'textarea', v = String(el.value)
      if (el.required && !el.readOnly) {
        if (type === 'checkbox') f.valueMissing = !el.checked
        else if (type === 'radio') f.valueMissing = !group(el).some(r => r.checked)
        else if (type === 'file') f.valueMissing = !el.files || !el.files.length
        else if (!/^(range|color|hidden|submit|image|reset|button)$/.test(type)) f.valueMissing = v === ''
      } else if (type === 'radio' && !el.checked) {
        const all = group(el)
        f.valueMissing = all.some(r => r.required) && !all.some(r => r.checked)
      }
      if (v === '') return f
      if (type === 'email') f.typeMismatch = !(el.multiple ? v.split(',').map(x => x.trim()) : [v]).every(x => EMAIL.test(x))
      else if (type === 'url') { try { new URL(v) } catch (_) { f.typeMismatch = true } }
      if (/^(text|search|url|tel|email|password)$/.test(type)) {
        const p = el.getAttribute('pattern')
        if (p) {
          let re = null
          try { re = new RegExp('^(?:' + p + ')$', 'v') } catch (_) { try { re = new RegExp('^(?:' + p + ')$', 'u') } catch (_) {} }
          if (re) f.patternMismatch = !(type === 'email' && el.multiple ? v.split(',').map(x => x.trim()) : [v]).every(x => re.test(x))
        }
      }
      // (Only what somebody typed counts as too long or short.)
      if (/^(text|search|url|tel|email|password|textarea)$/.test(type) && el === doc.activeElement) {
        const min = el.minLength, max = el.maxLength
        if (min > 0 && v.length < min) f.tooShort = true
        if (max >= 0 && v.length > max) f.tooLong = true
      }
      if (STEP[type]) {
        const n = number(type, v)
        if (n !== null) {
          const lo = limit(el, 'min'), hi = limit(el, 'max')
          if (type === 'time' && lo !== null && hi !== null && lo > hi) f.rangeUnderflow = f.rangeOverflow = n > hi && n < lo
          else { f.rangeUnderflow = lo !== null && n < lo; f.rangeOverflow = hi !== null && n > hi }
          const s = stepOf(el)
          if (s !== null) { const k = (n - baseOf(el)) / s; f.stepMismatch = Math.abs(k - Math.round(k)) > 1e-7 * Math.max(1, Math.abs(k)) }
        }
      }
      return f
    }
    const message = el => {
      if (!willValidate(el)) return ''
      const f = flaws(el)
      if (f.customError) return of(el).message
      if (f.valueMissing) return el.type === 'checkbox' ? 'Select this checkbox' : el.type === 'radio' ? 'Select one of these options' : el.localName === 'select' ? 'Select an item in the list' : 'Fill out this field'
      if (f.typeMismatch) return el.type === 'email' ? 'Enter an email address' : 'Enter a URL'
      if (f.patternMismatch) return el.title ? 'Match the requested format: ' + el.title : 'Match the requested format'
      if (f.tooShort) return 'Use at least ' + el.minLength + ' characters'
      if (f.tooLong) return 'Use no more than ' + el.maxLength + ' characters'
      if (f.rangeUnderflow) return 'Value must be greater than or equal to ' + el.min
      if (f.rangeOverflow) return 'Value must be less than or equal to ' + el.max
      if (f.stepMismatch) return 'Enter a valid value'
      return ''
    }
    const check = el => {
      if (!willValidate(el) || el.validity.valid) return true
      el.dispatchEvent(new Event('invalid', { cancelable: true }))
      return false
    }
    const labels = el => {
      const id = el.id, root = el.getRootNode()
      const all = root.querySelectorAll ? root.querySelectorAll('label') : []
      const list = Array.prototype.filter.call(all, l => control(l) === el)
      return Object.setPrototypeOf(list, P('NodeList'))
    }
    const LABELABLE = /^(button|input|meter|output|progress|select|textarea)$/
    const labelable = e => LABELABLE.test(e.localName) && !(e.localName === 'input' && e.type === 'hidden')
    const control = l => {
      if (l.hasAttribute('for')) { const r = l.getRootNode(), e = r.getElementById ? r.getElementById(l.getAttribute('for')) : null; return e && labelable(e) ? e : null }
      return Array.prototype.find.call(l.querySelectorAll('button, input, meter, output, progress, select, textarea'), labelable) || null
    }
    for (const n of ['HTMLButtonElement', 'HTMLFieldSetElement', 'HTMLInputElement', 'HTMLObjectElement', 'HTMLOutputElement', 'HTMLSelectElement', 'HTMLTextAreaElement']) {
      const p = P(n)
      if (!p) continue
      put(p, 'willValidate', function () { return willValidate(this) })
      put(p, 'validity', function () { const s = of(this); return s.validity || (s.validity = new ValidityState(this)) })
      put(p, 'validationMessage', function () { return message(this) })
      methods(p, {
        checkValidity() { return check(this) },
        reportValidity() { const ok = check(this); if (!ok && this.focus) this.focus(); return ok },
        setCustomValidity(m) { of(this).message = String(m).replace(/\r\n?/g, '\n') },
      })
    }
    for (const n of ['HTMLButtonElement', 'HTMLInputElement', 'HTMLMeterElement', 'HTMLOutputElement', 'HTMLProgressElement', 'HTMLSelectElement', 'HTMLTextAreaElement']) get(P(n), 'labels', function () { return n === 'HTMLInputElement' && this.type === 'hidden' ? null : labels(this) })
    put(P('HTMLLabelElement'), 'control', function () { return control(this) })
    const owned = form => Array.prototype.filter.call(form.elements, e => e.matches(LISTED))
    methods(P('HTMLFormElement'), {
      checkValidity() { let ok = true; for (const e of owned(this)) if (!check(e)) ok = false; return ok },
      reportValidity() { let first = null; for (const e of owned(this)) if (!check(e) && !first) first = e; if (first && first.focus) first.focus(); return !first },
    })
    get(P('HTMLFormElement'), 'length', function () { return this.elements.length })
    get(P('HTMLFieldSetElement'), 'type', () => 'fieldset')
    get(P('HTMLOutputElement'), 'type', () => 'output')

    const I = P('HTMLInputElement'), T = P('HTMLTextAreaElement'), S = P('HTMLSelectElement'), O = P('HTMLOptionElement')
    const none = () => Object.create(g.FileList.prototype, { length: { value: 0 } })
    put(I, 'files', function () { if (this.type !== 'file') return null; const s = of(this); return s.files || (s.files = none()) }, function (v) { if (this.type === 'file' && v && 'length' in v) of(this).files = v })
    get(I, 'indeterminate', function () { return !!of(this).mixed }, function (v) { of(this).mixed = !!v })
    get(I, 'list', function () { const id = this.getAttribute('list'), r = this.getRootNode(), e = id && r.getElementById ? r.getElementById(id) : null; return e && e.localName === 'datalist' ? e : null })
    get(I, 'valueAsDate', function () { const n = /^(date|month|week|time)$/.test(this.type) ? number(this.type, this.value) : null; return n === null ? null : new Date(this.type === 'month' ? Date.UTC(1970, n, 1) : n) },
      function (d) {
        if (!/^(date|month|week|time)$/.test(this.type)) throw err('This input element does not support Date values.', 'InvalidStateError')
        if (d === null) { this.value = ''; return }
        if (!(d instanceof Date)) throw new TypeError('The provided value is not a Date.')
        this.value = isNaN(d) ? '' : written(this.type, this.type === 'month' ? (d.getUTCFullYear() - 1970) * 12 + d.getUTCMonth() : this.type === 'week' ? +d - ((d.getUTCDay() + 6) % 7) * DAY : this.type === 'time' ? ((+d % DAY) + DAY) % DAY : +d)
      })
    const step = (el, by) => {
      if (!STEP[el.type]) throw err('This form element is not steppable.', 'InvalidStateError')
      const s = stepOf(el)
      if (s === null) throw err('This form element does not have an allowed value step.', 'InvalidStateError')
      const lo = limit(el, 'min'), hi = limit(el, 'max'), base = baseOf(el)
      if (lo !== null && hi !== null && lo > hi) return
      let n = number(el.type, el.value) ?? 0
      const was = n, k = (n - base) / s, off = Math.abs(k - Math.round(k)) > 1e-7
      if (off) n = base + (by < 0 ? Math.floor(k) + by + 1 : Math.ceil(k) + by - 1) * s
      else n += by * s
      if (lo !== null && n < lo) n = base + Math.ceil((lo - base) / s - 1e-9) * s
      if (hi !== null && n > hi) n = base + Math.floor((hi - base) / s + 1e-9) * s
      if ((by < 0 && n > was) || (by > 0 && n < was)) return
      el.value = written(el.type, n)
    }
    methods(I, { stepUp(n = 1) { step(this, n | 0) }, stepDown(n = 1) { step(this, -(n | 0)) } })
    for (const p of [I, T]) if (p) {
      methods(p, {
        setRangeText(text, from, to, mode) {
          const v = this.value, n = v.length
          if (arguments.length === 1) { from = this.selectionStart; to = this.selectionEnd }
          from = Math.min(from >>> 0, n); to = Math.min(to >>> 0, n)
          if (from > to) throw err('The start position is after the end position.', 'IndexSizeError')
          text = String(text)
          const at = this.selectionStart
          this.value = v.slice(0, from) + text + v.slice(to)
          const end = from + text.length
          const put = mode === 'select' ? [from, end] : mode === 'start' ? [from, from] : mode === 'end' ? [end, end] : at > to ? [at + end - to, at + end - to] : at > from ? [end, end] : [at, at]
          this.setSelectionRange(put[0], put[1])
        },
        showPicker() { throw err('Showing a picker needs a click.', 'NotAllowedError') },
      })
      get(p, 'selectionDirection', () => 'none', noop)
    }
    get(T, 'type', () => 'textarea')
    get(T, 'textLength', function () { return this.value.length })
    if (S) {
      get(S, 'length', function () { return this.options.length }, function (n) {
        n = n >>> 0
        const o = this.options
        if (n > 100000) return
        for (let i = o.length; i < n; i++) this.appendChild(this.ownerDocument.createElement('option'))
        for (const x of Array.from(o).slice(n)) x.remove()
      })
      get(S, 'selectedOptions', function () { return Object.setPrototypeOf(Array.prototype.filter.call(this.options, o => o.selected), g.HTMLCollection.prototype) })
      const remove = E.remove
      methods(S, {
        item(i) { return this.options[i >>> 0] ?? null },
        namedItem(k) { k = String(k); return Array.prototype.find.call(this.options, o => o.id === k || o.getAttribute('name') === k) ?? null },
        remove(i) { if (!arguments.length) return remove.call(this); const o = this.options[i | 0]; if (o) o.remove() },
        showPicker() { throw err('Showing a picker needs a click.', 'NotAllowedError') },
      })
    }
    get(O, 'index', function () { const s = this.closest('select'); return s ? Math.max(0, Array.prototype.indexOf.call(s.options, this)) : 0 })
    get(P('HTMLProgressElement'), 'position', function () { return this.hasAttribute('value') ? Math.min(1, this.value / this.max) : -1 })
    get(P('HTMLMapElement'), 'areas', function () { return this.querySelectorAll('area') })
    get(P('HTMLLegendElement'), 'form', function () { const f = this.parentNode; return f && f.localName === 'fieldset' ? f.form : null })
    get(P('HTMLDataListElement'), 'options', function () { return this.querySelectorAll('option') })
  }

  // -------------------------------------------------------------------- SVG
  if (g.SVGElement && g.DOMMatrix) {
    const NS = 'http://www.w3.org/2000/svg'
    const svg = P('SVGElement'), G = P('SVGGraphicsElement')
    // SVGGeometryElement and the text interfaces sit between the element's own and SVGGraphicsElement.
    const between = (name, parent, kids) => {
      const C = named(name, parent)
      for (const k of kids) if (g[k]) { Object.setPrototypeOf(g[k].prototype, C.prototype); Object.setPrototypeOf(g[k], C) }
      return C
    }
    const Geometry = between('SVGGeometryElement', g.SVGGraphicsElement, ['SVGPathElement', 'SVGCircleElement', 'SVGRectElement', 'SVGLineElement', 'SVGPolygonElement', 'SVGPolylineElement', 'SVGEllipseElement'])
    const TextContent = between('SVGTextContentElement', g.SVGGraphicsElement, ['SVGTextPathElement'])
    between('SVGTextPositioningElement', TextContent, ['SVGTextElement', 'SVGTSpanElement'])
    between('SVGGradientElement', g.SVGElement, ['SVGLinearGradientElement', 'SVGRadialGradientElement'])
    between('SVGAnimationElement', g.SVGElement, ['SVGAnimateElement', 'SVGAnimateMotionElement', 'SVGAnimateTransformElement', 'SVGSetElement'])
    for (const k of ['getTotalLength', 'isPointInFill', 'getPointAtLength']) {
      const d = Object.getOwnPropertyDescriptor(G, k)
      if (d) { Object.defineProperty(Geometry.prototype, k, d); delete G[k] }
    }
    for (const k of ['createSVGPoint', 'createSVGMatrix']) {
      const d = Object.getOwnPropertyDescriptor(G, k)
      if (d) { Object.defineProperty(P('SVGSVGElement'), k, d); delete G[k] }
    }
    const root = e => { let s = null; for (let p = e.parentNode; p && p.nodeType === 1 && p.namespaceURI === NS; p = p.parentNode) if (p.localName === 'svg') { s = p; break } return s }
    get(svg, 'ownerSVGElement', function () { return root(this) })
    get(svg, 'viewportElement', function () { return root(this) })
    get(G, 'nearestViewportElement', function () { return root(this) })
    get(G, 'farthestViewportElement', function () { let s = root(this), n; while (s && (n = root(s))) s = n; return s })
    // Lengths: a number with a unit, kept in the attribute.
    const UNITS = ['', '', '%', 'em', 'ex', 'px', 'cm', 'mm', 'in', 'pt', 'pc']
    const PX = { '': 1, px: 1, cm: 96 / 2.54, mm: 96 / 25.4, in: 96, pt: 4 / 3, pc: 16 }
    const read = v => { const m = /^\s*([-+]?(?:\d+\.?\d*|\.\d+)(?:e[-+]?\d+)?)\s*(%|[a-z]*)\s*$/i.exec(v || ''); return m ? [+m[1], m[2].toLowerCase()] : [0, ''] }
    class SVGLength {
      constructor() { illegal() }
      get _p() { const s = of(this); return read(s.el.getAttribute(s.a) ?? s.d) }
      get unitType() { return Math.max(1, UNITS.indexOf(this._p[1], 1)) }
      get valueInSpecifiedUnits() { return this._p[0] }
      set valueInSpecifiedUnits(v) { this.valueAsString = String(+v) + this._p[1] }
      get valueAsString() { const [n, u] = this._p; return n + u }
      set valueAsString(v) { const s = of(this); s.el.setAttribute(s.a, String(v)) }
      get value() {
        const [n, u] = this._p, s = of(this)
        if (u in PX) return n * PX[u]
        if (u === 'em' || u === 'ex') return n * (parseFloat(getComputedStyle(s.el).fontSize) || 16) * (u === 'ex' ? 0.5 : 1)
        const [w, h] = viewport(s.el)
        return (n / 100) * (s.dir === 'x' ? w : s.dir === 'y' ? h : Math.sqrt((w * w + h * h) / 2))
      }
      set value(v) { this.valueAsString = String(+v) }
      newValueSpecifiedUnits(t, v) { this.valueAsString = String(+v) + (UNITS[t] || '') }
      convertToSpecifiedUnits(t) { const u = UNITS[t] || ''; if (u in PX) this.valueAsString = String(this.value / PX[u]) + u }
    }
    consts(SVGLength, { SVG_LENGTHTYPE_UNKNOWN: 0, SVG_LENGTHTYPE_NUMBER: 1, SVG_LENGTHTYPE_PERCENTAGE: 2, SVG_LENGTHTYPE_EMS: 3, SVG_LENGTHTYPE_EXS: 4, SVG_LENGTHTYPE_PX: 5, SVG_LENGTHTYPE_CM: 6, SVG_LENGTHTYPE_MM: 7, SVG_LENGTHTYPE_IN: 8, SVG_LENGTHTYPE_PT: 9, SVG_LENGTHTYPE_PC: 10 })
    tag(SVGLength)
    const viewport = el => { const s = root(el) || el, b = box(s); if (b) return [b[2], b[3]]; const r = s.getBoundingClientRect(); return [r.width, r.height] }
    const box = s => { const v = (s.getAttribute('viewBox') || '').trim().split(/[\s,]+/).map(Number); return v.length === 4 && v.every(isFinite) && v[2] >= 0 && v[3] >= 0 ? v : null }
    const animated = (name, make) => {
      const C = named(name)
      put(C.prototype, 'baseVal', function () { return make(of(this)) }, function (v) { const s = of(this); if (s.write) s.write(v) })
      put(C.prototype, 'animVal', function () { return make(of(this)) })
      return (el, init) => { const o = Object.create(C.prototype); Object.assign(of(o), { el }, init); return o }
    }
    const kept = (el, k, make) => { const s = of(el); s.svg = s.svg || {}; return s.svg[k] || (s.svg[k] = make()) }
    const length = animated('SVGAnimatedLength', s => s.len || (s.len = (() => { const l = Object.create(SVGLength.prototype); Object.assign(of(l), s); return l })()))
    const lengths = (names, list) => {
      for (const n of names) for (const [k, dir, d, a] of list) get(P(n), k, function () { return kept(this, k, () => length(this, { a: a || k, dir, d: d || '0' })) })
    }
    const XY = [['x', 'x'], ['y', 'y']], WH = [['width', 'x'], ['height', 'y']]
    const FULL = [['width', 'x', '100%'], ['height', 'y', '100%']]
    lengths(['SVGSVGElement'], XY.concat(FULL))
    lengths(['SVGRectElement'], XY.concat(WH, [['rx', 'x'], ['ry', 'y']]))
    lengths(['SVGUseElement', 'SVGImageElement', 'SVGForeignObjectElement', 'SVGPatternElement'], XY.concat(WH))
    lengths(['SVGMaskElement', 'SVGFilterElement'], [['x', 'x', '-10%'], ['y', 'y', '-10%'], ['width', 'x', '120%'], ['height', 'y', '120%']])
    lengths(['SVGCircleElement'], [['cx', 'x'], ['cy', 'y'], ['r', 'd']])
    lengths(['SVGEllipseElement'], [['cx', 'x'], ['cy', 'y'], ['rx', 'x'], ['ry', 'y']])
    lengths(['SVGLineElement'], [['x1', 'x'], ['y1', 'y'], ['x2', 'x'], ['y2', 'y']])
    lengths(['SVGLinearGradientElement'], [['x1', 'x'], ['y1', 'y'], ['x2', 'x', '100%'], ['y2', 'y']])
    lengths(['SVGRadialGradientElement'], [['cx', 'x', '50%'], ['cy', 'y', '50%'], ['r', 'd', '50%'], ['fx', 'x', '50%'], ['fy', 'y', '50%'], ['fr', 'd']])
    lengths(['SVGMarkerElement'], [['refX', 'x'], ['refY', 'y'], ['markerWidth', 'x', '3'], ['markerHeight', 'y', '3']])
    lengths(['SVGTextContentElement'], [['textLength', 'x']])
    const num = animated('SVGAnimatedNumber', s => read(s.el.getAttribute(s.a))[0] / (read(s.el.getAttribute(s.a))[1] === '%' ? 100 : 1))
    const numbers = (n, k) => get(P(n), k, function () { return kept(this, k, () => num(this, { a: k, write: v => this.setAttribute(k, String(+v)) })) })
    numbers('SVGGeometryElement', 'pathLength'); numbers('SVGStopElement', 'offset')
    // Lists of points and transforms: read from the attribute when asked, written back when changed.
    const listClass = (name, parse, print, check) => {
      const C = named(name), p = C.prototype
      const items = l => { const s = of(l), t = s.el ? s.el.getAttribute(s.a) || '' : s.text || ''; if (s.items === undefined || t !== s.text) { s.text = t; s.items = parse(t, l) } return s.items }
      const save = l => { const s = of(l); s.text = s.items.map(print).join(' '); if (s.el) s.el.setAttribute(s.a, s.text) }
      const at = (l, i) => { const a = items(l); if ((i >>>= 0) >= a.length) throw err('The index provided (' + i + ') is greater than the maximum bound.', 'IndexSizeError'); return i }
      put(p, 'length', function () { return items(this).length }); put(p, 'numberOfItems', function () { return items(this).length })
      methods(p, {
        getItem(i) { return items(this)[at(this, i)] },
        appendItem(v) { items(this).push((v = check(v, this))); save(this); return v },
        insertItemBefore(v, i) { const a = items(this); a.splice(Math.min(i >>> 0, a.length), 0, (v = check(v, this))); save(this); return v },
        replaceItem(v, i) { i = at(this, i); items(this)[i] = v = check(v, this); save(this); return v },
        removeItem(i) { i = at(this, i); const [v] = items(this).splice(i, 1); save(this); return v },
        initialize(v) { items(this).length = 0; return this.appendItem(v) },
        clear() { items(this).length = 0; save(this) },
      })
      Object.defineProperty(p, Symbol.iterator, { value() { return items(this)[Symbol.iterator]() }, writable: true, configurable: true })
      const seen = { get: (t, k) => typeof k === 'string' && /^\d+$/.test(k) ? items(t)[k] : typeof (k = t[k]) === 'function' ? k.bind(t) : k, has: (t, k) => (typeof k === 'string' && /^\d+$/.test(k) ? +k < items(t).length : k in t) }
      return { make: (el, a) => { const l = Object.create(p); Object.assign(of(l), { el, a }); return new Proxy(l, seen) }, save }
    }
    const pointsOf = listClass('SVGPointList', t => { const n = (t.match(/[-+]?(?:\d+\.?\d*|\.\d+)(?:e[-+]?\d+)?/gi) || []).map(Number), out = []; for (let i = 0; i + 1 < n.length; i += 2) out.push(new DOMPoint(n[i], n[i + 1])); return out },
      p => p.x + ',' + p.y, p => new DOMPoint(p.x, p.y))
    for (const n of ['SVGPolygonElement', 'SVGPolylineElement']) for (const k of ['points', 'animatedPoints']) get(P(n), k, function () { return kept(this, 'points', () => pointsOf.make(this, 'points')) })

    const TYPES = ['', 'matrix', 'translate', 'scale', 'rotate', 'skewX', 'skewY']
    const matrixOf = (name, a) => {
      const m = new DOMMatrix()
      switch (name) {
        case 'matrix': return a.length === 6 ? new DOMMatrix(a) : m
        case 'translate': return m.translate(a[0] || 0, a[1] || 0)
        case 'scale': return m.scale(a[0], a[1] ?? a[0])
        case 'rotate': return m.translate(a[1] || 0, a[2] || 0).rotate(a[0] || 0).translate(-(a[1] || 0), -(a[2] || 0))
        case 'skewX': return m.skewX(a[0] || 0)
        case 'skewY': return m.skewY(a[0] || 0)
      }
      return m
    }
    class SVGTransform {
      constructor() { illegal() }
      get type() { return of(this).type }
      get angle() { return of(this).type >= 4 ? of(this).args[0] || 0 : 0 }
      get matrix() { const s = of(this); return s.matrix || (s.matrix = matrixOf(TYPES[s.type], s.args)) }
      setMatrix(m) { set(this, 1, [m.a, m.b, m.c, m.d, m.e, m.f]) }
      setTranslate(x, y) { set(this, 2, [+x, +y]) }
      setScale(x, y) { set(this, 3, [+x, +y]) }
      setRotate(a, x, y) { set(this, 4, [+a, +x || 0, +y || 0]) }
      setSkewX(a) { set(this, 5, [+a]) }
      setSkewY(a) { set(this, 6, [+a]) }
    }
    consts(SVGTransform, { SVG_TRANSFORM_UNKNOWN: 0, SVG_TRANSFORM_MATRIX: 1, SVG_TRANSFORM_TRANSLATE: 2, SVG_TRANSFORM_SCALE: 3, SVG_TRANSFORM_ROTATE: 4, SVG_TRANSFORM_SKEWX: 5, SVG_TRANSFORM_SKEWY: 6 })
    tag(SVGTransform)
    const set = (t, type, args) => { const s = of(t); s.type = type; s.args = args; s.matrix = null; if (s.list) transforms.save(s.list) }
    const transform = (type, args, list) => { const t = Object.create(SVGTransform.prototype); Object.assign(of(t), { type, args, list }); return t }
    const parseTransforms = (t, list) => {
      const out = [], re = /(matrix|translate|scale|rotate|skewX|skewY)\s*\(([^)]*)\)/g
      let m
      while ((m = re.exec(t))) out.push(transform(TYPES.indexOf(m[1]), (m[2].match(/[-+]?(?:\d+\.?\d*|\.\d+)(?:e[-+]?\d+)?/gi) || []).map(Number), list))
      return out
    }
    const transforms = listClass('SVGTransformList', parseTransforms, t => TYPES[of(t).type] + '(' + of(t).args.join(' ') + ')', (t, list) => { if (!(t instanceof SVGTransform)) throw new TypeError("parameter 1 is not of type 'SVGTransform'."); of(t).list = list; return t })
    methods(P('SVGTransformList'), {
      createSVGTransformFromMatrix(m) { return transform(1, [m.a, m.b, m.c, m.d, m.e, m.f]) },
      consolidate() { if (!this.length) return null; let m = new DOMMatrix(); for (const t of this) m = m.multiply(t.matrix); const t = transform(1, [m.a, m.b, m.c, m.d, m.e, m.f]); this.initialize(t); return t },
    })
    const animatedTransforms = animated('SVGAnimatedTransformList', s => s.list || (s.list = transforms.make(s.el, s.a)))
    get(G, 'transform', function () { return kept(this, 'transform', () => animatedTransforms(this, { a: 'transform' })) })
    get(P('SVGGradientElement'), 'gradientTransform', function () { return kept(this, 'transform', () => animatedTransforms(this, { a: 'gradientTransform' })) })
    get(P('SVGPatternElement'), 'patternTransform', function () { return kept(this, 'transform', () => animatedTransforms(this, { a: 'patternTransform' })) })

    // viewBox, and where it puts things.
    const rect = animated('SVGAnimatedRect', s => { const v = box(s.el) || [0, 0, 0, 0]; const r = new DOMRect(v[0], v[1], v[2], v[3]); return r })
    const ratio = animated('SVGAnimatedPreserveAspectRatio', s => { const [a, how] = (s.el.getAttribute('preserveAspectRatio') || 'xMidYMid meet').trim().split(/\s+/); const i = ['', 'none', 'xMinYMin', 'xMidYMin', 'xMaxYMin', 'xMinYMid', 'xMidYMid', 'xMaxYMid', 'xMinYMax', 'xMidYMax', 'xMaxYMax'].indexOf(a); return { align: i < 1 ? 6 : i, meetOrSlice: how === 'slice' ? 2 : 1 } })
    for (const n of ['SVGSVGElement', 'SVGSymbolElement', 'SVGMarkerElement', 'SVGPatternElement', 'SVGViewElement']) get(P(n), 'viewBox', function () { return kept(this, 'viewBox', () => rect(this)) })
    for (const n of ['SVGSVGElement', 'SVGSymbolElement', 'SVGImageElement', 'SVGMarkerElement', 'SVGPatternElement', 'SVGViewElement']) get(P(n), 'preserveAspectRatio', function () { return kept(this, 'ratio', () => ratio(this)) })
    // From an <svg>'s user units to its box: the viewBox fitted into it.
    const fit = (s, w, h) => {
      const b = box(s), m = new DOMMatrix()
      if (!b || !b[2] || !b[3]) return m
      const a = (s.getAttribute('preserveAspectRatio') || 'xMidYMid meet').trim()
      let x = w / b[2], y = h / b[3], dx = 0, dy = 0
      if (!a.startsWith('none')) {
        x = y = /slice/.test(a) ? Math.max(x, y) : Math.min(x, y)
        const p = k => (k === 'Min' ? 0 : k === 'Max' ? 1 : 0.5), al = /x(Min|Mid|Max)Y(Min|Mid|Max)/.exec(a) || [0, 'Mid', 'Mid']
        dx = (w - b[2] * x) * p(al[1]); dy = (h - b[3] * y) * p(al[2])
      }
      return m.translate(dx, dy).scale(x, y).translate(-b[0], -b[1])
    }
    const own = e => { let m = new DOMMatrix(); for (const t of parseTransforms(e.getAttribute('transform') || '')) m = m.multiply(t.matrix); return m }
    const up = (el, all) => {
      let m = new DOMMatrix()
      for (let e = el; e && e.nodeType === 1 && e.namespaceURI === NS; e = e.parentNode) {
        if (e.localName !== 'svg') { m = own(e).multiply(m); if (e.localName === 'use' ) m = new DOMMatrix(); continue }
        const outer = !root(e), r = outer ? e.getBoundingClientRect() : null
        const w = r ? r.width : e.width.baseVal.value, h = r ? r.height : e.height.baseVal.value
        m = fit(e, w, h).multiply(m)
        if (outer) { if (all) m = new DOMMatrix().translate(r.left, r.top).multiply(m); break }
        m = new DOMMatrix().translate(e.x.baseVal.value, e.y.baseVal.value).multiply(m)
        if (!all) break
      }
      return m
    }
    methods(G, { getCTM() { return this.isConnected ? up(this, false) : null }, getScreenCTM() { return this.isConnected ? up(this, true) : null } })
    methods(Geometry.prototype, { isPointInStroke(p) { return Geometry.prototype.isPointInFill ? this.isPointInFill(p) : false } })
    const units = (el, t) => { const s = of(t); s.el = el; return t }
    let floating = 0
    const loose = () => { const l = Object.create(SVGLength.prototype), e = doc.createElementNS(NS, 'g'); Object.assign(of(l), { el: units(e, e), a: 'x', d: '0', dir: 'x' }); floating++; return l }
    methods(P('SVGSVGElement'), {
      createSVGLength() { return loose() }, createSVGNumber() { return { value: 0 } }, createSVGRect() { return new DOMRect() }, createSVGAngle() { return { unitType: 1, value: 0, valueInSpecifiedUnits: 0, valueAsString: '0' } },
      createSVGTransform() { return transform(1, [1, 0, 0, 1, 0, 0]) }, createSVGTransformFromMatrix(m) { return transform(1, [m.a, m.b, m.c, m.d, m.e, m.f]) },
      getElementById(id) { return this.querySelector('#' + CSS.escape(String(id))) },
      suspendRedraw() { return 1 }, unsuspendRedraw() {}, unsuspendRedrawAll() {}, forceRedraw() {}, pauseAnimations() {}, unpauseAnimations() {}, animationsPaused() { return false }, getCurrentTime() { return performance.now() / 1000 }, setCurrentTime() {}, deselectAll() { const s = getSelection(); if (s) s.removeAllRanges() },
      checkIntersection(e, r) { const b = e.getBBox(); return b.x < r.x + r.width && b.x + b.width > r.x && b.y < r.y + r.height && b.y + b.height > r.y },
      checkEnclosure(e, r) { const b = e.getBBox(); return b.x >= r.x && b.y >= r.y && b.x + b.width <= r.x + r.width && b.y + b.height <= r.y + r.height },
    })
    get(P('SVGSVGElement'), 'currentScale', () => 1, noop)
    get(P('SVGSVGElement'), 'currentTranslate', function () { return kept(this, 'moved', () => new DOMPoint()) })
    // Text, measured as a whole and shared out by character.
    const width = e => e.getBBox().width
    methods(TextContent.prototype, {
      getNumberOfChars() { return this.textContent.length },
      getComputedTextLength() { return width(this) },
      getSubStringLength(at, n) { const t = this.textContent; if ((at >>>= 0) >= t.length) throw err('The charnum provided is out of range.', 'IndexSizeError'); return (width(this) * Math.min(n >>> 0, t.length - at)) / t.length },
      getStartPositionOfChar(i) { const b = this.getBBox(); return new DOMPoint(b.x + this.getSubStringLength(0, 1) * i, read(this.getAttribute('y'))[0]) },
      getEndPositionOfChar(i) { return this.getStartPositionOfChar(i + 1) },
      getExtentOfChar(i) { const b = this.getBBox(), w = this.getSubStringLength(i, 1); return new DOMRect(b.x + w * i, b.y, w, b.height) },
      getRotationOfChar() { return 0 },
    })
    for (const n of ['SVGAElement', 'SVGUseElement', 'SVGImageElement', 'SVGPatternElement', 'SVGGradientElement', 'SVGTextPathElement', 'SVGFilterElement', 'SVGMPathElement', 'SVGScriptElement']) get(P(n), 'href', function () {
      return kept(this, 'href', () => { const el = this, o = Object.create(g.SVGAnimatedString.prototype); const a = () => (el.hasAttribute('href') ? 'href' : 'xlink:href'); Object.defineProperties(o, { baseVal: { get: () => el.getAttribute(a()) || '', set: v => el.setAttribute(el.hasAttribute('xlink:href') && !el.hasAttribute('href') ? 'xlink:href' : 'href', String(v)), enumerable: true }, animVal: { get: () => el.getAttribute(a()) || '', enumerable: true } }); return o })
    })
    for (const n of ['SVGAnimatedNumberList', 'SVGAnimatedLengthList', 'SVGAnimatedEnumeration', 'SVGAnimatedInteger', 'SVGAnimatedBoolean', 'SVGAnimatedAngle', 'SVGLengthList', 'SVGNumberList', 'SVGStringList', 'SVGNumber', 'SVGAngle', 'SVGPreserveAspectRatio', 'SVGUnitTypes']) named(n)
    if (!g.SVGPoint) g.SVGPoint = DOMPoint
    if (!g.SVGRect) g.SVGRect = DOMRect
    if (!g.SVGMatrix) g.SVGMatrix = DOMMatrix
  }

  // ------------------------------------------------------------ CSS objects
  {
    named('StyleSheet')
    if (g.CSSRule) consts(g.CSSRule, { STYLE_RULE: 1, CHARSET_RULE: 2, IMPORT_RULE: 3, MEDIA_RULE: 4, FONT_FACE_RULE: 5, PAGE_RULE: 6, KEYFRAMES_RULE: 7, KEYFRAME_RULE: 8, MARGIN_RULE: 9, NAMESPACE_RULE: 10, COUNTER_STYLE_RULE: 11, SUPPORTS_RULE: 12 })
    // A media query's list, which tells its listeners when the window's size changes the answer.
    const asked = new Set()
    class MediaQueryList extends EventTarget {
      constructor() { super(); illegal() }
      get media() { return of(this).q }
      get matches() { return __media(of(this).q) }
      get onchange() { return of(this).on || null }
      set onchange(f) { of(this).on = typeof f === 'function' ? f : null; watch(this) }
      addListener(f) { if (f) this.addEventListener('change', f) }
      removeListener(f) { if (f) this.removeEventListener('change', f) }
      addEventListener(t, f, o) { super.addEventListener(t, f, o); if (String(t) === 'change') watch(this) }
    }
    tag(MediaQueryList)
    class MediaQueryListEvent extends Event { constructor(t, o) { super(t, o); o = o || {}; this.media = String(o.media ?? ''); this.matches = !!o.matches } }
    tag(MediaQueryListEvent)
    const watch = m => { of(m).was = m.matches; asked.add(m) }
    g.__mediaChanged = () => {
      for (const m of [...asked]) { const s = of(m), now = m.matches; if (now !== s.was) { s.was = now; m.dispatchEvent(new MediaQueryListEvent('change', { media: s.q, matches: now })) } }
    }
    g.matchMedia = function matchMedia(q) {
      if (!arguments.length) throw new TypeError("Failed to execute 'matchMedia' on 'Window': 1 argument required, but only 0 present.")
      const m = Reflect.construct(EventTarget, [], MediaQueryList)
      of(m).q = String(q)
      return m
    }
  }

  // ---------------------------------------------------------------- window
  {
    class VisualViewport extends EventTarget {
      constructor() { super(); illegal() }
      get offsetLeft() { return 0 } get offsetTop() { return 0 }
      get pageLeft() { return g.scrollX } get pageTop() { return g.scrollY }
      get width() { return g.innerWidth } get height() { return g.innerHeight }
      get scale() { return 1 }
    }
    tag(VisualViewport)
    const view = Reflect.construct(EventTarget, [], VisualViewport)
    view.onresize = view.onscroll = view.onscrollend = null
    get(g, 'visualViewport', () => view)
    g.addEventListener('resize', e => { if (e.target !== g) return; view.dispatchEvent(new Event('resize')); g.__mediaChanged() })
    const BarProp = named('BarProp')
    for (const k of ['locationbar', 'menubar', 'personalbar', 'scrollbars', 'statusbar', 'toolbar']) if (!(k in g)) { const b = Object.create(BarProp.prototype, { visible: { value: true, enumerable: true } }); g[k] = b }
    if (!('status' in g)) g.status = ''
    if (!('external' in g)) g.external = { AddSearchProvider: noop, IsSearchProviderInstalled: noop }
    if (!('clientInformation' in g)) get(g, 'clientInformation', () => g.navigator)
    for (const k of ['moveBy', 'moveTo', 'resizeBy', 'resizeTo', 'captureEvents', 'releaseEvents']) if (!(k in g)) g[k] = { [k]() {} }[k]
    if (!('find' in g)) g.find = function find() { return false }
    if (!('originAgentCluster' in g)) g.originAgentCluster = false
    // The screen, and which way up it is.
    const S = g.screen
    if (S && !(S instanceof EventTarget)) Object.setPrototypeOf(P('Screen'), EventTarget.prototype)
    for (const [k, v] of [['availLeft', 0], ['availTop', 25]]) get(P('Screen'), k, () => v)
    class ScreenOrientation extends EventTarget {
      constructor() { super(); illegal() }
      get type() { return 'landscape-primary' } get angle() { return 0 }
      lock() { return refuse('screen.orientation.lock() is not available on this device.', 'NotSupportedError') } unlock() {}
    }
    tag(ScreenOrientation)
    if (S) { const o = Reflect.construct(EventTarget, [], ScreenOrientation); o.onchange = null; delete S.orientation; put(P('Screen'), 'orientation', () => o) }
  }

  // -------------------------------------------------------------- document
  {
    const D = P('Document')
    for (const [k, v] of Object.entries({ fullscreenEnabled: false, fullscreen: false, fullscreenElement: null, pointerLockElement: null, pictureInPictureEnabled: false, pictureInPictureElement: null, xmlEncoding: null, rootElement: null })) if (!(k in D)) get(D, k, () => v)
    get(D, 'xmlVersion', function () { return this instanceof g.HTMLDocument ? null : '1.0' }, noop)
    get(D, 'xmlStandalone', () => false, noop)
    get(D, 'designMode', function () { return of(this).design || 'off' }, function (v) { v = String(v).toLowerCase(); if (v === 'on' || v === 'off') of(this).design = v })
    const loaded = new Date(), two = n => String(n).padStart(2, '0')
    get(D, 'lastModified', () => two(loaded.getMonth() + 1) + '/' + two(loaded.getDate()) + '/' + loaded.getFullYear() + ' ' + two(loaded.getHours()) + ':' + two(loaded.getMinutes()) + ':' + two(loaded.getSeconds()))
    get(D, 'plugins', function () { return this.embeds || this.querySelectorAll('embed') })
    get(D, 'applets', function () { return this.querySelectorAll('no-applets') })
    const add = m => { for (const k of Object.keys(m)) if (!(k in D)) methods(D, { [k]: m[k] }) }
    add({
      exitFullscreen() { return Promise.reject(new TypeError('Document not active')) }, exitPointerLock() {}, exitPictureInPicture() { return refuse('There is no Picture-in-Picture element in this document.', 'InvalidStateError') },
      hasStorageAccess() { return Promise.resolve(true) }, requestStorageAccess() { return Promise.resolve() },
      execCommand() { return false }, queryCommandEnabled() { return false }, queryCommandIndeterm() { return false }, queryCommandState() { return false }, queryCommandSupported() { return false }, queryCommandValue() { return '' },
      captureEvents() {}, releaseEvents() {}, clear() {},
    })
  }

  // ------------------------------------------------------------- navigator
  {
    const N = P('Navigator')
    for (const [k, v] of [['appCodeName', 'Mozilla'], ['productSub', '20030107'], ['vendorSub', '']]) get(N, k, () => v)
    if (!N.getGamepads) methods(N, { getGamepads() { return [null, null, null, null] } })
    const single = (k, name, members, target) => {
      if (k in N) return
      const C = named(name, target ? EventTarget : null)
      methods(C.prototype, members)
      const o = target ? Reflect.construct(EventTarget, [], C) : Object.create(C.prototype)
      get(N, k, () => o)
      return o
    }
    const GeolocationPositionError = named('GeolocationPositionError')
    consts(GeolocationPositionError, { PERMISSION_DENIED: 1, POSITION_UNAVAILABLE: 2, TIMEOUT: 3 })
    const lost = f => { if (typeof f === 'function') setTimeout(() => f(Object.create(GeolocationPositionError.prototype, { code: { value: 1, enumerable: true }, message: { value: 'User denied Geolocation', enumerable: true } })), 0) }
    single('geolocation', 'Geolocation', { getCurrentPosition(ok, no) { lost(no) }, watchPosition(ok, no) { lost(no); return 1 }, clearWatch() {} })
    const devices = single('mediaDevices', 'MediaDevices', {
      enumerateDevices() { return Promise.resolve([]) }, getSupportedConstraints() { return {} },
      getUserMedia() { return refuse('Requested device not found', 'NotFoundError') }, getDisplayMedia() { return refuse('Permission denied') },
    }, true)
    if (devices) devices.ondevicechange = null
    single('mediaCapabilities', 'MediaCapabilities', { decodingInfo() { return Promise.resolve({ supported: false, smooth: false, powerEfficient: false }) }, encodingInfo() { return Promise.resolve({ supported: false, smooth: false, powerEfficient: false }) } })
    const session = single('mediaSession', 'MediaSession', { setActionHandler() {}, setPositionState() {}, setCameraActive() {}, setMicrophoneActive() {} })
    if (session) { session.metadata = null; session.playbackState = 'none' }
    if (!g.MediaMetadata) tag(class MediaMetadata { constructor(o) { o = o || {}; this.title = String(o.title ?? ''); this.artist = String(o.artist ?? ''); this.album = String(o.album ?? ''); this.artwork = Object.freeze([...(o.artwork || [])]) } })
    single('credentials', 'CredentialsContainer', { get() { return Promise.resolve(null) }, store(c) { return Promise.resolve(c) }, create() { return refuse('The operation is not allowed.') }, preventSilentAccess() { return Promise.resolve() } })
    single('storage', 'StorageManager', { estimate() { return Promise.resolve({ quota: 1073741824, usage: 0 }) }, persist() { return Promise.resolve(false) }, persisted() { return Promise.resolve(false) } })
    single('wakeLock', 'WakeLock', { request() { return refuse('Wake Lock permission request denied') } })
    if (!N.requestMediaKeySystemAccess) methods(N, { requestMediaKeySystemAccess() { return refuse('Unsupported keySystem or supportedConfigurations.', 'NotSupportedError') } })
    // Web Locks, between this page's own scripts.
    const held = [], waiting = []
    const Lock = named('Lock')
    const free = (name, mode) => !held.some(h => h.name === name && (mode === 'exclusive' || h.mode === 'exclusive'))
    const next = () => {
      for (let i = 0; i < waiting.length; i++) {
        const w = waiting[i]
        if (!free(w.name, w.mode) || waiting.slice(0, i).some(b => b.name === w.name)) continue
        waiting.splice(i--, 1)
        grant(w)
      }
    }
    const grant = w => {
      const h = { name: w.name, mode: w.mode, no: w.no }
      held.push(h)
      const done = () => { const i = held.indexOf(h); if (i >= 0) held.splice(i, 1); next() }
      const lock = Object.create(Lock.prototype, { name: { value: w.name, enumerable: true }, mode: { value: w.mode, enumerable: true } })
      new Promise(r => r(w.f(lock))).then(v => { done(); w.yes(v) }, e => { done(); w.no(e) })
    }
    single('locks', 'LockManager', {
      request(name, o, f) {
        if (typeof o === 'function') { f = o; o = {} }
        if (typeof f !== 'function') return Promise.reject(new TypeError("Failed to execute 'request' on 'LockManager': the callback is not a function."))
        name = String(name); o = o || {}
        const mode = o.mode === 'shared' ? 'shared' : 'exclusive', sig = o.signal
        if (name[0] === '-') return refuse("Names cannot start with '-'.", 'NotSupportedError')
        if (sig && sig.aborted) return Promise.reject(sig.reason)
        return new Promise((yes, no) => {
          const w = { name, mode, f, yes, no }
          if (o.steal) for (const h of held.splice(0)) { if (h.name === name) h.no(err('Lock broken by another request', 'AbortError')); else held.push(h) }
          else if (o.ifAvailable && (!free(name, mode) || waiting.some(b => b.name === name))) { new Promise(r => r(f(null))).then(yes, no); return }
          if (sig) sig.addEventListener('abort', () => { const i = waiting.indexOf(w); if (i >= 0) { waiting.splice(i, 1); no(sig.reason) } })
          waiting.push(w)
          queueMicrotask(next)
        })
      },
      query() { const say = l => l.map(h => ({ name: h.name, mode: h.mode, clientId: '' })); return Promise.resolve({ held: say(held), pending: say(waiting) }) },
    })
    // Whether somebody has touched the page (and is still at it).
    let at = -Infinity
    const touched = e => { if (e.isTrusted) at = performance.now() }
    for (const t of ['mousedown', 'keydown', 'click']) g.addEventListener(t, touched, { capture: true, passive: true })
    if (!('userActivation' in N)) {
      const A = named('UserActivation'), o = Object.create(A.prototype)
      get(A.prototype, 'hasBeenActive', () => at > -Infinity); get(A.prototype, 'isActive', () => performance.now() - at < 5000)
      get(N, 'userActivation', () => o)
    }
  }

  // ------------------------------------------------- selection and the rest
  const Sel = P('Selection')
  if (Sel) for (const [k, from] of [['baseNode', 'anchorNode'], ['baseOffset', 'anchorOffset'], ['extentNode', 'focusNode'], ['extentOffset', 'focusOffset']]) get(Sel, k, function () { return this[from] })
  named('HTMLOptionsCollection', g.HTMLCollection); named('HTMLFormControlsCollection', g.HTMLCollection); named('RadioNodeList', g.NodeList)
  for (const n of ['DOMStringMap', 'CryptoKey', 'Plugin', 'PluginArray', 'MimeType', 'MimeTypeArray', 'IdleDeadline', 'Clipboard', 'Permissions']) named(n)
  if (g.navigator.plugins) Object.setPrototypeOf(g.PluginArray.prototype, Array.prototype), Object.setPrototypeOf(g.navigator.plugins, g.PluginArray.prototype)
  if (g.navigator.mimeTypes) Object.setPrototypeOf(g.MimeTypeArray.prototype, Array.prototype), Object.setPrototypeOf(g.navigator.mimeTypes, g.MimeTypeArray.prototype)
  if (g.navigator.clipboard) Object.setPrototypeOf(g.navigator.clipboard, g.Clipboard.prototype)
  // What a drag or paste carries, as scripts build it themselves.
  if (!g.DataTransfer) {
    class DataTransfer {
      constructor() { Object.assign(of(this), { data: new Map(), files: [] }); this.dropEffect = 'none'; this.effectAllowed = 'none' }
      getData(t) { return of(this).data.get(kind(t)) || '' }
      setData(t, v) { of(this).data.set(kind(t), String(v)) }
      clearData(t) { if (t === undefined) of(this).data.clear(); else of(this).data.delete(kind(t)) }
      setDragImage() {}
      get types() { const s = of(this); return Object.freeze([...s.data.keys()].concat(s.files.length ? ['Files'] : [])) }
      get files() { const l = of(this).files, o = Object.create(g.FileList.prototype, { length: { value: l.length } }); l.forEach((f, i) => { o[i] = f }); return o }
      get items() {
        const s = of(this), list = [...s.data].map(([type, v]) => ({ kind: 'string', type, getAsString(f) { if (f) setTimeout(() => f(v), 0) }, getAsFile: () => null })).concat(s.files.map(f => ({ kind: 'file', type: f.type, getAsFile: () => f, getAsString: noop })))
        list.add = (d, t) => { if (d instanceof g.File) s.files.push(d); else this.setData(t, d); return null }
        list.clear = () => { s.files.length = 0; s.data.clear() }
        list.remove = i => { const n = s.data.size; if (i < n) s.data.delete([...s.data.keys()][i]); else s.files.splice(i - n, 1) }
        return list
      }
    }
    const kind = t => { t = String(t).toLowerCase(); return t === 'text' ? 'text/plain' : t === 'url' ? 'text/uri-list' : t }
    tag(DataTransfer)
  }
})(window)
