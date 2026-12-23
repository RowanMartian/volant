// Volant's web platform, written in JavaScript on top of the engine's native
// hooks (__fetch, __media, __resolve, __navigate, __setURL, __url, __width,
// __dark, __computed, __makeEvent). Runs once in every page before its scripts.
(function (g) {
  'use strict'
  const noop = () => {}
  // (The originals: pages put their own in their place, some built on what's below.)
  const { setTimeout, clearTimeout, setInterval, clearInterval, queueMicrotask } = g
  const define = (o, k, get, set) => Object.defineProperty(o, k, { get, set: set || noop })

  // ---------------------------------------------------------------- DOMException
  const DOM_CODES = { IndexSizeError: 1, HierarchyRequestError: 3, WrongDocumentError: 4, InvalidCharacterError: 5, NoModificationAllowedError: 7,
    NotFoundError: 8, NotSupportedError: 9, InUseAttributeError: 10, InvalidStateError: 11, SyntaxError: 12, InvalidModificationError: 13,
    NamespaceError: 14, InvalidAccessError: 15, TypeMismatchError: 17, SecurityError: 18, NetworkError: 19, AbortError: 20, URLMismatchError: 21,
    QuotaExceededError: 22, TimeoutError: 23, InvalidNodeTypeError: 24, DataCloneError: 25 }
  const DOM_CONSTANTS = { INDEX_SIZE_ERR: 1, DOMSTRING_SIZE_ERR: 2, HIERARCHY_REQUEST_ERR: 3, WRONG_DOCUMENT_ERR: 4, INVALID_CHARACTER_ERR: 5,
    NO_DATA_ALLOWED_ERR: 6, NO_MODIFICATION_ALLOWED_ERR: 7, NOT_FOUND_ERR: 8, NOT_SUPPORTED_ERR: 9, INUSE_ATTRIBUTE_ERR: 10, INVALID_STATE_ERR: 11,
    SYNTAX_ERR: 12, INVALID_MODIFICATION_ERR: 13, NAMESPACE_ERR: 14, INVALID_ACCESS_ERR: 15, VALIDATION_ERR: 16, TYPE_MISMATCH_ERR: 17,
    SECURITY_ERR: 18, NETWORK_ERR: 19, ABORT_ERR: 20, URL_MISMATCH_ERR: 21, QUOTA_EXCEEDED_ERR: 22, TIMEOUT_ERR: 23, INVALID_NODE_TYPE_ERR: 24, DATA_CLONE_ERR: 25 }
  function DOMException(message, name) {
    if (!new.target) throw new TypeError("Constructor DOMException requires 'new'")
    // Made as an Error (Error.isError, structuredClone), with new.target's prototype.
    const e = Reflect.construct(Error, [], new.target)
    Object.defineProperty(e, 'message', { value: message === undefined ? '' : String(message), writable: true, configurable: true })
    Object.defineProperty(e, 'name', { value: name === undefined ? 'Error' : String(name), writable: true, configurable: true })
    Object.defineProperty(e, 'code', { value: DOM_CODES[e.name] || 0, writable: true, configurable: true })
    Object.defineProperty(e, 'stack', { value: '', writable: true, configurable: true })
    return e
  }
  DOMException.prototype = Object.create(Error.prototype)
  Object.defineProperty(DOMException.prototype, 'constructor', { value: DOMException, writable: true, configurable: true })
  Object.defineProperty(DOMException.prototype, Symbol.toStringTag, { value: 'DOMException', configurable: true })
  Object.defineProperty(DOMException.prototype, 'toString', { value: function () { return this.name + (this.message ? ': ' + this.message : '') }, writable: true, configurable: true })
  for (const k in DOM_CONSTANTS) {
    Object.defineProperty(DOMException, k, { value: DOM_CONSTANTS[k], enumerable: true })
    Object.defineProperty(DOMException.prototype, k, { value: DOM_CONSTANTS[k], enumerable: true })
  }
  g.DOMException = DOMException

  // ---------------------------------------------------------------- events
  const EventProto = Object.getPrototypeOf(__makeEvent('x'))
  // The Event interfaces, each a real subclass of its parent: an event's
  // dictionary members start from its init dictionary, else their defaults,
  // and the defaults also sit on the prototype for events the engine makes.
  const eventClass = (name, parent, members) => {
    const P = parent ? g[parent] : null
    const all = Object.assign({}, P ? P.__members : {}, members)
    function E(type, init) {
      if (!new.target) throw new TypeError("Failed to construct '" + name + "': Please use the 'new' operator.")
      if (arguments.length < 1) throw new TypeError("Failed to construct '" + name + "': 1 argument required, but only 0 present.")
      if (init !== undefined && init !== null && typeof init !== 'object' && typeof init !== 'function') throw new TypeError("Failed to construct '" + name + "': The provided value is not of type '" + name + "Init'.")
      const e = __makeEvent(String(type), init)
      Object.setPrototypeOf(e, new.target.prototype)
      for (const k in all) {
        const v = init != null ? init[k] : undefined
        e[k] = v === undefined ? all[k] : v
      }
      return e
    }
    E.prototype = P ? Object.create(P.prototype) : EventProto
    Object.defineProperty(E.prototype, 'constructor', { value: E, writable: true, configurable: true })
    if (P) {
      Object.setPrototypeOf(E, P)
      for (const k in members) Object.defineProperty(E.prototype, k, { value: members[k], writable: true, configurable: true, enumerable: true })
    }
    Object.defineProperty(E, 'name', { value: name })
    Object.defineProperty(E, 'length', { value: 1 })
    Object.defineProperty(E, '__members', { value: all })
    g[name] = E
  }
  const MODS = { ctrlKey: false, shiftKey: false, altKey: false, metaKey: false }
  eventClass('Event', null, {})
  for (const [k, v] of [['NONE', 0], ['CAPTURING_PHASE', 1], ['AT_TARGET', 2], ['BUBBLING_PHASE', 3]]) {
    for (const o of [g.Event, g.Event.prototype]) Object.defineProperty(o, k, { value: v, enumerable: true })
  }
  eventClass('CustomEvent', 'Event', { detail: null })
  eventClass('UIEvent', 'Event', { view: null, detail: 0, which: 0 })
  eventClass('FocusEvent', 'UIEvent', { relatedTarget: null })
  eventClass('MouseEvent', 'UIEvent', Object.assign({ screenX: 0, screenY: 0, clientX: 0, clientY: 0, button: 0, buttons: 0, relatedTarget: null,
    pageX: 0, pageY: 0, offsetX: 0, offsetY: 0, movementX: 0, movementY: 0, layerX: 0, layerY: 0 }, MODS))
  eventClass('WheelEvent', 'MouseEvent', { deltaX: 0, deltaY: 0, deltaZ: 0, deltaMode: 0 })
  eventClass('DragEvent', 'MouseEvent', { dataTransfer: null })
  eventClass('PointerEvent', 'MouseEvent', { pointerId: 0, width: 1, height: 1, pressure: 0, tangentialPressure: 0, tiltX: 0, tiltY: 0, twist: 0,
    altitudeAngle: Math.PI / 2, azimuthAngle: 0, pointerType: '', isPrimary: false })
  eventClass('KeyboardEvent', 'UIEvent', Object.assign({ key: '', code: '', location: 0, repeat: false, isComposing: false, charCode: 0, keyCode: 0 }, MODS))
  eventClass('InputEvent', 'UIEvent', { data: null, inputType: '', isComposing: false, dataTransfer: null })
  eventClass('CompositionEvent', 'UIEvent', { data: '' })
  eventClass('TextEvent', 'UIEvent', { data: '' })
  eventClass('TouchEvent', 'UIEvent', Object.assign({ touches: [], targetTouches: [], changedTouches: [] }, MODS))
  eventClass('ErrorEvent', 'Event', { message: '', filename: '', lineno: 0, colno: 0, error: undefined })
  eventClass('ProgressEvent', 'Event', { lengthComputable: false, loaded: 0, total: 0 })
  eventClass('MessageEvent', 'Event', { data: null, origin: '', lastEventId: '', source: null, ports: [] })
  eventClass('PopStateEvent', 'Event', { state: null, hasUAVisualTransition: false })
  eventClass('HashChangeEvent', 'Event', { oldURL: '', newURL: '' })
  eventClass('PageTransitionEvent', 'Event', { persisted: false })
  eventClass('PromiseRejectionEvent', 'Event', { promise: null, reason: undefined })
  eventClass('StorageEvent', 'Event', { key: null, oldValue: null, newValue: null, url: '', storageArea: null })
  eventClass('AnimationEvent', 'Event', { animationName: '', elapsedTime: 0, pseudoElement: '' })
  eventClass('TransitionEvent', 'Event', { propertyName: '', elapsedTime: 0, pseudoElement: '' })
  eventClass('SubmitEvent', 'Event', { submitter: null })
  eventClass('FormDataEvent', 'Event', { formData: null })
  eventClass('ClipboardEvent', 'Event', { clipboardData: null })
  eventClass('BeforeUnloadEvent', 'Event', { returnValue: '' })
  eventClass('PromiseRejectionEvent', 'Event', { promise: undefined, reason: undefined })
  eventClass('CloseEvent', 'Event', { wasClean: false, code: 0, reason: '' })
  eventClass('ToggleEvent', 'Event', { oldState: '', newState: '' })
  eventClass('DeviceMotionEvent', 'Event', { acceleration: null, accelerationIncludingGravity: null, rotationRate: null, interval: 0 })
  eventClass('DeviceOrientationEvent', 'Event', { alpha: null, beta: null, gamma: null, absolute: false })
  eventClass('SecurityPolicyViolationEvent', 'Event', { documentURI: '', referrer: '', blockedURI: '', violatedDirective: '', effectiveDirective: '', originalPolicy: '',
    sourceFile: '', sample: '', disposition: 'enforce', statusCode: 0, lineNumber: 0, columnNumber: 0 })
  for (const C of [g.MouseEvent, g.KeyboardEvent, g.TouchEvent]) C.prototype.getModifierState = function (k) { return !!this[{ Control: 'ctrlKey', Shift: 'shiftKey', Alt: 'altKey', Meta: 'metaKey' }[k]] }
  g.UIEvent.prototype.initUIEvent = function (type, bubbles, cancelable, view, detail) { this.initEvent(type, bubbles, cancelable); this.view = view ?? null; this.detail = detail | 0 }
  g.MouseEvent.prototype.initMouseEvent = function (type, bubbles, cancelable, view, detail, sx, sy, cx, cy, ctrl, alt, shift, meta, button, related) {
    this.initUIEvent(type, bubbles, cancelable, view, detail)
    Object.assign(this, { screenX: sx | 0, screenY: sy | 0, clientX: cx | 0, clientY: cy | 0, ctrlKey: !!ctrl, altKey: !!alt, shiftKey: !!shift, metaKey: !!meta, button: button | 0, relatedTarget: related ?? null })
  }
  g.KeyboardEvent.prototype.initKeyboardEvent = function (type, bubbles, cancelable, view, key, location, ctrl, alt, shift, meta) {
    this.initUIEvent(type, bubbles, cancelable, view, 0)
    Object.assign(this, { key: key === undefined ? '' : String(key), location: location >>> 0, ctrlKey: !!ctrl, altKey: !!alt, shiftKey: !!shift, metaKey: !!meta })
  }
  g.CompositionEvent.prototype.initCompositionEvent = function (type, bubbles, cancelable, view, data) { this.initUIEvent(type, bubbles, cancelable, view, 0); this.data = data === undefined ? '' : String(data) }
  g.TextEvent.prototype.initTextEvent = function (type, bubbles, cancelable, view, data) { this.initUIEvent(type, bubbles, cancelable, view, 0); this.data = data === undefined ? 'undefined' : String(data) }
  g.MessageEvent.prototype.initMessageEvent = function (type, bubbles, cancelable, data, origin, lastEventId, source, ports) {
    this.initEvent(type, bubbles, cancelable); Object.assign(this, { data: data ?? null, origin: String(origin ?? ''), lastEventId: String(lastEventId ?? ''), source: source ?? null, ports: ports ? Array.from(ports) : [] })
  }
  g.StorageEvent.prototype.initStorageEvent = function (type, bubbles, cancelable, key, oldValue, newValue, url, area) {
    this.initEvent(type, bubbles, cancelable); Object.assign(this, { key: key ?? null, oldValue: oldValue ?? null, newValue: newValue ?? null, url: String(url ?? ''), storageArea: area ?? null })
  }
  // document.createEvent's legacy interface names.
  const CREATE_EVENT = { beforeunloadevent: 'BeforeUnloadEvent', compositionevent: 'CompositionEvent', customevent: 'CustomEvent', devicemotionevent: 'DeviceMotionEvent',
    deviceorientationevent: 'DeviceOrientationEvent', dragevent: 'DragEvent', event: 'Event', events: 'Event', focusevent: 'FocusEvent', hashchangeevent: 'HashChangeEvent',
    htmlevents: 'Event', keyboardevent: 'KeyboardEvent', messageevent: 'MessageEvent', mouseevent: 'MouseEvent', mouseevents: 'MouseEvent', storageevent: 'StorageEvent',
    svgevents: 'Event', textevent: 'TextEvent', uievent: 'UIEvent', uievents: 'UIEvent' }
  g.__createEvent = name => {
    const C = CREATE_EVENT[String(name).toLowerCase()]
    if (!C) throw new DOMException("The provided event type ('" + name + "') is invalid.", 'NotSupportedError')
    const e = new g[C]('')
    e.isTrusted = false
    Object.defineProperty(e, '__uninit', { value: true, configurable: true, writable: true })
    return e
  }
  // initEvent starts the event afresh (but not while it's being dispatched).
  EventProto.initEvent = function (type, bubbles, cancelable) {
    if (arguments.length < 1) throw new TypeError("Failed to execute 'initEvent' on 'Event': 1 argument required, but only 0 present.")
    if (this['\0dispatching']) return
    this['\0stop'] = this['\0stopNow'] = false
    delete this.__uninit
    this.defaultPrevented = false; this.isTrusted = false; this.target = null
    this.type = String(type); this.bubbles = !!bubbles; this.cancelable = !!cancelable
  }
  EventProto.initCustomEvent = function (type, bubbles, cancelable, detail) { this.initEvent(type, bubbles, cancelable); this.detail = detail }

  // EventTarget for objects that aren't nodes (AbortSignal, XMLHttpRequest,
  // new EventTarget()...): the same listener rules as the native one.
  const targetListeners = new WeakMap()
  const captureOf = opts => typeof opts === 'boolean' ? opts : !!(opts && typeof opts === 'object' && opts.capture)
  class EventTarget {
    addEventListener(type, f, opts) {
      if (!f) return
      type = String(type)
      const capture = captureOf(opts), o = opts && typeof opts === 'object' ? opts : {}
      if (o.signal && o.signal.aborted) return
      let all = targetListeners.get(this)
      if (!all) targetListeners.set(this, all = new Map())
      const l = all.get(type) || (all.set(type, []), all.get(type))
      if (l.some(x => x.f === f && x.capture === capture)) return
      l.push({ f, capture, once: !!o.once, passive: !!o.passive })
      if (o.signal) o.signal.addEventListener('abort', () => this.removeEventListener(type, f, { capture }))
    }
    removeEventListener(type, f, opts) {
      const all = targetListeners.get(this), l = all && all.get(String(type))
      if (!l) return
      const capture = captureOf(opts), at = l.findIndex(x => x.f === f && x.capture === capture)
      if (at >= 0) { l[at].removed = true; l.splice(at, 1) }
    }
    dispatchEvent(e) {
      if (e === null || typeof e !== 'object') throw new TypeError("Failed to execute 'dispatchEvent' on 'EventTarget': parameter 1 is not of type 'Event'.")
      if (e['\0dispatching'] || e.__uninit) throw new DOMException("Failed to execute 'dispatchEvent' on 'EventTarget': The event is already being dispatched, or wasn't initialized.", 'InvalidStateError')
      try { e.isTrusted = false; e.target = this; e.srcElement = this; e.currentTarget = this; e.eventPhase = 2 } catch (_) {}
      e['\0dispatching'] = true
      try {
        const h = this['on' + e.type]
        if (typeof h === 'function' && g.__fullyActive(h)) {
          if (h.call(this, e) === false) e.preventDefault()
        }
        const all = targetListeners.get(this), l = (all && all.get(e.type)) || []
        for (const x of l.slice()) {
          if (e['\0stopNow']) break
          if (x.removed) continue
          if (x.once) this.removeEventListener(e.type, x.f, { capture: x.capture })
          e['\0passive'] = x.passive
          try {
            if (typeof x.f === 'function') { if (g.__fullyActive(x.f)) x.f.call(this, e) }
            else if (x.f && typeof x.f.handleEvent === 'function') { const he = x.f.handleEvent; if (g.__fullyActive(he)) he.call(x.f, e) }
          } catch (err) { if (g.reportError) g.reportError(err); else setTimeout(() => { throw err }) } finally { e['\0passive'] = false }
        }
      } finally {
        e['\0dispatching'] = e['\0stop'] = e['\0stopNow'] = false
        try { e.eventPhase = 0; e.currentTarget = null } catch (_) {}
      }
      return !e.defaultPrevented
    }
  }
  g.EventTarget = EventTarget
  // Dispatches through a target and what it's in: IndexedDB's request, transaction and database
  // (idb.js). True if a listener threw.
  g.__firePath = (e, path) => {
    let threw = false
    const call = (t, f, passive) => {
      if (!f) return
      e['\0passive'] = passive
      try {
        if (typeof f === 'function') { if (g.__fullyActive(f)) f.call(t, e) } else f.handleEvent(e)
      } catch (err) { threw = true; g.reportError(err) } finally { e['\0passive'] = false }
    }
    const at = (t, phase, capture) => {
      if (e['\0stop']) return
      try { e.currentTarget = t; e.eventPhase = phase } catch (_) {}
      const all = targetListeners.get(t), l = (all && all.get(e.type)) || []
      const h = capture ? null : t['on' + e.type]
      if (h) call(t, h)
      for (const x of l.slice()) {
        if (e['\0stopNow']) break
        if (x.removed || x.capture !== capture) continue
        if (x.once) t.removeEventListener(e.type, x.f, { capture })
        call(t, x.f, x.passive)
      }
    }
    e['\0dispatching'] = true
    try { e.isTrusted = true; e.target = path[0]; e.srcElement = path[0] } catch (_) {}
    for (let i = path.length - 1; i > 0; i--) at(path[i], 1, true)
    at(path[0], 2, true); at(path[0], 2, false)
    if (e.bubbles) for (let i = 1; i < path.length; i++) at(path[i], 3, false)
    e['\0dispatching'] = e['\0stop'] = e['\0stopNow'] = false
    try { e.eventPhase = 0; e.currentTarget = null } catch (_) {}
    return threw
  }
  // IndexedDB (and the Cache API, which keeps things in it) is read in when a script first asks for any of it.
  for (const k of ['indexedDB', 'IDBCursor', 'IDBCursorWithValue', 'IDBDatabase', 'IDBFactory', 'IDBIndex', 'IDBKeyRange', 'IDBObjectStore', 'IDBOpenDBRequest', 'IDBRecord', 'IDBRequest', 'IDBTransaction', 'IDBVersionChangeEvent', 'DOMStringList', 'caches', 'Cache', 'CacheStorage']) {
    Object.defineProperty(g, k, { get() { __idbLoad(); return g[k] }, set(v) { Object.defineProperty(g, k, { value: v, writable: true, configurable: true, enumerable: true }) }, configurable: true, enumerable: k === 'indexedDB' || k === 'caches' })
  }

  class AbortSignal extends EventTarget {
    constructor() { super(); this.aborted = false; this.reason = undefined; this.onabort = null }
    throwIfAborted() { if (this.aborted) throw this.reason }
    static abort(reason) { const c = new AbortController(); c.abort(reason); return c.signal }
    static timeout(ms) { const c = new AbortController(); setTimeout(() => c.abort(new DOMException('The operation timed out.', 'TimeoutError')), ms); return c.signal }
    static any(list) {
      const c = new AbortController(), all = [...list]
      const gone = all.find(s => s.aborted)
      if (gone) c.abort(gone.reason)
      else for (const s of all) s.addEventListener('abort', () => c.abort(s.reason), { once: true })
      return c.signal
    }
  }
  class AbortController {
    constructor() { this.signal = new AbortSignal() }
    abort(reason) {
      if (this.signal.aborted) return
      this.signal.aborted = true
      this.signal.reason = reason === undefined ? new DOMException('The operation was aborted.', 'AbortError') : reason
      this.signal.dispatchEvent(new Event('abort'))
    }
  }
  g.AbortSignal = AbortSignal
  g.AbortController = AbortController

  // ---------------------------------------------------------------- URLs
  // USVString conversion. Strings here are UTF-8 underneath, so lone
  // surrogates are already U+FFFD and this is just ToString.
  const usv = String
  const needs = (n, k, what) => { if (n < k) throw new TypeError(what + ': ' + k + ' argument' + (k > 1 ? 's' : '') + ' required, but only ' + n + ' present.') }
  class URLSearchParams {
    constructor(init) {
      this._p = []
      this._owner = null
      if (init === undefined) return
      if (init !== null && (typeof init === 'object' || typeof init === 'function')) {
        const it = init[Symbol.iterator]
        if (it !== undefined) {
          if (typeof it !== 'function') throw new TypeError("URLSearchParams: the iterator isn't callable")
          for (const pair of init) {
            if (pair === null || typeof pair !== 'object' && typeof pair !== 'function' || typeof pair[Symbol.iterator] !== 'function') throw new TypeError('URLSearchParams: each pair must be a sequence')
            const kv = Array.from(pair)
            if (kv.length !== 2) throw new TypeError('URLSearchParams: each pair must hold a name and a value')
            this._p.push([usv(kv[0]), usv(kv[1])])
          }
        } else {
          for (const k of Reflect.ownKeys(init)) {
            if (typeof k !== 'string') continue
            const d = Object.getOwnPropertyDescriptor(init, k)
            if (d && d.enumerable) this._p.push([usv(k), usv(init[k])])
          }
        }
        return
      }
      let str = usv(init)
      if (str[0] === '?') str = str.slice(1)
      this._p = __formParse(str)
    }
    _changed() { const o = this._owner; if (o) { const s = UrlState.get(o); s.p = __urlSet(s.p[0], 'query', this.toString()) } }
    get size() { return this._p.length }
    append(k, v) { needs(arguments.length, 2, "URLSearchParams.append"); this._p.push([usv(k), usv(v)]); this._changed() }
    delete(k, v) {
      needs(arguments.length, 1, 'URLSearchParams.delete'); k = usv(k)
      if (v === undefined) this._p = this._p.filter(x => x[0] !== k)
      else { v = usv(v); this._p = this._p.filter(x => x[0] !== k || x[1] !== v) }
      this._changed()
    }
    get(k) { needs(arguments.length, 1, 'URLSearchParams.get'); k = usv(k); const f = this._p.find(x => x[0] === k); return f ? f[1] : null }
    getAll(k) { needs(arguments.length, 1, 'URLSearchParams.getAll'); k = usv(k); return this._p.filter(x => x[0] === k).map(x => x[1]) }
    has(k, v) {
      needs(arguments.length, 1, 'URLSearchParams.has'); k = usv(k)
      if (v === undefined) return this._p.some(x => x[0] === k)
      v = usv(v); return this._p.some(x => x[0] === k && x[1] === v)
    }
    set(k, v) {
      needs(arguments.length, 2, 'URLSearchParams.set'); k = usv(k); v = usv(v)
      const i = this._p.findIndex(x => x[0] === k)
      if (i < 0) this._p.push([k, v])
      else { this._p[i][1] = v; this._p = this._p.filter((x, j) => j <= i || x[0] !== k) }
      this._changed()
    }
    sort() {
      // Stable, by UTF-16 code units of the names.
      this._p = this._p.map((x, i) => [x, i]).sort((a, b) => (a[0][0] < b[0][0] ? -1 : a[0][0] > b[0][0] ? 1 : a[1] - b[1])).map(x => x[0])
      this._changed()
    }
    forEach(f, t) {
      if (typeof f !== 'function') throw new TypeError('URLSearchParams.forEach: the callback must be a function')
      for (let i = 0; i < this._p.length; i++) { const [k, v] = this._p[i]; f.call(t, v, k, this) }
    }
    *_iter(kind) { for (let i = 0; i < this._p.length; i++) { const [k, v] = this._p[i]; yield kind === 0 ? k : kind === 1 ? v : [k, v] } }
    keys() { return this._iter(0) }
    values() { return this._iter(1) }
    entries() { return this._iter(2) }
    [Symbol.iterator]() { return this._iter(2) }
    toString() { return this._p.map(([k, v]) => __formEncode(k) + '=' + __formEncode(v)).join('&') }
    get [Symbol.toStringTag]() { return 'URLSearchParams' }
  }
  Object.defineProperty(URLSearchParams.prototype, '_iter', { enumerable: false })
  Object.defineProperty(URLSearchParams.prototype, '_changed', { enumerable: false })
  g.URLSearchParams = URLSearchParams

  // A URL's state: the native parser's parts (href, origin, protocol,
  // username, password, host, hostname, port, pathname, search, hash,
  // query) and its URLSearchParams.
  const UrlState = new WeakMap()
  const urlState = u => { const s = UrlState.get(u); if (!s) throw new TypeError('Illegal invocation'); return s }
  const syncParams = s => { s.params._p = __formParse(s.p[11]) }
  // blob: URLs and the Blobs they stand for (fetch, XHR and workers read them).
  const blobURLs = new Map()
  class URL {
    constructor(url, base) {
      needs(arguments.length, 1, 'URL constructor')
      const p = __urlParse(usv(url), base === undefined ? undefined : usv(base))
      if (!p) throw new TypeError("URL constructor: " + String(url) + ' is not a valid URL.')
      const params = new URLSearchParams()
      params._owner = this
      const s = { p, params }
      UrlState.set(this, s)
      syncParams(s)
    }
    get href() { return urlState(this).p[0] }
    set href(v) {
      const s = urlState(this)
      const p = __urlParse(usv(v))
      if (!p) throw new TypeError("URL.href: " + String(v) + ' is not a valid URL.')
      s.p = p
      syncParams(s)
    }
    get origin() { return urlState(this).p[1] }
    get searchParams() { return urlState(this).params }
    toString() { return urlState(this).p[0] }
    toJSON() { return urlState(this).p[0] }
    static canParse(u, b) { needs(arguments.length, 1, 'URL.canParse'); return __urlParse(usv(u), b === undefined ? undefined : usv(b)) !== null }
    static parse(u, b) { needs(arguments.length, 1, 'URL.parse'); try { return new URL(u, b) } catch (_) { return null } }
    static createObjectURL(obj) {
      needs(arguments.length, 1, 'URL.createObjectURL')
      const u = 'blob:' + new URL(__url()).origin + '/' + crypto.randomUUID()
      if (g.Blob && obj instanceof g.Blob) {
        blobURLs.set(u, obj)
        if (!obj.type || /script/.test(obj.type)) __blobscript(u, obj._t)
      }
      return u
    }
    static revokeObjectURL(u) { blobURLs.delete(String(u)); __blobscript(String(u)) }
  }
  ;['protocol', 'username', 'password', 'host', 'hostname', 'port', 'pathname', 'search', 'hash'].forEach((k, n) => {
    const idx = n + 2
    Object.defineProperty(URL.prototype, k, {
      get() { return urlState(this).p[idx] },
      set(v) {
        const s = urlState(this)
        s.p = __urlSet(s.p[0], k, usv(v))
        if (k === 'search') syncParams(s)
      },
      enumerable: true, configurable: true,
    })
  })
  Object.defineProperty(URL.prototype, Symbol.toStringTag, { value: 'URL', configurable: true })
  // WebIDL operations are enumerable, and their length counts required arguments only.
  for (const k of ['canParse', 'parse', 'createObjectURL', 'revokeObjectURL']) Object.defineProperty(URL, k, { enumerable: true })
  Object.defineProperty(URL.canParse, 'length', { value: 1 })
  Object.defineProperty(URL.parse, 'length', { value: 1 })
  Object.defineProperty(URL.createObjectURL, 'length', { value: 1 })
  Object.defineProperty(URL.revokeObjectURL, 'length', { value: 1 })
  g.URL = URL
  g.webkitURL = URL

  // ---------------------------------------------------------------- location, history
  const location = {}
  for (const k of ['protocol', 'host', 'hostname', 'port', 'pathname', 'search', 'hash', 'origin']) {
    define(location, k, () => new URL(__url())[k], v => { const u = new URL(__url()); u[k] = v; if (k === 'hash') __setURL(u.href); else __navigate(u.href) })
  }
  define(location, 'href', () => __url(), v => __navigate(String(v)))
  location.assign = u => __navigate(String(u))
  location.replace = u => __navigate(String(u))
  location.reload = () => __navigate(__url())
  location.toString = () => __url()
  location.ancestorOrigins = []
  g.location = location
  define(document, 'location', () => location, v => __navigate(String(v)))
  // Documents without a browsing context have no location.
  Object.defineProperty(Document.prototype, 'location', { get() { return null }, set(_) {}, configurable: true, enumerable: true })
  const history = {
    length: 1, state: null, scrollRestoration: 'auto',
    pushState(state, _t, url) { this.state = state; if (url != null) __setURL(String(url)); this.length++ },
    replaceState(state, _t, url) { this.state = state; if (url != null) __setURL(String(url)) },
    back: noop, forward: noop, go: noop,
  }
  g.history = history

  // ---------------------------------------------------------------- window
  g.navigator = {
    userAgent: 'Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Safari/605.1.15 Volant/1.0',
    appName: 'Netscape', appVersion: '5.0 (Macintosh)', product: 'Gecko', vendor: 'Apple Computer, Inc.', platform: 'MacIntel',
    language: 'en-US', languages: ['en-US', 'en'], onLine: true, cookieEnabled: true, hardwareConcurrency: 8, maxTouchPoints: 0,
    deviceMemory: 8, webdriver: false, doNotTrack: '1', pdfViewerEnabled: false,
    clipboard: { writeText: () => Promise.resolve(), readText: () => Promise.resolve('') },
    permissions: { query: () => Promise.resolve({ state: 'prompt', onchange: null }) },
    sendBeacon(url) { if (!__urlParse(String(url), document.baseURI)) throw new TypeError('sendBeacon: ' + url + ' is not a valid URL.'); return true }, vibrate: () => false, share: () => Promise.reject(new Error('NotAllowedError')),
    javaEnabled: () => false,
    plugins: Object.assign([], { item: () => null, namedItem: () => null, refresh: noop }),
    mimeTypes: Object.assign([], { item: () => null, namedItem: () => null }),
  }
  g.screen = { width: 1512, height: 982, availWidth: 1512, availHeight: 950, colorDepth: 24, pixelDepth: 24, orientation: { type: 'landscape-primary', angle: 0, addEventListener: noop } }
  for (const k of ['innerWidth', 'outerWidth']) define(g, k, () => __width())
  define(g, 'innerHeight', () => __height())
  define(g, 'outerHeight', () => __height() + 80)
  g.devicePixelRatio = 2
  for (const k of ['scrollY', 'pageYOffset']) define(g, k, () => __pageScroll())
  for (const k of ['scrollX', 'pageXOffset', 'screenX', 'screenY', 'screenLeft', 'screenTop']) g[k] = 0
  // scroll(x, y) or scroll({ top }): the window scrolls down only (Canard fits pages to its width).
  const scrollY = a => { const v = a.length > 1 ? a[1] : a[0] && typeof a[0] === 'object' ? a[0].top : undefined; return v === undefined ? null : +v || 0 }
  g.scroll = function scroll(...a) { const y = scrollY(a); if (y !== null) __pageScroll(y) }
  g.scrollTo = function scrollTo(...a) { const y = scrollY(a); if (y !== null) __pageScroll(y) }
  g.scrollBy = function scrollBy(...a) { const y = scrollY(a); if (y) __pageScroll(__pageScroll() + y) }
  g.alert = noop
  g.print = noop
  g.confirm = () => false
  g.prompt = () => null
  g.open = (url = '') => { url = String(url); if (url !== '' && !__urlParse(url, document.baseURI)) throw new DOMException(url + ' is not a valid URL.', 'SyntaxError'); return null }
  g.focus = g.blur = g.close = g.stop = noop
  g.top = g.parent = g.frames = g
  g.opener = null
  g.frameElement = null
  // window.event is [Replaceable]: setting it makes a plain property dispatch leaves alone.
  Object.defineProperty(g, 'event', { configurable: true, get: () => g['\0event'], set(v) { Object.defineProperty(g, 'event', { value: v, writable: true, configurable: true, enumerable: true }) } })
  { let name = ''; Object.defineProperty(g, 'name', { configurable: true, enumerable: true, get: () => name, set: v => { name = String(v) } }) }
  g.length = 0
  g.closed = false
  g.isSecureContext = true
  g.crossOriginIsolated = false
  define(g, 'origin', () => location.origin)
  g.postMessage = (data, origin) => {
    const copy = structuredClone(data)
    setTimeout(() => {
      const e = new MessageEvent('message', { data: copy, origin: location.origin, source: g })
      g.dispatchEvent(e)
    }, 0)
  }
  g.matchMedia = q => ({
    media: String(q), matches: __media(String(q)), onchange: null,
    addListener: noop, removeListener: noop, addEventListener: noop, removeEventListener: noop, dispatchEvent: () => true,
  })
  // getComputedStyle: a live, read-only view of the engine's cascade.
  // Any property name works (camelCase, kebab-case, `--custom`).
  let computedNames
  const kebabs = new Map()
  const kebab = p => {
    let k = kebabs.get(p)
    if (k === undefined) {
      k = p.startsWith('--') ? p : p.replace(/[A-Z]/g, c => '-' + c.toLowerCase()).replace(/^(webkit|moz|ms)-/, '-$1-')
      if (kebabs.size < 2000) kebabs.set(p, k)
    }
    return k
  }
  const usedSize = (el, p, v) => {
    // `width`/`height` resolve to the used size once laid out, as in browsers.
    if (!(v === 'auto' || v.endsWith('%') || v.startsWith('calc')) || __computed(el, 'display') === 'none' || __computed(el, 'display') === 'inline') return v
    if (!el.isConnected) return v
    const r = el.getBoundingClientRect()
    const box = __computed(el, 'box-sizing') === 'border-box'
    const a = p === 'width' ? ['left', 'right'] : ['top', 'bottom']
    let n = p === 'width' ? r.width : r.height
    if (!box) for (const s of a) n -= (parseFloat(__computed(el, 'padding-' + s)) || 0) + (parseFloat(__computed(el, 'border-' + s + '-width')) || 0)
    return Math.max(0, Math.round(n * 100) / 100) + 'px'
  }
  g.CSSStyleDeclaration = g.CSSStyleDeclaration || function CSSStyleDeclaration() {}
  const readOnly = name => () => { throw new DOMException(`Failed to execute '${name}' on 'CSSStyleDeclaration': These styles are computed, and therefore read-only.`, 'NoModificationAllowedError') }
  const names = () => computedNames ||= __computedNames()
  const computedMethods = {
    getPropertyPriority: () => '',
    setProperty: readOnly('setProperty'),
    removeProperty: readOnly('removeProperty'),
    item: i => names()[i] ?? '',
  }
  // The proxies' handler: each element's is made from it.
  const computedView = {
    read(p) {
      p = kebab(String(p))
      const { el, pseudo } = this
      if (pseudo) return p === 'content' && /^:?:?(before|after)$/.test(pseudo) ? 'none' : __computed(el, p)
      const v = __computed(el, p)
      return p === 'width' || p === 'height' ? usedSize(el, p, v) : v
    },
    get(t, k) {
      if (k === 'getPropertyValue') return this.value ||= p => this.read(p)
      if (typeof k === 'symbol') return k === Symbol.iterator ? function* () { yield* names() } : t[k]
      if (Object.hasOwn(computedMethods, k)) return computedMethods[k]
      if (k === 'length') return names().length
      if (k === 'cssText') return ''
      if (k === 'parentRule') return null
      if (k === 'cssFloat') return this.read('float')
      const c = k.charCodeAt(0)
      if (c >= 48 && c <= 57 && /^\d+$/.test(k)) return names()[+k]
      // (The prototype's methods; its properties are the computed values here.)
      if ((k in t && typeof t[k] === 'function') || k === 'constructor' || k === 'toString' || k === 'then') return t[k]
      return this.read(k)
    },
    set() { return true },
    has(t, k) { return typeof k === 'string' && (k === 'getPropertyValue' || k === 'length' || /^[a-zA-Z-]/.test(k)) },
  }
  g.getComputedStyle = (el, pseudo) => {
    if (!(el instanceof Element)) throw new TypeError("Failed to execute 'getComputedStyle' on 'Window': parameter 1 is not of type 'Element'.")
    const view = Object.create(computedView)
    view.el = el
    view.pseudo = pseudo
    return new Proxy(Object.create(CSSStyleDeclaration.prototype), view)
  }

  // localStorage and sessionStorage: the site's own store (__local, __session), with its names as properties.
  const stores = new WeakMap()
  const storeOf = s => { const f = stores.get(s); if (!f) throw new TypeError('Illegal invocation'); return f }
  class Storage {
    constructor() { throw new TypeError('Illegal constructor') }
    get length() { return storeOf(this)('len') }
    key(i) { if (!arguments.length) throw new TypeError("Failed to execute 'key' on 'Storage': 1 argument required, but only 0 present."); return storeOf(this)('key', i >>> 0) }
    getItem(k) { if (!arguments.length) throw new TypeError("Failed to execute 'getItem' on 'Storage': 1 argument required, but only 0 present."); return storeOf(this)('get', String(k)) }
    setItem(k, v) {
      if (arguments.length < 2) throw new TypeError(`Failed to execute 'setItem' on 'Storage': 2 arguments required, but only ${arguments.length} present.`)
      if (!storeOf(this)('set', String(k), String(v))) throw new DOMException(`Failed to execute 'setItem' on 'Storage': Setting the value of '${k}' exceeded the quota.`, 'QuotaExceededError')
    }
    removeItem(k) { if (!arguments.length) throw new TypeError("Failed to execute 'removeItem' on 'Storage': 1 argument required, but only 0 present."); storeOf(this)('delete', String(k)) }
    clear() { storeOf(this)('clear') }
  }
  Object.defineProperty(Storage.prototype, Symbol.toStringTag, { value: 'Storage', configurable: true })
  g.Storage = Storage
  // Window's attributes are accessors on the window itself (scripts read
  // Object.getOwnPropertyDescriptor(window, 'localStorage').get).
  {
    const open = f => {
      const has = (t, k) => typeof k === 'string' && !(k in t) && f('get', k) !== null
      const p = new Proxy(Object.create(Storage.prototype), {
        get(t, k) { if (typeof k !== 'string' || k in t) return Reflect.get(t, k, p); const v = f('get', k); return v === null ? undefined : v },
        set(t, k, v) { if (typeof k !== 'string') return Reflect.set(t, k, v); p.setItem(k, v); return true },
        has(t, k) { return k in t || has(t, k) },
        deleteProperty(t, k) { if (has(t, k)) f('delete', k); else delete t[k]; return true },
        ownKeys(t) { return [...new Set([...f('keys'), ...Reflect.ownKeys(t)])] },
        getOwnPropertyDescriptor(t, k) { return has(t, k) ? { value: f('get', k), writable: true, enumerable: true, configurable: true } : Reflect.getOwnPropertyDescriptor(t, k) },
        defineProperty(t, k, d) { if (typeof k !== 'string') return Reflect.defineProperty(t, k, d); p.setItem(k, d.value); return true },
      })
      stores.set(p, f)
      return p
    }
    const local = open(__local), session = open(__session)
    Object.defineProperties(g, {
      localStorage: { get: Object.getOwnPropertyDescriptor({ get localStorage() { return local } }, 'localStorage').get, enumerable: true, configurable: true },
      sessionStorage: { get: Object.getOwnPropertyDescriptor({ get sessionStorage() { return session } }, 'sessionStorage').get, enumerable: true, configurable: true },
    })
  }

  // ---------------------------------------------------------------- network
  class Headers {
    constructor(init) {
      this._h = new Map()
      if (init) {
        if (init instanceof Headers) init.forEach((v, k) => this.set(k, v))
        else if (Array.isArray(init)) for (const [k, v] of init) this.append(k, v)
        else for (const k of Object.keys(init)) this.set(k, init[k])
      }
    }
    get(k) { return this._h.has(String(k).toLowerCase()) ? this._h.get(String(k).toLowerCase()) : null }
    set(k, v) { this._h.set(String(k).toLowerCase(), String(v)) }
    append(k, v) { const o = this.get(k); this.set(k, o == null ? v : o + ', ' + v) }
    has(k) { return this._h.has(String(k).toLowerCase()) }
    delete(k) { this._h.delete(String(k).toLowerCase()) }
    forEach(f, t) { for (const [k, v] of this._h) f.call(t, v, k, this) }
    entries() { return this._h.entries() }
    keys() { return this._h.keys() }
    values() { return this._h.values() }
    getSetCookie() { return [] }
    [Symbol.iterator]() { return this._h.entries() }
  }
  g.Headers = Headers
  class Response {
    constructor(body, init) {
      init = init || {}
      let type = typeof body === 'string' ? 'text/plain;charset=UTF-8' : null
      if (body instanceof FormData || body instanceof URLSearchParams) [body, type] = encodeBody(body)
      if (body != null && typeof body === 'object' && g.ReadableStream && body instanceof g.ReadableStream) { this._stream = body; this._body = '' }
      else if (body instanceof ArrayBuffer) this._bytes = body.slice(0)
      else if (body != null && ArrayBuffer.isView(body)) this._bytes = body.buffer.slice(body.byteOffset, body.byteOffset + body.byteLength)
      else if (g.Blob && body instanceof g.Blob) { const u = body._u8(); this._bytes = u.buffer.slice(u.byteOffset, u.byteOffset + u.length); this._btype = type = body.type }
      else this._body = body == null ? '' : String(body)
      if (this._bytes) this._body = undefined
      this['\0status'] = init.status === undefined ? 200 : init.status
      this['\0statusText'] = init.statusText === undefined ? '' : String(init.statusText)
      this['\0headers'] = new Headers(init.headers)
      if (type && !this['\0headers'].has('content-type')) this['\0headers'].set('content-type', type)
      this['\0url'] = init.url || ''
      this['\0redirected'] = false
      this['\0type'] = 'default'
      this['\0bodyUsed'] = false
    }
    get ok() { const s = this.status; return s >= 200 && s < 300 }
    // The whole body as bytes (an ArrayBuffer), reading a stream body to its end.
    _all() {
      if (this.bodyUsed) return Promise.reject(new TypeError('The body has already been read'))
      this['\0bodyUsed'] = true
      if (this._feed && !this._stream) return this._feed.all()
      const s = this._stream
      if (!s) return Promise.resolve(this._bytes ? this._bytes.slice(0) : new TextEncoder().encode(this._body || '').buffer)
      if (s.locked) return Promise.reject(new TypeError('The body is locked'))
      const reader = s.getReader(), parts = []
      const pump = () => reader.read().then(({ value, done }) => {
        if (done) {
          let n = 0
          for (const p of parts) n += p.length
          const out = new Uint8Array(n)
          let at = 0
          for (const p of parts) { out.set(p, at); at += p.length }
          return out.buffer
        }
        parts.push(typeof value === 'string' ? new TextEncoder().encode(value) : value instanceof ArrayBuffer ? new Uint8Array(value) : new Uint8Array(value.buffer, value.byteOffset, value.byteLength))
        return pump()
      })
      return pump()
    }
    text() {
      if (!this._feed && !this._stream && this._bytes === undefined) { if (this.bodyUsed) return Promise.reject(new TypeError('The body has already been read')); this['\0bodyUsed'] = true; return Promise.resolve(this._body) }
      return this._all().then(b => new TextDecoder().decode(b))
    }
    json() { return this.text().then(t => JSON.parse(t)) }
    blob() { return this._all().then(b => new Blob([b], { type: this.headers.get('content-type') || this._btype || '' })) }
    arrayBuffer() { return this._all() }
    bytes() { return this.arrayBuffer().then(b => new Uint8Array(b)) }
    formData() {
      const type = this.headers.get('content-type') || this._btype || ''
      if (/^application\/x-www-form-urlencoded/i.test(type)) return this.text().then(t => { const f = new FormData(); new URLSearchParams(t).forEach((v, k) => f.append(k, v)); return f })
      const m = /^multipart\/form-data.*?boundary="?([^";]+)/i.exec(type)
      if (!m) return this._all().then(() => { throw new TypeError('Failed to fetch') })
      // Each part as Latin-1, so files keep their bytes.
      return this._all().then(b => {
        const f = new FormData(), u = new Uint8Array(b), raw = []
        for (let i = 0; i < u.length; i += 8192) raw.push(String.fromCharCode.apply(null, u.subarray(i, i + 8192)))
        const bytes = s => { const o = new Uint8Array(s.length); for (let i = 0; i < s.length; i++) o[i] = s.charCodeAt(i); return o }
        const words = s => new TextDecoder().decode(bytes(s))
        for (const part of raw.join('').split('--' + m[1]).slice(1, -1)) {
          const at = part.indexOf('\r\n\r\n')
          if (at < 0) continue
          const head = words(part.slice(0, at)), body = part.slice(at + 4, -2)
          const name = /name="([^"]*)"/i.exec(head), file = /filename="([^"]*)"/i.exec(head), kind = /content-type:\s*(\S+)/i.exec(head)
          if (name) f.append(name[1], file ? new g.File([bytes(body)], file[1], { type: kind ? kind[1] : 'application/octet-stream' }) : words(body))
        }
        return f
      })
    }
    clone() {
      if (this.bodyUsed) throw new TypeError('The body has already been read')
      const r = new Response(null, { status: this.status, statusText: this.statusText, headers: this.headers, url: this.url })
      r['\0type'] = this.type; r['\0redirected'] = this.redirected
      if (this._stream) { const [a, b] = this._stream.tee(); this._stream = a; r._stream = b }
      else if (this._feed) r._feed = this._feed
      else { r._body = this._body; r._bytes = this._bytes && this._bytes.slice(0); r._btype = this._btype }
      return r
    }
    static json(data, init) { return new Response(JSON.stringify(data), Object.assign({ headers: { 'content-type': 'application/json' } }, init)) }
    static error() { const r = new Response(null, { status: 0 }); r['\0type'] = 'error'; return r }
    static redirect(url, status) { return new Response('', { status: status || 302, headers: { location: url } }) }
  }
  g.Response = Response
  // An interface's read-only fields: getters on its prototype, over what the object keeps.
  const fields = (C, names) => {
    for (const k of names.split(' ')) {
      const own = '\0' + k
      Object.defineProperty(C.prototype, k, { get() { const v = this[own]; if (v === undefined && !(own in this)) throw new TypeError('Illegal invocation'); return v }, configurable: true, enumerable: true })
    }
  }
  fields(Response, 'status statusText headers url redirected type bodyUsed')
  class Request {
    constructor(input, init) {
      if (!arguments.length) throw new TypeError("Failed to construct 'Request': 1 argument required, but only 0 present.")
      init = init || {}
      const from = input instanceof Request ? input : null
      this['\0url'] = from ? from.url : __resolve(String(input))
      let method = String(init.method || (from && from.method) || 'GET')
      if (/^(delete|get|head|options|post|put)$/i.test(method)) method = method.toUpperCase()
      this['\0method'] = method
      this['\0headers'] = new Headers(init.headers || (from && from.headers))
      const pick = (k, d) => init[k] !== undefined ? init[k] : from ? from[k] : d
      for (const [k, d] of REQUEST) this['\0' + k] = pick(k, d)
      this['\0destination'] = ''
      this['\0signal'] = init.signal || (from && from.signal) || new AbortController().signal
      let body = init.body
      if (body == null && from && from._r) {
        if (from.bodyUsed) throw new TypeError("Failed to construct 'Request': Cannot construct a Request with a Request object that has already been used.")
        body = from._b
        // (Its body is this request's now.)
        if (init.body === undefined && !init['\0clone']) from._r['\0bodyUsed'] = true
      }
      if (body != null && (method === 'GET' || method === 'HEAD')) throw new TypeError("Failed to construct 'Request': Request with GET/HEAD method cannot have body.")
      let read = null
      if (body != null) {
        // Read as a response's body is; what it was made from is what gets sent.
        const stream = g.ReadableStream && body instanceof g.ReadableStream
        const [data, type] = stream ? [body, null] : encodeBody(body)
        if (type && !this.headers.has('content-type')) this.headers.set('content-type', type)
        if (!stream && body instanceof FormData) body = data
        read = new Response(data, { headers: this.headers })
      }
      Object.defineProperties(this, { _b: { value: body ?? null, writable: true }, _r: { value: read } })
    }
    get body() { return this._r ? this._r.body : null }
    get bodyUsed() { return this._r ? this._r.bodyUsed : false }
    clone() {
      if (this.bodyUsed) throw new TypeError("Failed to execute 'clone' on 'Request': Request body is already used")
      return new Request(this, { '\0clone': true })
    }
  }
  const REQUEST = [['credentials', 'same-origin'], ['mode', 'cors'], ['cache', 'default'], ['redirect', 'follow'], ['referrer', 'about:client'], ['referrerPolicy', ''], ['integrity', ''], ['keepalive', false], ['duplex', 'half']]
  fields(Request, 'url method headers destination signal ' + REQUEST.map(r => r[0]).join(' '))
  for (const k of ['text', 'json', 'blob', 'arrayBuffer', 'bytes', 'formData']) Object.defineProperty(Request.prototype, k, { value: { [k]() { return (this._r || new Response(null))[k]() } }[k], writable: true, configurable: true, enumerable: true })
  g.Request = Request
  // A request body as text, and the type it implies (FormData goes as multipart).
  const encodeBody = b => {
    if (b == null) return [undefined, null]
    if (typeof b === 'string') return [b, 'text/plain;charset=UTF-8']
    if (b instanceof URLSearchParams) return [b.toString(), 'application/x-www-form-urlencoded;charset=UTF-8']
    if (b instanceof FormData) {
      const boundary = '----VolantFormBoundary' + Math.random().toString(36).slice(2, 14)
      const parts = [], q = s => String(s).replace(/\r?\n|\r/g, '%0D%0A').replace(/"/g, '%22')
      for (const [k, v] of b._e) {
        const file = v instanceof g.Blob
        parts.push('--' + boundary + '\r\nContent-Disposition: form-data; name="' + q(k) + '"' +
          (file ? '; filename="' + q(v.name || 'blob') + '"\r\nContent-Type: ' + (v.type || 'application/octet-stream') : '') + '\r\n\r\n', v, '\r\n')
      }
      parts.push('--' + boundary + '--\r\n')
      // (Files keep their bytes: a picture isn't text.)
      return [parts.some(p => p instanceof g.Blob) ? new g.Blob(parts)._u8() : parts.join(''), 'multipart/form-data; boundary=' + boundary]
    }
    if (b instanceof g.Blob) return ['_tx' in b._d ? b._d._tx : b._u8(), b.type || null]
    if (b instanceof ArrayBuffer || ArrayBuffer.isView(b)) return [b, null]
    return [String(b), 'text/plain;charset=UTF-8']
  }
  const requestHeaders = (headers, type) => {
    const h = []
    headers.forEach((v, k) => h.push([k, v]))
    if (type && !headers.has('content-type')) h.push(['content-type', type])
    return h
  }
  // Volant's request, waiting for the answer: [status, contentType, text, finalUrl, headers, bytes] or null.
  const send = (method, url, headers, body, credentials, mode) => {
    const u = String(url)
    if (u.startsWith('blob:')) {
      const b = blobURLs.get(u.split('#')[0])
      if (!b || method !== 'GET') return null
      const bytes = b._u8()
      return [200, b.type, b._t, u, `content-type: ${b.type}\r\ncontent-length: ${bytes.length}\r\n`, bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.length)]
    }
    const [data, type] = encodeBody(body)
    return __fetch(method, url, data, requestHeaders(headers, type), credentials || 'same-origin', mode || 'cors')
  }
  // What the network brings to requests and sockets under way, by id (see script/net.rs).
  const underWay = new Map()
  g.__netEvent = (id, kind, ...a) => {
    const h = underWay.get(id)
    if (!h) return
    if (kind === 'end' || kind === 'fail' || kind === 'closed') underWay.delete(id)
    try { h(kind, ...a) } catch (e) { g.reportError(e) }
  }
  const drop = id => { underWay.delete(id); __fetchStop(id) }
  // Starts a request that doesn't hold the page up; `on(kind, ...)` hears head, data, end or fail.
  // Null if it has to be made with `send` (blob: and data: URLs, hosts with no other way).
  const start = (method, url, headers, body, credentials, mode, on) => {
    if (/^(blob|data):/i.test(url)) return null
    const [data, type] = encodeBody(body)
    const id = __fetchStart(method, url, data, requestHeaders(headers, type), credentials || 'same-origin', mode || 'cors')
    if (id !== null) underWay.set(id, on)
    return id
  }
  const parseHeaders = raw => {
    const h = new Headers()
    for (const line of String(raw || '').split('\r\n')) {
      const i = line.indexOf(':')
      if (i > 0) h.append(line.slice(0, i).trim(), line.slice(i + 1).trim())
    }
    return h
  }
  const joined = parts => {
    if (parts.length === 1) return parts[0]
    let n = 0
    for (const p of parts) n += p.byteLength
    const out = new Uint8Array(n)
    let at = 0
    for (const p of parts) { out.set(new Uint8Array(p), at); at += p.byteLength }
    return out.buffer
  }
  // A body still arriving: its pieces so far, for whoever wants them all or as they come.
  class Feed {
    constructor(stop) { this.parts = []; this.done = false; this.err = null; this.waits = []; this.streams = []; this.stop = stop }
    data(buf) { this.parts.push(buf); for (const c of this.streams) try { c.enqueue(new Uint8Array(buf)) } catch (_) {} }
    end() { this.done = true; for (const [res] of this.waits.splice(0)) res(this.joined()); for (const c of this.streams.splice(0)) try { c.close() } catch (_) {} }
    fail(e) { if (this.done || this.err) return; this.err = [e]; for (const w of this.waits.splice(0)) w[1](e); for (const c of this.streams.splice(0)) try { c.error(e) } catch (_) {} }
    joined() { const b = joined(this.parts); if (this.parts.length !== 1) this.parts = [b]; return b.slice(0) }
    all() { return this.err ? Promise.reject(this.err[0]) : this.done ? Promise.resolve(this.joined()) : new Promise((res, rej) => this.waits.push([res, rej])) }
    into(c) {
      for (const p of this.parts) if (p.byteLength) c.enqueue(new Uint8Array(p.slice(0)))
      if (this.err) c.error(this.err[0])
      else if (this.done) c.close()
      else this.streams.push(c)
    }
  }
  g.fetch = function fetch(input, init) {
    let method, url, headers, body, credentials, mode, signal
    try {
      init = init || {}
      const req = input instanceof Request ? input : null
      url = __resolve(req ? req.url : String(input))
      method = (init.method || (req && req.method) || 'GET').toUpperCase()
      signal = init.signal || (req && req.signal)
      if (signal && signal.aborted) return Promise.reject(signal.reason)
      headers = new Headers(init.headers || (req && req.headers))
      credentials = init.credentials || (req && req.credentials) || 'same-origin'
      mode = init.mode || (req && req.mode) || 'cors'
      if (!['cors', 'no-cors', 'same-origin', 'navigate'].includes(mode)) throw new TypeError(`Failed to execute 'fetch': '${mode}' is not a valid RequestMode.`)
      body = init.body !== undefined ? init.body : req && req._b
      if (req && init.body === undefined && req._r) {
        if (req.bodyUsed) throw new TypeError('Cannot construct a Request with a Request object that has already been used.')
        req._r['\0bodyUsed'] = true
      }
    } catch (e) { return Promise.reject(e) }
    // A stream as the body: read to its end, then sent.
    if (body && g.ReadableStream && body instanceof g.ReadableStream) {
      return new Response(body).arrayBuffer().then(b => g.fetch(url, Object.assign({}, init, { method, headers, credentials, mode, signal, body: b })))
    }
    const answer = (status, type, at, raw) => {
      const res = new Response(null, { status: status || 200, headers: parseHeaders(raw), url: at })
      if (status === 0) { res['\0status'] = 0; res['\0type'] = 'opaque'; res['\0url'] = ''; return res }
      res['\0type'] = __origin(at) !== __origin(location.href) ? 'cors' : 'basic'
      if (!res.headers.has('content-type') && type) res.headers.set('content-type', type)
      res['\0redirected'] = at !== url
      return res
    }
    return new Promise((resolve, reject) => {
      let feed = null, id = null
      const abort = () => { if (id !== null) drop(id); const why = signal.reason; reject(why); if (feed) feed.fail(why) }
      const over = () => { if (signal) signal.removeEventListener('abort', abort) }
      id = start(method, url, headers, body, credentials, mode, (kind, ...a) => {
        if (kind === 'head') {
          const res = answer(...a)
          feed = new Feed(() => { drop(id); over() })
          Object.defineProperty(res, '_feed', { value: feed, writable: true })
          resolve(res)
        } else if (kind === 'data') feed.data(a[0])
        else if (kind === 'end') { over(); if (feed) feed.end() }
        else { over(); const e = new TypeError('Failed to fetch'); reject(e); if (feed) feed.fail(e) }
      })
      if (id !== null) { if (signal) signal.addEventListener('abort', abort); return }
      const r = send(method, url, headers, body, credentials, mode)
      if (!r) { reject(new TypeError('Failed to fetch')); return }
      const res = answer(r[0], r[1], r[3], r[4])
      res._body = r[2]
      if (r[5]) Object.defineProperty(res, '_bytes', { value: r[5] })
      resolve(res)
    })
  }

  class XMLHttpRequestEventTarget extends EventTarget {}
  class XMLHttpRequestUpload extends XMLHttpRequestEventTarget {}
  // Each request's insides: how it was opened, and what has come back.
  const xhrs = new WeakMap()
  const XHR_EVENTS = ['loadstart', 'progress', 'abort', 'error', 'load', 'timeout', 'loadend']
  class XMLHttpRequest extends XMLHttpRequestEventTarget {
    constructor() {
      super()
      const upload = new XMLHttpRequestUpload()
      for (const k of XHR_EVENTS) { this['on' + k] = null; upload['on' + k] = null }
      this.onreadystatechange = null
      this.timeout = 0; this.withCredentials = false
      xhrs.set(this, { state: 0, status: 0, text: '', type: '', url: '', headers: null, mine: new Headers(), parts: [], id: null, rtype: '', upload, async: true, run: 0 })
    }
    get readyState() { return xhrs.get(this).state }
    get status() { return xhrs.get(this).status }
    get statusText() { return STATUS[xhrs.get(this).status] || '' }
    get responseURL() { return xhrs.get(this).url.split('#')[0] }
    get upload() { return xhrs.get(this).upload }
    get responseType() { return xhrs.get(this).rtype }
    set responseType(t) {
      const x = xhrs.get(this)
      t = String(t)
      if (x.state >= 3) throw new DOMException("Failed to set the 'responseType' property on 'XMLHttpRequest': The response type cannot be set if the object's state is LOADING or DONE.", 'InvalidStateError')
      if (['', 'arraybuffer', 'blob', 'document', 'json', 'text'].includes(t)) x.rtype = t
    }
    get responseText() {
      const x = xhrs.get(this)
      if (x.rtype !== '' && x.rtype !== 'text') throw new DOMException("Failed to read the 'responseText' property from 'XMLHttpRequest': The value is only accessible if the object's 'responseType' is '' or 'text' (was '" + x.rtype + "').", 'InvalidStateError')
      return xhrText(x)
    }
    get responseXML() {
      const x = xhrs.get(this)
      if (x.rtype !== '' && x.rtype !== 'document') throw new DOMException("Failed to read the 'responseXML' property from 'XMLHttpRequest': The value is only accessible if the object's 'responseType' is '' or 'document'.", 'InvalidStateError')
      return xhrDocument(x)
    }
    get response() {
      const x = xhrs.get(this)
      if (x.rtype === '' || x.rtype === 'text') return xhrText(x)
      if (x.state !== 4 || x.failed) return null
      if ('made' in x) return x.made
      const ct = xhrType(x)
      if (x.rtype === 'json') { try { x.made = JSON.parse(new TextDecoder().decode(joined(x.parts))) } catch (_) { x.made = null } }
      else if (x.rtype === 'document') x.made = xhrDocument(x)
      else { const b = joined(x.parts); x.made = x.rtype === 'blob' ? new g.Blob([b], { type: ct }) : b.slice(0) }
      return x.made
    }
    open(method, url, async) {
      const x = xhrs.get(this)
      method = String(method)
      const at = __urlParse(String(url), document.baseURI)
      if (!at) throw new DOMException(url + ' is not a valid URL.', 'SyntaxError')
      if (!/^[!#$%&'*+\-.^_`|~\w]+$/.test(method)) throw new DOMException("'" + method + "' is not a valid HTTP method.", 'SyntaxError')
      if (/^(connect|trace|track)$/i.test(method)) throw new DOMException("'" + method + "' HTTP method is unsupported.", 'SecurityError')
      if (x.id !== null) drop(x.id)
      Object.assign(x, { method: /^(get|post|head|put|delete|options)$/i.test(method) ? method.toUpperCase() : method, at: at[0], async: arguments.length < 3 || !!async,
        mine: new Headers(), headers: null, parts: [], id: null, status: 0, url: '', failed: false, sent: false, text: '', mime: x.mime, run: x.run + 1 })
      delete x.made
      if (x.state !== 1) { x.state = 1; this.dispatchEvent(new Event('readystatechange')) }
    }
    setRequestHeader(k, v) {
      const x = xhrs.get(this)
      if (x.state !== 1 || x.sent) throw new DOMException("Failed to execute 'setRequestHeader' on 'XMLHttpRequest': The object's state must be OPENED.", 'InvalidStateError')
      x.mine.append(k, String(v).trim())
    }
    overrideMimeType(t) { xhrs.get(this).mime = String(t) }
    getResponseHeader(k) { const h = xhrs.get(this).headers; return h ? h.get(k) : null }
    getAllResponseHeaders() { const h = xhrs.get(this).headers; return h ? [...h].sort((a, b) => a[0] < b[0] ? -1 : 1).map(([k, v]) => k + ': ' + v + '\r\n').join('') : '' }
    abort() {
      const x = xhrs.get(this)
      if (x.id !== null) { drop(x.id); x.id = null }
      x.run++
      if ((x.state === 1 && x.sent) || x.state === 2 || x.state === 3) xhrFail(this, x, 'abort')
      if (x.state === 4) x.state = 0
    }
    send(body) {
      const x = xhrs.get(this)
      if (x.state !== 1 || x.sent) throw new DOMException("Failed to execute 'send' on 'XMLHttpRequest': The object's state must be OPENED.", 'InvalidStateError')
      x.sent = true
      if (x.method === 'GET' || x.method === 'HEAD') body = null
      if (body && body.nodeType === 9) body = new XMLSerializer().serializeToString(body)
      const cred = this.withCredentials ? 'include' : 'same-origin'
      const run = x.run
      const step = n => { x.state = n; this.dispatchEvent(new Event('readystatechange')) }
      const progress = (t, k) => { const total = +(x.headers && !x.headers.has('content-encoding') && x.headers.get('content-length')) || 0; const loaded = x.parts.reduce((n, p) => n + p.byteLength, 0); t.dispatchEvent(new ProgressEvent(k, { lengthComputable: total > 0, loaded, total })) }
      const head = (status, type, at, raw) => {
        x.status = status; x.url = at; x.headers = parseHeaders(raw)
        if (!x.headers.has('content-type') && type) x.headers.set('content-type', type)
      }
      const finish = () => { x.id = null; x.state = 4; this.dispatchEvent(new Event('readystatechange')); if (x.run !== run) return; progress(this, 'load'); progress(this, 'loadend') }
      const whole = r => {
        if (!r) return false
        head(r[0], r[1], r[3], r[4])
        x.parts = [r[5] || new TextEncoder().encode(r[2]).buffer]
        return true
      }
      if (!x.async) {
        if (!whole(send(x.method, x.at, x.mine, body, cred, 'cors'))) { x.state = 4; x.failed = true; throw new DOMException("Failed to execute 'send' on 'XMLHttpRequest': Failed to load '" + x.at + "'.", 'NetworkError') }
        x.state = 4
        this.dispatchEvent(new Event('readystatechange'))
        this.dispatchEvent(new ProgressEvent('load')); this.dispatchEvent(new ProgressEvent('loadend'))
        return
      }
      const up = body != null
      const uploaded = () => { if (!up || x.uploaded === run) return; x.uploaded = run; for (const k of ['progress', 'load', 'loadend']) x.upload.dispatchEvent(new ProgressEvent(k)) }
      this.dispatchEvent(new ProgressEvent('loadstart'))
      if (up) x.upload.dispatchEvent(new ProgressEvent('loadstart'))
      if (x.run !== run || x.state !== 1) return
      let last = 0
      x.id = start(x.method, x.at, x.mine, body, cred, 'cors', (kind, ...a) => {
        if (x.run !== run) return
        if (kind === 'head') { uploaded(); head(...a); step(2) }
        else if (kind === 'data') {
          x.parts.push(a[0])
          if (x.state !== 3) x.state = 3
          this.dispatchEvent(new Event('readystatechange'))
          const now = performance.now()
          if (x.run === run && now - last > 50) { last = now; progress(this, 'progress') }
        }
        else if (kind === 'end') finish()
        else xhrFail(this, x, 'error')
      })
      if (this.timeout > 0) setTimeout(() => { if (x.run !== run || x.state === 4) return; if (x.id !== null) drop(x.id); xhrFail(this, x, 'timeout') }, this.timeout)
      if (x.id !== null) return
      const r = send(x.method, x.at, x.mine, body, cred, 'cors')
      setTimeout(() => {
        if (x.run !== run) return
        if (!whole(r)) { xhrFail(this, x, 'error'); return }
        uploaded(); step(2); if (x.run !== run) return
        step(3); if (x.run !== run) return
        progress(this, 'progress'); finish()
      }, 0)
    }
  }
  const STATUS = { 200: 'OK', 201: 'Created', 202: 'Accepted', 204: 'No Content', 206: 'Partial Content', 301: 'Moved Permanently', 302: 'Found', 304: 'Not Modified', 400: 'Bad Request', 401: 'Unauthorized',
    403: 'Forbidden', 404: 'Not Found', 405: 'Method Not Allowed', 409: 'Conflict', 410: 'Gone', 413: 'Payload Too Large', 422: 'Unprocessable Entity', 429: 'Too Many Requests', 500: 'Internal Server Error',
    502: 'Bad Gateway', 503: 'Service Unavailable', 504: 'Gateway Timeout' }
  const xhrType = x => x.mime || (x.headers && x.headers.get('content-type')) || 'text/xml'
  const xhrFail = (xhr, x, kind) => {
    Object.assign(x, { id: null, state: 4, sent: false, status: 0, url: '', headers: null, parts: [], failed: true })
    x.run++
    xhr.dispatchEvent(new Event('readystatechange'))
    xhr.dispatchEvent(new ProgressEvent(kind)); xhr.dispatchEvent(new ProgressEvent('loadend'))
  }
  // The text so far, in the encoding the answer names (UTF-8 otherwise), decoded again only when there's more.
  const xhrText = x => {
    if (x.state < 3 || x.failed) return ''
    if (x.textOf === x.parts && x.textAt === x.parts.length) return x.text
    const named = /charset=["']?([^"';\s]+)/i.exec(xhrType(x))
    let d
    try { d = new TextDecoder(named ? named[1] : 'utf-8') } catch (_) { d = new TextDecoder() }
    x.text = d.decode(joined(x.parts)); x.textOf = x.parts; x.textAt = x.parts.length
    return x.text
  }
  const xhrDocument = x => {
    if (x.state !== 4 || x.failed) return null
    if ('doc' in x && x.docOf === x.parts) return x.doc
    const t = xhrType(x).split(';')[0].trim().toLowerCase()
    const kind = t === 'text/html' ? (x.rtype === 'document' ? 'text/html' : null) : t === 'text/xml' || t === 'application/xml' || t.endsWith('+xml') ? 'application/xml' : null
    x.docOf = x.parts
    x.doc = null
    if (kind) { const doc = new DOMParser().parseFromString(xhrText(x), kind); if (kind === 'text/html' || !doc.getElementsByTagName('parsererror').length) x.doc = doc }
    return x.doc
  }
  for (const C of [XMLHttpRequest, XMLHttpRequest.prototype]) for (const [k, v] of Object.entries({ UNSENT: 0, OPENED: 1, HEADERS_RECEIVED: 2, LOADING: 3, DONE: 4 })) Object.defineProperty(C, k, { value: v, enumerable: true })
  Object.assign(g, { XMLHttpRequestEventTarget, XMLHttpRequestUpload, XMLHttpRequest })

  const states = (C, names) => { for (const o of [C, C.prototype]) names.forEach((n, i) => Object.defineProperty(o, n, { value: i, enumerable: true })) }
  const sockets = new WeakMap()
  g.WebSocket = class WebSocket extends EventTarget {
    constructor(url, protocols) {
      super()
      if (!arguments.length) throw new TypeError("Failed to construct 'WebSocket': 1 argument required, but only 0 present.")
      const p = __urlParse(String(url), document.baseURI)
      if (!p) throw new DOMException(`Failed to construct 'WebSocket': The URL '${url}' is invalid.`, 'SyntaxError')
      const href = p[0].replace(/^http/, 'ws')
      if (!/^wss?:/.test(href)) throw new DOMException(`Failed to construct 'WebSocket': The URL's scheme must be either 'http', 'https', 'ws', or 'wss'.`, 'SyntaxError')
      if (href.includes('#')) throw new DOMException(`Failed to construct 'WebSocket': The URL contains a fragment identifier.`, 'SyntaxError')
      const list = protocols === undefined ? [] : typeof protocols === 'string' ? [protocols] : [...protocols].map(String)
      if (new Set(list).size !== list.length || list.some(x => !/^[!#$%&'*+\-.^_`|~\w]+$/.test(x))) throw new DOMException(`Failed to construct 'WebSocket': The subprotocol list is invalid.`, 'SyntaxError')
      const host = new URL(href.replace(/^ws/, 'http')).hostname
      if (href.startsWith('ws:') && location.protocol === 'https:' && !/^(localhost|127\.|\[::1\])/.test(host)) throw new DOMException(`Failed to construct 'WebSocket': An insecure WebSocket connection may not be initiated from a page loaded over HTTPS.`, 'SecurityError')
      const s = { url: href, state: 0, protocol: '', binary: 'blob', id: null, waiting: 0 }
      sockets.set(this, s)
      this.onopen = this.onmessage = this.onerror = this.onclose = null
      const closed = (code, reason, clean) => {
        if (s.state === 3) return
        s.state = 3
        if (!clean) this.dispatchEvent(new Event('error'))
        this.dispatchEvent(new CloseEvent('close', { code, reason, wasClean: clean }))
      }
      s.closed = closed
      s.id = __wsOpen(href.replace(/^ws/, 'http'), ...list)
      if (s.id === null) { setTimeout(() => closed(1006, '', false), 0); return }
      const origin = __origin(href.replace(/^ws/, 'http')).replace(/^http/, 'ws')
      const message = data => { if (s.state === 1) this.dispatchEvent(new MessageEvent('message', { data, origin })) }
      underWay.set(s.id, (kind, ...a) => {
        if (kind === 'open') { if (s.state === 0) { s.state = 1; s.protocol = a[0]; this.dispatchEvent(new Event('open')) } }
        else if (kind === 'text') message(a[0])
        else if (kind === 'binary') message(s.binary === 'blob' ? new g.Blob([a[0]]) : a[0])
        else closed(...a)
      })
    }
    get url() { return sockets.get(this).url }
    get readyState() { return sockets.get(this).state }
    get protocol() { return sockets.get(this).protocol }
    get extensions() { return '' }
    get bufferedAmount() { return sockets.get(this).waiting }
    get binaryType() { return sockets.get(this).binary }
    set binaryType(v) { if (v === 'blob' || v === 'arraybuffer') sockets.get(this).binary = v }
    send(data) {
      if (!arguments.length) throw new TypeError("Failed to execute 'send' on 'WebSocket': 1 argument required, but only 0 present.")
      const s = sockets.get(this)
      if (s.state === 0) throw new DOMException("Failed to execute 'send' on 'WebSocket': Still in CONNECTING state.", 'InvalidStateError')
      const d = data instanceof g.Blob ? data._u8() : data instanceof ArrayBuffer || ArrayBuffer.isView(data) ? data : String(data)
      if (s.state !== 1) { s.waiting += typeof d === 'string' ? d.length : d.byteLength; return }
      __wsSend(s.id, d)
    }
    close(code, reason) {
      const s = sockets.get(this)
      if (code !== undefined && (code = +code) !== 1000 && !(code >= 3000 && code <= 4999)) throw new DOMException(`Failed to execute 'close' on 'WebSocket': The close code must be either 1000, or between 3000 and 4999. ${code} is neither.`, 'InvalidAccessError')
      reason = reason === undefined ? '' : String(reason)
      if (new TextEncoder().encode(reason).length > 123) throw new DOMException("Failed to execute 'close' on 'WebSocket': The close reason must not be greater than 123 UTF-8 bytes.", 'SyntaxError')
      if (s.state >= 2) return
      const early = s.state === 0
      s.state = 2
      if (s.id === null) return
      __wsClose(s.id, code === undefined ? (reason ? 1000 : undefined) : code, reason)
      if (early) { underWay.delete(s.id); setTimeout(() => s.closed(1006, '', false), 0) }
    }
  }
  states(g.WebSocket, ['CONNECTING', 'OPEN', 'CLOSING', 'CLOSED'])
  Object.defineProperty(g.WebSocket.prototype, Symbol.toStringTag, { value: 'WebSocket', configurable: true })

  // Server-sent events: a GET whose answer never ends, read line by line; dropped connections are made again.
  const sources = new WeakMap()
  g.EventSource = class EventSource extends EventTarget {
    constructor(url, init) {
      super()
      const p = __urlParse(String(url), document.baseURI)
      if (!p) throw new DOMException(`Failed to construct 'EventSource': Cannot open an EventSource to '${url}'. The URL is invalid.`, 'SyntaxError')
      const s = { url: p[0], state: 0, retry: 3000, last: '', id: null, cred: !!(init && init.withCredentials) }
      sources.set(this, s)
      this.onopen = this.onmessage = this.onerror = null
      const connect = () => {
        if (s.state === 2) return
        const h = new Headers({ Accept: 'text/event-stream', 'Cache-Control': 'no-store' })
        if (s.last) h.set('Last-Event-ID', s.last)
        const dec = new TextDecoder()
        let rest = '', data = [], type = '', origin = '', lastId = s.last
        const line = l => {
          if (l === '') {
            s.last = lastId
            if (data.length) { const e = new MessageEvent(type || 'message', { data: data.join('\n'), origin, lastEventId: s.last }); data = []; type = ''; if (s.state !== 2) this.dispatchEvent(e) }
            type = ''
            return
          }
          const k = l.indexOf(':')
          if (k === 0) return
          const f = k < 0 ? l : l.slice(0, k)
          let v = k < 0 ? '' : l.slice(k + 1)
          if (v[0] === ' ') v = v.slice(1)
          if (f === 'data') data.push(v)
          else if (f === 'event') type = v
          else if (f === 'id') { if (!v.includes('\0')) lastId = v }
          else if (f === 'retry' && /^\d+$/.test(v)) s.retry = +v
        }
        const text = t => {
          rest += t
          let at = 0
          for (;;) {
            const m = /\r\n|\n|\r/g
            m.lastIndex = at
            const e = m.exec(rest)
            // (A \r at the very end may be half of a \r\n.)
            if (!e || (e[0] === '\r' && e.index === rest.length - 1)) break
            line(rest.slice(at, e.index))
            at = e.index + e[0].length
          }
          rest = rest.slice(at)
        }
        const over = again => {
          if (s.state === 2) return
          s.id = null
          s.state = again ? 0 : 2
          this.dispatchEvent(new Event('error'))
          if (again) setTimeout(connect, s.retry)
        }
        s.id = start('GET', s.url, h, null, s.cred ? 'include' : 'same-origin', 'event-source', (kind, ...a) => {
          if (s.state === 2) return
          if (kind === 'head') {
            if (a[0] !== 200 || !/^text\/event-stream\b/i.test(a[1])) { drop(s.id); over(false); return }
            origin = __origin(a[2])
            s.state = 1
            this.dispatchEvent(new Event('open'))
          } else if (kind === 'data') text(dec.decode(a[0], { stream: true }))
          else over(true)
        })
        if (s.id === null) setTimeout(() => over(false), 0)
      }
      connect()
    }
    get url() { return sources.get(this).url }
    get readyState() { return sources.get(this).state }
    get withCredentials() { return sources.get(this).cred }
    close() { const s = sources.get(this); s.state = 2; if (s.id !== null) { drop(s.id); s.id = null } }
  }
  states(g.EventSource, ['CONNECTING', 'OPEN', 'CLOSED'])

  // ---------------------------------------------------------------- observers
  // Both kinds look when __observe is called: after the page's work, once its layout,
  // its scroll position or its window may have changed (and soon after observe()).
  const resizers = new Set(), watchers = new Set()
  let unseen = false
  const report = (o, cb, list) => { try { cb.call(o, list, o) } catch (e) { g.reportError(e) } }
  const boxOf = b => new g.DOMRectReadOnly(b[0], b[1], b[2], b[3])
  const needElement = (el, what) => { if (!(el && el.nodeType === 1)) throw new TypeError(`Failed to execute 'observe' on '${what}': parameter 1 is not of type 'Element'.`) }
  g.__observe = changed => {
    if (!changed && !unseen) return
    unseen = false
    // Sizes first, over again while callbacks change them (deeper ones only, as the specification has it, so it ends).
    for (let depth = 0, round = 0; round < 8; round++) {
      let least = Infinity
      const due = []
      for (const o of resizers) {
        const list = []
        for (const [el, t] of o._t) {
          const b = (el.isConnected && __box(el)) || [0, 0, 0, 0, 0, 0, 0, 0]
          const w = t.border ? b[2] : b[6], h = t.border ? b[3] : b[7]
          if (w === t.w && h === t.h) continue
          const at = t.depth()
          if (round && at <= depth) continue
          t.w = w; t.h = h
          least = Math.min(least, at)
          const size = (w, h) => Object.freeze([Object.assign(Object.create(ResizeObserverSize.prototype), { inlineSize: w, blockSize: h })])
          const k = g.devicePixelRatio
          list.push(Object.assign(Object.create(ResizeObserverEntry.prototype), { target: el, contentRect: boxOf([b[4], b[5], b[6], b[7]]), borderBoxSize: size(b[2], b[3]), contentBoxSize: size(b[6], b[7]), devicePixelContentBoxSize: size(Math.round(b[6] * k), Math.round(b[7] * k)) }))
        }
        if (list.length) due.push([o, list])
      }
      if (!due.length) break
      depth = least
      for (const [o, list] of due) report(o, o._cb, list)
    }
    for (const o of [...watchers]) {
      if (!o._t.size) continue
      const root = o.root && o.root.nodeType === 1 ? o.root : null
      const rb = root ? __box(root) : [0, 0, g.innerWidth, g.innerHeight]
      const list = [], time = performance.now()
      const R = rb && [rb[0] - o._m[3](rb[2]), rb[1] - o._m[0](rb[3]), rb[0] + rb[2] + o._m[1](rb[2]), rb[1] + rb[3] + o._m[2](rb[3])]
      for (const [el, was] of o._t) {
        const b = R && el.isConnected && (!root || (root !== el && root.contains(el))) ? __box(el) : null
        let hit = false, ratio = 0, x = [0, 0, 0, 0]
        if (b) {
          const l = Math.max(b[0], R[0]), t = Math.max(b[1], R[1]), r = Math.min(b[0] + b[2], R[2]), m = Math.min(b[1] + b[3], R[3])
          hit = r >= l && m >= t
          if (hit) { x = [l, t, r - l, m - t]; ratio = b[2] * b[3] > 0 ? Math.min(1, (x[2] * x[3]) / (b[2] * b[3])) : 1 }
        }
        let at = 0
        if (hit) { at = o.thresholds.findIndex(v => v > ratio); if (at < 0) at = o.thresholds.length }
        if (was.at === at && was.hit === hit) continue
        o._t.set(el, { at, hit })
        list.push(new IntersectionObserverEntry({ time, target: el, rootBounds: R ? boxOf([R[0], R[1], R[2] - R[0], R[3] - R[1]]) : null, boundingClientRect: boxOf(b || [0, 0, 0, 0]), intersectionRect: boxOf(x), isIntersecting: hit, intersectionRatio: ratio, isVisible: false }))
      }
      if (list.length) report(o, o._cb, list)
    }
  }
  const look = () => { unseen = true }
  class ResizeObserverEntry { constructor() { throw new TypeError('Illegal constructor') } }
  class ResizeObserverSize { constructor() { throw new TypeError('Illegal constructor') } }
  g.ResizeObserverEntry = ResizeObserverEntry
  g.ResizeObserverSize = ResizeObserverSize
  g.ResizeObserver = class ResizeObserver {
    constructor(cb) {
      if (typeof cb !== 'function') throw new TypeError("Failed to construct 'ResizeObserver': parameter 1 is not of type 'Function'.")
      Object.defineProperties(this, { _cb: { value: cb }, _t: { value: new Map() } })
    }
    observe(el, o) {
      needElement(el, 'ResizeObserver')
      this._t.delete(el)
      this._t.set(el, { w: 0, h: 0, border: !!o && o.box === 'border-box', depth: () => { let n = 0; for (let e = el; e; e = e.parentElement) n++; return n } })
      resizers.add(this)
      look()
    }
    unobserve(el) { needElement(el, 'ResizeObserver'); this._t.delete(el); if (!this._t.size) resizers.delete(this) }
    disconnect() { this._t.clear(); resizers.delete(this) }
  }
  g.ReportingObserver = class ReportingObserver { observe() {} disconnect() {} }
  class IntersectionObserverEntry {
    constructor(init) { Object.assign(this, init) }
  }
  g.IntersectionObserverEntry = IntersectionObserverEntry
  g.IntersectionObserver = class IntersectionObserver {
    constructor(cb, opts) {
      if (typeof cb !== 'function') throw new TypeError("Failed to construct 'IntersectionObserver': parameter 1 is not of type 'Function'.")
      opts = opts || {}
      const parts = String(opts.rootMargin === undefined ? '0px' : opts.rootMargin).trim().split(/\s+/).filter(Boolean)
      const m = (parts.length ? parts : ['0px']).map(p => { const v = /^([+-]?[\d.]+)(px|%)?$/.exec(p); if (!v || (!v[2] && +v[1])) throw new DOMException("Failed to construct 'IntersectionObserver': rootMargin must be specified in pixels or percent.", 'SyntaxError'); return [+v[1], v[2] === '%' ? '%' : 'px'] })
      if (m.length > 4) throw new DOMException("Failed to construct 'IntersectionObserver': Extra text found at the end of rootMargin.", 'SyntaxError')
      const sides = [m[0], m[1] || m[0], m[2] || m[0], m[3] || m[1] || m[0]]
      const t = (opts.threshold === undefined ? [0] : [].concat(opts.threshold)).map(Number)
      if (t.some(v => !(v >= 0 && v <= 1))) throw new RangeError("Failed to construct 'IntersectionObserver': Threshold values must be numbers between 0 and 1")
      if (!t.length) t.push(0)
      this.root = opts.root || null
      this.rootMargin = sides.map(v => v[0] + v[1]).join(' ')
      this.thresholds = Object.freeze(t.sort((a, b) => a - b))
      Object.defineProperties(this, { _cb: { value: cb }, _t: { value: new Map() }, _m: { value: sides.map(([n, u]) => len => u === '%' ? n * len / 100 : n) } })
    }
    observe(el) { needElement(el, 'IntersectionObserver'); if (this._t.has(el)) return; this._t.set(el, { at: -1, hit: null }); watchers.add(this); look() }
    unobserve(el) { needElement(el, 'IntersectionObserver'); this._t.delete(el); if (!this._t.size) watchers.delete(this) }
    disconnect() { this._t.clear(); watchers.delete(this) }
    takeRecords() { return [] }
  }

  // ---------------------------------------------------------------- data
  const B64 = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/'
  // Window's btoa and atob (forgiving base64), with the spec's errors.
  g.btoa = function btoa(s) {
    if (!arguments.length) throw new TypeError("Window.btoa: At least 1 argument required, but only 0 passed")
    s = String(s)
    const out = []
    for (let i = 0; i < s.length; i += 3) {
      const a = s.charCodeAt(i), b = s.charCodeAt(i + 1), c = s.charCodeAt(i + 2)
      if (a > 255 || b > 255 || c > 255) throw new DOMException('The string contains characters outside of the Latin1 range.', 'InvalidCharacterError')
      const n = (a << 16) | ((b || 0) << 8) | (c || 0)
      out.push(B64[(n >> 18) & 63] + B64[(n >> 12) & 63] + (i + 1 < s.length ? B64[(n >> 6) & 63] : '=') + (i + 2 < s.length ? B64[n & 63] : '='))
    }
    return out.join('')
  }
  g.atob = function atob(s) {
    if (!arguments.length) throw new TypeError("Window.atob: At least 1 argument required, but only 0 passed")
    s = String(s).replace(/[\t\n\f\r ]/g, '')
    if (s.length % 4 === 0) s = s.replace(/==?$/, '')
    if (s.length % 4 === 1 || /[^A-Za-z0-9+/]/.test(s)) throw new DOMException('The string to be decoded is not correctly encoded.', 'InvalidCharacterError')
    const out = []
    let bits = 0, n = 0
    for (let i = 0; i < s.length; i++) {
      n = ((n << 6) | B64.indexOf(s[i])) & 0xffffff; bits += 6
      if (bits >= 8) { bits -= 8; out.push((n >> bits) & 255) }
    }
    let r = ''
    for (let i = 0; i < out.length; i += 8192) r += String.fromCharCode.apply(null, out.slice(i, i + 8192))
    return r
  }
  g.TextEncoder = class TextEncoder {
    get encoding() { return 'utf-8' }
    encode(s) { return __encode(s === undefined ? '' : String(s)) }
    encodeInto(s, dest) {
      if (!(dest instanceof Uint8Array)) throw new TypeError('encodeInto needs a Uint8Array')
      s = String(s)
      let read = 0, written = 0
      for (const ch of s) {
        const b = __encode(ch)
        if (written + b.length > dest.length) break
        dest.set(b, written)
        written += b.length
        read += ch.length
      }
      return { read, written }
    }
  }
  g.TextDecoder = class TextDecoder {
    constructor(label, options) {
      const enc = __encodingFor(label === undefined ? 'utf-8' : String(label))
      if (enc === null || enc === 'replacement') throw new RangeError('The encoding label provided (' + label + ') is invalid.')
      options = options == null ? {} : options
      if (typeof options !== 'object' && typeof options !== 'function') throw new TypeError('options must be an object')
      Object.defineProperty(this, '_s', { value: { enc, fatal: !!options.fatal, ignoreBOM: !!options.ignoreBOM, pending: [], bomSeen: false } })
    }
    get encoding() { return this._s.enc.toLowerCase() }
    get fatal() { return this._s.fatal }
    get ignoreBOM() { return this._s.ignoreBOM }
    decode(input, options) {
      const s = this._s
      const stream = !!(options && options.stream)
      let bytes
      if (input === undefined) bytes = new Uint8Array(0)
      else if (input instanceof ArrayBuffer || (typeof SharedArrayBuffer !== 'undefined' && input instanceof SharedArrayBuffer)) bytes = new Uint8Array(input)
      else if (ArrayBuffer.isView(input)) bytes = new Uint8Array(input.buffer, input.byteOffset, input.byteLength)
      else throw new TypeError('decode needs an ArrayBuffer or a view of one')
      if (s.pending.length) { const all = new Uint8Array(s.pending.length + bytes.length); all.set(s.pending); all.set(bytes, s.pending.length); bytes = all }
      const [text, used] = __decode(s.enc, bytes, s.fatal, stream)
      s.pending = stream ? Array.from(bytes.subarray(used)) : []
      let out = text
      // A byte order mark at the very start is dropped (unless ignoreBOM).
      if (!s.bomSeen && out.length) {
        s.bomSeen = true
        if (!s.ignoreBOM && ['UTF-8', 'UTF-16LE', 'UTF-16BE'].includes(s.enc) && out.charCodeAt(0) === 0xFEFF) out = out.slice(1)
      }
      if (!stream) s.bomSeen = false
      return out
    }
  }
  g.unescape = g.unescape || (s => String(s).replace(/%([0-9a-fA-F]{2})/g, (_, h) => String.fromCharCode(parseInt(h, 16))))
  g.escape = g.escape || (s => String(s).replace(/[^A-Za-z0-9@*_+\-./]/g, c => { const n = c.charCodeAt(0); return n < 256 ? '%' + (n < 16 ? '0' : '') + n.toString(16).toUpperCase() : '%u' + n.toString(16).toUpperCase().padStart(4, '0') }))
  // A Blob keeps text as text until its bytes are wanted, and bytes as bytes.
  g.Blob = class Blob {
    constructor(parts, opts) {
      parts = parts == null ? [] : parts
      if (typeof parts !== 'object' || typeof parts[Symbol.iterator] !== 'function') throw new TypeError("Failed to construct 'Blob': The provided value cannot be converted to a sequence.")
      const list = [...parts]
      let text = true
      for (const p of list) if (p instanceof ArrayBuffer || ArrayBuffer.isView(p) || (p instanceof Blob && !('_tx' in p._d))) text = false
      const d = {}
      if (text) d._tx = list.map(p => p instanceof Blob ? p._d._tx : String(p)).join('')
      else {
        const chunks = list.map(p => p instanceof ArrayBuffer ? new Uint8Array(p) : ArrayBuffer.isView(p) ? new Uint8Array(p.buffer, p.byteOffset, p.byteLength) : p instanceof Blob ? p._u8() : __encode(String(p)))
        const out = new Uint8Array(chunks.reduce((n, c) => n + c.length, 0))
        let at = 0
        for (const c of chunks) { out.set(c, at); at += c.length }
        d._b = out
      }
      Object.defineProperty(this, '_d', { value: d })
      const type = opts && opts.type !== undefined ? String(opts.type) : ''
      this.type = /[^\x20-\x7e]/.test(type) ? '' : type.toLowerCase()
    }
    get size() { return this._u8().length }
    get _t() { const d = this._d; return '_tx' in d ? d._tx : (d._tx = new TextDecoder().decode(d._b)) }
    _u8() { const d = this._d; return d._b || (d._b = __encode(d._tx)) }
    text() { return Promise.resolve(this._t) }
    arrayBuffer() { const u = this._u8(); return Promise.resolve(u.buffer.slice(u.byteOffset, u.byteOffset + u.length)) }
    bytes() { return Promise.resolve(new Uint8Array(this._u8())) }
    slice(a, b, type) {
      const u = this._u8(), n = u.length
      const at = v => v === undefined ? undefined : v < 0 ? Math.max(n + v, 0) : Math.min(v, n)
      const s = at(a) || 0, e = b === undefined ? n : at(b)
      return new Blob([u.slice(s, Math.max(s, e))], { type: type === undefined ? '' : type })
    }
    stream() { const u = this._u8(); return new ReadableStream({ start(c) { c.enqueue(new Uint8Array(u)); c.close() } }) }
  }
  // Blobs and files can be cloned (they share their bytes, which never change) and stored (script/storage.rs).
  Object.defineProperty(g.Blob.prototype, Symbol.toStringTag, { value: 'Blob', configurable: true })
  Object.defineProperty(g.Blob.prototype, '\0clone', { value() {
    const c = Object.create(Object.getPrototypeOf(this))
    Object.defineProperty(c, '_d', { value: this._d })
    for (const k of ['type', 'name', 'lastModified']) if (k in this) c[k] = this[k]
    return c
  } })
  Object.defineProperty(g.Blob.prototype, '\0save', { value() { const f = g.File && this instanceof g.File; return ['Blob', this._u8(), this.type, f ? this.name : null, f ? this.lastModified : null] } })
  g.__revive = ([kind, bytes, type, name, at]) => {
    if (kind !== 'Blob') return null
    if (name === null) return new g.Blob([bytes], { type })
    return Object.assign(new g.File([bytes], name, { type }), { lastModified: at })
  }
  // ---- Streams: ReadableStream, WritableStream, TransformStream and the
  // encoder/decoder streams, with the queueing the specification describes.
  {
    const size1 = () => 1
    const strategyOf = (s, hwm) => {
      s = s || {}
      const h = s.highWaterMark === undefined ? hwm : Number(s.highWaterMark)
      if (Number.isNaN(h) || h < 0) throw new RangeError('highWaterMark must be a non-negative number')
      if (s.size !== undefined && typeof s.size !== 'function') throw new TypeError('size must be a function')
      return { hwm: h, size: s.size || size1 }
    }
    const later = f => Promise.resolve().then(f)
    class ReadableStreamDefaultController {
      constructor() { throw new TypeError('Illegal constructor') }
      get desiredSize() { const s = this._s; return s._state === 'errored' ? null : s._state === 'closed' ? 0 : this._hwm - this._qsize }
      enqueue(chunk) {
        const s = this._s
        if (this._closing || s._state !== 'readable') throw new TypeError('The stream is not readable')
        if (s._reads.length) { s._reads.shift().res({ value: chunk, done: false }) }
        else {
          let n
          try { n = Number(this._size(chunk)) } catch (e) { this.error(e); throw e }
          if (Number.isNaN(n) || n < 0 || n === Infinity) { const e = new RangeError('invalid chunk size'); this.error(e); throw e }
          this._q.push([chunk, n]); this._qsize += n
        }
        this._pullMaybe()
      }
      close() {
        const s = this._s
        if (this._closing || s._state !== 'readable') throw new TypeError('The stream can\'t be closed')
        this._closing = true
        if (!this._q.length) s._close()
      }
      error(e) { this._s._error(e) }
      _pullMaybe() {
        const s = this._s
        if (!this._started || this._closing || s._state !== 'readable') return
        if (!(s._reads.length || this.desiredSize > 0)) return
        if (this._pulling) { this._again = true; return }
        this._pulling = true
        let p
        try { p = Promise.resolve(this._pull ? this._pull(this) : undefined) } catch (e) { p = Promise.reject(e) }
        p.then(() => { this._pulling = false; if (this._again) { this._again = false; this._pullMaybe() } }, e => this.error(e))
      }
    }
    class ReadableStreamDefaultReader {
      constructor(stream) {
        if (!(stream instanceof ReadableStream)) throw new TypeError('not a ReadableStream')
        if (stream._reader) throw new TypeError('The stream is locked')
        stream._reader = this
        this._s = stream
        this._closed = new Promise((res, rej) => { this._cres = res; this._crej = rej })
        this._closed.catch(() => {})
        if (stream._state === 'closed') this._cres()
        else if (stream._state === 'errored') this._crej(stream._err)
      }
      get closed() { return this._closed }
      read() {
        const s = this._s
        if (!s) return Promise.reject(new TypeError('The reader was released'))
        if (s._state === 'closed') return Promise.resolve({ value: undefined, done: true })
        if (s._state === 'errored') return Promise.reject(s._err)
        const c = s._c
        if (c._q.length) {
          const [v, n] = c._q.shift()
          c._qsize -= n
          if (c._closing && !c._q.length) s._close()
          else c._pullMaybe()
          return Promise.resolve({ value: v, done: false })
        }
        return new Promise((res, rej) => { s._reads.push({ res, rej }); c._pullMaybe() })
      }
      cancel(reason) { return this._s ? this._s._cancel(reason) : Promise.reject(new TypeError('The reader was released')) }
      releaseLock() {
        const s = this._s
        if (!s) return
        const e = new TypeError('The reader was released')
        for (const r of s._reads.splice(0)) r.rej(e)
        if (s._state === 'readable') this._crej(e)
        else { this._closed = Promise.reject(e); this._closed.catch(() => {}) }
        s._reader = null; this._s = null
      }
    }
    class ReadableStream {
      constructor(source, strategy) {
        source = source == null ? {} : source
        if (source.type === 'bytes') strategy = Object.assign({ highWaterMark: 0 }, strategy, { size: undefined })
        const { hwm, size } = strategyOf(strategy, 1)
        this._state = 'readable'; this._reads = []; this._reader = null
        const c = Object.create(ReadableStreamDefaultController.prototype)
        Object.assign(c, { _s: this, _q: [], _qsize: 0, _hwm: hwm, _size: size, _closing: false, _started: false, _pulling: false, _again: false })
        c._pull = source.pull && (ctl => source.pull.call(source, ctl))
        c._cancel = source.cancel && (r => source.cancel.call(source, r))
        if (source.type === 'bytes') { c.byobRequest = null }
        this._c = c
        const st = source.start ? source.start.call(source, c) : undefined
        Promise.resolve(st).then(() => { c._started = true; c._pullMaybe() }, e => c.error(e))
      }
      get locked() { return !!this._reader }
      getReader(opts) {
        if (opts && opts.mode !== undefined && String(opts.mode) !== 'byob') throw new TypeError('invalid reader mode')
        return new ReadableStreamDefaultReader(this)
      }
      cancel(reason) { return this._reader ? Promise.reject(new TypeError('The stream is locked')) : this._cancel(reason) }
      _cancel(reason) {
        if (this._state === 'closed') return Promise.resolve()
        if (this._state === 'errored') return Promise.reject(this._err)
        this._c._q = []; this._c._qsize = 0
        this._close()
        let p
        try { p = Promise.resolve(this._c._cancel ? this._c._cancel(reason) : undefined) } catch (e) { p = Promise.reject(e) }
        return p.then(() => undefined)
      }
      _close() {
        if (this._state !== 'readable') return
        this._state = 'closed'
        for (const r of this._reads.splice(0)) r.res({ value: undefined, done: true })
        if (this._reader) this._reader._cres()
      }
      _error(e) {
        if (this._state !== 'readable') return
        this._state = 'errored'; this._err = e
        this._c._q = []; this._c._qsize = 0
        for (const r of this._reads.splice(0)) r.rej(e)
        if (this._reader) this._reader._crej(e)
      }
      tee() {
        const reader = this.getReader()
        let ca, cb, canceled = 0, reasons = []
        let resolveCancel
        const cancelled = new Promise(r => { resolveCancel = r })
        const pump = () => reader.read().then(({ value, done }) => {
          if (done) { try { ca.close() } catch (e) {} try { cb.close() } catch (e) {} return }
          try { ca.enqueue(value) } catch (e) {}
          try { cb.enqueue(value) } catch (e) {}
        }, e => { ca.error(e); cb.error(e) })
        const branch = i => new ReadableStream({
          start(c) { if (i) cb = c; else ca = c },
          pull: () => pump(),
          cancel(r) { reasons[i] = r; if (++canceled === 2) resolveCancel(reader.cancel(reasons)); return cancelled }
        })
        return [branch(0), branch(1)]
      }
      pipeTo(dest, opts) {
        opts = opts || {}
        if (!(dest instanceof WritableStream)) return Promise.reject(new TypeError('pipeTo needs a WritableStream'))
        if (this.locked || dest.locked) return Promise.reject(new TypeError('The stream is locked'))
        const reader = this.getReader(), writer = dest.getWriter()
        const signal = opts.signal
        return new Promise((res, rej) => {
          let done = false
          const finish = (err, failed) => {
            if (done) return
            done = true
            reader.releaseLock(); writer.releaseLock()
            failed ? rej(err) : res()
          }
          if (signal) {
            const abort = () => {
              const why = signal.reason
              const steps = []
              if (!opts.preventAbort) steps.push(writer.abort(why))
              if (!opts.preventCancel) steps.push(reader.cancel(why))
              Promise.all(steps).then(() => finish(why, true), e => finish(e, true))
            }
            if (signal.aborted) return abort()
            signal.addEventListener('abort', abort)
          }
          const step = () => {
            if (done) return
            writer.ready.then(() => reader.read()).then(({ value, done: end }) => {
              if (end) {
                if (opts.preventClose) finish()
                else writer.close().then(() => finish(), e => finish(e, true))
                return
              }
              writer.write(value).catch(() => {})
              step()
            }, e => {
              if (this._state === 'errored') {
                if (opts.preventAbort) finish(e, true)
                else writer.abort(e).then(() => finish(e, true), () => finish(e, true))
              } else {
                if (opts.preventCancel) finish(e, true)
                else reader.cancel(e).then(() => finish(e, true), () => finish(e, true))
              }
            })
          }
          step()
        })
      }
      pipeThrough(pair, opts) {
        if (this.locked) throw new TypeError('The stream is locked')
        if (pair.writable.locked) throw new TypeError('The writable side is locked')
        this.pipeTo(pair.writable, opts).catch(() => {})
        return pair.readable
      }
      values(opts) {
        const reader = this.getReader(), keep = opts && opts.preventCancel
        const it = {
          next: () => reader.read().then(r => { if (r.done) reader.releaseLock(); return r }),
          return: v => {
            const p = keep ? Promise.resolve() : reader.cancel(v)
            reader.releaseLock()
            return p.then(() => ({ value: v, done: true }))
          },
          [Symbol.asyncIterator]() { return this }
        }
        return it
      }
      [Symbol.asyncIterator](opts) { return this.values(opts) }
      static from(src) {
        if (src instanceof ReadableStream) return src
        const it = src[Symbol.asyncIterator] ? src[Symbol.asyncIterator]() : src[Symbol.iterator]()
        return new ReadableStream({
          pull(c) { return Promise.resolve(it.next()).then(r => Promise.resolve(r.value).then(v => r.done ? c.close() : c.enqueue(v))) },
          cancel(r) { return it.return ? Promise.resolve(it.return(r)).then(() => undefined) : undefined }
        }, { highWaterMark: 0 })
      }
    }
    Object.defineProperty(ReadableStream.prototype, Symbol.toStringTag, { value: 'ReadableStream', configurable: true })
    class WritableStreamDefaultController {
      constructor() { throw new TypeError('Illegal constructor') }
      error(e) { this._s._error(e) }
      get signal() { return this._ac.signal }
    }
    class WritableStreamDefaultWriter {
      constructor(stream) {
        if (!(stream instanceof WritableStream)) throw new TypeError('not a WritableStream')
        if (stream._writer) throw new TypeError('The stream is locked')
        stream._writer = this
        this._s = stream
        this._closed = new Promise((res, rej) => { this._cres = res; this._crej = rej })
        this._closed.catch(() => {})
        if (stream._state === 'closed') this._cres()
        else if (stream._state === 'errored') this._crej(stream._err)
      }
      get closed() { return this._closed }
      get ready() { const s = this._s; return s ? s._ready() : Promise.reject(new TypeError('The writer was released')) }
      get desiredSize() { const s = this._s; if (!s) throw new TypeError('The writer was released'); return s._state === 'errored' ? null : s._state === 'closed' ? 0 : s._hwm - s._qsize }
      write(chunk) { return this._s ? this._s._write(chunk) : Promise.reject(new TypeError('The writer was released')) }
      close() { return this._s ? this._s._closeW() : Promise.reject(new TypeError('The writer was released')) }
      abort(r) { return this._s ? this._s._abort(r) : Promise.reject(new TypeError('The writer was released')) }
      releaseLock() {
        const s = this._s
        if (!s) return
        const e = new TypeError('The writer was released')
        if (s._state === 'writable') this._crej(e)
        else { this._closed = Promise.reject(e); this._closed.catch(() => {}) }
        s._writer = null; this._s = null
      }
    }
    class WritableStream {
      constructor(sink, strategy) {
        sink = sink == null ? {} : sink
        const { hwm, size } = strategyOf(strategy, 1)
        Object.assign(this, { _state: 'writable', _writer: null, _q: [], _qsize: 0, _hwm: hwm, _size: size, _busy: false, _started: false, _closing: null, _waiters: [] })
        this._sink = sink
        const c = Object.create(WritableStreamDefaultController.prototype)
        c._s = this; c._ac = new AbortController()
        this._c = c
        const st = sink.start ? sink.start.call(sink, c) : undefined
        Promise.resolve(st).then(() => { this._started = true; this._advance() }, e => this._error(e))
      }
      get locked() { return !!this._writer }
      getWriter() { return new WritableStreamDefaultWriter(this) }
      abort(r) { return this._writer ? Promise.reject(new TypeError('The stream is locked')) : this._abort(r) }
      close() { return this._writer ? Promise.reject(new TypeError('The stream is locked')) : this._closeW() }
      _ready() {
        if (this._state === 'errored') return Promise.reject(this._err)
        if (this._state !== 'writable' || this._qsize < this._hwm || this._hwm === Infinity) return Promise.resolve()
        return new Promise((res, rej) => this._waiters.push({ res, rej }))
      }
      _wake() {
        if (this._qsize < this._hwm) for (const w of this._waiters.splice(0)) w.res()
      }
      _write(chunk) {
        if (this._state === 'errored') return Promise.reject(this._err)
        if (this._state !== 'writable' || this._closing) return Promise.reject(new TypeError('The stream is closing or closed'))
        let n
        try { n = Number(this._size(chunk)) } catch (e) { this._error(e); return Promise.reject(e) }
        return new Promise((res, rej) => {
          this._q.push({ chunk, n, res, rej }); this._qsize += n
          this._advance()
        })
      }
      _advance() {
        if (!this._started || this._busy || this._state !== 'writable') return
        const w = this._q[0]
        if (!w) {
          if (this._closing) {
            this._busy = true
            let p
            try { p = Promise.resolve(this._sink.close ? this._sink.close.call(this._sink) : undefined) } catch (e) { p = Promise.reject(e) }
            p.then(() => {
              this._state = 'closed'
              this._closing.res()
              if (this._writer) this._writer._cres()
            }, e => { this._closing.rej(e); this._error(e) })
          }
          return
        }
        this._busy = true
        let p
        try { p = Promise.resolve(this._sink.write ? this._sink.write.call(this._sink, w.chunk, this._c) : undefined) } catch (e) { p = Promise.reject(e) }
        p.then(() => {
          this._q.shift(); this._qsize -= w.n; this._busy = false
          w.res(); this._wake(); this._advance()
        }, e => { this._busy = false; w.rej(e); this._error(e) })
      }
      _closeW() {
        if (this._state === 'errored') return Promise.reject(this._err)
        if (this._state !== 'writable' || this._closing) return Promise.reject(new TypeError('The stream is closing or closed'))
        return new Promise((res, rej) => { this._closing = { res, rej }; this._advance() })
      }
      _abort(r) {
        if (this._state === 'closed') return Promise.resolve()
        if (this._state === 'errored') return Promise.resolve()
        this._c._ac.abort(r)
        this._error(r)
        let p
        try { p = Promise.resolve(this._sink.abort ? this._sink.abort.call(this._sink, r) : undefined) } catch (e) { p = Promise.reject(e) }
        return p.then(() => undefined)
      }
      _error(e) {
        if (this._state === 'errored' || this._state === 'closed') return
        this._state = 'errored'; this._err = e
        for (const w of this._q.splice(0)) w.rej(e)
        this._qsize = 0
        for (const w of this._waiters.splice(0)) w.rej(e)
        if (this._closing) this._closing.rej(e)
        if (this._writer) this._writer._crej(e)
      }
    }
    Object.defineProperty(WritableStream.prototype, Symbol.toStringTag, { value: 'WritableStream', configurable: true })
    class TransformStreamDefaultController {
      constructor() { throw new TypeError('Illegal constructor') }
      get desiredSize() { return this._rc.desiredSize }
      enqueue(c) { this._rc.enqueue(c) }
      error(e) { this._rc.error(e); this._ts.writable._error(e) }
      terminate() { try { this._rc.close() } catch (e) {} this._ts.writable._error(new TypeError('The stream was terminated')) }
    }
    class TransformStream {
      constructor(t, ws, rs) {
        t = t == null ? {} : t
        const tc = Object.create(TransformStreamDefaultController.prototype)
        tc._ts = this
        let started
        const ready = new Promise(r => { started = r })
        this.readable = new ReadableStream({ start(c) { tc._rc = c; return ready } }, rs || { highWaterMark: 0 })
        // What goes wrong on the writing side is the reader's to hear of too.
        const failed = e => { try { tc._rc.error(e) } catch (_) {} throw e }
        this.writable = new WritableStream({
          start() { return ready },
          write(chunk) {
            if (t.transform) return new Promise(r => r(t.transform.call(t, chunk, tc))).catch(failed)
            tc.enqueue(chunk)
          },
          close() { return new Promise(r => r(t.flush ? t.flush.call(t, tc) : undefined)).then(() => { try { tc._rc.close() } catch (e) {} }, failed) },
          abort(r) { tc._rc.error(r); return t.cancel ? t.cancel.call(t, r) : undefined }
        }, ws)
        Promise.resolve(t.start ? t.start.call(t, tc) : undefined).then(started, e => { started(); tc.error(e) })
      }
    }
    class CountQueuingStrategy {
      constructor(o) { this.highWaterMark = o.highWaterMark }
      get size() { return size1 }
    }
    const byteSize = c => c.byteLength
    class ByteLengthQueuingStrategy {
      constructor(o) { this.highWaterMark = o.highWaterMark }
      get size() { return byteSize }
    }
    class TextEncoderStream extends TransformStream {
      constructor() { const e = new TextEncoder(); super({ transform(c, ctl) { const b = e.encode(String(c)); if (b.length) ctl.enqueue(b) } }) }
      get encoding() { return 'utf-8' }
    }
    class TextDecoderStream extends TransformStream {
      constructor(label, opts) {
        const d = new TextDecoder(label, opts)
        super({
          transform(c, ctl) { const s = d.decode(c, { stream: true }); if (s) ctl.enqueue(s) },
          flush(ctl) { const s = d.decode(); if (s) ctl.enqueue(s) }
        })
        this._d = d
      }
      get encoding() { return this._d.encoding }
      get fatal() { return this._d.fatal }
      get ignoreBOM() { return this._d.ignoreBOM }
    }
    // Packed and unpacked whole, once it has all come (a stream's end checks it all the same).
    const squeeze = (name, how) => {
      const C = { [name]: class extends TransformStream {
        constructor(format) {
          needs(arguments.length, 1, `${name} constructor`)
          if (!['gzip', 'deflate', 'deflate-raw'].includes(String(format))) throw new TypeError(`Failed to construct '${name}': Unsupported compression format: '${format}'`)
          const parts = []
          let n = 0
          super({
            transform(c) {
              if (!(c instanceof ArrayBuffer) && !ArrayBuffer.isView(c)) throw new TypeError(`Failed to execute 'write' on '${name}': not a BufferSource`)
              const u = new Uint8Array(c instanceof ArrayBuffer ? c.slice(0) : c.buffer.slice(c.byteOffset, c.byteOffset + c.byteLength))
              parts.push(u); n += u.length
            },
            flush(ctl) {
              const all = new Uint8Array(n)
              let at = 0
              for (const p of parts) { all.set(p, at); at += p.length }
              const out = how(String(format), all)
              for (let i = 0; i < out.length; i += 65536) ctl.enqueue(out.slice(i, i + 65536))
            },
          })
        }
      } }[name]
      Object.defineProperty(C.prototype, Symbol.toStringTag, { value: name, configurable: true })
      Object.defineProperty(g, name, { value: C, writable: true, configurable: true, enumerable: false })
    }
    squeeze('CompressionStream', __pack)
    squeeze('DecompressionStream', __unpack)
    Object.assign(g, { ReadableStream, ReadableStreamDefaultReader, ReadableStreamDefaultController, WritableStream, WritableStreamDefaultWriter, WritableStreamDefaultController, TransformStream, TransformStreamDefaultController, CountQueuingStrategy, ByteLengthQueuingStrategy, TextEncoderStream, TextDecoderStream })
    // A response's body as a stream of bytes.
    const bodyStream = r => {
      if (r._stream === undefined && r._feed) {
        const f = r._feed
        r._stream = new ReadableStream({ start(c) { f.into(c) }, cancel() { f.stop() } })
      }
      if (r._stream === undefined) {
        const has = r._bytes || (r._body !== undefined && r._body !== '')
        r._stream = has ? new ReadableStream({
          start(c) {
            const u = r._bytes ? new Uint8Array(r._bytes) : new TextEncoder().encode(r._body)
            if (u.length) c.enqueue(u)
            c.close()
          }
        }) : null
      }
      return r._stream
    }
    Object.defineProperty(g.Response.prototype, 'body', { get() { return bodyStream(this) }, configurable: true, enumerable: true })
  }
  // ---- XPath (document.evaluate): location paths with the child, descendant,
  // parent, self, attribute and following-sibling axes, name tests, text() and
  // node(), and predicates (positions, comparisons, contains, starts-with,
  // and/or/not, normalize-space, count, last, position, string-length).
  {
    class XPathResult {
      constructor(type, nodes, value) {
        this.resultType = type; this._n = nodes || []; this._i = 0
        if (type === 1) this.numberValue = value
        if (type === 2) this.stringValue = value
        if (type === 3) this.booleanValue = value
        if (type === 8 || type === 9) this.singleNodeValue = this._n[0] || null
        if (type === 6 || type === 7) this.snapshotLength = this._n.length
      }
      iterateNext() { return this._n[this._i++] || null }
      snapshotItem(i) { return this._n[i] || null }
    }
    const T = ['ANY_TYPE', 'NUMBER_TYPE', 'STRING_TYPE', 'BOOLEAN_TYPE', 'UNORDERED_NODE_ITERATOR_TYPE', 'ORDERED_NODE_ITERATOR_TYPE', 'UNORDERED_NODE_SNAPSHOT_TYPE', 'ORDERED_NODE_SNAPSHOT_TYPE', 'ANY_UNORDERED_NODE_TYPE', 'FIRST_ORDERED_NODE_TYPE']
    T.forEach((n, i) => { XPathResult[n] = i; XPathResult.prototype[n] = i })
    const lexed = new Map()
    const lex = src => {
      const known = lexed.get(src)
      if (known) return known
      const out = [], re = /\s*(\/\/|\/|\.\.|\.|@|::|\(|\)|\[|\]|,|\||!=|<=|>=|=|<|>|\*|-?\d+(?:\.\d+)?|"[^"]*"|'[^']*'|[A-Za-z_][\w.-]*(?::[A-Za-z_][\w.-]*)?)/y
      let m
      re.lastIndex = 0
      while (re.lastIndex < src.length && (m = re.exec(src))) out.push(m[1])
      if (src.slice(re.lastIndex).trim()) throw domErr('SyntaxError', 'The expression is not a legal expression.')
      if (lexed.size > 500) lexed.clear()
      lexed.set(src, out)
      return out
    }
    const strOf = v => Array.isArray(v) ? (v.length ? v[0].textContent || (v[0].nodeValue || '') : '') : typeof v === 'boolean' ? String(v) : typeof v === 'number' ? String(v) : String(v)
    const numOf = v => Number(Array.isArray(v) ? strOf(v) : v)
    const boolOf = v => Array.isArray(v) ? v.length > 0 : typeof v === 'string' ? v.length > 0 : !!v
    const kids = n => Array.from(n.childNodes || [])
    const desc = (n, out) => { for (let c = n.firstChild; c; c = c.nextSibling) { out.push(c); desc(c, out) } return out }
    // In document order, each once. (Many nodes: by their places in one walk of the tree, kept until it changes.)
    let places = null, placesOf = null, placesAt = -1
    const order = list => {
      if (list.length < 2) return list
      const uniq = [...new Set(list)]
      if (uniq.some(n => n.nodeType === 2)) return uniq
      if (uniq.length > 8 && uniq.every(n => n.nodeType !== 2)) {
        let root = uniq[0]
        while (root.parentNode) root = root.parentNode
        const now = g.__generation()
        if (placesOf !== root || placesAt !== now) { places = new Map(); placesOf = root; placesAt = now; [root, ...desc(root, [])].forEach((n, i) => places.set(n, i)) }
        if (uniq.every(n => places.has(n))) return uniq.sort((a, b) => places.get(a) - places.get(b))
      }
      return uniq.sort((a, b) => a === b ? 0 : (a.compareDocumentPosition(b) & 4) ? -1 : 1)
    }
    function evaluate(expr, ctx) {
      const t = lex(expr)
      let p = 0
      const peek = () => t[p], next = () => t[p++], eat = x => t[p] === x ? (p++, true) : false
      const nameTest = (n, test, axis) => {
        if (test === 'node()') return true
        if (test === 'text()') return n.nodeType === 3
        if (test === 'comment()') return n.nodeType === 8
        if (axis === 'attribute') return test === '*' || n.name === test
        if (n.nodeType !== 1) return false
        return test === '*' || n.localName === test.toLowerCase() || n.tagName === test
      }
      const axisNodes = (n, axis) => {
        switch (axis) {
          case 'child': return kids(n)
          case 'descendant': return desc(n, [])
          case 'descendant-or-self': return [n, ...desc(n, [])]
          case 'parent': return n.parentNode ? [n.parentNode] : []
          case 'ancestor': { const o = []; let x = n.parentNode; while (x) { o.push(x); x = x.parentNode } return o }
          case 'ancestor-or-self': { const o = [n]; let x = n.parentNode; while (x) { o.push(x); x = x.parentNode } return o }
          case 'self': return [n]
          case 'attribute': return n.attributes ? Array.from(n.attributes) : []
          case 'following-sibling': { const o = []; let x = n.nextSibling; while (x) { o.push(x); x = x.nextSibling } return o }
          case 'preceding-sibling': { const o = []; let x = n.previousSibling; while (x) { o.push(x); x = x.previousSibling } return o }
          default: throw domErr('SyntaxError', 'unsupported XPath axis ' + axis)
        }
      }
      // A step: [axis::]test[predicates]*, applied to each context node.
      // `deep`: it follows `//`, so it's for all that's below them too.
      const step = (nodes, deep) => {
        let axis = 'child', test
        const below = () => { if (deep) nodes = order(nodes.flatMap(n => [n, ...desc(n, [])])); return nodes }
        if (eat('.')) return below()
        if (eat('..')) return order(below().flatMap(n => n.parentNode ? [n.parentNode] : []))
        if (eat('@')) axis = 'attribute'
        else if (t[p + 1] === '::') { axis = next(); p++ }
        test = next()
        if (t[p] === '(' && t[p + 1] === ')' && /^(text|node|comment)$/.test(test)) { p += 2; test += '()' }
        const preds = []
        while (peek() === '[') { p++; const s = p; let depth = 1; while (p < t.length && depth) { if (t[p] === '[') depth++; else if (t[p] === ']') depth--; p++ } preds.push(t.slice(s, p - 1)) }
        let out = []
        // `//name[…]` is their descendants of that name, as long as places among siblings don't come into it.
        const named = axis === 'child' && /^([a-z][a-z0-9-]*|\*)$/.test(test)
        if (deep && axis === 'child' && preds.every(pr => /^(@|contains|starts-with|not|normalize-space|text)$/.test(pr[0]) && !pr.some(x => x === 'position' || x === 'last' || x === '*'))) axis = 'descendant'
        else below()
        for (const n of nodes) {
          let got = named && axis === 'descendant' && n.getElementsByTagName ? Array.from(n.getElementsByTagName(test)) : axisNodes(n, axis).filter(x => nameTest(x, test, axis))
          for (const pr of preds) got = got.filter((x, i) => { const v = sub(pr, x, i + 1, got.length); return typeof v === 'number' ? v === i + 1 : boolOf(v) })
          for (const x of got) out.push(x)
        }
        // (One node's children, descendants or attributes are in order already.)
        return nodes.length === 1 && !axis.startsWith('preceding') && !axis.startsWith('ancestor') ? out : order(out)
      }
      const path = (start) => {
        let nodes
        if (peek() === '/' || peek() === '//') {
          const root = ctx.nodeType === 9 ? ctx : ctx.ownerDocument
          nodes = [root]
          const deep = next() === '//'
          if (p >= t.length || /^[)\],|=<>!]/.test(peek()) || peek() === 'and' || peek() === 'or') return nodes
          nodes = step(nodes, deep)
        } else nodes = step(start)
        while (peek() === '/' || peek() === '//') {
          nodes = step(nodes, next() === '//')
        }
        return nodes
      }
      let cur = [ctx], pos = 1, size = 1
      const fn = (name, args) => {
        const a = args.map(f => f())
        switch (name) {
          case 'contains': return strOf(a[0]).includes(strOf(a[1]))
          case 'starts-with': return strOf(a[0]).startsWith(strOf(a[1]))
          case 'not': return !boolOf(a[0])
          case 'normalize-space': return strOf(a.length ? a[0] : cur).trim().replace(/\s+/g, ' ')
          case 'string-length': return strOf(a.length ? a[0] : cur).length
          case 'string': return strOf(a.length ? a[0] : cur)
          case 'number': return numOf(a.length ? a[0] : cur)
          case 'count': return a[0].length
          case 'last': return size
          case 'position': return pos
          case 'concat': return a.map(strOf).join('')
          case 'translate': { const [s, f, r] = a.map(strOf); return [...s].map(c => { const k = f.indexOf(c); return k < 0 ? c : (r[k] || '') }).join('') }
          case 'true': return true
          case 'false': return false
          case 'name': case 'local-name': { const n = a.length ? a[0][0] : cur[0]; return n ? (n.localName || n.nodeName || '').toString() : '' }
          default: throw domErr('SyntaxError', 'unsupported XPath function ' + name)
        }
      }
      // expression := or; deferred evaluation keeps the context right in predicates.
      const primary = () => {
        const k = peek()
        if (k === undefined) throw domErr('SyntaxError', 'The expression is not a legal expression.')
        if (k === '(') { p++; const v = or(); eat(')'); return v }
        if (/^["']/.test(k)) { p++; const s = k.slice(1, -1); return () => s }
        if (/^-?\d/.test(k)) { p++; const n = Number(k); return () => n }
        if (/^[A-Za-z_]/.test(k) && t[p + 1] === '(' && !/^(text|node|comment)$/.test(k)) {
          p += 2
          const args = []
          if (!eat(')')) { do args.push(or()); while (eat(',')); eat(')') }
          return () => fn(k, args)
        }
        const s = p
        // A path: find where it ends, then evaluate it against the context each time.
        let depth = 0
        while (p < t.length) {
          const x = t[p]
          if (x === '[' || x === '(') depth++
          else if (x === ']' || x === ')') { if (!depth) break; depth-- }
          else if (!depth && (x === ',' || x === '|' || x === '=' || x === '!=' || x === '<' || x === '>' || x === '<=' || x === '>=' || ((x === 'and' || x === 'or') && p > s && t[p - 1] !== '/' && t[p - 1] !== '//' && t[p - 1] !== '@' && t[p - 1] !== '::'))) break
          p++
        }
        const toks = t.slice(s, p)
        return () => { const saveT = t.splice(0, t.length, ...toks), saveP = p; p = 0; try { return path(cur) } finally { t.splice(0, t.length, ...saveT); p = saveP } }
      }
      const union = () => { let a = primary(); while (eat('|')) { const l = a, r = primary(); a = () => order([...l(), ...r()]) } return a }
      const cmp = () => {
        let a = union()
        while (['=', '!=', '<', '>', '<=', '>='].includes(peek())) {
          const op = next(), l = a, r = union()
          a = () => {
            const x = l(), y = r()
            const xs = Array.isArray(x) ? x.map(n => n.textContent !== undefined && n.nodeType !== 2 ? n.textContent : n.value) : [x]
            const ys = Array.isArray(y) ? y.map(n => n.textContent !== undefined && n.nodeType !== 2 ? n.textContent : n.value) : [y]
            const num = op !== '=' && op !== '!='
            return xs.some(u => ys.some(v => {
              if (num || typeof u === 'number' || typeof v === 'number') { u = Number(u); v = Number(v) } else if (typeof u === 'boolean' || typeof v === 'boolean') { u = boolOf(u); v = boolOf(v) } else { u = String(u); v = String(v) }
              return op === '=' ? u === v : op === '!=' ? u !== v : op === '<' ? u < v : op === '>' ? u > v : op === '<=' ? u <= v : u >= v
            }))
          }
        }
        return a
      }
      const and = () => { let a = cmp(); while (eat('and')) { const l = a, r = cmp(); a = () => boolOf(l()) && boolOf(r()) } return a }
      function or() { let a = and(); while (eat('or')) { const l = a, r = and(); a = () => boolOf(l()) || boolOf(r()) } return a }
      function sub(toks, node, ps, sz) {
        const saveT = t.splice(0, t.length, ...toks), saveP = p, saveC = cur, savePos = pos, saveSize = size
        p = 0; cur = [node]; pos = ps; size = sz
        try { const f = or(); return f() } finally { t.splice(0, t.length, ...saveT); p = saveP; cur = saveC; pos = savePos; size = saveSize }
      }
      const f = or()
      if (p < t.length) throw domErr('SyntaxError', 'The expression is not a legal expression.')
      return f()
    }
    g.XPathResult = XPathResult
    g.XPathExpression = class XPathExpression { constructor(e) { this._e = e } evaluate(n, type) { return document.evaluate(this._e, n, null, type) } }
    g.XPathEvaluator = class XPathEvaluator {
      createExpression(e) { lex(String(e)); return new g.XPathExpression(String(e)) }
      createNSResolver(n) { return n }
      evaluate(e, n, r, type) { return document.evaluate(e, n, r, type) }
    }
    const docEval = function (expr, node, resolver, type) {
      node = node || this
      type = Number(type) || 0
      const v = evaluate(String(expr), node)
      if (Array.isArray(v)) {
        if (type === 1 || type === 2 || type === 3) return new XPathResult(type, [], type === 1 ? numOf(v) : type === 2 ? strOf(v) : boolOf(v))
        if (type === 0) type = 4
        return new XPathResult(type, v)
      }
      if (type === 0) type = typeof v === 'number' ? 1 : typeof v === 'string' ? 2 : 3
      if (type >= 4) throw new TypeError('The result is not a node set')
      return new XPathResult(type, [], type === 1 ? Number(v) : type === 2 ? String(v) : boolOf(v))
    }
    if (g.Document) {
      g.Document.prototype.evaluate = docEval
      g.Document.prototype.createExpression = function (e) { return new g.XPathEvaluator().createExpression(e) }
      g.Document.prototype.createNSResolver = function (n) { return n }
    }
  }
  g.SVGAnimatedString = class SVGAnimatedString { constructor(v) { this.baseVal = v || ''; this.animVal = v || '' } }
  g.FileList = class FileList {
    constructor() { throw new TypeError('Illegal constructor') }
    item(i) { return this[i] ?? null }
    *[Symbol.iterator]() { for (let i = 0; i < this.length; i++) yield this[i] }
  }
  g.File = class File extends g.Blob { constructor(parts, name, opts) { super(parts, opts); this.name = String(name); this.lastModified = opts && opts.lastModified !== undefined ? Number(opts.lastModified) : Date.now() } }
  Object.defineProperty(g.File.prototype, Symbol.toStringTag, { value: 'File', configurable: true })
  g.FileReader = class FileReader extends EventTarget {
    constructor() {
      super()
      Object.defineProperties(this, { _s: { value: { state: 0, result: null, error: null, turn: 0 } } })
      for (const k of ['loadstart', 'progress', 'load', 'abort', 'error', 'loadend']) this['on' + k] = null
    }
    get readyState() { return this._s.state }
    get result() { return this._s.result }
    get error() { return this._s.error }
    readAsText(b, enc) { this._read(b, u => { let d; try { d = new TextDecoder(enc || (/charset=([^;]+)/i.exec(b.type) || [])[1] || 'utf-8') } catch (_) { d = new TextDecoder() } return d.decode(u) }) }
    readAsDataURL(b) { this._read(b, u => 'data:' + (b.type || 'application/octet-stream') + ';base64,' + btoa(latin(u))) }
    readAsArrayBuffer(b) { this._read(b, u => u.buffer.slice(u.byteOffset, u.byteOffset + u.length)) }
    readAsBinaryString(b) { this._read(b, latin) }
    _read(b, make) {
      if (!(b instanceof g.Blob)) throw new TypeError("Failed to execute 'read' on 'FileReader': parameter 1 is not of type 'Blob'.")
      const s = this._s
      if (s.state === 1) throw new DOMException('The object is already busy reading Blobs.', 'InvalidStateError')
      s.state = 1; s.result = null; s.error = null
      const turn = ++s.turn
      const say = k => { const e = new g.ProgressEvent(k, { lengthComputable: true, loaded: k === 'loadstart' ? 0 : b.size, total: b.size }); this.dispatchEvent(e) }
      setTimeout(() => {
        if (s.turn !== turn) return
        say('loadstart')
        if (s.turn !== turn) return
        setTimeout(() => {
          if (s.turn !== turn) return
          if (b.size) say('progress')
          try { s.result = make(b._u8()) } catch (e) { s.error = e }
          s.state = 2
          say(s.error ? 'error' : 'load')
          if (s.state === 2 && s.turn === turn) say('loadend')
        }, 0)
      }, 0)
    }
    abort() {
      const s = this._s
      if (s.state !== 1) { s.result = null; return }
      s.turn++; s.state = 2; s.result = null; s.error = new DOMException('An ongoing operation was aborted.', 'AbortError')
      this.dispatchEvent(new g.ProgressEvent('abort')); this.dispatchEvent(new g.ProgressEvent('loadend'))
    }
  }
  for (const [k, v] of [['EMPTY', 0], ['LOADING', 1], ['DONE', 2]]) for (const o of [g.FileReader, g.FileReader.prototype]) Object.defineProperty(o, k, { value: v, enumerable: true })
  const latin = u => { let s = ''; for (let i = 0; i < u.length; i += 8192) s += String.fromCharCode.apply(null, u.subarray(i, i + 8192)); return s }
  class FormData {
    constructor(form) {
      this._e = []
      if (form && form.elements) {
        for (const el of form.elements) {
          if (!el.name || el.disabled) continue
          const t = (el.type || '').toLowerCase()
          if ((t === 'checkbox' || t === 'radio') && !el.checked) continue
          if (t === 'submit' || t === 'button' || t === 'reset' || t === 'file') continue
          this._e.push([el.name, el.value])
        }
      }
    }
    append(k, v) { this._e.push([String(k), v instanceof g.Blob ? v : String(v)]) }
    set(k, v) { this.delete(k); this.append(k, v) }
    get(k) { const f = this._e.find(x => x[0] === k); return f ? f[1] : null }
    getAll(k) { return this._e.filter(x => x[0] === k).map(x => x[1]) }
    has(k) { return this._e.some(x => x[0] === k) }
    delete(k) { this._e = this._e.filter(x => x[0] !== k) }
    forEach(f, t) { for (const [k, v] of this._e) f.call(t, v, k, this) }
    entries() { return this._e.map(x => x.slice()).values() }
    keys() { return this._e.map(x => x[0]).values() }
    values() { return this._e.map(x => x[1]).values() }
    [Symbol.iterator]() { return this.entries() }
  }
  g.FormData = FormData
  // Web Crypto: random values from the operating system, and SubtleCrypto's
  // digests (its other operations are refused as not supported).
  {
    const ctorOnly = name => { const C = { [name]: function () { throw new TypeError('Illegal constructor') } }[name]; return C }
    const Crypto = ctorOnly('Crypto'), SubtleCrypto = ctorOnly('SubtleCrypto')
    const integerView = a => ArrayBuffer.isView(a) && !(a instanceof DataView) && !(a instanceof Float32Array) && !(a instanceof Float64Array) &&
      !(typeof Float16Array === 'function' && a instanceof Float16Array)
    Crypto.prototype.getRandomValues = function getRandomValues(a) {
      if (!integerView(a)) throw new DOMException("The provided ArrayBufferView is not an integer array type.", 'TypeMismatchError')
      if (a.byteLength > 65536) throw new DOMException(`The ArrayBufferView's byte length (${a.byteLength}) exceeds the number of bytes of entropy available via this API (65536).`, 'QuotaExceededError')
      if (!__randomFill(a)) throw new DOMException('The system has no randomness to give.', 'OperationError')
      return a
    }
    Crypto.prototype.randomUUID = function randomUUID() {
      const r = new Uint8Array(16); this.getRandomValues(r)
      r[6] = (r[6] & 0x0f) | 0x40; r[8] = (r[8] & 0x3f) | 0x80
      const h = [...r].map(x => x.toString(16).padStart(2, '0')).join('')
      return `${h.slice(0, 8)}-${h.slice(8, 12)}-${h.slice(12, 16)}-${h.slice(16, 20)}-${h.slice(20)}`
    }
    const subtle = Object.create(SubtleCrypto.prototype)
    SubtleCrypto.prototype.digest = function digest(alg, data) {
      return new Promise(resolve => {
        const name = String(alg !== null && typeof alg === 'object' ? alg.name : alg).toUpperCase()
        if (!(data instanceof ArrayBuffer || ArrayBuffer.isView(data))) throw new TypeError("Failed to execute 'digest' on 'SubtleCrypto': parameter 2 is not of type '(ArrayBuffer or ArrayBufferView)'.")
        const out = __digest(name, data)
        if (out === null) throw new DOMException('Unrecognized algorithm name', 'NotSupportedError')
        resolve(out)
      })
    }
    for (const m of ['encrypt', 'decrypt', 'sign', 'verify', 'generateKey', 'deriveKey', 'deriveBits', 'importKey', 'exportKey', 'wrapKey', 'unwrapKey']) {
      SubtleCrypto.prototype[m] = { [m]() { return Promise.reject(new DOMException('The operation is not supported.', 'NotSupportedError')) } }[m]
    }
    Object.defineProperty(Crypto.prototype, 'subtle', { get: Object.getOwnPropertyDescriptor({ get subtle() { return subtle } }, 'subtle').get, enumerable: true, configurable: true })
    for (const C of [Crypto, SubtleCrypto]) Object.defineProperty(C.prototype, Symbol.toStringTag, { value: C.name, configurable: true })
    g.Crypto = Crypto; g.SubtleCrypto = SubtleCrypto
    g.crypto = Object.create(Crypto.prototype)
  }
  // ---------------------------------------------------------------- custom elements
  {
    const XHTML = 'http://www.w3.org/1999/xhtml'
    const defs = new Map(), byCtor = new Map(), waiting = new Map()
    const state = new WeakMap(), defOf = new WeakMap() // element -> 'custom' | 'failed', and its definition
    const ALREADY = {}
    const reserved = new Set(['annotation-xml', 'color-profile', 'font-face', 'font-face-src', 'font-face-uri', 'font-face-format', 'font-face-name', 'missing-glyph'])
    const pcen = /^[a-z](?:[-.0-9_a-z\xB7\xC0-\xD6\xD8-\xF6\xF8-\u037D\u037F-\u1FFF\u200C\u200D\u203F\u2040\u2070-\u218F\u2C00-\u2FEF\u3001-\uD7FF\uF900-\uFDCF\uFDF0-\uFFFD]|[\u{10000}-\u{EFFFF}])*$/u
    const validName = n => n.includes('-') && !reserved.has(n) && pcen.test(n)
    const report = e => { if (g.reportError) g.reportError(e); else setTimeout(() => { throw e }) }
    const call = (el, f, args) => { if (typeof f === 'function') try { f.apply(el, args) } catch (e) { report(e) } }
    const lower = n => String(n).replace(/[A-Z]+/g, c => c.toLowerCase())
    const D = Document.prototype
    const create = D.createElement, createNS = D.createElementNS

    // HTMLElement can be constructed, by a defined custom element's constructor:
    // a new element, or the one being upgraded.
    const Native = g.HTMLElement
    const HTMLElement = function HTMLElement() {
      const nt = new.target
      if (!nt) throw new TypeError("Failed to construct 'HTMLElement': Please use the 'new' operator, this DOM object constructor cannot be called as a function.")
      const def = byCtor.get(nt)
      if (!def) throw new TypeError("Failed to construct 'HTMLElement': Illegal constructor")
      let el
      if (def.stack.length) {
        el = def.stack[def.stack.length - 1]
        if (el === ALREADY) throw new TypeError("Failed to construct 'HTMLElement': this element was already constructed")
        def.stack[def.stack.length - 1] = ALREADY
      } else {
        el = create.call(document, def.name)
        state.set(el, 'custom'); defOf.set(el, def)
      }
      const proto = nt.prototype
      Object.setPrototypeOf(el, proto !== null && typeof proto === 'object' ? proto : Native.prototype)
      return el
    }
    HTMLElement.prototype = Native.prototype
    Object.defineProperty(HTMLElement, 'prototype', { writable: false, enumerable: false, configurable: false })
    Object.defineProperty(Native.prototype, 'constructor', { value: HTMLElement, writable: true, configurable: true })
    Object.setPrototypeOf(HTMLElement, Object.getPrototypeOf(Native))
    for (const k of Object.getOwnPropertyNames(g)) {
      if (!k.startsWith('HTML') || k === 'HTMLElement') continue
      const d = Object.getOwnPropertyDescriptor(g, k)
      if (d && typeof d.value === 'function' && Object.getPrototypeOf(d.value) === Native) Object.setPrototypeOf(d.value, HTMLElement)
    }
    Object.defineProperty(g, 'HTMLElement', { value: HTMLElement, writable: true, configurable: true, enumerable: false })

    const upgrade = (el, def) => {
      if (state.has(el)) return
      state.set(el, 'failed'); defOf.set(el, def)
      def.stack.push(el)
      try {
        const r = Reflect.construct(def.ctor, [])
        if (r !== el) throw new TypeError("custom element constructor for '" + def.name + "' didn't return the element")
      } catch (e) {
        report(e)
        return
      } finally { def.stack.pop() }
      state.set(el, 'custom')
      if (def.changed) for (const a of def.observed) { const v = el.getAttribute(a); if (v !== null) call(el, def.changed, [a, null, v, null]) }
      if (el.isConnected) call(el, def.connected, [])
    }
    const candidate = el => !state.has(el) && el.namespaceURI === XHTML && el.ownerDocument === document && defs.get(el.localName)
    // The tree changed (connected nodes, attributes of hyphenated elements).
    g.__ceChanged = list => {
      if (!defs.size) return
      for (let j = 0; j < list.length; j++) {
        const r = list[j], k = r[0]
        if (k === 1 || k === 0) {
          const node = r[2]
          if (node.nodeType !== 1) continue
          if (k === 1 && !node.isConnected) continue
          for (const el of __hyphened(node)) {
            const s = state.get(el)
            if (s === 'custom') call(el, k ? defOf.get(el).connected : defOf.get(el).disconnected, [])
            else if (k && !s) { const d = candidate(el); if (d) upgrade(el, d) }
          }
        } else if (k === 2 && state.get(r[1]) === 'custom') {
          const el = r[1], d = defOf.get(el)
          if (d.changed && d.observed.includes(r[2])) call(el, d.changed, [r[2], r[3], el.getAttribute(r[2]), null])
        }
      }
    }
    // Attribute changes of elements outside the document (the tree records only connected ones).
    const EP = g.Element.prototype
    for (const m of ['setAttribute', 'removeAttribute', 'toggleAttribute', 'setAttributeNS', 'removeAttributeNS']) {
      const f = EP[m]
      if (typeof f !== 'function') continue
      const ns = m.endsWith('NS')
      EP[m] = { [m](...a) {
        if (state.get(this) !== 'custom' || this.isConnected) return f.apply(this, a)
        const d = defOf.get(this)
        const name = String(ns ? a[1] : a[0])
        const local = ns ? name.slice(name.indexOf(':') + 1) : lower(name)
        if (!d.changed || !d.observed.includes(local)) return f.apply(this, a)
        const old = this.getAttribute(local)
        const r = f.apply(this, a)
        const now = this.getAttribute(local)
        if (old !== now || m === 'setAttribute' || m === 'setAttributeNS') call(this, d.changed, [local, old, now, null])
        return r
      } }[m]
    }

    const construct = (def, fallback) => {
      try {
        const r = Reflect.construct(def.ctor, [])
        if (!(r instanceof Native)) throw new TypeError("custom element constructor for '" + def.name + "' didn't return an HTML element")
        if (r.attributes.length || r.hasChildNodes() || r.parentNode || r.ownerDocument !== document || r.localName !== def.name || r.namespaceURI !== XHTML) {
          throw new DOMException("custom element constructor for '" + def.name + "' returned an element that isn't new and empty", 'NotSupportedError')
        }
        return r
      } catch (e) {
        report(e)
        const el = fallback()
        state.set(el, 'failed')
        if (g.HTMLUnknownElement) Object.setPrototypeOf(el, g.HTMLUnknownElement.prototype)
        return el
      }
    }
    D.createElement = { createElement(name, opts) {
      if (this === document && defs.size && arguments.length) {
        const def = defs.get(lower(name))
        if (def) return construct(def, () => create.call(this, name))
      }
      return create.apply(this, arguments)
    } }.createElement
    D.createElementNS = { createElementNS(ns, name, opts) {
      if (this === document && defs.size && ns === XHTML) {
        const def = defs.get(String(name))
        if (def) return construct(def, () => createNS.call(this, ns, name))
      }
      return createNS.apply(this, arguments)
    } }.createElementNS

    // A frame's registry keeps its definitions apart (its elements aren't upgraded).
    const others = new WeakMap()
    const other = r => { let o = others.get(r); if (!o) others.set(r, o = { defs: new Map(), ctors: new Set(), waiting: new Map() }); return o }
    class CustomElementRegistry {
      define(name, ctor, options) {
        if (arguments.length < 2) throw new TypeError("Failed to execute 'define' on 'CustomElementRegistry': 2 arguments required")
        if (this !== registry) {
          name = String(name)
          const o = other(this)
          if (typeof ctor !== 'function' || !('prototype' in ctor)) throw new TypeError("Failed to execute 'define' on 'CustomElementRegistry': The provided value is not a constructor")
          if (!validName(name)) throw new DOMException("Failed to execute 'define' on 'CustomElementRegistry': \"" + name + '" is not a valid custom element name', 'SyntaxError')
          if (o.defs.has(name) || o.ctors.has(ctor)) throw new DOMException("Failed to execute 'define' on 'CustomElementRegistry': \"" + name + '" has already been used with this registry', 'NotSupportedError')
          o.defs.set(name, ctor); o.ctors.add(ctor)
          const w = o.waiting.get(name)
          if (w) { o.waiting.delete(name); w[1](ctor) }
          return
        }
        name = String(name)
        if (typeof ctor !== 'function' || !('prototype' in ctor)) throw new TypeError("Failed to execute 'define' on 'CustomElementRegistry': The provided value is not a constructor")
        if (!validName(name)) throw new DOMException("Failed to execute 'define' on 'CustomElementRegistry': \"" + name + '" is not a valid custom element name', 'SyntaxError')
        if (defs.has(name)) throw new DOMException("Failed to execute 'define' on 'CustomElementRegistry': the name \"" + name + '" has already been used with this registry', 'NotSupportedError')
        if (byCtor.has(ctor)) throw new DOMException("Failed to execute 'define' on 'CustomElementRegistry': this constructor has already been used with this registry", 'NotSupportedError')
        if (this._defining) throw new DOMException("Failed to execute 'define' on 'CustomElementRegistry': a definition is already running", 'NotSupportedError')
        const ext = options && options.extends != null ? String(options.extends) : null
        if (ext !== null && validName(ext)) throw new DOMException("Failed to execute 'define' on 'CustomElementRegistry': \"" + ext + '" is a custom element name', 'NotSupportedError')
        let def
        this._defining = true
        try {
          const proto = ctor.prototype
          if (proto === null || typeof proto !== 'object') throw new TypeError("Failed to execute 'define' on 'CustomElementRegistry': the constructor's prototype isn't an object")
          const cb = k => {
            const f = proto[k]
            if (f !== undefined && typeof f !== 'function') throw new TypeError("Failed to execute 'define' on 'CustomElementRegistry': '" + k + "' isn't a function")
            return f
          }
          def = { name, ctor, stack: [], extends: ext, connected: cb('connectedCallback'), disconnected: cb('disconnectedCallback'), adopted: cb('adoptedCallback'), changed: cb('attributeChangedCallback'), observed: [] }
          if (def.changed) {
            const o = ctor.observedAttributes
            if (o !== undefined) def.observed = Array.from(o, String)
          }
          const dis = ctor.disabledFeatures
          if (dis !== undefined) Array.from(dis, String)
          if (ctor.formAssociated) for (const k of ['formAssociatedCallback', 'formResetCallback', 'formDisabledCallback', 'formStateRestoreCallback']) cb(k)
        } finally { this._defining = false }
        // (Customized built-in elements, `is`, aren't supported, as in Safari.)
        if (ext !== null) { byCtor.set(ctor, def); return }
        defs.set(name, def); byCtor.set(ctor, def)
        if (defs.size === 1) __ceWatch()
        for (const el of __hyphened(document)) if (el.localName === name && candidate(el)) upgrade(el, def)
        const w = waiting.get(name)
        if (w) { waiting.delete(name); w[1](ctor) }
      }
      get(name) { if (this !== registry) return other(this).defs.get(String(name)); const d = defs.get(String(name)); return d ? d.ctor : undefined }
      getName(ctor) {
        if (this !== registry) { for (const [n, c] of other(this).defs) if (c === ctor) return n; return null }
        const d = byCtor.get(ctor); return d && !d.extends ? d.name : null
      }
      whenDefined(name) {
        name = String(name)
        if (!validName(name)) return Promise.reject(new DOMException('"' + name + '" is not a valid custom element name', 'SyntaxError'))
        if (this !== registry) {
          const o = other(this), c = o.defs.get(name)
          if (c) return Promise.resolve(c)
          let w = o.waiting.get(name)
          if (!w) { let res; const p = new Promise(r => { res = r }); o.waiting.set(name, w = [p, res]) }
          return w[0]
        }
        const d = defs.get(name)
        if (d) return Promise.resolve(d.ctor)
        let w = waiting.get(name)
        if (!w) { let res; const p = new Promise(r => { res = r }); waiting.set(name, w = [p, res]) }
        return w[0]
      }
      upgrade(root) {
        if (this !== registry) return
        if (!(root instanceof Node)) throw new TypeError("Failed to execute 'upgrade' on 'CustomElementRegistry': parameter 1 is not of type 'Node'")
        for (const el of __hyphened(root)) {
          if (state.has(el) || el.namespaceURI !== XHTML) continue
          const d = defs.get(el.localName)
          if (d) upgrade(el, d)
        }
      }
    }
    Object.defineProperty(CustomElementRegistry.prototype, '_defining', { value: false, writable: true })
    Object.defineProperty(CustomElementRegistry.prototype, Symbol.toStringTag, { value: 'CustomElementRegistry', configurable: true })
    const registry = new CustomElementRegistry()
    g.CustomElementRegistry = function CustomElementRegistry() { throw new TypeError('Illegal constructor') }
    g.CustomElementRegistry.prototype = CustomElementRegistry.prototype
    Object.defineProperty(CustomElementRegistry.prototype, 'constructor', { value: g.CustomElementRegistry, writable: true, configurable: true })
    g.customElements = registry
    g.__newRegistry = () => new CustomElementRegistry()
  }
  // ---------------------------------------------------------------- more documents
  const NS = { html: 'http://www.w3.org/1999/xhtml', svg: 'http://www.w3.org/2000/svg' }
  class DOMImplementation {
    constructor(doc) { Object.defineProperty(this, '_doc', { value: doc }) }
    hasFeature() { return true }
    createHTMLDocument(title) {
      const d = __parseDocument('<!DOCTYPE html><html><head></head><body></body></html>')
      if (title !== undefined) { const t = d.createElement('title'); t.appendChild(d.createTextNode(String(title))); d.head.appendChild(t) }
      return d
    }
    createDocument(namespace, qualifiedName, doctype) {
      if (arguments.length < 2) throw new TypeError('createDocument needs 2 arguments')
      const ns = namespace == null || namespace === '' ? null : String(namespace)
      const d = __newDocument(ns === NS.html ? 'application/xhtml+xml' : ns === NS.svg ? 'image/svg+xml' : 'application/xml')
      if (doctype != null) d.appendChild(doctype)
      const q = qualifiedName === null ? '' : String(qualifiedName)
      if (q !== '') d.appendChild(d.createElementNS(ns, q))
      return d
    }
    createDocumentType(name, publicId, systemId) {
      if (arguments.length < 3) throw new TypeError('createDocumentType needs 3 arguments')
      return __createDocumentType(name, publicId, systemId, this._doc)
    }
  }
  g.DOMImplementation = DOMImplementation
  const impls = new WeakMap()
  Object.defineProperty(Document.prototype, 'implementation', {
    get() { let m = impls.get(this); if (!m) { m = new DOMImplementation(this); impls.set(this, m) } return m },
    configurable: true, enumerable: true,
  })
  {
    const P = Document.prototype
    const D = function Document() { if (!new.target) throw new TypeError("Constructor Document requires 'new'"); const d = __newDocument('application/xml'); Object.setPrototypeOf(d, P); return d }
    D.prototype = P
    Object.defineProperty(P, 'constructor', { value: D, writable: true, configurable: true })
    Object.setPrototypeOf(D, g.Node)
    g.Document = D
  }
  g.Audio = function (src) { const a = document.createElement('audio'); if (src) a.src = src; return a }
  g.Option = function (text, value, def, selected) {
    const o = document.createElement('option')
    if (text !== undefined) o.textContent = text
    if (value !== undefined) o.value = value
    if (selected) o.selected = true
    return o
  }
  g.DOMParser = class DOMParser {
    parseFromString(markup, type) {
      if (arguments.length < 2) throw new TypeError('parseFromString needs 2 arguments')
      type = String(type)
      if (!['text/html', 'text/xml', 'application/xml', 'application/xhtml+xml', 'image/svg+xml'].includes(type)) throw new TypeError('unsupported type ' + type)
      const d = __parseDocument(String(markup), type)
      g.__markScripts(d, true) // its scripts never run, even if moved into the page
      return d
    }
  }
  g.XMLSerializer = class XMLSerializer { serializeToString(n) { return n.outerHTML || n.textContent || '' } }
  const cssSupports = g.__cssSupports; delete g.__cssSupports
  g.CSS = { supports(...a) { if (!a.length) throw new TypeError('CSS.supports needs an argument'); return cssSupports(...a.slice(0, 2)) }, escape: s => String(s).replace(/([^\w-])/g, '\\$1') }
  {
    // CSS.registerProperty: a custom property's initial value (inherited from
    // the root, or on every element for one that doesn't inherit).
    const registered = new Set()
    g.CSS.registerProperty = function registerProperty(def) {
      if (def === null || typeof def !== 'object') throw new TypeError("CSS.registerProperty: The provided value is not of type 'PropertyDefinition'.")
      const name = String(def.name), syntax = def.syntax === undefined ? '*' : String(def.syntax)
      if (!name.startsWith('--')) throw new DOMException("CSS.registerProperty: '" + name + "' is not a custom property name", 'SyntaxError')
      if (registered.has(name)) throw new DOMException("CSS.registerProperty: '" + name + "' is already registered", 'InvalidModificationError')
      if (def.inherits === undefined) throw new TypeError("CSS.registerProperty: 'inherits' is required")
      if (syntax.trim() !== '*' && def.initialValue === undefined) throw new DOMException("CSS.registerProperty: an initial value is needed for syntax '" + syntax + "'", 'SyntaxError')
      registered.add(name)
      if (def.initialValue === undefined) return
      const sheet = new g.CSSStyleSheet()
      sheet.replaceSync((def.inherits ? ':root' : '*, ::before, ::after') + ' { ' + name + ': ' + String(def.initialValue) + ' }')
      document.adoptedStyleSheets = [sheet, ...document.adoptedStyleSheets]
    }
  }
  g.trustedTypes = undefined
  // ---------------------------------------------------------------- Intl
  // Number and date formatting as pages show it: English patterns, the
  // separators and currency placement of the common locales.
  g.Intl = (() => {
    const pick = loc => { const l = Array.isArray(loc) ? loc[0] : loc; return typeof l === 'string' && l ? l : (navigator.language || 'en-US') }
    const lang = l => l.split('-')[0].toLowerCase()
    const SEP = { de: ['.', ','], es: ['.', ','], it: ['.', ','], nl: ['.', ','], pt: ['.', ','], da: ['.', ','], tr: ['.', ','], id: ['.', ','], fr: [' ', ','], ru: [' ', ','], pl: [' ', ','], sv: [' ', ','], nb: [' ', ','], fi: [' ', ','], cs: [' ', ','], uk: [' ', ','] }
    const seps = l => (l === 'de-CH' ? ['’', '.'] : l === 'pt-BR' || l === 'pt-PT' ? ['.', ','] : SEP[lang(l)] || [',', '.'])
    const SYM = { USD: '$', EUR: '€', GBP: '£', JPY: '¥', INR: '₹', KRW: '₩', CNY: 'CN¥', CAD: 'CA$', AUD: 'A$', NZD: 'NZ$', HKD: 'HK$', MXN: 'MX$', BRL: 'R$', ILS: '₪', VND: '₫', TWD: 'NT$', PHP: '₱', THB: '฿', NGN: '₦', UAH: '₴', RUB: 'RUB', CHF: 'CHF' }
    const ZERO_DP = ['JPY', 'KRW', 'VND', 'CLP', 'ISK', 'HUF', 'TWD', 'UGX', 'XOF', 'XAF', 'PYG']
    const symbol = (cur, l) => { if (cur === 'JPY' && lang(l) === 'ja') return '￥'; if (cur === 'USD' && l !== 'en-US' && l !== 'en' && lang(l) === 'en') return 'US$'; if ((cur === 'CAD' && l === 'en-CA') || (cur === 'AUD' && l === 'en-AU') || (cur === 'NZD' && l === 'en-NZ')) return '$'; return SYM[cur] || cur }
    const group = (int, sep, min, indian) => {
      if (int.length < (min || 4)) return int
      let out = ''
      for (let i = 0; i < int.length; i++) { const left = int.length - i; if (i && (indian ? left === 3 || (left > 3 && (left - 3) % 2 === 0) : left % 3 === 0)) out += sep; out += int[i] }
      return out
    }
    // Plain digits of a big number (toFixed gives exponents from 1e21).
    const expand = s => { const m = /^(\d+)(?:\.(\d+))?e\+(\d+)$/.exec(s); if (!m) return s; const digits = m[1] + (m[2] || ''); return digits + '0'.repeat(Number(m[3]) - (m[2] || '').length) }
    const CUR_NAMES = { USD: 'US dollars', EUR: 'euros', GBP: 'British pounds', JPY: 'Japanese yen', CAD: 'Canadian dollars', AUD: 'Australian dollars', INR: 'Indian rupees', CNY: 'Chinese yuan', CHF: 'Swiss francs', MXN: 'Mexican pesos', BRL: 'Brazilian reals', KRW: 'South Korean won' }
    const COMPACT = [[1e12, 'T'], [1e9, 'B'], [1e6, 'M'], [1e3, 'K']]
    const LONG_COMPACT = { T: ' trillion', B: ' billion', M: ' million', K: ' thousand' }
    class NumberFormat {
      constructor(loc, o) {
        o = o || {}
        this._l = pick(loc)
        const style = o.style || 'decimal'
        const cur = o.currency ? String(o.currency).toUpperCase() : undefined
        if (style === 'currency' && !cur) throw new TypeError('Currency code is required with currency style.')
        const dmin = style === 'currency' ? (ZERO_DP.includes(cur) ? 0 : 2) : 0
        const dmax = style === 'currency' ? dmin : style === 'percent' ? 0 : 3
        let min = o.minimumFractionDigits, max = o.maximumFractionDigits
        if (min === undefined && max === undefined) { min = dmin; max = o.notation === 'compact' ? (style === 'currency' ? 0 : 0) : dmax } else if (min === undefined) min = Math.min(dmin, max); else if (max === undefined) max = Math.max(min, dmax)
        if (min > max || min < 0 || max > 100) throw new RangeError('maximumFractionDigits value is out of range.')
        this._o = { locale: this._l, numberingSystem: 'latn', style, currency: cur, currencyDisplay: o.currencyDisplay || 'symbol', unit: o.unit, unitDisplay: o.unitDisplay || 'short', minimumIntegerDigits: o.minimumIntegerDigits || 1, minimumFractionDigits: min, maximumFractionDigits: max, minimumSignificantDigits: o.minimumSignificantDigits, maximumSignificantDigits: o.maximumSignificantDigits, useGrouping: o.useGrouping === undefined ? 'auto' : o.useGrouping, notation: o.notation || 'standard', compactDisplay: o.compactDisplay || 'short', signDisplay: o.signDisplay || 'auto' }
      }
      formatToParts(n) {
        const o = this._o
        n = typeof n === 'bigint' ? Number(n) : Number(n)
        const [gs, ds] = seps(this._l)
        const parts = []
        const neg = n < 0 || Object.is(n, -0)
        if (isNaN(n)) parts.push({ type: 'nan', value: 'NaN' })
        else if (!isFinite(n)) parts.push({ type: 'infinity', value: '∞' })
        let a = Math.abs(n)
        if (o.style === 'percent') a *= 100
        let suffix = ''
        if (o.notation === 'compact' && isFinite(a)) {
          for (const [v, s] of COMPACT) if (a >= v * 0.9995) { a /= v; suffix = o.compactDisplay === 'long' ? LONG_COMPACT[s] : s; break }
          if (suffix && o.maximumSignificantDigits === undefined && this._o.maximumFractionDigits === 0) { const digits = a < 100 ? 2 : 3; a = Number(a.toPrecision(digits)) } else if (!suffix && o.maximumFractionDigits === 0) a = Number(a.toPrecision(Math.max(2, String(Math.round(a)).length)))
        }
        if (isFinite(a) && !isNaN(a)) {
          let txt
          if (o.maximumSignificantDigits !== undefined) {
            txt = String(Number(a.toPrecision(o.maximumSignificantDigits)))
            if (txt.includes('e')) txt = Number(txt).toFixed(0)
            if (o.minimumSignificantDigits) { const sig = txt.replace('.', '').replace(/^0+/, '').length; if (sig < o.minimumSignificantDigits) txt = Number(txt).toFixed(Math.max(0, (txt.split('.')[1] || '').length + o.minimumSignificantDigits - sig)) }
          } else if (suffix) {
            txt = String(a)
            if (o.maximumFractionDigits > 0 || txt.includes('.')) { const f = txt.split('.')[1] || ''; if (f.length > Math.max(o.maximumFractionDigits, 1)) txt = a.toFixed(Math.max(o.maximumFractionDigits, 1)).replace(/\.?0+$/, '') }
          } else {
            txt = expand(a.toFixed(o.maximumFractionDigits))
            if (txt.includes('.')) { let [i, f] = txt.split('.'); while (f.length > o.minimumFractionDigits && f.endsWith('0')) f = f.slice(0, -1); txt = f ? i + '.' + f : i }
          }
          let [int, frac] = txt.split('.')
          if (int.length < o.minimumIntegerDigits) int = int.padStart(o.minimumIntegerDigits, '0')
          const grouping = o.useGrouping === false || o.useGrouping === 'false' ? null : gs
          const minGroup = lang(this._l) === 'es' || lang(this._l) === 'pl' ? 5 : 4
          const grouped = grouping ? group(int, grouping, o.useGrouping === 'always' || o.useGrouping === true ? 4 : minGroup, this._l === 'en-IN' || this._l === 'hi-IN') : int
          grouped.split(grouping || '\u0000').forEach((p, i) => { if (i) parts.push({ type: 'group', value: grouping }); parts.push({ type: 'integer', value: p }) })
          if (frac) { parts.push({ type: 'decimal', value: ds }); parts.push({ type: 'fraction', value: frac }) }
        }
        if (suffix) parts.push({ type: 'compact', value: suffix })
        const zero = isFinite(n) && !isNaN(n) && parts.filter(p => p.type === 'integer' || p.type === 'fraction').every(p => /^0*$/.test(p.value))
        const sd = o.signDisplay
        let sign = ''
        if (neg && sd !== 'never' && !(zero && (sd === 'exceptZero' || sd === 'negative'))) sign = '-'
        else if (!neg && (sd === 'always' || (sd === 'exceptZero' && !zero))) sign = '+'
        if (o.style === 'currency') {
          const code = o.currencyDisplay === 'code', name = o.currencyDisplay === 'name'
          const sym = code ? o.currency : name ? o.currency : symbol(o.currency, this._l)
          if (name) { parts.push({ type: 'literal', value: ' ' }, { type: 'currency', value: CUR_NAMES[o.currency] || o.currency }) }
          else if ([',', '.'].indexOf(gs) === 0 && ds === '.') { parts.unshift({ type: 'currency', value: sym }); if (code) parts.splice(1, 0, { type: 'literal', value: ' ' }) }
          else parts.push({ type: 'literal', value: ' ' }, { type: 'currency', value: sym })
        } else if (o.style === 'percent') {
          if (ds === ',' && lang(this._l) !== 'pt' && lang(this._l) !== 'it' && lang(this._l) !== 'nl') parts.push({ type: 'literal', value: ' ' })
          parts.push({ type: 'percentSign', value: '%' })
        } else if (o.style === 'unit' && o.unit) {
          const U = { kilometer: 'km', meter: 'm', centimeter: 'cm', millimeter: 'mm', mile: 'mi', foot: 'ft', inch: 'in', kilogram: 'kg', gram: 'g', pound: 'lb', liter: 'L', 'kilometer-per-hour': 'km/h', 'mile-per-hour': 'mph', celsius: '°C', fahrenheit: '°F', percent: '%', second: 'sec', minute: 'min', hour: 'hr', day: 'day', byte: 'byte', kilobyte: 'kB', megabyte: 'MB', gigabyte: 'GB', terabyte: 'TB' }
          const u = U[o.unit] || o.unit
          const long = o.unitDisplay === 'long'
          parts.push({ type: 'literal', value: o.unit === 'celsius' || o.unit === 'fahrenheit' || o.unit === 'percent' ? '' : ' ' }, { type: 'unit', value: long ? o.unit + (Math.abs(n) === 1 ? '' : 's') : u })
        }
        if (sign) parts.unshift({ type: sign === '-' ? 'minusSign' : 'plusSign', value: sign })
        return parts.filter(p => p.value !== '')
      }
      format(n) { return this.formatToParts(n).map(p => p.value).join('') }
      formatRange(a, b) { return this.format(a) + '–' + this.format(b) }
      resolvedOptions() { const r = {}; for (const k in this._o) if (this._o[k] !== undefined) r[k] = this._o[k]; return r }
      static supportedLocalesOf(l) { return [].concat(l || []) }
    }
    Object.defineProperty(NumberFormat.prototype, 'format', { get() { const f = n => this.formatToParts(n).map(p => p.value).join(''); Object.defineProperty(this, 'format', { value: f }); return f }, configurable: true })

    const MONTHS = ['January', 'February', 'March', 'April', 'May', 'June', 'July', 'August', 'September', 'October', 'November', 'December']
    const DAYS = ['Sunday', 'Monday', 'Tuesday', 'Wednesday', 'Thursday', 'Friday', 'Saturday']
    const LOCAL_MONTHS = {
      de: ['Januar', 'Februar', 'März', 'April', 'Mai', 'Juni', 'Juli', 'August', 'September', 'Oktober', 'November', 'Dezember'],
      fr: ['janvier', 'février', 'mars', 'avril', 'mai', 'juin', 'juillet', 'août', 'septembre', 'octobre', 'novembre', 'décembre'],
      es: ['enero', 'febrero', 'marzo', 'abril', 'mayo', 'junio', 'julio', 'agosto', 'septiembre', 'octubre', 'noviembre', 'diciembre'],
      it: ['gennaio', 'febbraio', 'marzo', 'aprile', 'maggio', 'giugno', 'luglio', 'agosto', 'settembre', 'ottobre', 'novembre', 'dicembre'],
      pt: ['janeiro', 'fevereiro', 'março', 'abril', 'maio', 'junho', 'julho', 'agosto', 'setembro', 'outubro', 'novembro', 'dezembro'],
      nl: ['januari', 'februari', 'maart', 'april', 'mei', 'juni', 'juli', 'augustus', 'september', 'oktober', 'november', 'december'],
    }
    const SHORT_MONTHS = {
      de: ['Jan.', 'Feb.', 'März', 'Apr.', 'Mai', 'Juni', 'Juli', 'Aug.', 'Sept.', 'Okt.', 'Nov.', 'Dez.'],
      fr: ['janv.', 'févr.', 'mars', 'avr.', 'mai', 'juin', 'juil.', 'août', 'sept.', 'oct.', 'nov.', 'déc.'],
      es: ['ene', 'feb', 'mar', 'abr', 'may', 'jun', 'jul', 'ago', 'sept', 'oct', 'nov', 'dic'],
      it: ['gen', 'feb', 'mar', 'apr', 'mag', 'giu', 'lug', 'ago', 'set', 'ott', 'nov', 'dic'],
      pt: ['jan.', 'fev.', 'mar.', 'abr.', 'mai.', 'jun.', 'jul.', 'ago.', 'set.', 'out.', 'nov.', 'dez.'],
      nl: ['jan', 'feb', 'mrt', 'apr', 'mei', 'jun', 'jul', 'aug', 'sep', 'okt', 'nov', 'dec'],
    }
    const LOCAL_DAYS = {
      de: ['Sonntag', 'Montag', 'Dienstag', 'Mittwoch', 'Donnerstag', 'Freitag', 'Samstag'],
      fr: ['dimanche', 'lundi', 'mardi', 'mercredi', 'jeudi', 'vendredi', 'samedi'],
      es: ['domingo', 'lunes', 'martes', 'miércoles', 'jueves', 'viernes', 'sábado'],
      it: ['domenica', 'lunedì', 'martedì', 'mercoledì', 'giovedì', 'venerdì', 'sabato'],
      pt: ['domingo', 'segunda-feira', 'terça-feira', 'quarta-feira', 'quinta-feira', 'sexta-feira', 'sábado'],
      nl: ['zondag', 'maandag', 'dinsdag', 'woensdag', 'donderdag', 'vrijdag', 'zaterdag'],
    }
    const STYLES = { full: { weekday: 'long', year: 'numeric', month: 'long', day: 'numeric' }, long: { year: 'numeric', month: 'long', day: 'numeric' }, medium: { year: 'numeric', month: 'short', day: 'numeric' }, short: { year: '2-digit', month: 'numeric', day: 'numeric' } }
    const TSTYLES = { full: { hour: 'numeric', minute: '2-digit', second: '2-digit', timeZoneName: 'long' }, long: { hour: 'numeric', minute: '2-digit', second: '2-digit', timeZoneName: 'short' }, medium: { hour: 'numeric', minute: '2-digit', second: '2-digit' }, short: { hour: 'numeric', minute: '2-digit' } }
    // The offset of a named zone at an instant, in minutes east of UTC.
    const zoneOffset = (tz, t) => (!tz || tz === 'UTC' || tz === 'Etc/UTC' || tz === 'GMT' ? 0 : typeof __zoneOffset === 'function' ? __zoneOffset(tz, t) : null)
    class DateTimeFormat {
      constructor(loc, o, defaults) {
        o = Object.assign({}, o || {})
        this._l = pick(loc)
        const has = ['weekday', 'era', 'year', 'month', 'day', 'hour', 'minute', 'second', 'fractionalSecondDigits', 'dayPeriod', 'timeZoneName'].some(k => o[k] !== undefined)
        if (o.dateStyle) Object.assign(o, STYLES[o.dateStyle])
        if (o.timeStyle) Object.assign(o, TSTYLES[o.timeStyle])
        if (!has && !o.dateStyle && !o.timeStyle) {
          if (defaults !== 'time') Object.assign(o, { year: 'numeric', month: 'numeric', day: 'numeric' })
          if (defaults === 'time' || defaults === 'all') Object.assign(o, { hour: 'numeric', minute: '2-digit', second: '2-digit' })
        }
        if (o.timeZone !== undefined) { const z = String(o.timeZone); if (z.toUpperCase() === 'UTC') o.timeZone = 'UTC'; else if (zoneOffset(z, 0) === null && !/^[A-Za-z_]+(\/[A-Za-z_+\-0-9]+)*$/.test(z)) throw new RangeError('Invalid time zone specified: ' + z) }
        const h12 = o.hour12 !== undefined ? o.hour12 : o.hourCycle ? o.hourCycle === 'h12' || o.hourCycle === 'h11' : lang(this._l) === 'en' && this._l !== 'en-GB' && this._l !== 'en-IE'
        this._o = Object.assign(o, { locale: this._l, calendar: 'gregory', numberingSystem: 'latn', timeZone: o.timeZone || (typeof __localZone === 'function' ? __localZone() : 'UTC'), hour12: o.hour !== undefined ? h12 : undefined })
      }
      formatToParts(d) {
        const o = this._o
        const t = d === undefined ? Date.now() : +d
        if (isNaN(t)) throw new RangeError('Invalid time value')
        let off = zoneOffset(o.timeZone, t)
        if (off === null) off = -new Date(t).getTimezoneOffset()
        const u = new Date(t + off * 60000)
        const Y = u.getUTCFullYear(), M = u.getUTCMonth(), Dd = u.getUTCDate(), W = u.getUTCDay(), h = u.getUTCHours(), mi = u.getUTCMinutes(), s = u.getUTCSeconds()
        const pad = (n, w) => String(n).padStart(w, '0')
        const P = []
        const lit = v => P.push({ type: 'literal', value: v })
        const en = lang(this._l) === 'en', us = en && !['en-GB', 'en-AU', 'en-NZ', 'en-IE', 'en-IN', 'en-ZA'].includes(this._l)
        const names = LOCAL_MONTHS[lang(this._l)] || MONTHS
        const mon = o.month === 'long' ? names[M] : o.month === 'short' ? (names === MONTHS ? MONTHS[M].slice(0, 3) : SHORT_MONTHS[lang(this._l)][M]) : o.month === 'narrow' ? names[M][0] : o.month === '2-digit' ? pad(M + 1, 2) : o.month ? String(M + 1) : null
        const day = o.day === '2-digit' ? pad(Dd, 2) : o.day ? String(Dd) : null
        const year = o.year === '2-digit' ? pad(Y % 100, 2) : o.year ? String(Y) : null
        const dnames = LOCAL_DAYS[lang(this._l)] || DAYS
        const wd = o.weekday === 'long' ? dnames[W] : o.weekday === 'short' ? (dnames === DAYS ? DAYS[W].slice(0, 3) : dnames[W].slice(0, 2) + (lang(this._l) === 'de' ? '.' : '')) : o.weekday === 'narrow' ? dnames[W][0] : null
        const textMonth = o.month === 'long' || o.month === 'short' || o.month === 'narrow'
        let dated = false
        if (wd) { P.push({ type: 'weekday', value: wd }); if (mon || day || year) lit(', '); dated = true }
        if (mon || day || year) {
          dated = true
          if (textMonth) {
            if (us) { if (mon) P.push({ type: 'month', value: mon }); if (day) { if (mon) lit(' '); P.push({ type: 'day', value: day }) } if (year) { if (mon || day) lit(day ? ', ' : ' '); P.push({ type: 'year', value: year }) } }
            else { const dot = lang(this._l) === 'de' ? '. ' : ' '; if (day) { P.push({ type: 'day', value: day }); if (mon) lit(dot) } if (mon) P.push({ type: 'month', value: mon }); if (year) { if (mon || day) lit(' '); P.push({ type: 'year', value: year }) } }
          } else {
            const sep = lang(this._l) === 'de' || lang(this._l) === 'ru' || lang(this._l) === 'pl' ? '.' : lang(this._l) === 'nl' ? '-' : '/'
            const cjk = ['ja', 'zh'].includes(lang(this._l))
            const iso = cjk || ['sv', 'lt', 'hu'].includes(lang(this._l)) || this._l === 'en-CA' || this._l === 'fr-CA'
            const order = iso ? ['year', 'month', 'day'] : us ? ['month', 'day', 'year'] : ['day', 'month', 'year']
            const vals = { year, month: mon, day: iso || !us && lang(this._l) !== 'de' ? day && (o.day === 'numeric' && !iso ? pad(Dd, 2) : day) : day }
            if (!us && !iso && lang(this._l) !== 'de' && vals.month && o.month === 'numeric') vals.month = pad(M + 1, 2)
            if (iso && !cjk && vals.month) { vals.month = pad(M + 1, 2); if (vals.day) vals.day = pad(Dd, 2) }
            if (cjk) { vals.month = mon; vals.day = day }
            let first = true
            for (const k of order) if (vals[k]) { if (!first) lit(cjk ? '/' : iso ? '-' : sep); P.push({ type: k, value: vals[k] }); first = false }
          }
        }
        if (o.hour !== undefined || o.minute !== undefined || o.second !== undefined) {
          if (dated) lit(us || en ? ', ' : ' ')
          const H = o.hour12 ? (h % 12 || 12) : h
          if (o.hour !== undefined) P.push({ type: 'hour', value: o.hour === '2-digit' || (!o.hour12 && o.minute !== undefined) ? pad(H, 2) : String(H) })
          if (o.minute !== undefined) { if (o.hour !== undefined) lit(':'); P.push({ type: 'minute', value: o.hour !== undefined || o.minute === '2-digit' ? pad(mi, 2) : String(mi) }) }
          if (o.second !== undefined) { lit(':'); P.push({ type: 'second', value: pad(s, 2) }) }
          if (o.fractionalSecondDigits) { lit('.'); P.push({ type: 'fractionalSecond', value: pad(u.getUTCMilliseconds(), 3).slice(0, o.fractionalSecondDigits) }) }
          if (o.hour12 && o.hour !== undefined) { lit(' '); P.push({ type: 'dayPeriod', value: h < 12 ? 'AM' : 'PM' }) }
        }
        if (o.timeZoneName) {
          lit(' ')
          const sign = off < 0 ? '-' : '+', a = Math.abs(off)
          P.push({ type: 'timeZoneName', value: off === 0 && (o.timeZone === 'UTC' || o.timeZoneName.startsWith('long') === false) ? (o.timeZone === 'UTC' ? 'UTC' : 'GMT') : 'GMT' + sign + Math.floor(a / 60) + (a % 60 ? ':' + pad(a % 60, 2) : '') })
        }
        return P
      }
      format(d) { return this.formatToParts(d).map(p => p.value).join('') }
      formatRange(a, b) { return this.format(a) + ' – ' + this.format(b) }
      resolvedOptions() { const r = {}; for (const k in this._o) if (this._o[k] !== undefined) r[k] = this._o[k]; return r }
      static supportedLocalesOf(l) { return [].concat(l || []) }
    }
    Object.defineProperty(DateTimeFormat.prototype, 'format', { get() { const f = d => this.formatToParts(d).map(p => p.value).join(''); Object.defineProperty(this, 'format', { value: f }); return f }, configurable: true })

    class PluralRules {
      constructor(loc, o) { this._l = pick(loc); this._t = (o && o.type) || 'cardinal' }
      select(n) {
        n = Number(n)
        if (this._t === 'ordinal') { const a = n % 10, b = n % 100; return a === 1 && b !== 11 ? 'one' : a === 2 && b !== 12 ? 'two' : a === 3 && b !== 13 ? 'few' : 'other' }
        const l = lang(this._l)
        if (['ja', 'zh', 'ko', 'th', 'vi', 'id'].includes(l)) return 'other'
        if (l === 'fr') return n >= 0 && n < 2 ? 'one' : 'other'
        if (['ru', 'uk', 'pl'].includes(l) && Number.isInteger(n)) { const a = n % 10, b = n % 100; if (a === 1 && b !== 11) return l === 'pl' && n !== 1 ? 'many' : 'one'; if (a >= 2 && a <= 4 && (b < 12 || b > 14)) return 'few'; return 'many' }
        return n === 1 ? 'one' : 'other'
      }
      resolvedOptions() { return { locale: this._l, type: this._t, pluralCategories: ['one', 'other'] } }
      static supportedLocalesOf(l) { return [].concat(l || []) }
    }
    class RelativeTimeFormat {
      constructor(loc, o) { this._l = pick(loc); this._o = Object.assign({ numeric: 'always', style: 'long' }, o) }
      format(v, unit) {
        v = Number(v)
        unit = String(unit).replace(/s$/, '')
        if (!['second', 'minute', 'hour', 'day', 'week', 'month', 'quarter', 'year'].includes(unit)) throw new RangeError('Invalid unit argument for format() \'' + unit + '\'')
        if (this._o.numeric === 'auto') {
          const words = { day: ['yesterday', 'today', 'tomorrow'], year: ['last year', 'this year', 'next year'], month: ['last month', 'this month', 'next month'], week: ['last week', 'this week', 'next week'], quarter: ['last quarter', 'this quarter', 'next quarter'] }
          if (words[unit] && (v === -1 || v === 0 || v === 1)) return words[unit][v + 1]
          if (v === 0 && (unit === 'second')) return 'now'
          if (v === 0) return 'this ' + unit
        }
        const a = Math.abs(v)
        const short = { second: 'sec.', minute: 'min.', hour: 'hr.', day: 'day', week: 'wk.', month: 'mo.', quarter: 'qtr.', year: 'yr.' }
        const name = this._o.style === 'long' ? unit + (a === 1 ? '' : 's') : (short[unit] === 'day' ? (a === 1 ? 'day' : 'days') : short[unit])
        const num = new NumberFormat(this._l).format(a)
        return v < 0 || Object.is(v, -0) ? num + ' ' + name + ' ago' : 'in ' + num + ' ' + name
      }
      formatToParts(v, unit) { return [{ type: 'literal', value: this.format(v, unit) }] }
      resolvedOptions() { return Object.assign({ locale: this._l, numberingSystem: 'latn' }, this._o) }
      static supportedLocalesOf(l) { return [].concat(l || []) }
    }
    class ListFormat {
      constructor(loc, o) { this._l = pick(loc); this._o = Object.assign({ type: 'conjunction', style: 'long' }, o) }
      format(list) { return this.formatToParts(list).map(p => p.value).join('') }
      // English separators (CLDR): between items, and before the last of two or of more.
      formatToParts(list) {
        const a = Array.from(list, x => {
          if (typeof x !== 'string') throw new TypeError('ListFormat lists are lists of strings')
          return x
        })
        const { type, style } = this._o
        let mid = ', ', pair, last
        if (type === 'unit') { if (style === 'narrow') mid = ' '; pair = last = mid }
        else if (type === 'disjunction') { pair = ' or '; last = ', or ' }
        else if (style === 'long') { pair = ' and '; last = ', and ' }
        else if (style === 'short') { pair = ' & '; last = ', & ' }
        else { pair = ', '; last = ', ' }
        const out = []
        a.forEach((v, i) => {
          if (i) out.push({ type: 'literal', value: a.length === 2 ? pair : i === a.length - 1 ? last : mid })
          out.push({ type: 'element', value: v })
        })
        return out
      }
      resolvedOptions() { return Object.assign({ locale: this._l }, this._o) }
      static supportedLocalesOf(l) { return [].concat(l || []) }
    }
    const collate = String.prototype.localeCompare
    class Collator {
      constructor(loc, o) { this._l = pick(loc); this._o = Object.assign({ usage: 'sort', sensitivity: 'variant', ignorePunctuation: false, numeric: /-kn(?!-false)/.test(loc), caseFirst: 'false' }, o); this.compare = this.compare.bind(this) }
      compare(a, b) { return collate.call(String(a), String(b), this._l, this._o) }
      resolvedOptions() { return Object.assign({ locale: this._l, collation: 'default' }, this._o) }
      static supportedLocalesOf(l) { return [].concat(l || []) }
    }
    class Segmenter {
      constructor(loc, o) { this._l = pick(loc); this._g = (o && o.granularity) || 'grapheme' }
      segment(input) {
        const s = String(input), g = this._g, out = []
        if (g === 'word') { const re = /[\p{L}\p{N}_'’]+|\s+|[^\p{L}\p{N}_\s]/gu; let m; while ((m = re.exec(s))) out.push({ segment: m[0], index: m.index, input: s, isWordLike: /[\p{L}\p{N}]/u.test(m[0]) }) }
        else if (g === 'sentence') { const re = /[^.!?]+[.!?]*\s*/g; let m; while ((m = re.exec(s))) out.push({ segment: m[0], index: m.index, input: s }) }
        else { let i = 0; for (const ch of s) { const last = out[out.length - 1]; if (last && /[̀-ͯ‍️\u{1f3fb}-\u{1f3ff}]/u.test(ch)) last.segment += ch; else out.push({ segment: ch, index: i, input: s }); i += ch.length } }
        const it = { [Symbol.iterator]() { return out[Symbol.iterator]() }, containing(k) { return out.find(x => k >= x.index && k < x.index + x.segment.length) } }
        return it
      }
      resolvedOptions() { return { locale: this._l, granularity: this._g } }
      static supportedLocalesOf(l) { return [].concat(l || []) }
    }
    class DisplayNames {
      constructor(loc, o) { this._l = pick(loc); this._o = Object.assign({ style: 'long', fallback: 'code' }, o) }
      of(code) {
        const T = { region: { US: 'United States', GB: 'United Kingdom', CA: 'Canada', DE: 'Germany', FR: 'France', JP: 'Japan', CN: 'China', IN: 'India', AU: 'Australia', BR: 'Brazil', MX: 'Mexico', ES: 'Spain', IT: 'Italy' }, language: { en: 'English', 'en-US': 'American English', 'en-GB': 'British English', fr: 'French', de: 'German', es: 'Spanish', it: 'Italian', ja: 'Japanese', zh: 'Chinese', pt: 'Portuguese', ru: 'Russian', ko: 'Korean', ar: 'Arabic', hi: 'Hindi', nl: 'Dutch' }, currency: { USD: 'US Dollar', EUR: 'Euro', GBP: 'British Pound', JPY: 'Japanese Yen', CAD: 'Canadian Dollar' } }
        const t = T[this._o.type] || {}
        return t[code] || (this._o.fallback === 'none' ? undefined : String(code))
      }
      resolvedOptions() { return Object.assign({ locale: this._l }, this._o) }
    }
    class Locale {
      constructor(tag, o) { const p = String(tag).split('-'); this.language = p[0]; this.region = p.find((x, i) => i && /^[A-Z]{2}$/.test(x)); this.script = p.find((x, i) => i && /^[A-Z][a-z]{3}$/.test(x)); Object.assign(this, o); this.baseName = [this.language, this.script, this.region].filter(Boolean).join('-') }
      toString() { return this.baseName }
      maximize() { return this } minimize() { return this }
    }
    const I = { NumberFormat, DateTimeFormat, PluralRules, RelativeTimeFormat, ListFormat, Collator, Segmenter, DisplayNames, Locale, getCanonicalLocales: l => [].concat(l || []).map(String), supportedValuesOf: () => [] }
    Object.defineProperty(I, Symbol.toStringTag, { value: 'Intl' })
    // Callable without `new`, as the spec allows for these four.
    for (const k of ['NumberFormat', 'DateTimeFormat', 'Collator', 'PluralRules']) {
      const C = I[k]
      const F = function (a, b) { return new C(a, b) }
      F.prototype = C.prototype
      F.supportedLocalesOf = C.supportedLocalesOf
      Object.defineProperty(F, 'name', { value: k })
      Object.defineProperty(C.prototype, 'constructor', { value: F, configurable: true, writable: true })
      I[k] = F
    }
    const D = Date.prototype
    D.toLocaleDateString = function (l, o) { return isNaN(this) ? 'Invalid Date' : new DateTimeFormat(l, o, 'date').format(this) }
    D.toLocaleTimeString = function (l, o) { return isNaN(this) ? 'Invalid Date' : new DateTimeFormat(l, o, 'time').format(this) }
    D.toLocaleString = function (l, o) { return isNaN(this) ? 'Invalid Date' : new DateTimeFormat(l, o, 'all').format(this) }
    Number.prototype.toLocaleString = function (l, o) { return new NumberFormat(l, o).format(this) }
    return I
  })()

  // ---------------------------------------------------------------- the language, filled in
  // References are held strongly (nothing is collected early); finalizers never run.
  g.WeakRef = class WeakRef {
    #t
    constructor(t) { if (Object(t) !== t && typeof t !== 'symbol') throw new TypeError('WeakRef: target must be an object'); this.#t = t }
    deref() { return this.#t }
    get [Symbol.toStringTag]() { return 'WeakRef' }
  }
  g.FinalizationRegistry = class FinalizationRegistry {
    constructor(cb) { if (typeof cb !== 'function') throw new TypeError('FinalizationRegistry: cleanup must be callable') }
    register() {} unregister() { return false }
    get [Symbol.toStringTag]() { return 'FinalizationRegistry' }
  }
  g.AggregateError = g.AggregateError || class AggregateError extends Error {
    constructor(errors, message, opts) { super(message, opts); Object.defineProperty(this, 'errors', { value: Array.from(errors), writable: true, configurable: true }) }
    get name() { return 'AggregateError' }
  }
  Promise.try = Promise.try || function (f, ...a) { return new Promise(r => r(f(...a))) }
  Array.fromAsync = Array.fromAsync || async function (src, map, that) {
    const out = []
    let i = 0
    if (src != null && src[Symbol.asyncIterator]) { for await (const x of src) out.push(map ? await map.call(that, x, i++) : x) }
    else { for (const x of Array.from(src)) { const v = await x; out.push(map ? await map.call(that, v, i++) : v) } }
    return out
  }
  {
    const S2 = String.prototype
    for (const [a, b] of [['trimLeft', 'trimStart'], ['trimRight', 'trimEnd']]) if (!S2[a]) Object.defineProperty(S2, a, { value: S2[b], writable: true, configurable: true })
    for (const [k, tag, attr] of [['link', 'a', 'href'], ['big', 'big'], ['bold', 'b'], ['italics', 'i'], ['small', 'small'], ['strike', 'strike'], ['sub', 'sub'], ['sup', 'sup'], ['fixed', 'tt'], ['fontcolor', 'font', 'color'], ['fontsize', 'font', 'size']])
      if (!S2[k]) Object.defineProperty(S2, k, { value: function (v) { return '<' + tag + (attr ? ' ' + attr + '="' + String(v).replace(/"/g, '&quot;') + '"' : '') + '>' + this + '</' + tag + '>' }, writable: true, configurable: true })
  }
  String.raw = String.raw || function (strs, ...subs) { let out = ''; const raw = strs.raw || strs; for (let i = 0; i < raw.length; i++) { out += raw[i]; if (i < subs.length) out += subs[i] } return out }
  String.fromCodePoint = String.fromCodePoint || function (...cps) { return cps.map(c => c > 0xffff ? String.fromCharCode(0xd800 + ((c - 0x10000) >> 10), 0xdc00 + ((c - 0x10000) & 0x3ff)) : String.fromCharCode(c)).join('') }
  Object.is = Object.is || ((a, b) => (a === b ? a !== 0 || 1 / a === 1 / b : a !== a && b !== b))
  Object.getOwnPropertyDescriptor = Object.getOwnPropertyDescriptor || ((o, k) => (o != null && Object.prototype.hasOwnProperty.call(o, k) ? { value: o[k], writable: true, enumerable: true, configurable: true } : undefined))
  Object.getOwnPropertyDescriptors = Object.getOwnPropertyDescriptors || (o => { const r = {}; for (const k of Object.getOwnPropertyNames(o)) r[k] = Object.getOwnPropertyDescriptor(o, k); return r })
  Object.defineProperties = Object.defineProperties || ((o, ps) => { for (const k of Object.keys(ps)) Object.defineProperty(o, k, ps[k]); return o })
  Object.getOwnPropertySymbols = Object.getOwnPropertySymbols || (() => [])
  Object.isExtensible = Object.isExtensible || (() => true)
  Object.isSealed = Object.isSealed || (() => false)
  Object.groupBy = Object.groupBy || ((items, f) => { const r = {}; let i = 0; for (const x of items) { const k = f(x, i++); (r[k] || (r[k] = [])).push(x) } return r })
  Map.groupBy = Map.groupBy || ((items, f) => { const r = new Map(); let i = 0; for (const x of items) { const k = f(x, i++); if (!r.has(k)) r.set(k, []); r.get(k).push(x) } return r })
  g.Reflect = g.Reflect || {
    ownKeys: o => Object.getOwnPropertyNames(o), has: (o, k) => k in o, get: (o, k) => o[k], set: (o, k, v) => { o[k] = v; return true },
    apply: (f, t, a) => f.apply(t, a), construct: (F, a) => new F(...a), defineProperty: (o, k, d) => { Object.defineProperty(o, k, d); return true },
    getPrototypeOf: o => Object.getPrototypeOf(o), setPrototypeOf: (o, p) => { Object.setPrototypeOf(o, p); return true },
    deleteProperty: (o, k) => delete o[k], getOwnPropertyDescriptor: (o, k) => Object.getOwnPropertyDescriptor(o, k), isExtensible: o => Object.isExtensible(o),
  }
  Math.imul = Math.imul || ((a, b) => ((a | 0) * (b | 0)) | 0)
  Math.clz32 = Math.clz32 || (x => { x = x >>> 0; if (x === 0) return 32; let n = 0; while (!(x & 0x80000000)) { x <<= 1; n++ } return n })
  Math.log1p = Math.log1p || (x => Math.log(1 + x))
  Math.expm1 = Math.expm1 || (x => Math.exp(x) - 1)
  Math.sinh = Math.sinh || (x => (Math.exp(x) - Math.exp(-x)) / 2)
  Math.cosh = Math.cosh || (x => (Math.exp(x) + Math.exp(-x)) / 2)
  Math.tanh = Math.tanh || (x => { const a = Math.exp(x), b = Math.exp(-x); return (a - b) / (a + b) })
  g.Proxy = g.Proxy || function (target) { return target }
  g.SharedArrayBuffer = undefined

  // ---------------------------------------------------------------- geometry
  // DOMPoint, DOMRect, DOMQuad and DOMMatrix (CSS Geometry Interfaces).
  {
    const num = v => +v
    const dict = (v, what) => { if (v != null && typeof v !== 'object' && typeof v !== 'function') throw new TypeError("Failed to execute '" + what + "': The provided value is not of type 'Dictionary'."); return v || {} }
    const def = (o, k, v) => Object.defineProperty(o, k, { value: v, writable: true, configurable: true })
    const accessors = (C, names, writable, store) => {
      for (const n of names) Object.defineProperty(C.prototype, n, { get() { return this[store][n] }, set: writable ? function (v) { this[store][n] = num(v) } : undefined, enumerable: true, configurable: true })
    }
    class DOMPointReadOnly {
      constructor(x = 0, y = 0, z = 0, w = 1) { def(this, '_p', { x: num(x), y: num(y), z: num(z), w: num(w) }) }
      static fromPoint(...a) { const p = dict(a[0], 'fromPoint'); return new this(p.x, p.y, p.z, p.w) }
      matrixTransform(...a) {
        const m = DOMMatrixReadOnly.fromMatrix(a[0])
        const v = m._m, { x, y, z, w } = this._p
        return new DOMPoint(v[0] * x + v[4] * y + v[8] * z + v[12] * w, v[1] * x + v[5] * y + v[9] * z + v[13] * w, v[2] * x + v[6] * y + v[10] * z + v[14] * w, v[3] * x + v[7] * y + v[11] * z + v[15] * w)
      }
      toJSON() { const { x, y, z, w } = this._p; return { x, y, z, w } }
    }
    class DOMPoint extends DOMPointReadOnly {}
    accessors(DOMPointReadOnly, ['x', 'y', 'z', 'w'], false, '_p')
    accessors(DOMPoint, ['x', 'y', 'z', 'w'], true, '_p')
    const nanMin = (...v) => v.some(Number.isNaN) ? NaN : Math.min(...v)
    const nanMax = (...v) => v.some(Number.isNaN) ? NaN : Math.max(...v)
    class DOMRectReadOnly {
      constructor(x = 0, y = 0, width = 0, height = 0) { def(this, '_r', { x: num(x), y: num(y), width: num(width), height: num(height) }) }
      static fromRect(...a) { const r = dict(a[0], 'fromRect'); return new this(r.x, r.y, r.width, r.height) }
      get top() { const r = this._r; return nanMin(r.y, r.y + r.height) }
      get bottom() { const r = this._r; return nanMax(r.y, r.y + r.height) }
      get left() { const r = this._r; return nanMin(r.x, r.x + r.width) }
      get right() { const r = this._r; return nanMax(r.x, r.x + r.width) }
      toJSON() { const { x, y, width, height } = this._r; return { x, y, width, height, top: this.top, right: this.right, bottom: this.bottom, left: this.left } }
    }
    class DOMRect extends DOMRectReadOnly {}
    accessors(DOMRectReadOnly, ['x', 'y', 'width', 'height'], false, '_r')
    accessors(DOMRect, ['x', 'y', 'width', 'height'], true, '_r')
    for (const k of ['top', 'bottom', 'left', 'right']) Object.defineProperty(DOMRectReadOnly.prototype, k, { enumerable: true })
    class DOMQuad {
      constructor(p1, p2, p3, p4) { def(this, '_q', [p1, p2, p3, p4].map(p => DOMPoint.fromPoint(dict(p, 'DOMQuad')))) }
      static fromRect(r) { r = dict(r, 'fromRect'); const x = num(r.x ?? 0), y = num(r.y ?? 0), w = num(r.width ?? 0), h = num(r.height ?? 0); return new DOMQuad({ x, y }, { x: x + w, y }, { x: x + w, y: y + h }, { x, y: y + h }) }
      static fromQuad(q) { q = dict(q, 'fromQuad'); return new DOMQuad(q.p1, q.p2, q.p3, q.p4) }
      get p1() { return this._q[0] }
      get p2() { return this._q[1] }
      get p3() { return this._q[2] }
      get p4() { return this._q[3] }
      getBounds() {
        const xs = this._q.map(p => p.x), ys = this._q.map(p => p.y)
        const x = nanMin(...xs), y = nanMin(...ys)
        return new DOMRect(x, y, nanMax(...xs) - x, nanMax(...ys) - y)
      }
      toJSON() { return { p1: this.p1, p2: this.p2, p3: this.p3, p4: this.p4 } }
    }
    for (const k of ['p1', 'p2', 'p3', 'p4']) Object.defineProperty(DOMQuad.prototype, k, { enumerable: true })

    // Matrices are 16 numbers, column by column: [m11, m12, m13, m14, m21, …, m44].
    const ID = [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1]
    const mul = (A, B) => {
      const C = new Array(16)
      for (let c = 0; c < 4; c++) for (let r = 0; r < 4; r++) C[c * 4 + r] = A[r] * B[c * 4] + A[4 + r] * B[c * 4 + 1] + A[8 + r] * B[c * 4 + 2] + A[12 + r] * B[c * 4 + 3]
      return C
    }
    const two = (a, b, c, d, e, f) => [a, b, 0, 0, c, d, 0, 0, 0, 0, 1, 0, e, f, 0, 1]
    const NAMES = ['m11', 'm12', 'm13', 'm14', 'm21', 'm22', 'm23', 'm24', 'm31', 'm32', 'm33', 'm34', 'm41', 'm42', 'm43', 'm44']
    const ALIAS = { a: 0, b: 1, c: 4, d: 5, e: 12, f: 13 }
    const rad = d => d * Math.PI / 180
    const axisAngle = (x, y, z, deg) => {
      const len = Math.hypot(x, y, z)
      if (len === 0) return ID.slice()
      x /= len; y /= len; z /= len
      const half = rad(deg) / 2, sc = Math.sin(half) * Math.cos(half), sq = Math.sin(half) ** 2
      return [1 - 2 * (y * y + z * z) * sq, 2 * (x * y * sq + z * sc), 2 * (x * z * sq - y * sc), 0,
        2 * (x * y * sq - z * sc), 1 - 2 * (x * x + z * z) * sq, 2 * (y * z * sq + x * sc), 0,
        2 * (x * z * sq + y * sc), 2 * (y * z * sq - x * sc), 1 - 2 * (x * x + y * y) * sq, 0, 0, 0, 0, 1]
    }
    // A CSS transform list as a matrix and whether it's 2D (absolute lengths only).
    const parseTransform = str => {
      str = String(str).replace(/\/\*[\s\S]*?\*\//g, ' ').trim()
      if (str === '' || str.toLowerCase() === 'none') return [ID.slice(), true]
      const bad = () => { throw new DOMException("Failed to parse '" + str + "'.", 'SyntaxError') }
      let m = ID.slice(), is2D = true, rest = str
      const len = s => { const r = /^([+-]?(?:\d+\.?\d*|\.\d+)(?:e[+-]?\d+)?)(px)?$/i.exec(s); if (!r || (!r[2] && +r[1] !== 0)) bad(); return +r[1] }
      const ang = s => { const r = /^([+-]?(?:\d+\.?\d*|\.\d+)(?:e[+-]?\d+)?)(deg|rad|grad|turn)?$/i.exec(s); if (!r || (!r[2] && +r[1] !== 0)) bad(); const u = (r[2] || 'deg').toLowerCase(); return +r[1] * (u === 'rad' ? 180 / Math.PI : u === 'grad' ? 0.9 : u === 'turn' ? 360 : 1) }
      const n = s => { const r = /^[+-]?(?:\d+\.?\d*|\.\d+)(?:e[+-]?\d+)?$/i.exec(s); if (!r) bad(); return +s }
      while (rest.length) {
        const f = /^([a-zA-Z0-9]+)\(([^)]*)\)\s*/.exec(rest)
        if (!f) bad()
        rest = rest.slice(f[0].length)
        const name = f[1].toLowerCase(), args = f[2].split(',').map(a => a.trim())
        if (args.some(a => a === '')) bad()
        const k = cnt => { if (!(Array.isArray(cnt) ? cnt.includes(args.length) : args.length === cnt)) bad() }
        let t
        switch (name) {
          case 'matrix': k(6); t = two(...args.map(n)); break
          case 'matrix3d': k(16); t = args.map(n); is2D = false; break
          case 'translate': k([1, 2]); t = two(1, 0, 0, 1, len(args[0]), args[1] ? len(args[1]) : 0); break
          case 'translatex': k(1); t = two(1, 0, 0, 1, len(args[0]), 0); break
          case 'translatey': k(1); t = two(1, 0, 0, 1, 0, len(args[0])); break
          case 'translatez': k(1); t = ID.slice(); t[14] = len(args[0]); is2D = false; break
          case 'translate3d': k(3); t = ID.slice(); t[12] = len(args[0]); t[13] = len(args[1]); t[14] = len(args[2]); is2D = false; break
          case 'scale': k([1, 2]); { const x = n(args[0]); t = two(x, 0, 0, args[1] ? n(args[1]) : x, 0, 0) } break
          case 'scalex': k(1); t = two(n(args[0]), 0, 0, 1, 0, 0); break
          case 'scaley': k(1); t = two(1, 0, 0, n(args[0]), 0, 0); break
          case 'scalez': k(1); t = ID.slice(); t[10] = n(args[0]); is2D = false; break
          case 'scale3d': k(3); t = ID.slice(); t[0] = n(args[0]); t[5] = n(args[1]); t[10] = n(args[2]); is2D = false; break
          case 'rotate': case 'rotatez': k(1); { const a = rad(ang(args[0])); t = two(Math.cos(a), Math.sin(a), -Math.sin(a), Math.cos(a), 0, 0) } if (name === 'rotatez') is2D = false; break
          case 'rotatex': k(1); t = axisAngle(1, 0, 0, ang(args[0])); is2D = false; break
          case 'rotatey': k(1); t = axisAngle(0, 1, 0, ang(args[0])); is2D = false; break
          case 'rotate3d': k(4); t = axisAngle(n(args[0]), n(args[1]), n(args[2]), ang(args[3])); is2D = false; break
          case 'skew': k([1, 2]); t = two(1, Math.tan(rad(args[1] ? ang(args[1]) : 0)), Math.tan(rad(ang(args[0]))), 1, 0, 0); break
          case 'skewx': k(1); t = two(1, 0, Math.tan(rad(ang(args[0]))), 1, 0, 0); break
          case 'skewy': k(1); t = two(1, Math.tan(rad(ang(args[0]))), 0, 1, 0, 0); break
          case 'perspective': k(1); { const d = len(args[0]); t = ID.slice(); if (d !== 0) t[11] = -1 / d } is2D = false; break
          default: bad()
        }
        m = mul(m, t)
      }
      return [m, is2D]
    }
    const same = (a, b) => a === b || (Number.isNaN(a) && Number.isNaN(b))
    // Checks a DOMMatrixInit dictionary and fills in its gaps.
    const fixup = (o, only2D) => {
      o = dict(o, 'fromMatrix')
      for (const [al, idx] of Object.entries(ALIAS)) {
        const nm = NAMES[idx]
        if (o[al] !== undefined && o[nm] !== undefined && !same(+o[al], +o[nm])) throw new TypeError("Failed to execute 'fromMatrix': The '" + al + "' property should equal '" + nm + "'.")
      }
      const v = ID.slice()
      for (const [al, idx] of Object.entries(ALIAS)) { const x = o[NAMES[idx]] !== undefined ? o[NAMES[idx]] : o[al]; if (x !== undefined) v[idx] = +x }
      if (only2D) return [v, true]
      const third = [2, 3, 6, 7, 8, 9, 11, 14]
      let flat = true
      for (const k of [2, 3, 6, 7, 8, 9, 10, 11, 14, 15]) { if (o[NAMES[k]] !== undefined) { v[k] = +o[NAMES[k]]; if (third.includes(k) ? v[k] !== 0 : v[k] !== 1) flat = false } }
      if (o.is2D === true && !flat) throw new TypeError("Failed to execute 'fromMatrix': The is2D member is set to true but the input matrix is a 3D matrix.")
      return [v, o.is2D === undefined ? flat : !!o.is2D]
    }
    class DOMMatrixReadOnly {
      constructor(init) {
        let v = ID.slice(), is2D = true
        if (init === undefined) {} else if (typeof init === 'string') [v, is2D] = parseTransform(init)
        else if (init !== null && typeof init === 'object' && typeof init[Symbol.iterator] === 'function') {
          const a = [...init].map(num)
          if (a.length === 6) v = two(...a)
          else if (a.length === 16) { v = a; is2D = false }
          else throw new TypeError("Failed to construct 'DOMMatrix': The sequence must contain 6 elements for a 2D matrix or 16 elements for a 3D matrix.")
        } else [v, is2D] = parseTransform(String(init))
        def(this, '_m', v)
        def(this, '_2d', is2D)
      }
      static fromMatrix(...a) { const o = a[0]; if (o instanceof DOMMatrixReadOnly) return this._of(o._m.slice(), o._2d); const [v, d] = fixup(o); return this._of(v, d) }
      static fromFloat32Array(a) { if (!(a instanceof Float32Array)) throw new TypeError('Not a Float32Array'); return new this([...a]) }
      static fromFloat64Array(a) { if (!(a instanceof Float64Array)) throw new TypeError('Not a Float64Array'); return new this([...a]) }
      static _of(v, is2D) { const m = new this(); m._m = v; m._2d = is2D; return m }
      get is2D() { return this._2d }
      get isIdentity() { return this._m.every((x, k) => x === ID[k]) }
      _copy() { return DOMMatrix._of(this._m.slice(), this._2d) }
      translate(...a) { return this._copy().translateSelf(...a) }
      scale(...a) { return this._copy().scaleSelf(...a) }
      scaleNonUniform(...a) { return this._copy().scaleSelf(a[0] ?? 1, a[1] ?? 1, 1, 0, 0, 0) }
      scale3d(...a) { return this._copy().scale3dSelf(...a) }
      rotate(...a) { return this._copy().rotateSelf(...a) }
      rotateFromVector(...a) { return this._copy().rotateFromVectorSelf(...a) }
      rotateAxisAngle(...a) { return this._copy().rotateAxisAngleSelf(...a) }
      skewX(...a) { return this._copy().skewXSelf(...a) }
      skewY(...a) { return this._copy().skewYSelf(...a) }
      multiply(...a) { return this._copy().multiplySelf(...a) }
      flipX() { return this._copy().multiplySelf(DOMMatrix._of(two(-1, 0, 0, 1, 0, 0), true)) }
      flipY() { return this._copy().multiplySelf(DOMMatrix._of(two(1, 0, 0, -1, 0, 0), true)) }
      inverse() { return this._copy().invertSelf() }
      transformPoint(...a) { return DOMPoint.fromPoint(a[0]).matrixTransform(this) }
      toFloat32Array() { return new Float32Array(this._m) }
      toFloat64Array() { return new Float64Array(this._m) }
      toString() {
        if (!this._m.every(Number.isFinite)) throw new DOMException('Cannot serialize a matrix with non-finite values.', 'InvalidStateError')
        const v = this._m
        return this._2d ? 'matrix(' + [v[0], v[1], v[4], v[5], v[12], v[13]].join(', ') + ')' : 'matrix3d(' + v.join(', ') + ')'
      }
      toJSON() { const o = {}; for (const k of ['a', 'b', 'c', 'd', 'e', 'f', ...NAMES]) o[k] = this[k]; o.is2D = this.is2D; o.isIdentity = this.isIdentity; return o }
    }
    class DOMMatrix extends DOMMatrixReadOnly {
      multiplySelf(...a) { const o = DOMMatrixReadOnly.fromMatrix(a[0]); this._m = mul(this._m, o._m); if (!o._2d) this._2d = false; return this }
      preMultiplySelf(...a) { const o = DOMMatrixReadOnly.fromMatrix(a[0]); this._m = mul(o._m, this._m); if (!o._2d) this._2d = false; return this }
      translateSelf(...a) { const x = +(a[0] ?? 0), y = +(a[1] ?? 0), z = +(a[2] ?? 0); const t = ID.slice(); t[12] = x; t[13] = y; t[14] = z; this._m = mul(this._m, t); if (z !== 0) this._2d = false; return this }
      scaleSelf(...a) {
        const sx = +(a[0] ?? 1), sy = a[1] === undefined ? sx : +a[1], sz = +(a[2] ?? 1), ox = +(a[3] ?? 0), oy = +(a[4] ?? 0), oz = +(a[5] ?? 0)
        this.translateSelf(ox, oy, oz)
        const t = ID.slice(); t[0] = sx; t[5] = sy; t[10] = sz
        this._m = mul(this._m, t)
        this.translateSelf(-ox, -oy, -oz)
        if (sz !== 1 || oz !== 0) this._2d = false
        return this
      }
      scale3dSelf(...a) { const s = a[0] ?? 1; this.scaleSelf(s, s, s, a[1] ?? 0, a[2] ?? 0, a[3] ?? 0); if (+s !== 1) this._2d = false; return this }
      rotateSelf(rx = 0, ry, rz) {
        if (ry === undefined && rz === undefined) { rz = rx; rx = 0; ry = 0 }
        rx = +rx; ry = +(ry ?? 0); rz = +(rz ?? 0)
        if (rx !== 0 || ry !== 0) this._2d = false
        if (rz) this._m = mul(this._m, axisAngle(0, 0, 1, rz))
        if (ry) this._m = mul(this._m, axisAngle(0, 1, 0, ry))
        if (rx) this._m = mul(this._m, axisAngle(1, 0, 0, rx))
        return this
      }
      rotateFromVectorSelf(...a) { const x = +(a[0] ?? 0), y = +(a[1] ?? 0); const a = x === 0 && y === 0 ? 0 : Math.atan2(y, x) * 180 / Math.PI; if (a) this._m = mul(this._m, axisAngle(0, 0, 1, a)); return this }
      rotateAxisAngleSelf(...a) { const x = +(a[0] ?? 0), y = +(a[1] ?? 0), z = +(a[2] ?? 0), angle = +(a[3] ?? 0); this._m = mul(this._m, axisAngle(x, y, z, angle)); if (x !== 0 || y !== 0) this._2d = false; return this }
      skewXSelf(...a) { const s = a[0] ?? 0; this._m = mul(this._m, two(1, 0, Math.tan(rad(+s)), 1, 0, 0)); return this }
      skewYSelf(...a) { const s = a[0] ?? 0; this._m = mul(this._m, two(1, Math.tan(rad(+s)), 0, 1, 0, 0)); return this }
      invertSelf() {
        const m = this._m, inv = new Array(16)
        inv[0] = m[5] * m[10] * m[15] - m[5] * m[11] * m[14] - m[9] * m[6] * m[15] + m[9] * m[7] * m[14] + m[13] * m[6] * m[11] - m[13] * m[7] * m[10]
        inv[4] = -m[4] * m[10] * m[15] + m[4] * m[11] * m[14] + m[8] * m[6] * m[15] - m[8] * m[7] * m[14] - m[12] * m[6] * m[11] + m[12] * m[7] * m[10]
        inv[8] = m[4] * m[9] * m[15] - m[4] * m[11] * m[13] - m[8] * m[5] * m[15] + m[8] * m[7] * m[13] + m[12] * m[5] * m[11] - m[12] * m[7] * m[9]
        inv[12] = -m[4] * m[9] * m[14] + m[4] * m[10] * m[13] + m[8] * m[5] * m[14] - m[8] * m[6] * m[13] - m[12] * m[5] * m[10] + m[12] * m[6] * m[9]
        inv[1] = -m[1] * m[10] * m[15] + m[1] * m[11] * m[14] + m[9] * m[2] * m[15] - m[9] * m[3] * m[14] - m[13] * m[2] * m[11] + m[13] * m[3] * m[10]
        inv[5] = m[0] * m[10] * m[15] - m[0] * m[11] * m[14] - m[8] * m[2] * m[15] + m[8] * m[3] * m[14] + m[12] * m[2] * m[11] - m[12] * m[3] * m[10]
        inv[9] = -m[0] * m[9] * m[15] + m[0] * m[11] * m[13] + m[8] * m[1] * m[15] - m[8] * m[3] * m[13] - m[12] * m[1] * m[11] + m[12] * m[3] * m[9]
        inv[13] = m[0] * m[9] * m[14] - m[0] * m[10] * m[13] - m[8] * m[1] * m[14] + m[8] * m[2] * m[13] + m[12] * m[1] * m[10] - m[12] * m[2] * m[9]
        inv[2] = m[1] * m[6] * m[15] - m[1] * m[7] * m[14] - m[5] * m[2] * m[15] + m[5] * m[3] * m[14] + m[13] * m[2] * m[7] - m[13] * m[3] * m[6]
        inv[6] = -m[0] * m[6] * m[15] + m[0] * m[7] * m[14] + m[4] * m[2] * m[15] - m[4] * m[3] * m[14] - m[12] * m[2] * m[7] + m[12] * m[3] * m[6]
        inv[10] = m[0] * m[5] * m[15] - m[0] * m[7] * m[13] - m[4] * m[1] * m[15] + m[4] * m[3] * m[13] + m[12] * m[1] * m[7] - m[12] * m[3] * m[5]
        inv[14] = -m[0] * m[5] * m[14] + m[0] * m[6] * m[13] + m[4] * m[1] * m[14] - m[4] * m[2] * m[13] - m[12] * m[1] * m[6] + m[12] * m[2] * m[5]
        inv[3] = -m[1] * m[6] * m[11] + m[1] * m[7] * m[10] + m[5] * m[2] * m[11] - m[5] * m[3] * m[10] - m[9] * m[2] * m[7] + m[9] * m[3] * m[6]
        inv[7] = m[0] * m[6] * m[11] - m[0] * m[7] * m[10] - m[4] * m[2] * m[11] + m[4] * m[3] * m[10] + m[8] * m[2] * m[7] - m[8] * m[3] * m[6]
        inv[11] = -m[0] * m[5] * m[11] + m[0] * m[7] * m[9] + m[4] * m[1] * m[11] - m[4] * m[3] * m[9] - m[8] * m[1] * m[7] + m[8] * m[3] * m[5]
        inv[15] = m[0] * m[5] * m[10] - m[0] * m[6] * m[9] - m[4] * m[1] * m[10] + m[4] * m[2] * m[9] + m[8] * m[1] * m[6] - m[8] * m[2] * m[5]
        const det = m[0] * inv[0] + m[1] * inv[4] + m[2] * inv[8] + m[3] * inv[12]
        if (det === 0 || !Number.isFinite(det)) { this._m = new Array(16).fill(NaN); this._2d = false; return this }
        this._m = inv.map(x => x / det)
        return this
      }
      setMatrixValue(str) { const [v, d] = parseTransform(str); this._m = v; this._2d = d; return this }
    }
    for (const [k, idx] of [...Object.entries(ALIAS), ...NAMES.map((n, i) => [n, i])]) {
      Object.defineProperty(DOMMatrixReadOnly.prototype, k, { get() { return this._m[idx] }, enumerable: true, configurable: true })
      const third = [2, 3, 6, 7, 8, 9, 11, 14].includes(idx), diag = idx === 10 || idx === 15
      Object.defineProperty(DOMMatrix.prototype, k, {
        get() { return this._m[idx] },
        set(v) { v = +v; this._m[idx] = v; if ((third && v !== 0) || (diag && v !== 1)) this._2d = false },
        enumerable: true, configurable: true,
      })
    }
    const all = { DOMPointReadOnly, DOMPoint, DOMRectReadOnly, DOMRect, DOMQuad, DOMMatrixReadOnly, DOMMatrix }
    // Serializable: structuredClone copies the state, not the properties.
    const cloner = (C, f) => Object.defineProperty(C.prototype, '\0clone', { value: f, configurable: true })
    cloner(DOMPointReadOnly, function () { const { x, y, z, w } = this._p; return new (this instanceof DOMPoint ? DOMPoint : DOMPointReadOnly)(x, y, z, w) })
    cloner(DOMRectReadOnly, function () { const { x, y, width, height } = this._r; return new (this instanceof DOMRect ? DOMRect : DOMRectReadOnly)(x, y, width, height) })
    cloner(DOMQuad, function () { return new DOMQuad(...this._q.map(p => ({ x: p._p.x, y: p._p.y, z: p._p.z, w: p._p.w }))) })
    cloner(DOMMatrixReadOnly, function () { return (this instanceof DOMMatrix ? DOMMatrix : DOMMatrixReadOnly)._of(this._m.slice(), this._2d) })
    for (const [k, C] of Object.entries(all)) {
      Object.defineProperty(C.prototype, Symbol.toStringTag, { value: k, configurable: true })
      Object.defineProperty(g, k, { value: C, writable: true, configurable: true })
    }
    Object.defineProperty(g, 'WebKitCSSMatrix', { value: DOMMatrix, writable: true, configurable: true })
    // A DOMMatrix2DInit for canvases: [a, b, c, d, e, f], checked and filled in.
    Object.defineProperty(g, '__m2d', { value: o => { if (o instanceof DOMMatrixReadOnly) { const v = o._m; return [v[0], v[1], v[4], v[5], v[12], v[13]] } const [v] = fixup(o, true); return [v[0], v[1], v[4], v[5], v[12], v[13]] } })
  }

  // ---------------------------------------------------------------- fonts
  // FontFace and document.fonts: Canard reads TrueType, OpenType and WOFF files itself.
  {
    const weights = w => {
      const one = v => v === 'normal' ? 400 : v === 'bold' ? 700 : Math.min(1000, Math.max(1, parseFloat(v) || 400))
      const p = String(w == null ? 'normal' : w).trim().split(/\s+/)
      return [one(p[0]), one(p[1] || p[0])]
    }
    const bufferish = v => v instanceof ArrayBuffer || ArrayBuffer.isView(v)
    class FontFace {
      constructor(family, source, desc) {
        if (arguments.length < 2) throw new TypeError("Failed to construct 'FontFace': 2 arguments required.")
        desc = desc || {}
        this.family = String(family).replace(/^["']|["']$/g, '')
        this.style = desc.style || 'normal'
        this.weight = String(desc.weight || 'normal')
        this.stretch = desc.stretch || 'normal'
        this.unicodeRange = desc.unicodeRange || 'U+0-10FFFF'
        this.variant = desc.variant || 'normal'
        this.featureSettings = desc.featureSettings || 'normal'
        this.display = desc.display || 'auto'
        this.ascentOverride = this.descentOverride = this.lineGapOverride = 'normal'
        this.status = 'unloaded'
        let ok, no
        this.loaded = new Promise((a, b) => { ok = a; no = b })
        this.loaded.catch(() => {})
        Object.defineProperty(this, '_src', { value: source })
        Object.defineProperty(this, '_done', { value: [ok, no] })
        // Bytes load straight away; addresses when asked to (or when the set needs them).
        if (bufferish(source)) this._load()
        else if (typeof source !== 'string') { this.status = 'error'; no(new DOMException('The source is not a string or buffer.', 'SyntaxError')) }
      }
      _load() {
        if (this.status !== 'unloaded') return
        this.status = 'loading'
        const [lo, hi] = weights(this.weight)
        const ok = __fontload(this.family, this._src, lo, hi, /italic|oblique/.test(this.style))
        this.status = ok ? 'loaded' : 'error'
        if (ok) this._done[0](this)
        else this._done[1](new DOMException('A network error occurred.', 'NetworkError'))
        fonts._changed()
      }
      load() { this._load(); return this.loaded }
    }
    g.FontFace = FontFace
    class FontFaceSetLoadEvent extends Event {
      constructor(type, init) { super(type, init); this.fontfaces = (init && init.fontfaces) || [] }
    }
    g.FontFaceSetLoadEvent = FontFaceSetLoadEvent
    // The page's own @font-face rules load the first time anything asks.
    let sheetsLoaded = false
    const sheets = () => { if (!sheetsLoaded) { sheetsLoaded = true; __fontfaces() } }
    class FontFaceSet extends EventTarget {
      constructor() { super(); Object.defineProperty(this, '_faces', { value: new Set() }) }
      get size() { return this._faces.size }
      get status() { for (const f of this._faces) if (f.status === 'loading') return 'loading'; return 'loaded' }
      get ready() { sheets(); return Promise.resolve(this) }
      add(f) { if (!(f instanceof FontFace)) throw new TypeError("Failed to execute 'add' on 'FontFaceSet': parameter 1 is not of type 'FontFace'."); this._faces.add(f); return this }
      delete(f) { return this._faces.delete(f) }
      has(f) { return this._faces.has(f) }
      clear() { this._faces.clear() }
      forEach(cb, self) { for (const f of this._faces) cb.call(self, f, f, this) }
      values() { return this._faces.values() }
      keys() { return this._faces.values() }
      entries() { return this._faces.entries() }
      [Symbol.iterator]() { return this._faces.values() }
      _matching(font) {
        const m = /([^,]*?)\s*(\d+(?:\.\d+)?(?:px|pt|em|rem|%))(?:\/\S+)?\s+(.+)$/.exec(String(font).trim())
        if (!m) throw new DOMException('Could not resolve \'' + font + '\' as a font.', 'SyntaxError')
        const fams = m[3].split(',').map(f => f.trim().replace(/^["']|["']$/g, '').toLowerCase())
        return [...this._faces].filter(f => fams.includes(f.family.toLowerCase()))
      }
      load(font, text) {
        sheets()
        let faces
        try { faces = this._matching(font) } catch (e) { return Promise.reject(e) }
        for (const f of faces) f._load()
        return Promise.all(faces.map(f => f.loaded))
      }
      check(font, text) {
        sheets()
        return this._matching(font).every(f => f.status === 'loaded')
      }
      _changed() {}
    }
    g.FontFaceSet = FontFaceSet
    const fonts = new FontFaceSet()
    Object.defineProperty(document, 'fonts', { get: () => fonts, configurable: true })
  }

  // ---------------------------------------------------------------- canvas
  // A 2D context queues commands (the numbers in script/canvas_run.rs), and
  // Canard carries them out on the canvas's pixels when the page reads them
  // back or the page is drawn. Getters answer from the state kept here.
  const CV = { SAVE: 1, RESTORE: 2, RESET: 3, TRANSFORM: 10, SET_TRANSFORM: 11, SET: 20, DASH: 21, BEGIN: 30, MOVE: 31, LINE: 32, QUAD: 33, CUBIC: 34, ARC: 35, ELLIPSE: 36, ARC_TO: 37, RECT: 38, ROUND_RECT: 39, CLOSE: 40, SVG: 41, ADD_PATH: 42, FILL: 50, STROKE: 51, CLIP: 52, FILL_RECT: 53, STROKE_RECT: 54, CLEAR_RECT: 55, FILL_TEXT: 60, STROKE_TEXT: 61, DRAW_IMAGE: 70, GET: 80, PUT: 81, URL: 82, HIT: 83 }
  const MAX_QUEUE = 100000
  const domErr = (name, msg) => new DOMException(msg || name, name)
  const fin = (...a) => a.every(Number.isFinite)
  const needArgs = (n, args, what) => { if (args.length < n) throw new TypeError("Failed to execute '" + what + "': " + n + ' arguments required, but only ' + args.length + ' present.') }
  class CanvasGradient {
    constructor(k, a) { this._k = k; this._a = a; this._s = [] }
    addColorStop(o, c) {
      needArgs(2, arguments, 'addColorStop')
      o = +o
      if (!Number.isFinite(o)) throw new TypeError('The provided double value is non-finite.')
      if (o < 0 || o > 1) throw domErr('IndexSizeError', 'The provided value (' + o + ') is outside the range (0.0, 1.0).')
      if (__cvcolor(String(c)) === null) throw domErr('SyntaxError', "The value provided ('" + c + "') could not be parsed as a color.")
      this._s.push([o, String(c)])
    }
  }
  class CanvasPattern {
    constructor(img, rep) { this._k = 'pattern'; this._i = img; this._r = rep; this._m = null }
    setTransform(m) { this._m = __m2d(m) }
  }
  // Path commands, shared by contexts and Path2D.
  const pathMethods = {
    moveTo(x, y) { this._p(CV.MOVE, +x, +y) },
    lineTo(x, y) { this._p(CV.LINE, +x, +y) },
    quadraticCurveTo(cx, cy, x, y) { this._p(CV.QUAD, +cx, +cy, +x, +y) },
    bezierCurveTo(a, b, c, d, e, f) { this._p(CV.CUBIC, +a, +b, +c, +d, +e, +f) },
    arc(x, y, r, a0, a1, ccw) {
      needArgs(5, arguments, 'arc')
      if (fin(+x, +y, +r, +a0, +a1) && r < 0) throw domErr('IndexSizeError', 'The radius provided (' + r + ') is negative.')
      this._p(CV.ARC, +x, +y, +r, +a0, +a1, ccw ? 1 : 0)
    },
    ellipse(x, y, rx, ry, rot, a0, a1, ccw) {
      needArgs(7, arguments, 'ellipse')
      if (fin(+x, +y, +rx, +ry, +rot, +a0, +a1) && (rx < 0 || ry < 0)) throw domErr('IndexSizeError', 'The radius provided is negative.')
      this._p(CV.ELLIPSE, +x, +y, +rx, +ry, +rot, +a0, +a1, ccw ? 1 : 0)
    },
    arcTo(x1, y1, x2, y2, r) {
      needArgs(5, arguments, 'arcTo')
      if (fin(+x1, +y1, +x2, +y2, +r) && r < 0) throw domErr('IndexSizeError', 'The radius provided (' + r + ') is negative.')
      this._p(CV.ARC_TO, +x1, +y1, +x2, +y2, +r)
    },
    rect(x, y, w, h) { this._p(CV.RECT, +x, +y, +w, +h) },
    roundRect(x, y, w, h, radii) {
      if (radii === undefined) radii = 0
      const list = (typeof radii === 'object' && radii !== null && typeof radii[Symbol.iterator] === 'function') ? Array.from(radii) : [radii]
      if (list.length < 1 || list.length > 4) throw new RangeError(list.length + ' radii provided. Between one and four radii are necessary.')
      const flat = []
      for (const r of list) {
        const [rx, ry] = typeof r === 'object' && r !== null ? [+(r.x || 0), +(r.y || 0)] : [+r, +r]
        if (!fin(rx, ry)) return
        if (rx < 0 || ry < 0) throw new RangeError('Radius value ' + r + ' is negative.')
        flat.push(rx, ry)
      }
      this._p(CV.ROUND_RECT, +x, +y, +w, +h, flat)
    },
    closePath() { this._p(CV.CLOSE) },
  }
  class Path2D {
    constructor(src) {
      this._c = []
      if (src instanceof Path2D) this._c = src._c.slice()
      else if (src !== undefined) this._c.push(CV.SVG, String(src))
    }
    _p(...a) { for (const v of a) this._c.push(v) }
    addPath(p, m) {
      if (!(p instanceof Path2D)) throw new TypeError("Failed to execute 'addPath': parameter 1 is not of type 'Path2D'.")
      const [a, b, c, d, e, f] = __m2d(m)
      this._c.push(CV.ADD_PATH, p._c.slice(), a, b, c, d, e, f)
    }
  }
  Object.assign(Path2D.prototype, pathMethods)
  class ImageData {
    constructor(a, b, c, opts) {
      if (a instanceof Uint8ClampedArray) {
        const n = a.length
        if (n === 0 || n % 4) throw domErr('InvalidStateError', 'The input data length is not a multiple of 4.')
        b = b >>> 0
        if (!b) throw domErr('IndexSizeError', 'The source width is zero or not a number.')
        if ((n / 4) % b) throw domErr('IndexSizeError', 'The input data length is not a multiple of (4 * width).')
        const h = n / 4 / b
        if (c !== undefined && c >>> 0 !== h) throw domErr('IndexSizeError', 'The input data length is not equal to (4 * width * height).')
        Object.defineProperties(this, { width: { value: b, enumerable: true }, height: { value: h, enumerable: true }, data: { value: a, enumerable: true } })
      } else {
        needArgs(2, arguments, 'ImageData')
        const w = Math.trunc(+a), h = Math.trunc(+b)
        if (!w || !h || !Number.isFinite(w) || !Number.isFinite(h)) throw domErr('IndexSizeError', 'The source width or height is zero.')
        const [aw, ah] = [Math.abs(w), Math.abs(h)]
        if (aw * ah > 1 << 28) throw new RangeError('Out of memory at ImageData creation')
        Object.defineProperties(this, { width: { value: aw, enumerable: true }, height: { value: ah, enumerable: true }, data: { value: new Uint8ClampedArray(aw * ah * 4), enumerable: true } })
      }
      Object.defineProperty(this, 'colorSpace', { value: (opts && opts.colorSpace) || 'srgb', enumerable: true })
    }
  }
  class TextMetrics {}
  // Each style property: (index for the queue, default, how to check a new value; undefined means ignore it).
  const ops = ['source-over', 'source-in', 'source-out', 'source-atop', 'destination-over', 'destination-in', 'destination-out', 'destination-atop', 'lighter', 'copy', 'xor', 'multiply', 'screen', 'overlay', 'darken', 'lighten', 'color-dodge', 'color-burn', 'hard-light', 'soft-light', 'difference', 'exclusion', 'hue', 'saturation', 'color', 'luminosity']
  const oneOf = list => v => (v = String(v), list.includes(v) ? v : undefined)
  const positive = v => (v = +v, Number.isFinite(v) && v > 0 ? v : undefined)
  const finite = v => (v = +v, Number.isFinite(v) ? v : undefined)
  const style = (v, ctx) => {
    if (v instanceof CanvasGradient || v instanceof CanvasPattern) return v
    const c = __cvcolor(String(v), ctx && ctx.canvas)
    return c === null ? undefined : c
  }
  const props = {
    fillStyle: [0, '#000000', style], strokeStyle: [1, '#000000', style],
    lineWidth: [2, 1, positive], lineCap: [3, 'butt', oneOf(['butt', 'round', 'square'])], lineJoin: [4, 'miter', oneOf(['miter', 'round', 'bevel'])],
    miterLimit: [5, 10, positive], globalAlpha: [6, 1, v => (v = +v, Number.isFinite(v) && v >= 0 && v <= 1 ? v : undefined)],
    globalCompositeOperation: [7, 'source-over', oneOf(ops)],
    font: [8, '10px sans-serif', v => (v = String(v), __cvfont(v) ? v : undefined)],
    textAlign: [9, 'start', oneOf(['start', 'end', 'left', 'right', 'center'])],
    textBaseline: [10, 'alphabetic', oneOf(['top', 'hanging', 'middle', 'alphabetic', 'ideographic', 'bottom'])],
    shadowBlur: [11, 0, v => (v = +v, Number.isFinite(v) && v >= 0 ? v : undefined)],
    shadowColor: [12, 'rgba(0, 0, 0, 0)', (v, ctx) => { const c = __cvcolor(String(v), ctx && ctx.canvas); return c === null ? undefined : c }],
    shadowOffsetX: [13, 0, finite], shadowOffsetY: [14, 0, finite],
    imageSmoothingEnabled: [15, true, v => !!v], lineDashOffset: [16, 0, finite],
    direction: [17, 'inherit', oneOf(['ltr', 'rtl', 'inherit'])],
  }
  // Accepted and kept, but nothing draws differently for them yet.
  const quiet = { imageSmoothingQuality: ['low', oneOf(['low', 'medium', 'high'])], filter: ['none', v => String(v)], letterSpacing: ['0px', v => String(v)], wordSpacing: ['0px', v => String(v)], fontKerning: ['auto', oneOf(['auto', 'normal', 'none'])], fontStretch: ['normal', v => String(v)], fontVariantCaps: ['normal', v => String(v)], textRendering: ['auto', v => String(v)] }
  const fresh = () => {
    const s = { m: [1, 0, 0, 1, 0, 0], dash: [] }
    for (const k in props) s[k] = props[k][1]
    for (const k in quiet) s[k] = quiet[k][0]
    return s
  }
  // The pixels of an image source, checked as drawImage and createPattern check them: null when it isn't ready.
  const usable = (img, what) => {
    if (img && img.tagName === 'CANVAS') {
      if (!img.width || !img.height) throw domErr('InvalidStateError', "Failed to execute '" + what + "': The image argument is a canvas element with a width or height of 0.")
      if (img.__ctx) img.__ctx._flush()
      return true
    }
    if (img instanceof ImageData || (img && img._bitmap)) return true
    if (img && (img.tagName === 'IMG' || img.tagName === 'image')) return !!(img.getAttribute('src') || img.getAttribute('href'))
    if (img && img.tagName === 'VIDEO') return false
    throw new TypeError("Failed to execute '" + what + "': The provided value is not of type '(CSSImageValue or HTMLCanvasElement or HTMLImageElement or HTMLVideoElement or ImageBitmap or OffscreenCanvas or SVGImageElement or VideoFrame)'.")
  }
  class CanvasRenderingContext2D {
    constructor(canvas) { this.canvas = canvas; this._q = []; this._s = fresh(); this._stack = [] }
    _p(...a) { const q = this._q; for (const v of a) q.push(v); if (q.length > MAX_QUEUE) this._flush() }
    _flush() { if (this._q.length) { const q = this._q; this._q = []; __cv(this.canvas, q) } }
    _ask(...a) { const q = this._q; this._q = []; for (const v of a) q.push(v); return __cv(this.canvas, q) }
    _reset() { this._q = [CV.RESET]; this._s = fresh(); this._stack = [] }
    getContextAttributes() { return { alpha: true, desynchronized: false, colorSpace: 'srgb', willReadFrequently: false } }
    isContextLost() { return false }
    // state
    save() { this._stack.push(Object.assign({}, this._s, { m: this._s.m.slice(), dash: this._s.dash.slice() })); this._p(CV.SAVE) }
    restore() { if (this._stack.length) { this._s = this._stack.pop(); this._p(CV.RESTORE) } }
    reset() { this._reset() }
    // transforms
    transform(a, b, c, d, e, f) {
      needArgs(6, arguments, 'transform')
      a = +a; b = +b; c = +c; d = +d; e = +e; f = +f
      if (!fin(a, b, c, d, e, f)) return
      const m = this._s.m
      this._s.m = [m[0] * a + m[2] * b, m[1] * a + m[3] * b, m[0] * c + m[2] * d, m[1] * c + m[3] * d, m[0] * e + m[2] * f + m[4], m[1] * e + m[3] * f + m[5]]
      this._p(CV.TRANSFORM, a, b, c, d, e, f)
    }
    setTransform(a, b, c, d, e, f) {
      if (arguments.length <= 1) [a, b, c, d, e, f] = __m2d(a)
      a = +a; b = +b; c = +c; d = +d; e = +e; f = +f
      if (!fin(a, b, c, d, e, f)) return
      this._s.m = [a, b, c, d, e, f]
      this._p(CV.SET_TRANSFORM, a, b, c, d, e, f)
    }
    resetTransform() { this.setTransform(1, 0, 0, 1, 0, 0) }
    getTransform() { const [a, b, c, d, e, f] = this._s.m; return g.DOMMatrix ? new g.DOMMatrix([a, b, c, d, e, f]) : { a, b, c, d, e, f, is2D: true, isIdentity: a === 1 && b === 0 && c === 0 && d === 1 && e === 0 && f === 0 } }
    translate(x, y) { needArgs(2, arguments, 'translate'); this.transform(1, 0, 0, 1, x, y) }
    scale(x, y) { needArgs(2, arguments, 'scale'); this.transform(x, 0, 0, y, 0, 0) }
    rotate(r) { needArgs(1, arguments, 'rotate'); r = +r; if (Number.isFinite(r)) this.transform(Math.cos(r), Math.sin(r), -Math.sin(r), Math.cos(r), 0, 0) }
    // paths
    beginPath() { this._p(CV.BEGIN) }
    _rule(r) { return r === 'evenodd' ? 1 : 0 }
    _pathArgs(a) { return a[0] instanceof Path2D ? [a[0]._c.slice(), a[1]] : [null, a[0]] }
    fill(...a) { const [p, r] = this._pathArgs(a); this._p(CV.FILL, this._rule(r), p) }
    stroke(p) { this._p(CV.STROKE, p instanceof Path2D ? p._c.slice() : null) }
    clip(...a) { const [p, r] = this._pathArgs(a); this._p(CV.CLIP, this._rule(r), p) }
    isPointInPath(...a) {
      const p = a[0] instanceof Path2D ? a.shift()._c.slice() : null
      needArgs(2, a, 'isPointInPath')
      return this._ask(CV.HIT, 0, +a[0], +a[1], this._rule(a[2]), p)
    }
    isPointInStroke(...a) {
      const p = a[0] instanceof Path2D ? a.shift()._c.slice() : null
      needArgs(2, a, 'isPointInStroke')
      return this._ask(CV.HIT, 1, +a[0], +a[1], 0, p)
    }
    // rectangles
    fillRect(x, y, w, h) { needArgs(4, arguments, 'fillRect'); this._p(CV.FILL_RECT, +x, +y, +w, +h) }
    strokeRect(x, y, w, h) { needArgs(4, arguments, 'strokeRect'); this._p(CV.STROKE_RECT, +x, +y, +w, +h) }
    clearRect(x, y, w, h) {
      needArgs(4, arguments, 'clearRect')
      // Clearing the whole canvas with no transform or clip forgets what was queued.
      const m = this._s.m
      if (m[0] === 1 && m[1] === 0 && m[2] === 0 && m[3] === 1 && m[4] === 0 && m[5] === 0 && x <= 0 && y <= 0 && x + w >= this.canvas.width && y + h >= this.canvas.height && !this._stack.length && this._q.indexOf(CV.CLIP) < 0 && this._q.indexOf(CV.SAVE) < 0 && this._q.indexOf(CV.RESET) < 0 && this._q.indexOf(CV.SET) < 0) this._q = []
      this._p(CV.CLEAR_RECT, +x, +y, +w, +h)
    }
    // text
    fillText(t, x, y, mw) { needArgs(3, arguments, 'fillText'); this._p(CV.FILL_TEXT, String(t), +x, +y, mw === undefined ? null : +mw) }
    strokeText(t, x, y, mw) { needArgs(3, arguments, 'strokeText'); this._p(CV.STROKE_TEXT, String(t), +x, +y, mw === undefined ? null : +mw) }
    measureText(t) {
      needArgs(1, arguments, 'measureText')
      const [w, asc, desc] = __measure(String(t).replace(/[\t\n\f\r]/g, ' '), this._s.font)
      const m = new TextMetrics()
      const align = this._s.textAlign, rtl = this._s.direction === 'rtl'
      const left = align === 'center' ? w / 2 : (align === 'right' || (align === 'end' && !rtl) || (align === 'start' && rtl)) ? w : 0
      const bl = this._s.textBaseline
      const base = bl === 'top' ? asc : bl === 'hanging' ? asc * 0.8 : bl === 'middle' ? (asc - desc) / 2 : (bl === 'bottom' || bl === 'ideographic') ? -desc : 0
      Object.assign(m, {
        width: w, actualBoundingBoxLeft: left, actualBoundingBoxRight: w - left,
        actualBoundingBoxAscent: asc - base, actualBoundingBoxDescent: desc + base,
        fontBoundingBoxAscent: asc - base, fontBoundingBoxDescent: desc + base,
        emHeightAscent: asc - base, emHeightDescent: desc + base,
        hangingBaseline: asc * 0.8 - base, alphabeticBaseline: -base, ideographicBaseline: -desc - base,
      })
      return m
    }
    // images
    drawImage(img, ...a) {
      if (![2, 4, 8].includes(a.length)) throw new TypeError("Failed to execute 'drawImage': Valid arities are: [3, 5, 9], but " + (a.length + 1) + ' arguments provided.')
      if (!usable(img, 'drawImage')) return
      const n = a.map(v => +v)
      while (n.length < 8) n.push(0)
      this._p(CV.DRAW_IMAGE, img, a.length, ...n)
    }
    createPattern(img, rep) {
      needArgs(2, arguments, 'createPattern')
      rep = rep === null || rep === '' ? 'repeat' : String(rep)
      if (!['repeat', 'repeat-x', 'repeat-y', 'no-repeat'].includes(rep)) throw domErr('SyntaxError', "Failed to execute 'createPattern': The provided type ('" + rep + "') is not one of 'repeat', 'no-repeat', 'repeat-x', or 'repeat-y'.")
      if (!usable(img, 'createPattern')) return null
      // A canvas pattern keeps the canvas as it is now.
      if (img && img.tagName === 'CANVAS') { const copy = new ImageData(img.width, img.height); const d = img.getContext('2d').getImageData(0, 0, img.width, img.height); copy.data.set(d.data); img = copy }
      return new CanvasPattern(img, rep)
    }
    // gradients
    createLinearGradient(x0, y0, x1, y1) {
      needArgs(4, arguments, 'createLinearGradient')
      const a = [+x0, +y0, +x1, +y1]
      if (!fin(...a)) throw new TypeError("Failed to execute 'createLinearGradient': The provided double value is non-finite.")
      return new CanvasGradient('linear', a)
    }
    createRadialGradient(x0, y0, r0, x1, y1, r1) {
      needArgs(6, arguments, 'createRadialGradient')
      const a = [+x0, +y0, +r0, +x1, +y1, +r1]
      if (!fin(...a)) throw new TypeError("Failed to execute 'createRadialGradient': The provided double value is non-finite.")
      if (a[2] < 0 || a[5] < 0) throw domErr('IndexSizeError', 'The radius provided is negative.')
      return new CanvasGradient('radial', a)
    }
    createConicGradient(angle, x, y) {
      needArgs(3, arguments, 'createConicGradient')
      const a = [+angle, +x, +y]
      if (!fin(...a)) throw new TypeError("Failed to execute 'createConicGradient': The provided double value is non-finite.")
      return new CanvasGradient('conic', a)
    }
    // pixels
    createImageData(w, h) {
      if (w instanceof ImageData) return new ImageData(w.width, w.height)
      needArgs(2, arguments, 'createImageData')
      return new ImageData(w, h)
    }
    getImageData(x, y, w, h) {
      needArgs(4, arguments, 'getImageData')
      x = Math.trunc(+x); y = Math.trunc(+y); w = Math.trunc(+w); h = Math.trunc(+h)
      if (!fin(x, y, w, h)) throw new TypeError("Failed to execute 'getImageData': The provided double value is non-finite.")
      if (!w || !h) throw domErr('IndexSizeError', "Failed to execute 'getImageData': The source " + (w ? 'height' : 'width') + ' is 0.')
      if (w < 0) { x += w; w = -w }
      if (h < 0) { y += h; h = -h }
      if (w * h > 1 << 28) throw new RangeError('Out of memory at ImageData creation')
      return new ImageData(this._ask(CV.GET, x, y, w, h), w)
    }
    putImageData(d, dx, dy, x, y, w, h) {
      if (!(d instanceof ImageData)) throw new TypeError("Failed to execute 'putImageData': parameter 1 is not of type 'ImageData'.")
      needArgs(3, arguments, 'putImageData')
      if (arguments.length === 3) { x = 0; y = 0; w = d.width; h = d.height }
      const n = [dx, dy, x, y, w, h].map(v => Math.trunc(+v))
      if (!fin(...n)) throw new TypeError("Failed to execute 'putImageData': The provided double value is non-finite.")
      this._p(CV.PUT, d.data, d.width, d.height, ...n)
    }
    setLineDash(d) {
      const list = Array.from(d || [], v => +v)
      if (list.some(v => !Number.isFinite(v) || v < 0)) return
      if (list.length % 2) list.push(...list)
      this._s.dash = list
      this._p(CV.DASH, list.slice())
    }
    getLineDash() { return this._s.dash.slice() }
    drawFocusIfNeeded() {}
    scrollPathIntoView() {}
  }
  Object.assign(CanvasRenderingContext2D.prototype, pathMethods)
  for (const k in props) {
    const [idx, , check] = props[k]
    Object.defineProperty(CanvasRenderingContext2D.prototype, k, {
      get() { return this._s[k] },
      set(v) { v = check(v, this); if (v === undefined) return; this._s[k] = v; this._p(CV.SET, idx, v) },
      configurable: true, enumerable: true,
    })
  }
  for (const k in quiet) {
    const check = quiet[k][1]
    Object.defineProperty(CanvasRenderingContext2D.prototype, k, { get() { return this._s[k] }, set(v) { v = check(v); if (v !== undefined) this._s[k] = v }, configurable: true, enumerable: true })
  }
  g.CanvasRenderingContext2D = CanvasRenderingContext2D
  g.CanvasGradient = CanvasGradient
  g.CanvasPattern = CanvasPattern
  g.Path2D = Path2D
  g.ImageData = ImageData
  g.TextMetrics = TextMetrics
  class ImageBitmap {
    constructor(src, w, h) { this._bitmap = true; this._src = src; this.width = w; this.height = h }
    close() { this._src = null; this.width = 0; this.height = 0 }
  }
  g.ImageBitmap = ImageBitmap
  g.createImageBitmap = function (src) {
    return new Promise((resolve, reject) => {
      try {
        if (src instanceof ImageData) return resolve(Object.assign(new ImageBitmap(null, src.width, src.height), { data: src.data }))
        if (src && src.tagName === 'CANVAS') {
          const d = src.getContext('2d').getImageData(0, 0, src.width, src.height)
          return resolve(Object.assign(new ImageBitmap(null, d.width, d.height), { data: d.data }))
        }
        if (src instanceof ImageBitmap) return resolve(Object.assign(new ImageBitmap(src._src, src.width, src.height), { data: src.data }))
        if (src && src.tagName === 'IMG') return resolve(new ImageBitmap(src, src.naturalWidth || src.width, src.naturalHeight || src.height))
        if (src instanceof g.Blob) {
          const p = __picture(src._u8(), src.type)
          if (!p) return reject(new DOMException('The source image could not be decoded.', 'InvalidStateError'))
          return resolve(Object.assign(new ImageBitmap(null, p[0], p[1]), { data: p[2] }))
        }
        reject(new TypeError('The provided value is not of an image type.'))
      } catch (e) { reject(e) }
    })
  }
  {
    const EP = Object.getPrototypeOf(document.createElement('canvas'))
    EP.getContext = function (type) {
      if (this.tagName !== 'CANVAS') return null
      if (String(type) !== '2d') return null
      return this.__ctx || (this.__ctx = new CanvasRenderingContext2D(this))
    }
    EP.toDataURL = function () {
      if (!this.width || !this.height) return 'data:,'
      const ctx = this.__ctx || this.getContext('2d')
      return ctx._ask(CV.URL, 0)
    }
    EP.toBlob = function (cb, type) {
      if (typeof cb !== 'function') throw new TypeError("Failed to execute 'toBlob': The callback provided as parameter 1 is not a function.")
      const url = this.toDataURL(type)
      setTimeout(() => {
        if (url === 'data:,') return cb(null)
        const bin = atob(url.slice(url.indexOf(',') + 1))
        const u = new Uint8Array(bin.length)
        for (let i = 0; i < bin.length; i++) u[i] = bin.charCodeAt(i)
        cb(new g.Blob([u], { type: 'image/png' }))
      }, 0)
    }
    EP.transferControlToOffscreen = function () { throw domErr('NotSupportedError', 'OffscreenCanvas is not supported yet.') }
    EP.captureStream = function () { throw domErr('NotSupportedError', 'Canvas capture is not supported yet.') }
  }
  // ---------------------------------------------------------------- images
  // An <img>'s picture is fetched and decoded when the page needs to know about
  // it: a load or error listener, naturalWidth, complete, decode() or a canvas.
  // Otherwise the app loads pictures on its own, to show them.
  {
    const IP = Object.getPrototypeOf(document.createElement('img'))
    const find = (o, k) => { for (; o; o = Object.getPrototypeOf(o)) { const d = Object.getOwnPropertyDescriptor(o, k); if (d) return d } }
    const srcD = find(IP, 'src'), setAttr = IP.setAttribute, ael = IP.addEventListener
    const info = el => el.__pic || (el.__pic = { url: undefined, size: null, pending: false })
    // The picture's size, fetching it if its address changed ([w, h], or null if it can't be shown).
    const fetchPic = el => {
      const s = info(el), url = el.getAttribute('src')
      if (s.url !== url) { s.url = url; s.size = url ? __img(el) : null }
      return s.size
    }
    const wanted = el => el.__wantload || typeof el.onload === 'function' || typeof el.onerror === 'function' || el.hasAttribute('onload') || el.hasAttribute('onerror')
    const schedule = el => {
      const s = info(el)
      if (s.pending) return
      s.pending = true
      if (wanted(el)) { const u = el.getAttribute('src'); if (u) __prefetch(u) }
      setTimeout(() => {
        s.pending = false
        if (el.getAttribute('src') === null || !wanted(el)) return
        el.dispatchEvent(new Event(fetchPic(el) ? 'load' : 'error'))
      }, 0)
    }
    Object.defineProperty(IP, 'src', { get() { return srcD.get.call(this) }, set(v) { srcD.set.call(this, v); if (this.tagName === 'IMG') schedule(this) }, configurable: true, enumerable: true })
    IP.setAttribute = function (k, v) { const r = setAttr.call(this, k, v); if (this.tagName === 'IMG' && String(k).toLowerCase() === 'src') schedule(this); return r }
    IP.addEventListener = function (t, ...rest) { if (this.tagName === 'IMG' && (t === 'load' || t === 'error')) this.__wantload = true; return ael.call(this, t, ...rest) }
    const sized = k => function () { if (this.tagName !== 'IMG') return 0; const s = fetchPic(this); return s ? s[k] : 0 }
    Object.defineProperty(IP, 'naturalWidth', { get: sized(0), configurable: true, enumerable: true })
    Object.defineProperty(IP, 'naturalHeight', { get: sized(1), configurable: true, enumerable: true })
    Object.defineProperty(IP, 'complete', { get() { if (this.tagName !== 'IMG') return true; if (!this.getAttribute('src')) return true; fetchPic(this); return true }, configurable: true, enumerable: true })
    IP.decode = function () {
      return new Promise((resolve, reject) => setTimeout(() => (this.getAttribute('src') && fetchPic(this) ? resolve() : reject(new DOMException('The source image cannot be decoded.', 'EncodingError'))), 0))
    }
    // Pictures in the page's markup with handlers: they load (and say so) once the page is parsed.
    document.addEventListener('DOMContentLoaded', () => {
      const imgs = Array.from(document.getElementsByTagName('img')).filter(img => img.getAttribute('src') !== null && wanted(img))
      __prefetch(...imgs.map(img => img.getAttribute('src')))
      for (const img of imgs) schedule(img)
    })
    g.Image = function Image(w, h) {
      const img = document.createElement('img')
      if (w !== undefined) img.setAttribute('width', String(w))
      if (h !== undefined) img.setAttribute('height', String(h))
      return img
    }
    g.Image.prototype = IP
  }

  // ------------------------------------------------- attribute nodes
  // Each element keeps one Attr per attribute, so the same one comes back;
  // an Attr whose attribute is gone has no owner and keeps its last value.
  const attrCache = new WeakMap()
  const attrKey = (ns, local) => (ns || '') + '\u0000' + local
  class Attr {
    constructor(name, value, owner, ns = null, prefix = null, local = name) { this._name = name; this._value = value; this._owner = owner || null; this._ns = ns; this._prefix = prefix; this._local = local }
    get ownerElement() {
      const o = this._owner
      if (!o) return null
      const m = attrCache.get(o)
      if (m && m.get(attrKey(this._ns, this._local)) === this && o.hasAttributeNS(this._ns, this._local)) return o
      this._owner = null
      return null
    }
    get name() { return this._name }
    get nodeName() { return this._name }
    get localName() { return this._local }
    get namespaceURI() { return this._ns }
    get prefix() { return this._prefix }
    get specified() { return true }
    get nodeType() { return 2 }
    get ownerDocument() { return this._owner ? this._owner.ownerDocument : document }
    get value() { const o = this.ownerElement; if (o) this._value = o.getAttributeNS(this._ns, this._local); return this._value }
    set value(v) { this._value = String(v); const o = this.ownerElement; if (o) o.setAttributeNS(this._ns, this._name, this._value) }
    get nodeValue() { return this.value }
    set nodeValue(v) { this.value = v === null ? '' : v }
    get textContent() { return this.value }
    set textContent(v) { this.value = v === null ? '' : v }
    cloneNode() { return new Attr(this._name, this.value, null, this._ns, this._prefix, this._local) }
    isEqualNode(o) { return !!o && o.nodeType === 2 && o.namespaceURI === this._ns && o.localName === this._local && o.value === this.value }
  }
  const attrFor = (el, a) => {
    let m = attrCache.get(el)
    if (!m) attrCache.set(el, (m = new Map()))
    const k = attrKey(a.namespaceURI, a.localName)
    let at = m.get(k)
    if (!at || at._name !== a.name || at._owner !== el) m.set(k, (at = new Attr(a.name, a.value, el, a.namespaceURI, a.prefix, a.localName)))
    else at._value = a.value
    return at
  }
  class NamedNodeMap {
    item(i) { return this[i] || null }
    getNamedItem(n) { n = String(n); if (this._lower) n = n.toLowerCase(); for (let i = 0; i < this.length; i++) if (this[i].name === n) return this[i]; return null }
    getNamedItemNS(ns, n) { ns = ns == null || ns === '' ? null : String(ns); n = String(n); for (let i = 0; i < this.length; i++) if (this[i].namespaceURI === ns && this[i].localName === n) return this[i]; return null }
    setNamedItem(a) { return this._el.setAttributeNode(a) }
    setNamedItemNS(a) { return this._el.setAttributeNodeNS(a) }
    removeNamedItem(n) { const a = this.getNamedItem(n); if (!a) throw new DOMException('no such attribute', 'NotFoundError'); return this._el.removeAttributeNode(a) }
    removeNamedItemNS(ns, n) { const a = this.getNamedItemNS(ns, n); if (!a) throw new DOMException('no such attribute', 'NotFoundError'); return this._el.removeAttributeNode(a) }
    [Symbol.iterator]() { return Array.prototype.values.call(this) }
  }
  g.Attr = Attr
  g.NamedNodeMap = NamedNodeMap
  {
    const EP = Element.prototype
    const lowers = el => el.namespaceURI === 'http://www.w3.org/1999/xhtml' && (!el.ownerDocument || el.ownerDocument.contentType === 'text/html')
    const pairs = Object.getOwnPropertyDescriptor(EP, 'attributes').get
    // A live map, the same object every time: its length, items and names
    // are accessors that read the attributes again whenever the document
    // changed since (so a loop removing `attributes[0]` until none are left ends).
    const maps = new WeakMap()
    const gen = () => g.__generation()
    const liveMap = el => {
      const m = Object.create(NamedNodeMap.prototype)
      let at = -1, list = [], defined = 0, names = []
      const sync = () => {
        const now = gen()
        if (now === at) return
        at = now
        list = pairs.call(el).map(a => attrFor(el, a))
        for (let i = list.length; i < defined; i++) delete m[i]
        for (let i = defined; i < list.length; i++) Object.defineProperty(m, i, { get() { sync(); return list[i] }, enumerable: true, configurable: true })
        defined = list.length
        for (const n of names) delete m[n]
        names = []
        for (const a of list) {
          if (a.name in m || a.name in NamedNodeMap.prototype) continue
          const n = a.name
          Object.defineProperty(m, n, { get() { sync(); return list.find(x => x.name === n) }, enumerable: false, configurable: true })
          names.push(n)
        }
      }
      Object.defineProperty(m, 'length', { get() { sync(); return list.length } })
      Object.defineProperty(m, '_el', { value: el })
      Object.defineProperty(m, '_lower', { get() { return lowers(el) } })
      sync()
      return [m, sync]
    }
    Object.defineProperty(EP, 'attributes', {
      configurable: true, enumerable: true,
      get() {
        // Read again here too: an index added since has no accessor yet.
        let m = maps.get(this)
        if (!m) maps.set(this, (m = liveMap(this)))
        else m[1]()
        return m[0]
      },
    })
    // Removing an attribute leaves its Attr with the value it had.
    const keep = el => { const m = attrCache.get(el); if (m) for (const at of m.values()) if (at._owner === el) void at.value }
    for (const k of ['removeAttribute', 'removeAttributeNS', 'toggleAttribute']) {
      const f = EP[k]
      EP[k] = function (...a) { keep(this); return f.apply(this, a) }
    }
    EP.getAttributeNode = function (n) { return this.attributes.getNamedItem(n) }
    EP.getAttributeNodeNS = function (ns, n) { return this.attributes.getNamedItemNS(ns, n) }
    EP.setAttributeNode = function (a) {
      if (!(a instanceof Attr)) throw new TypeError('not an Attr')
      const owner = a.ownerElement
      if (owner && owner !== this) throw new DOMException('the attribute is in use', 'InUseAttributeError')
      const old = this.getAttributeNodeNS(a.namespaceURI, a.localName)
      if (old === a) return a
      if (old) { void old.value; old._owner = null }
      const v = a._value == null ? '' : a._value
      if (old) this.setAttributeNS(a.namespaceURI, old.name, v)
      else this.setAttributeNS(a.namespaceURI, a.name, v)
      a._owner = this
      let m = attrCache.get(this)
      if (!m) attrCache.set(this, (m = new Map()))
      m.set(attrKey(a.namespaceURI, a.localName), a)
      return old
    }
    EP.setAttributeNodeNS = EP.setAttributeNode
    EP.removeAttributeNode = function (a) {
      if (!(a instanceof Attr) || a.ownerElement !== this) throw new DOMException('no such attribute', 'NotFoundError')
      void a.value
      this.removeAttributeNS(a.namespaceURI, a.localName)
      a._owner = null
      return a
    }
    const DP = Document.prototype
    DP.createAttribute = function (n) {
      n = String(n)
      if (!n || /[\t\n\f\r \0\/=>]/.test(n)) throw new DOMException('not a valid attribute name', 'InvalidCharacterError')
      return new Attr(this.contentType === 'text/html' ? n.toLowerCase() : n, '', null)
    }
    DP.createAttributeNS = function (ns, n) {
      ns = ns == null || ns === '' ? null : String(ns); n = String(n)
      // Reuses createElementNS's validation of the name against the namespace.
      const probe = this.createElementNS(ns, n)
      return new Attr(n, '', null, ns, probe.prefix, probe.localName)
    }
  }

  // ------------------------------------------------- interfaces, as in browsers
  // Nodes are EventTargets; window, navigator, history, screen and location are
  // instances of their interfaces, whose prototypes hold their members.
  Object.setPrototypeOf(Node.prototype, EventTarget.prototype)
  // As in browsers, the listener methods are EventTarget.prototype's and work
  // on any target: the engine keeps nodes' and windows' listeners, the class
  // above everyone else's (workers, XHR...). Scripts that save and wrap
  // these (consent managers) call them on all kinds of targets.
  for (const k of ['addEventListener', 'removeEventListener', 'dispatchEvent']) {
    const nat = Object.getOwnPropertyDescriptor(Node.prototype, k).value, js = EventTarget.prototype[k]
    const m = { [k](...a) { return this == null || g.__nativeTarget(this) ? nat.apply(this, a) : js.apply(this, a) } }[k]
    Object.defineProperty(m, 'length', { value: k === 'dispatchEvent' ? 1 : 2 })
    Object.defineProperty(EventTarget.prototype, k, { value: m, writable: true, enumerable: true, configurable: true })
    delete Node.prototype[k]
  }
  const iface = (name, obj, parent) => {
    const C = function () { throw new TypeError('Illegal constructor') }
    Object.defineProperty(C, 'name', { value: name })
    const proto = Object.create(parent ? parent.prototype : Object.prototype)
    Object.defineProperty(proto, 'constructor', { value: C, writable: true, configurable: true })
    Object.defineProperty(proto, Symbol.toStringTag, { value: name, configurable: true })
    C.prototype = proto
    if (obj) {
      // Methods move to the prototype; values stay on the object (they change).
      for (const k of Object.getOwnPropertyNames(obj)) {
        const d = Object.getOwnPropertyDescriptor(obj, k)
        if (typeof d.value === 'function' || d.get || d.set) {
          Object.defineProperty(proto, k, Object.assign(d, { configurable: true }))
          delete obj[k]
        }
      }
      Object.setPrototypeOf(obj, proto)
    }
    g[name] = C
    return C
  }
  {
    // navigator's fields are fixed: getters on Navigator.prototype, as in browsers.
    const nav = g.navigator, fields = {}
    for (const k of Object.keys(nav)) if (typeof nav[k] !== 'function') { fields[k] = nav[k]; delete nav[k] }
    const Navigator = iface('Navigator', nav)
    for (const k of Object.keys(fields)) Object.defineProperty(Navigator.prototype, k, { get() { return fields[k] }, configurable: true, enumerable: true })
  }
  iface('History', g.history)
  iface('Screen', g.screen)
  iface('Location', g.location)
  iface('Window', null, EventTarget)
  // The window is a Window (and so an EventTarget), as pages check.
  if (Object.getPrototypeOf(g) === Object.prototype) Object.setPrototypeOf(g, g.Window.prototype)
  g.HTMLCollection = g.NodeList
  // Media elements: Canard has no decoders yet, so they say they can't play anything (pages then
  // show a poster, a link or a message, or go to WebKit) instead of having no methods at all.
  if (g.HTMLMediaElement) {
    const M = g.HTMLMediaElement.prototype, own = new WeakMap()
    const of = el => own.get(el) || (own.set(el, { volume: 1, muted: null, rate: 1, defaultRate: 1, at: 0, error: null }), own.get(el))
    class TimeRanges { get length() { return 0 } start() { throw new DOMException('The index is not in the allowed range.', 'IndexSizeError') } end() { throw new DOMException('The index is not in the allowed range.', 'IndexSizeError') } }
    class MediaError { constructor(code, message) { this.code = code; this.message = message } }
    Object.assign(MediaError, { MEDIA_ERR_ABORTED: 1, MEDIA_ERR_NETWORK: 2, MEDIA_ERR_DECODE: 3, MEDIA_ERR_SRC_NOT_SUPPORTED: 4 })
    g.TimeRanges = TimeRanges
    g.MediaError = MediaError
    const noSource = el => { const s = of(el); s.error = new MediaError(4, 'No supported source was found.'); setTimeout(() => el.dispatchEvent(new Event('error')), 0) }
    const tracks = () => Object.assign([], { onaddtrack: null, onremovetrack: null, onchange: null, addEventListener: noop, removeEventListener: noop, getTrackById: () => null })
    const add = (k, get, set) => { if (!(k in M)) Object.defineProperty(M, k, { get, set: set || noop, configurable: true, enumerable: true }) }
    const method = (k, value) => { if (!(k in M)) Object.defineProperty(M, k, { value, writable: true, configurable: true, enumerable: true }) }
    for (const [k, v] of Object.entries({ paused: true, ended: false, seeking: false, readyState: 0, networkState: 3, duration: NaN, videoWidth: 0, videoHeight: 0 })) add(k, () => v)
    for (const k of ['buffered', 'played', 'seekable']) add(k, () => new TimeRanges())
    add('error', function () { return of(this).error })
    add('currentTime', function () { return of(this).at }, function (v) { of(this).at = +v || 0 })
    add('volume', function () { return of(this).volume }, function (v) { v = +v; if (!(v >= 0 && v <= 1)) throw new DOMException('The volume provided is outside the range [0, 1].', 'IndexSizeError'); of(this).volume = v; setTimeout(() => this.dispatchEvent(new Event('volumechange')), 0) })
    add('muted', function () { const m = of(this).muted; return m === null ? this.hasAttribute('muted') : m }, function (v) { of(this).muted = !!v; setTimeout(() => this.dispatchEvent(new Event('volumechange')), 0) })
    add('playbackRate', function () { return of(this).rate }, function (v) { of(this).rate = +v })
    add('defaultPlaybackRate', function () { return of(this).defaultRate }, function (v) { of(this).defaultRate = +v })
    add('currentSrc', function () { return this.src || '' })
    add('srcObject', function () { return of(this).stream || null }, function (v) { of(this).stream = v })
    for (const k of ['textTracks', 'audioTracks', 'videoTracks']) add(k, function () { const s = of(this); return s[k] || (s[k] = tracks()) })
    method('canPlayType', function canPlayType() { if (!arguments.length) throw new TypeError("Failed to execute 'canPlayType' on 'HTMLMediaElement': 1 argument required, but only 0 present."); return '' })
    method('play', function play() { noSource(this); return Promise.reject(new DOMException('The element has no supported sources.', 'NotSupportedError')) })
    method('pause', function pause() {})
    method('load', function load() { if (this.hasAttribute('src') || this.querySelector('source')) noSource(this) })
    method('fastSeek', function fastSeek(t) { this.currentTime = t })
    method('addTextTrack', function addTextTrack(kind, label, language) { return { kind, label: label || '', language: language || '', mode: 'hidden', cues: [], activeCues: [], addCue: noop, removeCue: noop, addEventListener: noop, removeEventListener: noop } })
    method('setSinkId', function setSinkId() { return Promise.reject(new DOMException('No audio output.', 'NotFoundError')) })
    for (const [k, v] of Object.entries({ NETWORK_EMPTY: 0, NETWORK_IDLE: 1, NETWORK_LOADING: 2, NETWORK_NO_SOURCE: 3, HAVE_NOTHING: 0, HAVE_METADATA: 1, HAVE_CURRENT_DATA: 2, HAVE_FUTURE_DATA: 3, HAVE_ENOUGH_DATA: 4 })) for (const o of [g.HTMLMediaElement, M]) if (!(k in o)) Object.defineProperty(o, k, { value: v, enumerable: true })
  }

  // ------------------------------------------------- tree walking
  const NodeFilter = {
    FILTER_ACCEPT: 1, FILTER_REJECT: 2, FILTER_SKIP: 3,
    SHOW_ALL: 0xFFFFFFFF, SHOW_ELEMENT: 0x1, SHOW_ATTRIBUTE: 0x2, SHOW_TEXT: 0x4, SHOW_CDATA_SECTION: 0x8,
    SHOW_PROCESSING_INSTRUCTION: 0x40, SHOW_COMMENT: 0x80, SHOW_DOCUMENT: 0x100, SHOW_DOCUMENT_TYPE: 0x200, SHOW_DOCUMENT_FRAGMENT: 0x400,
  }
  g.NodeFilter = NodeFilter
  // DOM's "filter" a node: whatToShow first, then the page's filter (never re-entered).
  const judge = (w, n) => {
    if (w._active) throw new DOMException('the filter is already running', 'InvalidStateError')
    if (!(w._what & (1 << (n.nodeType - 1)))) return 3
    const f = w._filter
    if (f === null) return 1
    w._active = true
    let r
    try {
      if (typeof f === 'function') r = f.call(undefined, n)
      else {
        const m = f.acceptNode
        if (typeof m !== 'function') throw new TypeError("NodeFilter: acceptNode isn't callable")
        r = m.call(f, n)
      }
    } finally { w._active = false }
    r = Math.trunc(Number(r))
    return isFinite(r) ? ((r % 65536) + 65536) % 65536 : 0
  }
  const following = (n, root) => {
    if (n.firstChild) return n.firstChild
    for (; n && n !== root; n = n.parentNode) if (n.nextSibling) return n.nextSibling
    return null
  }
  const preceding = (n, root) => {
    if (n === root) return null
    let p = n.previousSibling
    if (!p) return n.parentNode
    while (p.lastChild) p = p.lastChild
    return p
  }
  const MAKE = Symbol('make')
  const walkerFields = (w, root, what, filter) => {
    if (!(root instanceof Node)) throw new TypeError("parameter 1 is not of type 'Node'.")
    Object.defineProperties(w, {
      _root: { value: root }, _what: { value: what === undefined ? 0xFFFFFFFF : what >>> 0 },
      _filter: { value: filter === undefined ? null : filter }, _active: { value: false, writable: true },
    })
  }
  class TreeWalker {
    constructor(token, root, what, filter) {
      if (token !== MAKE) throw new TypeError('Illegal constructor')
      walkerFields(this, root, what, filter)
      Object.defineProperty(this, '_cur', { value: root, writable: true })
    }
    get root() { return this._root }
    get whatToShow() { return this._what }
    get filter() { return this._filter }
    get currentNode() { return this._cur }
    set currentNode(n) { if (!(n instanceof Node)) throw new TypeError("TreeWalker.currentNode: not a Node"); this._cur = n }
    parentNode() {
      for (let n = this._cur; n && n !== this._root;) {
        n = n.parentNode
        if (n && judge(this, n) === 1) return (this._cur = n)
      }
      return null
    }
    _children(first) {
      let n = first ? this._cur.firstChild : this._cur.lastChild
      while (n) {
        const r = judge(this, n)
        if (r === 1) return (this._cur = n)
        if (r === 3) { const c = first ? n.firstChild : n.lastChild; if (c) { n = c; continue } }
        while (n) {
          const s = first ? n.nextSibling : n.previousSibling
          if (s) { n = s; break }
          const p = n.parentNode
          if (!p || p === this._root || p === this._cur) return null
          n = p
        }
      }
      return null
    }
    firstChild() { return this._children(true) }
    lastChild() { return this._children(false) }
    _siblings(next) {
      let n = this._cur
      if (n === this._root) return null
      for (;;) {
        let s = next ? n.nextSibling : n.previousSibling
        while (s) {
          n = s
          const r = judge(this, n)
          if (r === 1) return (this._cur = n)
          s = next ? n.firstChild : n.lastChild
          if (r === 2 || !s) s = next ? n.nextSibling : n.previousSibling
        }
        n = n.parentNode
        if (!n || n === this._root) return null
        if (judge(this, n) === 1) return null
      }
    }
    nextSibling() { return this._siblings(true) }
    previousSibling() { return this._siblings(false) }
    previousNode() {
      let n = this._cur
      while (n !== this._root) {
        let s = n.previousSibling
        while (s) {
          n = s
          let r = judge(this, n)
          while (r !== 2 && n.lastChild) { n = n.lastChild; r = judge(this, n) }
          if (r === 1) return (this._cur = n)
          s = n.previousSibling
        }
        if (n === this._root || !n.parentNode) return null
        n = n.parentNode
        if (judge(this, n) === 1) return (this._cur = n)
      }
      return null
    }
    nextNode() {
      let n = this._cur, r = 1
      for (;;) {
        while (r !== 2 && n.firstChild) {
          n = n.firstChild
          r = judge(this, n)
          if (r === 1) return (this._cur = n)
        }
        let s = null
        for (let t = n; t; t = t.parentNode) {
          if (t === this._root) return null
          s = t.nextSibling
          if (s) break
        }
        if (!s) return null
        n = s
        r = judge(this, n)
        if (r === 1) return (this._cur = n)
      }
    }
  }
  // Iterators move off a node that's taken out of the tree (DOM's pre-removing steps),
  // which the tree's change records tell about afterwards.
  const iterators = new Set()
  class NodeIterator {
    constructor(token, root, what, filter) {
      if (token !== MAKE) throw new TypeError('Illegal constructor')
      walkerFields(this, root, what, filter)
      Object.defineProperties(this, { _ref: { value: root, writable: true }, _before: { value: true, writable: true } })
      iterators.add(this)
      if (iterators.size > 2000) iterators.delete(iterators.values().next().value)
      __watchDom()
    }
    get root() { return this._root }
    get whatToShow() { return this._what }
    get filter() { return this._filter }
    get referenceNode() { return this._ref }
    get pointerBeforeReferenceNode() { return this._before }
    _go(next) {
      let n = this._ref, before = this._before
      for (;;) {
        if (next) {
          if (!before) { n = following(n, this._root); if (!n) return null } else before = false
        } else {
          if (before) { n = preceding(n, this._root); if (!n) return null } else before = true
        }
        if (judge(this, n) === 1) break
      }
      this._ref = n; this._before = before
      return n
    }
    nextNode() { return this._go(true) }
    previousNode() { return this._go(false) }
    detach() {}
  }
  g.__iteratorsRemoved = (parent, node, prev, next) => {
    for (const it of iterators) {
      if (node.contains(it._root) || !node.contains(it._ref)) continue
      if (it._before) {
        // The first node after the removed one (and outside it) that's still in root.
        let f = next
        for (let p = parent; !f && p && p !== it._root; p = p.parentNode) f = p.nextSibling
        if (f && it._root.contains(f)) { it._ref = f; continue }
        it._before = false
      }
      if (!prev) it._ref = parent
      else { let d = prev; while (d.lastChild) d = d.lastChild; it._ref = d }
    }
  }
  for (const C of [TreeWalker, NodeIterator]) Object.defineProperty(C.prototype, Symbol.toStringTag, { value: C.name, configurable: true })
  g.TreeWalker = TreeWalker
  g.NodeIterator = NodeIterator
  Document.prototype.createTreeWalker = function (root, what, filter) { return new TreeWalker(MAKE, root, what, filter) }
  Document.prototype.createNodeIterator = function (root, what, filter) { return new NodeIterator(MAKE, root, what, filter) }

  // ------------------------------------------------- node comparisons, hit tests
  Node.prototype.isEqualNode = function (o) {
    if (!o || o.nodeType !== this.nodeType || o.nodeName !== this.nodeName) return false
    if (this.nodeType === 10) return o.publicId === this.publicId && o.systemId === this.systemId
    if (this.nodeType === 1 && (o.namespaceURI !== this.namespaceURI || o.prefix !== this.prefix || o.localName !== this.localName)) return false
    if (this.nodeType !== 1) return o.nodeValue === this.nodeValue && (this.nodeType !== 11 && this.nodeType !== 9 || sameKids(this, o))
    const a = this.attributes, b = o.attributes
    if (a.length !== b.length) return false
    for (let i = 0; i < a.length; i++) if (o.getAttribute(a[i].name) !== a[i].value) return false
    return sameKids(this, o)
  }
  const sameKids = (x, y) => {
    const a = x.childNodes, b = y.childNodes
    if (a.length !== b.length) return false
    for (let i = 0; i < a.length; i++) if (!a[i].isEqualNode(b[i])) return false
    return true
  }
  Document.prototype.elementFromPoint = function (x, y) {
    if (!(x >= 0 && y >= 0 && x <= g.innerWidth && y <= g.innerHeight)) return null
    return (this === g.document && __at(x, y)) || this.documentElement
  }
  // (The element there and what it's in.)
  Document.prototype.elementsFromPoint = function (x, y) { const out = []; for (let e = this.elementFromPoint(x, y); e; e = e.parentElement) out.push(e); return out }
  Document.prototype.caretRangeFromPoint = () => null
  if (g.HTMLSelectElement) {
    const SP = HTMLSelectElement.prototype
    if (typeof SP.add !== 'function') SP.add = function (o, before) {
      const ref = typeof before === 'number' ? this.options[before] : before
      ref && ref.parentNode ? ref.parentNode.insertBefore(o, ref) : this.appendChild(o)
    }
  }

  // ------------------------------------------------- messaging
  class MessagePort extends EventTarget {
    constructor() { super(); this._other = null; this._open = false; this._queue = []; this.onmessage = null }
    postMessage(data) {
      const to = this._other
      if (!to) return
      const copy = typeof structuredClone === 'function' ? structuredClone(data) : data
      setTimeout(() => {
        if (!to._open && !to.onmessage) { to._queue.push(copy); return }
        to._deliver(copy)
      }, 0)
    }
    _deliver(data) { const e = new Event('message'); e.data = data; e.ports = []; this.dispatchEvent(e); if (typeof this.onmessage === 'function') this.onmessage(e) }
    start() { this._open = true; const q = this._queue; this._queue = []; for (const d of q) this._deliver(d) }
    close() { this._other = null }
    addEventListener(t, f, o) { super.addEventListener(t, f, o); if (t === 'message') this.start() }
  }
  g.MessagePort = MessagePort
  g.MessageChannel = class MessageChannel {
    constructor() { this.port1 = new MessagePort(); this.port2 = new MessagePort(); this.port1._other = this.port2; this.port2._other = this.port1 }
  }
  const channels = {}
  g.BroadcastChannel = class BroadcastChannel extends EventTarget {
    constructor(name) { super(); this.name = String(name); this.onmessage = null; (channels[this.name] = channels[this.name] || []).push(this) }
    postMessage(data) {
      const copy = structuredClone(data)
      for (const c of channels[this.name] || []) if (c !== this) setTimeout(() => { const e = new MessageEvent('message', { data: structuredClone(copy) }); c.dispatchEvent(e); if (typeof c.onmessage === 'function') c.onmessage(e) }, 0)
    }
    close() { const l = channels[this.name] || []; const k = l.indexOf(this); if (k >= 0) l.splice(k, 1) }
  }

  // ---------------------------------------------------------------- workers
  // A dedicated worker runs in a realm of its own, on the page's thread: its
  // global is a DedicatedWorkerGlobalScope holding the page's non-DOM globals
  // (so `typeof document` is 'undefined' there), and messages go both ways as
  // structured clones, delivered as tasks.
  {
    const HIDE = new Set(('document window parent top frames opener frameElement self globalThis localStorage sessionStorage alert confirm prompt print open ' +
      'close stop focus blur getComputedStyle getSelection requestAnimationFrame cancelAnimationFrame customElements history screen visualViewport matchMedia ' +
      'scroll scrollTo scrollBy moveTo moveBy resizeTo resizeBy innerWidth innerHeight outerWidth outerHeight scrollX scrollY pageXOffset pageYOffset screenX ' +
      'screenY screenLeft screenTop devicePixelRatio external event name status closed length origin location onmessage onerror postMessage Image Audio Option ' +
      'Worker SharedWorker NodeFilter clientInformation styleMedia menubar toolbar locationbar personalbar scrollbars statusbar speechSynthesis').split(' '))
    const DOM = /^(HTML|SVG|MathML|CSS|Node|Element|Document|Text$|Comment$|CDATASection|Attr$|NamedNodeMap|ProcessingInstruction|ShadowRoot|CharacterData|Mutation|Intersection|Resize|TreeWalker|NodeIterator|Window|Screen|History|Storage|Selection|Range$|StaticRange|AbstractRange|DOMParser|XMLSerializer|XPath|StyleSheet|MediaQueryList|Mouse|Keyboard|Pointer|Touch|Wheel|Focus|Drag|Composition|UIEvent|InputEvent|DOMTokenList|DOMStringMap|ValidityState|Radio|Image$|Audio$|Option$)/
    class WorkerGlobalScope extends EventTarget { constructor() { throw new TypeError('Illegal constructor') } }
    class DedicatedWorkerGlobalScope extends WorkerGlobalScope {}
    class WorkerLocation { constructor() { throw new TypeError('Illegal constructor') } }
    for (const k of ['href', 'origin', 'protocol', 'host', 'hostname', 'port', 'pathname', 'search', 'hash']) Object.defineProperty(WorkerLocation.prototype, k, { get() { return this._u[k] }, enumerable: true, configurable: true })
    WorkerLocation.prototype.toString = function () { return this._u.href }
    for (const C of [WorkerGlobalScope, DedicatedWorkerGlobalScope, WorkerLocation]) Object.defineProperty(C.prototype, Symbol.toStringTag, { value: C.name, configurable: true })
    const fetchText = (u, what) => {
      const r = send('GET', u, new Headers(), null, 'same-origin', what === 'importScripts' ? 'classic-script' : 'same-origin')
      if (!r || r[0] < 200 || r[0] > 299) throw new DOMException(`${what}: couldn't load ${u}`, 'NetworkError')
      return r[2]
    }
    const errorEvent = (err, filename) => new ErrorEvent('error', { message: err && err.message !== undefined ? `Uncaught ${err.name || 'Error'}: ${err.message}` : 'Uncaught ' + String(err), filename, error: err, cancelable: true })
    class Worker extends EventTarget {
      constructor(url, opts = {}) {
        super()
        if (!new.target) throw new TypeError("Worker constructor: 'new' is required")
        if (!arguments.length) throw new TypeError('Worker constructor: 1 argument required, but only 0 present.')
        const o = opts || {}
        let abs
        try { abs = new URL(String(url), document.baseURI).href } catch (e) { throw new DOMException(`Worker constructor: ${url} is not a valid URL.`, 'SyntaxError') }
        const scheme = abs.slice(0, abs.indexOf(':'))
        if (scheme !== 'blob' && scheme !== 'data' && __origin(abs) !== __origin(location.href)) throw new DOMException(`Worker constructor: ${abs} is not same-origin with the page.`, 'SecurityError')
        let dead = false, started = false
        const pending = [] // messages posted before the worker's script has run
        const worker = this
        this.onmessage = null; this.onerror = null; this.onmessageerror = null
        const scope = Object.create(DedicatedWorkerGlobalScope.prototype)
        for (const k of Object.getOwnPropertyNames(g)) {
          if (HIDE.has(k) || k.startsWith('__') || DOM.test(k)) continue
          const d = Object.getOwnPropertyDescriptor(g, k)
          try { Object.defineProperty(scope, k, d) } catch (_) {}
        }
        const realm = __workerRealm(scope)
        const toWorker = data => {
          if (dead) return
          const e = new MessageEvent('message', { data })
          try { scope.dispatchEvent(e) } catch (err) { fail(err) }
        }
        const fail = err => {
          if (dead) return
          setTimeout(() => {
            if (dead) return
            const e = errorEvent(err, abs)
            worker.dispatchEvent(e)
            if (!e.defaultPrevented) reportError(err)
          }, 0)
        }
        const lifetime = f => function (cb, ...rest) { return f(typeof cb === 'function' ? function (...a) { if (!dead) return cb.apply(this, a) } : cb, ...rest) }
        const own = {
          self: scope, globalThis: scope, name: o.name === undefined ? '' : String(o.name), location: Object.assign(Object.create(WorkerLocation.prototype), { _u: new URL(abs) }),
          onmessage: null, onerror: null, onmessageerror: null,
          WorkerGlobalScope, DedicatedWorkerGlobalScope, WorkerLocation,
          addEventListener: (...a) => EventTarget.prototype.addEventListener.apply(scope, a),
          removeEventListener: (...a) => EventTarget.prototype.removeEventListener.apply(scope, a),
          dispatchEvent: e => EventTarget.prototype.dispatchEvent.call(scope, e),
          postMessage(data) {
            if (!arguments.length) throw new TypeError('postMessage: 1 argument required, but only 0 present.')
            const copy = structuredClone(data)
            setTimeout(() => { if (!dead) worker.dispatchEvent(new MessageEvent('message', { data: copy })) }, 0)
          },
          close() { dead = true },
          importScripts(...urls) {
            for (const u of urls) {
              const at = new URL(String(u), abs).href
              __runInRealm(realm, fetchText(at, 'importScripts'), at)
            }
          },
          setTimeout: lifetime(g.setTimeout), setInterval: lifetime(g.setInterval), queueMicrotask: lifetime(g.queueMicrotask),
        }
        for (const k of Object.keys(own)) Object.defineProperty(scope, k, { value: own[k], writable: true, configurable: true, enumerable: !(typeof own[k] === 'function' && /^[A-Z]/.test(k)) })
        Object.defineProperties(this, {
          _post: { value: data => { if (started) setTimeout(() => toWorker(data), 0); else pending.push(data) } },
          _kill: { value: () => { dead = true } },
        })
        setTimeout(() => {
          if (dead) return
          let text
          try { text = fetchText(abs, 'Worker') } catch (err) { worker.dispatchEvent(new Event('error', { cancelable: true })); return }
          try { __runInRealm(realm, text, abs) } catch (err) { fail(err) }
          started = true
          for (const d of pending.splice(0)) setTimeout(() => toWorker(d), 0)
        }, 0)
      }
      postMessage(data) {
        if (!arguments.length) throw new TypeError('Worker.postMessage: 1 argument required, but only 0 present.')
        this._post(structuredClone(data))
      }
      terminate() { this._kill() }
    }
    Object.defineProperty(Worker.prototype, Symbol.toStringTag, { value: 'Worker', configurable: true })
    g.Worker = Worker
  }

  // ------------------------------------------------- CSSOM: style sheets and their rules
  // A sheet's rules are read from its <style>'s text (re-read when the text
  // changes); insertRule and deleteRule write the text back so Canard draws them.
  const declsOf = text => {
    const d = { length: 0 }, names = [], vals = {}, prio = {}
    for (const part of text.split(';')) {
      const k = part.indexOf(':')
      if (k < 0) continue
      const name = part.slice(0, k).trim().toLowerCase()
      let v = part.slice(k + 1).trim()
      if (!name) continue
      const imp = /!\s*important$/i.test(v)
      if (imp) v = v.replace(/!\s*important$/i, '').trim()
      if (!(name in vals)) names.push(name)
      vals[name] = v; prio[name] = imp ? 'important' : ''
    }
    names.forEach((n, i) => { d[i] = n; d[n.startsWith('--') ? n : n.replace(/-([a-z])/g, (_, c) => c.toUpperCase())] = vals[n] })
    d.length = names.length
    d.cssText = names.map(n => n + ': ' + vals[n] + (prio[n] ? ' !important' : '') + ';').join(' ')
    d.getPropertyValue = n => vals[String(n).toLowerCase()] || ''
    d.getPropertyPriority = n => prio[String(n).toLowerCase()] || ''
    d.item = i => names[i] || ''
    return d
  }
  // Where a rule's block opens: its first '{' outside quotes (a selector can hold "{").
  const ruleHead = /^(?:[^{"']|"(?:[^"\\]|\\[\s\S])*"|'(?:[^'\\]|\\[\s\S])*')*/
  const braceAt = t => { const n = ruleHead.exec(t)[0].length; return n < t.length ? n : -1 }
  const ruleBody = t => { const a = braceAt(t), b = t.lastIndexOf('}'); return a < 0 ? '' : t.slice(a + 1, b < a ? t.length : b) }
  class CSSRule {
    constructor(text, sheet, parent) { this.cssText = text; this.parentStyleSheet = sheet || null; this.parentRule = parent || null }
  }
  Object.assign(CSSRule, { STYLE_RULE: 1, CHARSET_RULE: 2, IMPORT_RULE: 3, MEDIA_RULE: 4, FONT_FACE_RULE: 5, PAGE_RULE: 6, KEYFRAMES_RULE: 7, KEYFRAME_RULE: 8, NAMESPACE_RULE: 10, SUPPORTS_RULE: 12 })
  // A style rule's declarations, live: changes write the rule (and its sheet) back.
  const liveDecls = rule => {
    const list = [] // [name, value, important]
    const norm = n => { n = String(n).trim(); return n.startsWith('--') ? n : n.toLowerCase() }
    const parse = t => {
      for (const part of String(t).split(';')) {
        const k = part.indexOf(':')
        if (k < 0) continue
        const name = norm(part.slice(0, k))
        let v = part.slice(k + 1).trim()
        if (!name) continue
        const imp = /!\s*important$/i.test(v)
        if (imp) v = v.replace(/!\s*important$/i, '').trim()
        const at = list.findIndex(x => x[0] === name)
        if (at >= 0) list.splice(at, 1)
        list.push([name, v, imp])
      }
    }
    parse(ruleBody(rule.cssText))
    const text = () => list.map(([n, v, i]) => n + ': ' + v + (i ? ' !important' : '') + ';').join(' ')
    const write = () => {
      rule.cssText = rule.selectorText + ' { ' + text() + (list.length ? ' ' : '') + '}'
      const sh = rule.parentStyleSheet
      if (sh && sh._sync) sh._sync()
    }
    const find = n => list.findIndex(x => x[0] === n)
    const dash = k => k.startsWith('--') ? k : k.replace(/[A-Z]/g, c => '-' + c.toLowerCase()).replace(/^(webkit|moz|ms)-/, '-$1-')
    const api = {
      get length() { return list.length },
      item(i) { return list[i] ? list[i][0] : '' },
      getPropertyValue(n) { const k = find(norm(n)); return k < 0 ? '' : list[k][1] },
      getPropertyPriority(n) { const k = find(norm(n)); return k >= 0 && list[k][2] ? 'important' : '' },
      setProperty(n, v, prio) {
        n = norm(n)
        v = v == null ? '' : String(v).trim()
        if (!v) { this.removeProperty(n); return }
        const e = [n, v, String(prio || '').toLowerCase() === 'important'], k = find(n)
        if (k < 0) list.push(e); else list[k] = e
        write()
      },
      removeProperty(n) { n = norm(n); const k = find(n); if (k < 0) return ''; const old = list[k][1]; list.splice(k, 1); write(); return old },
      get cssText() { return text() },
      set cssText(t) { list.length = 0; parse(t); write() },
      get parentRule() { return rule },
    }
    return new Proxy(api, {
      get(t, k, r) { if (typeof k === 'string' && !(k in t)) return /^\d+$/.test(k) ? (list[+k] ? list[+k][0] : undefined) : t.getPropertyValue(dash(k)); return Reflect.get(t, k, r) },
      set(t, k, v, r) { if (typeof k === 'string' && !(k in t)) { t.setProperty(dash(k), v); return true } return Reflect.set(t, k, v, r) },
    })
  }
  class CSSStyleRule extends CSSRule {
    constructor(text, sheet, parent) { super(text, sheet, parent); this.type = 1; Object.defineProperty(this, '_sel', { value: text.slice(0, braceAt(text)).trim(), writable: true }) }
    get selectorText() { return this._sel }
    set selectorText(v) {
      v = String(v).trim()
      if (!v) return
      try { document.createDocumentFragment().querySelector(v) } catch (_) { return }
      this._sel = v
      this.cssText = v + ' {' + ruleBody(this.cssText) + '}'
      if (this.parentStyleSheet && this.parentStyleSheet._sync) this.parentStyleSheet._sync()
    }
    get style() { const d = liveDecls(this); Object.defineProperty(this, 'style', { value: d, configurable: true }); return d }
  }
  class CSSGroupingRule extends CSSRule {
    constructor(text, sheet, parent) { super(text, sheet, parent); this.cssRules = parseRules(ruleBody(text), sheet, this) }
    insertRule(text, at) { const r = parseRules(String(text), this.parentStyleSheet, this)[0]; if (!r) throw new DOMException('not a rule', 'SyntaxError'); this.cssRules.splice(at || 0, 0, r); return at || 0 }
    deleteRule(at) { this.cssRules.splice(at, 1) }
  }
  const condition = t => t.slice(t.indexOf(' '), braceAt(t)).trim()
  class CSSMediaRule extends CSSGroupingRule { constructor(t, s, p) { super(t, s, p); this.type = 4; this.conditionText = condition(t); this.media = { mediaText: this.conditionText, length: 1 } } }
  class CSSSupportsRule extends CSSGroupingRule { constructor(t, s, p) { super(t, s, p); this.type = 12; this.conditionText = condition(t) } }
  class CSSFontFaceRule extends CSSRule { constructor(t, s, p) { super(t, s, p); this.type = 5; this.style = declsOf(ruleBody(t)) } }
  class CSSKeyframeRule extends CSSRule { constructor(t, s, p) { super(t, s, p); this.type = 8; this.keyText = t.slice(0, braceAt(t)).trim(); this.style = declsOf(ruleBody(t)) } }
  class CSSKeyframesRule extends CSSRule {
    constructor(t, s, p) { super(t, s, p); this.type = 7; this.name = condition(t); this.cssRules = parseRules(ruleBody(t), s, this, true) }
  }
  class CSSImportRule extends CSSRule {
    constructor(t, s, p) { super(t, s, p); this.type = 3; const m = /url\(\s*['"]?([^'")]*)|['"]([^'"]*)/.exec(t); this.href = m ? m[1] || m[2] || '' : ''; this.media = { mediaText: '' }; this.styleSheet = null }
  }
  class CSSNamespaceRule extends CSSRule { constructor(t, s, p) { super(t, s, p); this.type = 10 } }
  const makeRule = (t, sheet, parent, frames) => {
    if (frames) return new CSSKeyframeRule(t, sheet, parent)
    const at = /^@(-[a-z]+-)?([a-z-]+)/i.exec(t)
    if (!at) return new CSSStyleRule(t, sheet, parent)
    switch (at[2].toLowerCase()) {
      case 'media': return new CSSMediaRule(t, sheet, parent)
      case 'supports': return new CSSSupportsRule(t, sheet, parent)
      case 'font-face': return new CSSFontFaceRule(t, sheet, parent)
      case 'keyframes': return new CSSKeyframesRule(t, sheet, parent)
      case 'import': return new CSSImportRule(t, sheet, parent)
      case 'namespace': return new CSSNamespaceRule(t, sheet, parent)
      default: { const r = new CSSRule(t, sheet, parent); r.type = 0; return r }
    }
  }
  // Splits CSS text into top-level rules (strings and comments respected). The
  // scan jumps from token to token: quoted strings, comments, braces and semicolons.
  // The list is marked clean when the text ended between rules, so text added
  // to the end can be read on its own.
  const cssTokens = /"(?:[^"\\]|\\[\s\S])*"?|'(?:[^'\\]|\\[\s\S])*'?|\/\*[\s\S]*?(?:\*\/|$)|[{};]/g
  function parseRules(text, sheet, parent, frames) {
    const out = []
    let depth = 0, start = 0, m
    const push = end => { const t = text.slice(start, end).trim(); start = end; if (t && t !== ';') out.push(makeRule(t, sheet, parent, frames)) }
    const re = new RegExp(cssTokens)
    while ((m = re.exec(text))) {
      const c = m[0], i = m.index
      if (c === '{') depth++
      else if (c === '}') { if (depth > 0 && --depth === 0) push(i + 1) }
      else if (c === ';') { if (depth === 0) push(i + 1) }
      else if (c[0] === '/' && depth === 0 && !text.slice(start, i).trim()) start = re.lastIndex
    }
    const rest = text.slice(start).trim()
    if (depth > 0) { if (rest) out.push(makeRule(rest + '}'.repeat(depth), sheet, parent, frames)) }
    out.clean = depth === 0 && !rest
    return out
  }
  g.CSSRule = CSSRule
  Object.assign(g, { CSSStyleRule, CSSGroupingRule, CSSConditionRule: CSSGroupingRule, CSSMediaRule, CSSSupportsRule, CSSFontFaceRule, CSSKeyframeRule, CSSKeyframesRule, CSSImportRule, CSSNamespaceRule })
  g.CSSStyleSheet = class CSSStyleSheet {
    constructor(opts) { this._rules = []; this._owner = null; this._text = null; this._disabled = !!(opts && opts.disabled); this.media = { mediaText: (opts && opts.media) || '' }; this.href = null; this.title = null; this.type = 'text/css'; this.parentStyleSheet = null; this.ownerRule = null }
    get ownerNode() { return this._owner }
    get disabled() { return this._owner && this._owner.localName === 'style' ? this._owner.hasAttribute('disabled') : this._disabled }
    set disabled(v) { if (this._owner && this._owner.localName === 'style') { if (v) this._owner.setAttribute('disabled', ''); else this._owner.removeAttribute('disabled') } else { this._disabled = !!v; this._sync() } }
    get cssRules() {
      const o = this._owner
      if (o && o.localName === 'style') {
        const t = o.textContent, old = this._text
        if (t !== old) {
          // Text added after whole rules (a script appending to its <style>): read just that.
          if (old && this._rules.clean && t.length > old.length && t.startsWith(old)) {
            const more = parseRules(t.slice(old.length), this)
            for (const r of more) this._rules.push(r)
            this._rules.clean = more.clean
          } else this._rules = parseRules(t, this)
          this._text = t
        }
      }
      return this._rules
    }
    get rules() { return this.cssRules }
    insertRule(text, at) {
      const rules = this.cssRules
      at = at === undefined ? 0 : at >>> 0
      if (at > rules.length) throw new DOMException('index out of range', 'IndexSizeError')
      const r = parseRules(String(text), this)
      if (r.length !== 1) throw new DOMException('not a single rule: ' + text, 'SyntaxError')
      rules.splice(at, 0, r[0])
      const o = this._owner
      if (o && o.localName === 'style' && at === rules.length - 1) { const add = '\n' + r[0].cssText; o.appendChild(document.createTextNode(add)); this._text += add }
      else this._sync()
      return at
    }
    deleteRule(at) { const rules = this.cssRules; if (at >= rules.length) throw new DOMException('index out of range', 'IndexSizeError'); rules.splice(at, 1); this._sync() }
    addRule(sel, body, at) { this.insertRule(sel + '{' + body + '}', at === undefined ? this.cssRules.length : at); return -1 }
    removeRule(at) { this.deleteRule(at || 0) }
    replaceSync(text) { this._rules = parseRules(String(text), this); this._sync() }
    replace(text) { this.replaceSync(text); return Promise.resolve(this) }
    // A <style>'s sheet writes its text; an adopted sheet is shown through a <style> Volant keeps for it.
    _sync() {
      const text = this._rules.map(r => r.cssText).join('\n')
      if (this._owner && this._owner.localName === 'style') { this._owner.textContent = text; this._text = this._owner.textContent }
      else if (this._style) this._style.textContent = this._disabled ? '' : text
      if (this._roots) for (const r of this._roots) g.__adoptedChanged(r)
    }
  }
  {
    const owned = new WeakMap(), kept = new WeakSet()
    const sheetFor = el => {
      if (!el.isConnected || kept.has(el)) return null
      if (el.localName === 'link' && !/(^|\s)stylesheet(\s|$)/i.test(el.getAttribute('rel') || '')) return null
      let s = owned.get(el)
      if (!s) {
        s = new CSSStyleSheet()
        s._owner = el
        if (el.localName === 'link') s.href = el.href
        s.title = el.getAttribute('title')
        s.media = { mediaText: el.getAttribute('media') || '' }
        owned.set(el, s)
      }
      return s
    }
    for (const C of [g.HTMLStyleElement, g.HTMLLinkElement]) if (C) Object.defineProperty(C.prototype, 'sheet', { configurable: true, enumerable: true, get() { return sheetFor(this) } })
    class StyleSheetList {
      item(i) { return this[i] || null }
      [Symbol.iterator]() { return Array.prototype[Symbol.iterator].call(this) }
    }
    g.StyleSheetList = StyleSheetList
    Object.defineProperty(Document.prototype, 'styleSheets', {
      configurable: true, enumerable: true,
      get() {
        const list = new StyleSheetList()
        let n = 0
        for (const el of this.querySelectorAll('style, link')) { const s = sheetFor(el); if (s) list[n++] = s }
        Object.defineProperty(list, 'length', { value: n })
        return list
      },
    })
    let adopted = []
    Object.defineProperty(Document.prototype, 'adoptedStyleSheets', {
      configurable: true,
      get() { return adopted },
      set(list) {
        for (const s of adopted) if (s._style && !list.includes(s)) { s._style.remove(); s._style = null }
        adopted = Array.from(list)
        for (const s of adopted) show(s)
      },
    })
    const show = s => { if (s instanceof CSSStyleSheet && !s._style) { s._style = document.createElement('style'); kept.add(s._style); (document.head || document.documentElement).appendChild(s._style); s._sync() } }
  }

  // <a> and <area> expose the parts of their address, like location does.
  // HTMLHyperlinkElementUtils: the href attribute parsed against the document's base URL.
  const URL_PART = { origin: 1, protocol: 2, username: 3, password: 4, host: 5, hostname: 6, port: 7, pathname: 8, search: 9, hash: 10 }
  const linkURL = el => { const a = el.getAttribute('href'); return a === null ? null : __urlParse(a, document.baseURI) }
  for (const C of [g.HTMLAnchorElement, g.HTMLAreaElement]) {
    if (!C) continue
    for (const k of ['protocol', 'host', 'hostname', 'port', 'pathname', 'search', 'hash', 'origin', 'username', 'password']) {
      if (Object.getOwnPropertyDescriptor(C.prototype, k)) continue
      Object.defineProperty(C.prototype, k, {
        configurable: true, enumerable: true,
        get() { const r = linkURL(this); return r ? r[URL_PART[k]] : k === 'protocol' ? ':' : '' },
        set(v) { if (k === 'origin') return; const r = linkURL(this); if (r) this.setAttribute('href', __urlSet(r[0], k, String(v))[0]) },
      })
    }
  }

  for (const C of [g.HTMLAnchorElement, g.HTMLAreaElement]) if (C) {
    Object.defineProperty(C.prototype, 'toString', { configurable: true, writable: true, value: function toString() { return this.href } })
  }
  if (!Element.prototype.hasAttributes) Object.defineProperty(Element.prototype, 'hasAttributes', { configurable: true, writable: true, value: function hasAttributes() { return this.attributes.length > 0 } })

  // ---------------------------------------------------------------- namespace lookup (DOM's "locate a namespace")
  {
    const XMLNS = 'http://www.w3.org/2000/xmlns/', XML = 'http://www.w3.org/XML/1998/namespace'
    const owner = n => {
      switch (n.nodeType) {
        case 1: return n
        case 9: return n.documentElement
        case 10: case 11: return null
        case 2: return n.ownerElement
        default: return n.parentElement
      }
    }
    const locate = (n, prefix) => {
      if (n.nodeType !== 1) { const e = owner(n); return e ? locate(e, prefix) : null }
      if (prefix === 'xml') return XML
      if (prefix === 'xmlns') return XMLNS
      if (n.namespaceURI !== null && n.prefix === prefix) return n.namespaceURI
      for (const a of n.attributes) {
        if ((a.namespaceURI === XMLNS && a.prefix === 'xmlns' && a.localName === prefix) || (prefix === null && a.namespaceURI === XMLNS && a.prefix === null && a.localName === 'xmlns'))
          return a.value === '' ? null : a.value
      }
      return n.parentElement ? locate(n.parentElement, prefix) : null
    }
    const prefixOf = (e, ns) => {
      for (; e; e = e.parentElement) {
        if (e.namespaceURI === ns && e.prefix !== null) return e.prefix
        for (const a of e.attributes) if (a.prefix === 'xmlns' && a.value === ns) return a.localName
      }
      return null
    }
    Node.prototype.lookupNamespaceURI = function (prefix) { return locate(this, prefix === '' || prefix === undefined ? null : prefix == null ? null : String(prefix)) }
    Node.prototype.lookupPrefix = function (ns) { if (ns == null || ns === '') return null; const e = owner(this); return e ? prefixOf(e, String(ns)) : null }
    Node.prototype.isDefaultNamespace = function (ns) { ns = ns == null || ns === '' ? null : String(ns); return locate(this, null) === ns }
  }
  Element.prototype.webkitMatchesSelector = Element.prototype.matches
  // outerText reads as innerText; setting it replaces the element with text.
  Object.defineProperty(HTMLElement.prototype, 'outerText', {
    configurable: true, enumerable: true,
    get() { return this.innerText },
    set(v) {
      const p = this.parentNode
      if (!p) throw new DOMException('the element has no parent', 'NoModificationAllowedError')
      const parts = String(v).split(/\r\n|\r|\n/), frag = document.createDocumentFragment()
      parts.forEach((t, i) => { if (i) frag.appendChild(document.createElement('br')); if (t) frag.appendChild(document.createTextNode(t)) })
      if (!frag.firstChild) frag.appendChild(document.createTextNode(''))
      p.replaceChild(frag, this)
    },
  })
  // The document's dir and its legacy colour attributes reflect <html dir> and <body>'s.
  {
    const DIRS = ['ltr', 'rtl', 'auto']
    Object.defineProperty(Document.prototype, 'dir', {
      configurable: true, enumerable: true,
      get() { const h = this.documentElement; const v = h && h.localName === 'html' ? (h.getAttribute('dir') || '').toLowerCase() : ''; return DIRS.includes(v) ? v : '' },
      set(v) { const h = this.documentElement; if (h && h.localName === 'html') h.setAttribute('dir', String(v)) },
    })
    for (const [prop, attr] of [['fgColor', 'text'], ['linkColor', 'link'], ['vlinkColor', 'vlink'], ['alinkColor', 'alink'], ['bgColor', 'bgcolor']]) {
      Object.defineProperty(Document.prototype, prop, {
        configurable: true, enumerable: true,
        get() { const b = this.body; return b && b.localName === 'body' ? b.getAttribute(attr) || '' : '' },
        set(v) { const b = this.body; if (b && b.localName === 'body') b.setAttribute(attr, v === null ? '' : String(v)) },
      })
    }
  }

  // ---------------------------------------------------------------- CharacterData, Text, Comment
  const needs = (args, n, what) => { if (args.length < n) throw new TypeError(what + ' needs ' + n + ' argument' + (n > 1 ? 's' : '')) }
  const reconstruct = (name, parent, make) => {
    const P = g[name].prototype
    const C = function () { if (!new.target) throw new TypeError("Constructor " + name + " requires 'new'"); return make.apply(null, arguments) }
    C.prototype = P
    Object.defineProperty(P, 'constructor', { value: C, writable: true, configurable: true })
    Object.defineProperty(C, 'name', { value: name })
    if (parent) Object.setPrototypeOf(C, parent)
    g[name] = C
  }
  reconstruct('Text', g.CharacterData, (d) => document.createTextNode(d === undefined ? '' : d))
  reconstruct('Comment', g.CharacterData, (d) => document.createComment(d === undefined ? '' : d))
  reconstruct('DocumentFragment', g.Node, () => document.createDocumentFragment())
  Object.setPrototypeOf(g.CharacterData, g.Node)
  Object.setPrototypeOf(g.ProcessingInstruction, g.CharacterData)
  Object.setPrototypeOf(g.DocumentType, g.Node)
  const CD = g.CharacterData.prototype
  const offsetIn = (node, off) => {
    off = off >>> 0
    if (off > node.data.length) throw new DOMException('offset ' + off + ' is past the end', 'IndexSizeError')
    return off
  }
  CD.substringData = function (off, count) {
    needs(arguments, 2, 'substringData')
    off = offsetIn(this, off)
    return this.data.substring(off, off + (count >>> 0))
  }
  CD.replaceData = function (off, count, data) {
    needs(arguments, 3, 'replaceData')
    off = offsetIn(this, off)
    count = count >>> 0
    const d = this.data
    this.data = d.slice(0, off) + String(data) + d.slice(Math.min(d.length, off + count))
  }
  CD.appendData = function (data) { needs(arguments, 1, 'appendData'); this.data = this.data + String(data) }
  CD.insertData = function (off, data) { needs(arguments, 2, 'insertData'); this.replaceData(off, 0, data) }
  CD.deleteData = function (off, count) { needs(arguments, 2, 'deleteData'); this.replaceData(off, count, '') }
  g.Text.prototype.splitText = function (off) {
    needs(arguments, 1, 'splitText')
    off = offsetIn(this, off)
    const d = this.data
    const rest = document.createTextNode(d.slice(off))
    if (this.parentNode) this.parentNode.insertBefore(rest, this.nextSibling)
    this.data = d.slice(0, off)
    return rest
  }

  // ---------------------------------------------------------------- live ranges, selection, mutation observers
  // Once __watchDom() is on, the tree reports every change to __domChanged as
  // [kind, ...]: 0 removed / 1 inserted [parent, node, index, prev, next],
  // 2 attribute [node, name, old], 3 data [node, old].
  {
    const need = (n, k, what) => { if (n < k) throw new TypeError(what + ': ' + k + ' argument' + (k > 1 ? 's' : '') + ' required, but only ' + n + ' present.') }
    const liveRanges = new Set()
    // window.reportError: the error reaches the page's error handling as an uncaught one would.
    // (An error event at the window first; one a handler cancels goes no further.)
    if (!g.reportError) {
      g.reportError = { reportError(e) {
        if (!arguments.length) throw new TypeError("Window.reportError: 1 argument required, but only 0 present.")
        let ev = null
        try {
          ev = new ErrorEvent('error', { message: e && e.message !== undefined ? `Uncaught ${e.name || 'Error'}: ${e.message}` : 'Uncaught ' + String(e), filename: location.href, error: e, cancelable: true })
          g.dispatchEvent(ev)
        } catch (_) {}
        if (!ev || !ev.defaultPrevented) setTimeout(() => { throw e }, 0)
      } }.reportError
    }
    const reportError = g.reportError
    const observed = new Map()
    const pending = new Set()
    let scheduled = false
    let cdHint = null
    const isCD = t => t === 3 || t === 4 || t === 7 || t === 8
    const nodeLength = n => isCD(n.nodeType) ? n.data.length : n.nodeType === 10 ? 0 : n.childNodes.length
    const isTxt = n => n.nodeType === 3 || n.nodeType === 4
    const indexOf = n => { let i = 0; for (let c = n.previousSibling; c; c = c.previousSibling) i++; return i }
    const rootOf = n => { while (n.parentNode) n = n.parentNode; return n }
    const inclusiveAncestor = (a, b) => { for (; b; b = b.parentNode) if (a === b) return true; return false }
    const nextIn = (n, root) => { if (n.firstChild) return n.firstChild; return skipIn(n, root) }
    const skipIn = (n, root) => { for (; n && n !== root; n = n.parentNode) if (n.nextSibling) return n.nextSibling; return null }
    // Where boundary point (a, ao) is relative to (b, bo): -1 before, 0 equal, 1 after.
    const cmpPoint = (a, ao, b, bo) => {
      if (a === b) return ao === bo ? 0 : ao < bo ? -1 : 1
      if (a.compareDocumentPosition(b) & 2) return -cmpPoint(b, bo, a, ao)
      if (inclusiveAncestor(a, b)) {
        let c = b
        while (c.parentNode !== a) c = c.parentNode
        if (indexOf(c) < ao) return 1
      }
      return -1
    }
    const wantNode = (n, what) => { if (!(n instanceof Node)) throw new TypeError(what + ": parameter 1 is not of type 'Node'.") }
    const bad = (name, msg) => new DOMException(msg, name)
    const contained = (n, r) => rootOf(n) === rootOf(r._sc) && cmpPoint(n, 0, r._sc, r._so) > 0 && cmpPoint(n, nodeLength(n), r._ec, r._eo) < 0
    const track = r => {
      liveRanges.add(r)
      // Ranges are never collected here: keep the newest few thousand live.
      if (liveRanges.size > 4000) liveRanges.delete(liveRanges.values().next().value)
      __watchDom()
    }
    const plainRange = (sc, so, ec, eo) => { const r = Object.create(Range.prototype); r._sc = sc; r._so = so; r._ec = ec; r._eo = eo; return r }

    class AbstractRange {
      constructor() { if (new.target === AbstractRange) throw new TypeError('Illegal constructor') }
      get startContainer() { return this._sc }
      get startOffset() { return this._so }
      get endContainer() { return this._ec }
      get endOffset() { return this._eo }
      get collapsed() { return this._sc === this._ec && this._so === this._eo }
    }
    class StaticRange extends AbstractRange {
      constructor(init) {
        super()
        if (arguments.length < 1) throw new TypeError("StaticRange: 1 argument required, but only 0 present.")
        if (init === null || typeof init !== 'object') throw new TypeError('StaticRange: init must be an object')
        for (const k of ['startContainer', 'startOffset', 'endContainer', 'endOffset']) if (init[k] === undefined) throw new TypeError("StaticRange: '" + k + "' is required")
        const { startContainer: sc, endContainer: ec } = init
        wantNode(sc, 'StaticRange'); wantNode(ec, 'StaticRange')
        for (const n of [sc, ec]) if (n.nodeType === 10 || n.nodeType === 2) throw bad('InvalidNodeTypeError', "a doctype or attribute can't hold a range boundary")
        this._sc = sc; this._so = init.startOffset >>> 0; this._ec = ec; this._eo = init.endOffset >>> 0
      }
    }
    class Range extends AbstractRange {
      constructor() { super(); this._sc = this._ec = document; this._so = this._eo = 0; track(this) }
      get commonAncestorContainer() { let n = this._sc; while (!inclusiveAncestor(n, this._ec)) n = n.parentNode; return n }
      _offset(node, off) {
        if (node.nodeType === 10) throw bad('InvalidNodeTypeError', "a doctype can't hold a range boundary")
        off = off >>> 0
        if (off > nodeLength(node)) throw bad('IndexSizeError', 'offset ' + off + ' is past the end of the node')
        return off
      }
      setStart(node, off) {
        need(arguments.length, 2, 'Range.setStart'); wantNode(node, 'Range.setStart')
        off = this._offset(node, off)
        this._sc = node; this._so = off
        if (rootOf(node) !== rootOf(this._ec) || cmpPoint(node, off, this._ec, this._eo) > 0) { this._ec = node; this._eo = off }
      }
      setEnd(node, off) {
        need(arguments.length, 2, 'Range.setEnd'); wantNode(node, 'Range.setEnd')
        off = this._offset(node, off)
        this._ec = node; this._eo = off
        if (rootOf(node) !== rootOf(this._sc) || cmpPoint(node, off, this._sc, this._so) < 0) { this._sc = node; this._so = off }
      }
      _parentOf(node, what) {
        need(1, 1, what); wantNode(node, what)
        const p = node.parentNode
        if (!p) throw bad('InvalidNodeTypeError', 'the node has no parent')
        return p
      }
      setStartBefore(node) { need(arguments.length, 1, 'Range.setStartBefore'); const p = this._parentOf(node, 'Range.setStartBefore'); this.setStart(p, indexOf(node)) }
      setStartAfter(node) { need(arguments.length, 1, 'Range.setStartAfter'); const p = this._parentOf(node, 'Range.setStartAfter'); this.setStart(p, indexOf(node) + 1) }
      setEndBefore(node) { need(arguments.length, 1, 'Range.setEndBefore'); const p = this._parentOf(node, 'Range.setEndBefore'); this.setEnd(p, indexOf(node)) }
      setEndAfter(node) { need(arguments.length, 1, 'Range.setEndAfter'); const p = this._parentOf(node, 'Range.setEndAfter'); this.setEnd(p, indexOf(node) + 1) }
      collapse(toStart = false) { if (toStart) { this._ec = this._sc; this._eo = this._so } else { this._sc = this._ec; this._so = this._eo } }
      selectNode(node) {
        need(arguments.length, 1, 'Range.selectNode')
        const p = this._parentOf(node, 'Range.selectNode'), i = indexOf(node)
        this._sc = this._ec = p; this._so = i; this._eo = i + 1
      }
      selectNodeContents(node) {
        need(arguments.length, 1, 'Range.selectNodeContents'); wantNode(node, 'Range.selectNodeContents')
        if (node.nodeType === 10) throw bad('InvalidNodeTypeError', "a doctype can't hold a range boundary")
        this._sc = this._ec = node; this._so = 0; this._eo = nodeLength(node)
      }
      compareBoundaryPoints(how, src) {
        need(arguments.length, 2, 'Range.compareBoundaryPoints')
        how = Math.trunc(Number(how)); how = isFinite(how) ? ((how % 65536) + 65536) % 65536 : 0
        if (how > 3) throw bad('NotSupportedError', 'unknown comparison ' + how)
        if (!(src instanceof Range)) throw new TypeError("Range.compareBoundaryPoints: parameter 2 is not of type 'Range'.")
        if (rootOf(this._sc) !== rootOf(src._sc)) throw bad('WrongDocumentError', 'the ranges are in different trees')
        switch (how) {
          case 0: return cmpPoint(this._sc, this._so, src._sc, src._so)
          case 1: return cmpPoint(this._ec, this._eo, src._sc, src._so)
          case 2: return cmpPoint(this._ec, this._eo, src._ec, src._eo)
          default: return cmpPoint(this._sc, this._so, src._ec, src._eo)
        }
      }
      comparePoint(node, off) {
        need(arguments.length, 2, 'Range.comparePoint'); wantNode(node, 'Range.comparePoint')
        if (rootOf(node) !== rootOf(this._sc)) throw bad('WrongDocumentError', 'the node is in a different tree')
        off = this._offset(node, off)
        if (cmpPoint(node, off, this._sc, this._so) < 0) return -1
        if (cmpPoint(node, off, this._ec, this._eo) > 0) return 1
        return 0
      }
      isPointInRange(node, off) {
        need(arguments.length, 2, 'Range.isPointInRange'); wantNode(node, 'Range.isPointInRange')
        if (rootOf(node) !== rootOf(this._sc)) return false
        off = this._offset(node, off)
        return cmpPoint(node, off, this._sc, this._so) >= 0 && cmpPoint(node, off, this._ec, this._eo) <= 0
      }
      intersectsNode(node) {
        need(arguments.length, 1, 'Range.intersectsNode'); wantNode(node, 'Range.intersectsNode')
        if (rootOf(node) !== rootOf(this._sc)) return false
        const p = node.parentNode
        if (!p) return true
        const i = indexOf(node)
        return cmpPoint(p, i, this._ec, this._eo) < 0 && cmpPoint(p, i + 1, this._sc, this._so) > 0
      }
      cloneRange() { const r = new Range(); r._sc = this._sc; r._so = this._so; r._ec = this._ec; r._eo = this._eo; return r }
      detach() {}
      toString() {
        const { _sc: sc, _so: so, _ec: ec, _eo: eo } = this
        if (sc === ec && isTxt(sc)) return sc.data.slice(so, eo)
        let s = isTxt(sc) ? sc.data.slice(so) : ''
        const root = this.commonAncestorContainer
        for (let n = root.firstChild; n; n = nextIn(n, root)) if (isTxt(n) && contained(n, this)) s += n.data
        if (isTxt(ec)) s += ec.data.slice(0, eo)
        return s
      }
      // Where the range collapses to once its contents are taken out.
      _after() {
        const { _sc: sc, _so: so, _ec: ec } = this
        if (inclusiveAncestor(sc, ec)) return [sc, so]
        let ref = sc
        while (ref.parentNode && !inclusiveAncestor(ref.parentNode, ec)) ref = ref.parentNode
        return [ref.parentNode, indexOf(ref) + 1]
      }
      deleteContents() {
        if (this.collapsed) return
        const { _sc: sc, _so: so, _ec: ec, _eo: eo } = this
        if (sc === ec && isCD(sc.nodeType)) { sc.replaceData(so, eo - so, ''); return }
        const remove = [], root = this.commonAncestorContainer
        for (let n = root.firstChild; n;) {
          if (contained(n, this)) { remove.push(n); n = skipIn(n, root) } else n = nextIn(n, root)
        }
        const [nn, no] = this._after()
        if (isCD(sc.nodeType)) sc.replaceData(so, nodeLength(sc) - so, '')
        for (const n of remove) if (n.parentNode) n.parentNode.removeChild(n)
        if (isCD(ec.nodeType)) ec.replaceData(0, eo, '')
        this._sc = this._ec = nn; this._so = this._eo = no
      }
      _copy(extract) {
        const { _sc: sc, _so: so, _ec: ec, _eo: eo } = this
        const frag = (sc.nodeType === 9 ? sc : sc.ownerDocument).createDocumentFragment()
        if (this.collapsed) return frag
        if (sc === ec && isCD(sc.nodeType)) {
          const c = sc.cloneNode(); c.data = sc.substringData(so, eo - so); frag.appendChild(c)
          if (extract) sc.replaceData(so, eo - so, '')
          return frag
        }
        const common = this.commonAncestorContainer
        let first = null, last = null
        if (!inclusiveAncestor(sc, ec)) { first = sc; while (first.parentNode !== common) first = first.parentNode }
        if (!inclusiveAncestor(ec, sc)) { last = ec; while (last.parentNode !== common) last = last.parentNode }
        const inside = []
        for (let c = common.firstChild; c; c = c.nextSibling) if (contained(c, this)) inside.push(c)
        if (inside.some(c => c.nodeType === 10)) throw bad('HierarchyRequestError', "a doctype can't go into a fragment")
        const after = extract ? this._after() : null
        if (first) {
          if (isCD(first.nodeType)) {
            const c = sc.cloneNode(); c.data = sc.substringData(so, nodeLength(sc) - so); frag.appendChild(c)
            if (extract) sc.replaceData(so, nodeLength(sc) - so, '')
          } else {
            const c = first.cloneNode(); frag.appendChild(c)
            c.appendChild(plainRange(sc, so, first, nodeLength(first))._copy(extract))
          }
        }
        for (const c of inside) frag.appendChild(extract ? c : c.cloneNode(true))
        if (last) {
          if (isCD(last.nodeType)) {
            const c = ec.cloneNode(); c.data = ec.substringData(0, eo); frag.appendChild(c)
            if (extract) ec.replaceData(0, eo, '')
          } else {
            const c = last.cloneNode(); frag.appendChild(c)
            c.appendChild(plainRange(last, 0, ec, eo)._copy(extract))
          }
        }
        if (after) { this._sc = this._ec = after[0]; this._so = this._eo = after[1] }
        return frag
      }
      extractContents() { return this._copy(true) }
      cloneContents() { return this._copy(false) }
      insertNode(node) {
        need(arguments.length, 1, 'Range.insertNode'); wantNode(node, 'Range.insertNode')
        const sc = this._sc, t = sc.nodeType
        if (t === 7 || t === 8 || ((t === 3 || t === 4) && !sc.parentNode) || sc === node) throw bad('HierarchyRequestError', "a node can't be inserted there")
        let ref = (t === 3 || t === 4) ? sc : sc.childNodes[this._so] || null
        const parent = ref ? ref.parentNode : sc
        // What insertBefore would refuse, checked before the text is split.
        const nt = node.nodeType
        if (isCD(parent.nodeType) || parent.nodeType === 10 || inclusiveAncestor(node, parent) || nt === 9 || (nt === 10 && parent.nodeType !== 9) || (nt === 3 && parent.nodeType === 9))
          throw bad('HierarchyRequestError', "the node can't be inserted there")
        if ((t === 3 || t === 4)) ref = sc.splitText(this._so)
        if (node === ref) ref = ref.nextSibling
        if (node.parentNode) node.parentNode.removeChild(node)
        let at = ref ? indexOf(ref) : nodeLength(parent)
        at += nt === 11 ? nodeLength(node) : 1
        parent.insertBefore(node, ref)
        if (this.collapsed) { this._ec = parent; this._eo = at }
      }
      surroundContents(np) {
        need(arguments.length, 1, 'Range.surroundContents'); wantNode(np, 'Range.surroundContents')
        const common = this.commonAncestorContainer
        for (let n = this._sc; n !== common; n = n.parentNode) if (!isTxt(n) && !inclusiveAncestor(n, this._ec)) throw bad('InvalidStateError', 'the range partly selects a non-text node')
        for (let n = this._ec; n !== common; n = n.parentNode) if (!isTxt(n) && !inclusiveAncestor(n, this._sc)) throw bad('InvalidStateError', 'the range partly selects a non-text node')
        if (np.nodeType === 9 || np.nodeType === 10 || np.nodeType === 11) throw bad('InvalidNodeTypeError', "that node can't surround a range")
        const frag = this.extractContents()
        while (np.firstChild) np.removeChild(np.firstChild)
        this.insertNode(np)
        np.appendChild(frag)
        this.selectNode(np)
      }
      createContextualFragment(html) {
        const doc = this._sc.nodeType === 9 ? this._sc : this._sc.ownerDocument
        const t = doc.createElement('template'); t.innerHTML = String(html)
        const f = doc.createDocumentFragment()
        const c = t.content || t
        while (c.firstChild) f.appendChild(c.firstChild)
        g.__markScripts(f, false) // unlike innerHTML's, these scripts run when inserted
        return f
      }
      getClientRects() {
        const rects = [], seen = new Set()
        const add = el => { if (!el || seen.has(el)) return; seen.add(el); const r = el.getBoundingClientRect(); if (r.width || r.height) rects.push(r) }
        const { _sc: sc, _ec: ec } = this
        if (isTxt(sc)) add(sc.parentElement)
        const root = this.commonAncestorContainer
        for (let n = root.firstChild; n;) {
          if (contained(n, this)) { if (n.nodeType === 1) add(n); else if (isTxt(n)) add(n.parentElement); n = skipIn(n, root) } else n = nextIn(n, root)
        }
        if (isTxt(ec)) add(ec.parentElement)
        return rects
      }
      getBoundingClientRect() {
        const rs = this.getClientRects()
        if (!rs.length) {
          const el = this._sc.nodeType === 1 ? this._sc : this._sc.parentElement
          const r = el ? el.getBoundingClientRect() : null
          return new DOMRect(r ? r.x : 0, r ? r.y : 0, 0, r ? r.height : 0)
        }
        let l = Infinity, t = Infinity, rr = -Infinity, b = -Infinity
        for (const r of rs) { l = Math.min(l, r.left); t = Math.min(t, r.top); rr = Math.max(rr, r.right); b = Math.max(b, r.bottom) }
        return new DOMRect(l, t, rr - l, b - t)
      }
    }
    for (const [k, v] of [['START_TO_START', 0], ['START_TO_END', 1], ['END_TO_END', 2], ['END_TO_START', 3]]) {
      Object.defineProperty(Range, k, { value: v, enumerable: true })
      Object.defineProperty(Range.prototype, k, { value: v, enumerable: true })
    }
    for (const C of [AbstractRange, StaticRange, Range]) Object.defineProperty(C.prototype, Symbol.toStringTag, { value: C.name, configurable: true })
    g.AbstractRange = AbstractRange
    g.StaticRange = StaticRange
    g.Range = Range
    Document.prototype.createRange = function () { const r = new Range(); r._sc = r._ec = this; return r }

    // One selection per window: a range (or none), and which end is the focus.
    class Selection {
      constructor() { this._r = null; this._back = false }
      get rangeCount() { return this._r ? 1 : 0 }
      get anchorNode() { return this._r ? (this._back ? this._r._ec : this._r._sc) : null }
      get anchorOffset() { return this._r ? (this._back ? this._r._eo : this._r._so) : 0 }
      get focusNode() { return this._r ? (this._back ? this._r._sc : this._r._ec) : null }
      get focusOffset() { return this._r ? (this._back ? this._r._so : this._r._eo) : 0 }
      get isCollapsed() { return !this._r || this._r.collapsed }
      get type() { return !this._r ? 'None' : this._r.collapsed ? 'Caret' : 'Range' }
      get direction() { return !this._r || this._r.collapsed ? 'none' : this._back ? 'backward' : 'forward' }
      getRangeAt(i) { if (!this._r || i >>> 0 !== 0) throw bad('IndexSizeError', 'no range at ' + i); return this._r }
      addRange(r) { need(arguments.length, 1, 'Selection.addRange'); if (!this._r && r instanceof Range && rootOf(r._sc) === rootOf(document)) { this._r = r; this._back = false } }
      removeRange(r) { if (r === this._r) this._r = null; else throw bad('NotFoundError', "the range isn't in this selection") }
      removeAllRanges() { this._r = null }
      empty() { this._r = null }
      collapse(node, off = 0) {
        if (node === null) { this._r = null; return }
        const r = document.createRange(); r.setStart(node, off); this._r = r; this._back = false
      }
      setPosition(node, off = 0) { this.collapse(node, off) }
      collapseToStart() { if (!this._r) throw bad('InvalidStateError', 'nothing is selected'); const r = this._r.cloneRange(); r.collapse(true); this._r = r }
      collapseToEnd() { if (!this._r) throw bad('InvalidStateError', 'nothing is selected'); const r = this._r.cloneRange(); r.collapse(false); this._r = r }
      extend(node, off = 0) {
        if (!this._r) throw bad('InvalidStateError', 'nothing is selected')
        const a = this.anchorNode, ao = this.anchorOffset, r = document.createRange()
        if (rootOf(node) === rootOf(a) && cmpPoint(node, off, a, ao) < 0) { r.setStart(node, off); r.setEnd(a, ao); this._back = true }
        else { r.setStart(a, ao); r.setEnd(node, off); this._back = false }
        this._r = r
      }
      setBaseAndExtent(a, ao, f, fo) { this.collapse(a, ao); this.extend(f, fo) }
      selectAllChildren(node) { const r = document.createRange(); r.selectNodeContents(node); this._r = r; this._back = false }
      deleteFromDocument() { if (this._r) this._r.deleteContents() }
      containsNode(node, partly = false) {
        if (!this._r || rootOf(node) !== rootOf(this._r._sc)) return false
        if (partly) return this._r.intersectsNode(node)
        const p = node.parentNode
        if (!p) return false
        const i = indexOf(node)
        return cmpPoint(p, i, this._r._sc, this._r._so) >= 0 && cmpPoint(p, i + 1, this._r._ec, this._r._eo) <= 0
      }
      getComposedRanges() { return this._r ? [new StaticRange({ startContainer: this._r._sc, startOffset: this._r._so, endContainer: this._r._ec, endOffset: this._r._eo })] : [] }
      modify() {}
      toString() { return this._r ? this._r.toString() : '' }
    }
    g.Selection = Selection
    const selection = new Selection()
    g.getSelection = () => selection

    // ------------------------------------------------ mutation observers
    class MutationRecord {
      constructor() { throw new TypeError('Illegal constructor') }
    }
    // addedNodes and removedNodes: arrays that also answer item().
    const ListProto = Object.create(Array.prototype, { item: { value(i) { return this[i >>> 0] ?? null } } })
    const noNodes = Object.setPrototypeOf([], ListProto)
    function Rec(type, target, name, old, added, removed, prev, next) {
      this.type = type; this.target = target
      this.addedNodes = added ? Object.setPrototypeOf(added, ListProto) : noNodes
      this.removedNodes = removed ? Object.setPrototypeOf(removed, ListProto) : noNodes
      this.previousSibling = prev || null; this.nextSibling = next || null
      this.attributeName = name ?? null; this.attributeNamespace = null; this.oldValue = old ?? null
    }
    Rec.prototype = MutationRecord.prototype
    const notify = () => {
      scheduled = false
      const list = [...pending]
      pending.clear()
      for (const obs of list) {
        const recs = obs.takeRecords()
        if (recs.length) try { obs._cb.call(obs, recs, obs) } catch (e) { reportError(e) }
      }
    }
    // `watchers`: the observed nodes at or above target (the tree works them out).
    // Observers that see the same old value share one record (a page with an
    // observer per component would otherwise make one per observer per change).
    const queueRecord = (type, target, watchers, name, old, added, removed, prev, next) => {
      const who = new Map()
      for (let w = 0; w < watchers.length; w++) {
        const n = watchers[w]
        const regs = observed.get(n)
        if (!regs) continue
        for (let r = 0; r < regs.length; r++) {
          const obs = regs[r].obs, o = regs[r].o
          if (n !== target && !o.subtree) continue
          if (type === 'attributes' && (!o.attributes || (o.attributeFilter && !o.attributeFilter.includes(name)))) continue
          if (type === 'characterData' && !o.characterData) continue
          if (type === 'childList' && !o.childList) continue
          const keep = type === 'attributes' ? o.attributeOldValue : type === 'characterData' ? o.characterDataOldValue : false
          if (keep) who.set(obs, true)
          else if (!who.has(obs)) who.set(obs, false)
        }
      }
      if (!who.size) return
      let plain = null, withOld = null
      for (const [obs, keep] of who) {
        const rec = keep ? (withOld ??= new Rec(type, target, name, old, added, removed, prev, next)) : (plain ??= new Rec(type, target, name, null, added, removed, prev, next))
        obs._records.push(rec)
        pending.add(obs)
      }
      if (!scheduled) { scheduled = true; queueMicrotask(notify) }
    }
    class MutationObserver {
      constructor(cb) {
        if (typeof cb !== 'function') throw new TypeError("MutationObserver: parameter 1 is not of type 'MutationCallback'.")
        Object.defineProperties(this, { _cb: { value: cb }, _records: { value: [], writable: true }, _regs: { value: new Map() } })
      }
      observe(target, opts = {}) {
        need(arguments.length, 1, 'MutationObserver.observe'); wantNode(target, 'MutationObserver.observe')
        let { childList = false, attributes, characterData, subtree = false, attributeOldValue, characterDataOldValue, attributeFilter } = opts || {}
        if ((attributeOldValue !== undefined || attributeFilter !== undefined) && attributes === undefined) attributes = true
        if (characterDataOldValue !== undefined && characterData === undefined) characterData = true
        if (!childList && !attributes && !characterData) throw new TypeError('MutationObserver.observe: one of childList, attributes or characterData must be true')
        if (attributeOldValue && !attributes) throw new TypeError("MutationObserver.observe: attributeOldValue needs attributes")
        if (attributeFilter !== undefined && !attributes) throw new TypeError('MutationObserver.observe: attributeFilter needs attributes')
        if (characterDataOldValue && !characterData) throw new TypeError('MutationObserver.observe: characterDataOldValue needs characterData')
        const o = { childList: !!childList, attributes: !!attributes, characterData: !!characterData, subtree: !!subtree, attributeOldValue: !!attributeOldValue, characterDataOldValue: !!characterDataOldValue, attributeFilter: attributeFilter === undefined ? null : Array.from(attributeFilter, String) }
        // Each observer keeps its registrations by node: many observers on one
        // node (a component each) stay linear.
        const have = this._regs.get(target)
        if (have) { have.o = o; return }
        let regs = observed.get(target)
        if (!regs) observed.set(target, regs = [])
        const reg = { obs: this, o }
        regs.push(reg)
        this._regs.set(target, reg)
        __watchDom(target, 1)
      }
      disconnect() {
        for (const [n, reg] of this._regs) {
          const regs = observed.get(n)
          if (!regs) continue
          const at = regs.indexOf(reg)
          if (at < 0) continue
          regs.splice(at, 1)
          __watchDom(n, -1)
          if (!regs.length) observed.delete(n)
        }
        this._regs.clear()
        this._records = []
      }
      takeRecords() { const r = this._records; this._records = []; return r }
    }
    for (const C of [Selection, MutationObserver, MutationRecord]) Object.defineProperty(C.prototype, Symbol.toStringTag, { value: C.name, configurable: true })
    g.MutationObserver = MutationObserver
    g.MutationRecord = MutationRecord
    g.WebKitMutationObserver = MutationObserver

    // The tree changed: move live ranges' boundaries, and tell observers
    // (one childList record per operation, as the DOM groups them).
    g.__domChanged = list => {
      if (g.__ceChanged) g.__ceChanged(list)
      if (g.__slotsChanged) g.__slotsChanged(list)
      const out = [], accs = new Map()
      for (const r of list) {
        const k = r[0]
        if (k === 0 || k === 1) {
          const [, parent, node, index, prev, next, w] = r
          // While the removed node is still out of a connected parent's tree, a
          // boundary that's connected can't be inside it (a moved node is back in, though).
          const conn = k === 0 && liveRanges.size && parent.isConnected && !node.isConnected
          const inside = n => (!conn || !n.isConnected) && inclusiveAncestor(node, n)
          if (k === 0 && g.__iteratorsRemoved) g.__iteratorsRemoved(parent, node, prev, next)
          for (const R of liveRanges) {
            if (k === 0) {
              if (inside(R._sc)) { R._sc = parent; R._so = index } else if (R._sc === parent && R._so > index) R._so--
              if (inside(R._ec)) { R._ec = parent; R._eo = index } else if (R._ec === parent && R._eo > index) R._eo--
            } else {
              if (R._sc === parent && R._so > index) R._so++
              if (R._ec === parent && R._eo > index) R._eo++
            }
          }
          if (!w.length) continue
          const a = accs.get(parent)
          const merges = a && (k === 0
            ? (a.added.length === 0 && index === a.at) || (a.removed.length === 0 && index === a.last + 1)
            : (a.added.length === 0 && index === a.at) || (a.added.length > 0 && index === a.last + 1))
          if (merges) {
            if (k === 0) { a.removed.push(node); a.next = next }
            else { if (a.removed.length === 0 || a.added.length > 0 && a.lastKind === 1) a.next = next; a.added.push(node); a.last = index }
            a.lastKind = k
          } else {
            const acc = { kind: 'childList', parent, w, added: k ? [node] : [], removed: k ? [] : [node], prev, next, at: index, last: index, lastKind: k }
            accs.set(parent, acc)
            out.push(acc)
          }
        } else if (k === 3) {
          const [, node, old, w] = r
          const h = cdHint && cdHint[0] === node ? cdHint : [node, 0, old.length, node.data.length]
          const [, off, count, len] = h
          for (const R of liveRanges) {
            if (R._sc === node && R._so > off) R._so = R._so <= off + count ? off : R._so + len - count
            if (R._ec === node && R._eo > off) R._eo = R._eo <= off + count ? off : R._eo + len - count
          }
          if (w.length) out.push({ kind: 'characterData', node, old, w })
        } else if (r[4].length) out.push({ kind: 'attributes', node: r[1], name: r[2], old: r[3], w: r[4] })
      }
      for (const o of out) {
        if (o.kind === 'childList') queueRecord('childList', o.parent, o.w, null, null, o.added, o.removed, o.prev, o.next)
        else queueRecord(o.kind, o.node, o.w, o.name, o.old)
      }
    }

    // Character data edits say exactly what they replaced, so ranges inside move as the DOM says.
    const CD = g.CharacterData.prototype
    const replaceData = CD.replaceData
    CD.replaceData = function (off, count, data) {
      need(arguments.length, 3, 'CharacterData.replaceData')
      const len = this.data.length
      off = off >>> 0
      if (off > len) throw bad('IndexSizeError', 'offset ' + off + ' is past the end')
      count = Math.min(count >>> 0, len - off)
      const prev = cdHint
      cdHint = [this, off, count, String(data).length]
      try { replaceData.call(this, off, count, data) } finally { cdHint = prev }
    }
    CD.appendData = function (data) { need(arguments.length, 1, 'CharacterData.appendData'); this.replaceData(this.data.length, 0, String(data)) }
    g.Text.prototype.splitText = function (off) {
      need(arguments.length, 1, 'Text.splitText')
      off = off >>> 0
      const d = this.data
      if (off > d.length) throw bad('IndexSizeError', 'offset ' + off + ' is past the end')
      const rest = (this.ownerDocument || document).createTextNode(d.slice(off))
      const parent = this.parentNode
      if (parent) {
        parent.insertBefore(rest, this.nextSibling)
        const i = indexOf(this)
        for (const R of liveRanges) {
          if (R._sc === this && R._so > off) { R._sc = rest; R._so -= off }
          if (R._ec === this && R._eo > off) { R._ec = rest; R._eo -= off }
          if (R._sc === parent && R._so === i + 1) R._so++
          if (R._ec === parent && R._eo === i + 1) R._eo++
        }
      }
      this.replaceData(off, d.length - off, '')
      return rest
    }
  }

  // ---------------------------------------------------------------- reflected attributes
  // HTML's IDL attributes that reflect content attributes, per interface:
  // [prop, type, attribute name (when not the lower-cased prop), extra]. Types:
  // s string, sn string ([LegacyNullToEmptyString]), u URL, b boolean, l long,
  // ul unsigned long, lul unsigned long > 0, cl clamped [min, max], d double,
  // e enumerated {k: keywords, m: missing default, i: invalid default, n: nullable}, t DOMTokenList.
  const REF = { k: ['', 'no-referrer', 'no-referrer-when-downgrade', 'same-origin', 'origin', 'strict-origin', 'origin-when-cross-origin', 'strict-origin-when-cross-origin', 'unsafe-url'] }
  const CORS = { k: ['anonymous', 'use-credentials'], m: null, i: 'anonymous', n: true }
  const LOADING = { k: ['lazy', 'eager'], m: 'eager', i: 'eager' }
  const ENCTYPE = { k: ['application/x-www-form-urlencoded', 'multipart/form-data', 'text/plain'], m: 'application/x-www-form-urlencoded', i: 'application/x-www-form-urlencoded' }
  const FMETHOD = { k: ['get', 'post', 'dialog'], m: 'get', i: 'get' }
  const CELL = [['align', 's'], ['ch', 's', 'char'], ['chOff', 's', 'charoff'], ['vAlign', 's']]
  const LINK = [['target', 's'], ['download', 's'], ['ping', 's'], ['rel', 's'], ['relList', 't', 'rel'], ['hreflang', 's'], ['type', 's'], ['referrerPolicy', 'e', 0, REF]]
  const REFLECT = {
    HTMLElement: [['title', 's'], ['lang', 's'], ['accessKey', 's'], ['dir', 'e', 0, { k: ['ltr', 'rtl', 'auto'] }], ['hidden', 'b'], ['inert', 'b'], ['autofocus', 'b'],
      ['enterKeyHint', 'e', 0, { k: ['enter', 'done', 'go', 'next', 'previous', 'search', 'send'] }],
      ['inputMode', 'e', 0, { k: ['none', 'text', 'tel', 'url', 'email', 'numeric', 'decimal', 'search'] }]],
    HTMLAnchorElement: LINK.concat([['coords', 's'], ['charset', 's'], ['name', 's'], ['rev', 's'], ['shape', 's']]),
    HTMLAreaElement: LINK.concat([['alt', 's'], ['coords', 's'], ['shape', 's'], ['noHref', 'b']]),
    HTMLBaseElement: [['target', 's']],
    HTMLQuoteElement: [['cite', 'u']],
    HTMLModElement: [['cite', 'u'], ['dateTime', 's']],
    HTMLBodyElement: [['text', 'sn'], ['link', 'sn'], ['vLink', 'sn', 'vlink'], ['aLink', 'sn', 'alink'], ['bgColor', 'sn', 'bgcolor'], ['background', 's']],
    HTMLBRElement: [['clear', 's']],
    HTMLButtonElement: [['disabled', 'b'], ['formAction', 'u', 'formaction'], ['formEnctype', 'e', 'formenctype', Object.assign({}, ENCTYPE, { m: '' })],
      ['formMethod', 'e', 'formmethod', Object.assign({}, FMETHOD, { m: '' })], ['formNoValidate', 'b', 'formnovalidate'], ['formTarget', 's', 'formtarget'],
      ['name', 's'], ['type', 'e', 0, { k: ['submit', 'reset', 'button'], m: 'submit', i: 'submit' }], ['value', 's']],
    // HTMLCanvasElement's width and height stay native: setting them clears the canvas.
    HTMLDataElement: [['value', 's']],
    HTMLDetailsElement: [['open', 'b'], ['name', 's']],
    HTMLDialogElement: [['open', 'b']],
    HTMLDivElement: [['align', 's']],
    HTMLDListElement: [['compact', 'b']],
    HTMLDirectoryElement: [['compact', 'b']],
    HTMLMenuElement: [['compact', 'b']],
    HTMLEmbedElement: [['src', 'u'], ['type', 's'], ['width', 's'], ['height', 's'], ['align', 's'], ['name', 's']],
    HTMLFieldSetElement: [['disabled', 'b'], ['name', 's']],
    HTMLFontElement: [['color', 'sn'], ['face', 's'], ['size', 's']],
    HTMLFormElement: [['acceptCharset', 's', 'accept-charset'], ['autocomplete', 'e', 0, { k: ['on', 'off'], m: 'on', i: 'on' }], ['enctype', 'e', 0, ENCTYPE],
      ['encoding', 'e', 'enctype', ENCTYPE], ['method', 'e', 0, FMETHOD], ['name', 's'], ['noValidate', 'b', 'novalidate'], ['target', 's'], ['rel', 's'], ['relList', 't', 'rel']],
    HTMLHeadingElement: [['align', 's']],
    HTMLHRElement: [['align', 's'], ['color', 's'], ['noShade', 'b', 'noshade'], ['size', 's'], ['width', 's']],
    HTMLHtmlElement: [['version', 's']],
    HTMLIFrameElement: [['src', 'u'], ['srcdoc', 's'], ['name', 's'], ['sandbox', 't'], ['allow', 's'], ['allowFullscreen', 'b', 'allowfullscreen'], ['width', 's'], ['height', 's'],
      ['referrerPolicy', 'e', 0, REF], ['loading', 'e', 0, LOADING], ['align', 's'], ['scrolling', 's'], ['frameBorder', 's', 'frameborder'], ['longDesc', 'u', 'longdesc'],
      ['marginHeight', 'sn', 'marginheight'], ['marginWidth', 'sn', 'marginwidth']],
    HTMLImageElement: [['alt', 's'], ['src', 'u'], ['srcset', 's'], ['sizes', 's'], ['crossOrigin', 'e', 'crossorigin', CORS], ['useMap', 's', 'usemap'], ['isMap', 'b', 'ismap'],
      ['referrerPolicy', 'e', 0, REF], ['decoding', 'e', 0, { k: ['sync', 'async', 'auto'], m: 'auto', i: 'auto' }], ['loading', 'e', 0, LOADING], ['name', 's'],
      ['lowsrc', 'u'], ['align', 's'], ['hspace', 'ul'], ['vspace', 'ul'], ['longDesc', 'u', 'longdesc'], ['border', 'sn']],
    HTMLInputElement: [['accept', 's'], ['alt', 's'], ['defaultChecked', 'b', 'checked'], ['dirName', 's', 'dirname'], ['disabled', 'b'], ['formAction', 'u', 'formaction'],
      ['formNoValidate', 'b', 'formnovalidate'], ['formTarget', 's', 'formtarget'], ['height', 'ul'], ['max', 's'], ['min', 's'], ['multiple', 'b'], ['name', 's'],
      ['pattern', 's'], ['placeholder', 's'], ['readOnly', 'b', 'readonly'], ['required', 'b'], ['size', 'lul', 0, 20], ['src', 'u'], ['step', 's'],
      ['type', 'e', 0, { k: ['hidden', 'text', 'search', 'tel', 'url', 'email', 'password', 'date', 'month', 'week', 'time', 'datetime-local', 'number', 'range', 'color', 'checkbox', 'radio', 'file', 'submit', 'image', 'reset', 'button'], m: 'text', i: 'text' }],
      ['defaultValue', 's', 'value'], ['width', 'ul'], ['align', 's'], ['useMap', 's', 'usemap'],
      ['formEnctype', 'e', 'formenctype', Object.assign({}, ENCTYPE, { m: '' })], ['formMethod', 'e', 'formmethod', Object.assign({}, FMETHOD, { m: '' })]],
    HTMLMarqueeElement: [['behavior', 's'], ['bgColor', 's', 'bgcolor'], ['direction', 's'], ['height', 's'], ['hspace', 'ul'], ['scrollAmount', 'ul', 'scrollamount', 6],
      ['scrollDelay', 'ul', 'scrolldelay', 85], ['trueSpeed', 'b', 'truespeed'], ['vspace', 'ul'], ['width', 's']],
    HTMLFrameElement: [['name', 's'], ['scrolling', 's'], ['src', 'u'], ['frameBorder', 's', 'frameborder'], ['longDesc', 'u', 'longdesc'], ['noResize', 'b', 'noresize'],
      ['marginHeight', 'sn', 'marginheight'], ['marginWidth', 'sn', 'marginwidth']],
    HTMLFrameSetElement: [['cols', 's'], ['rows', 's']],
    HTMLLabelElement: [['htmlFor', 's', 'for']],
    HTMLLegendElement: [['align', 's']],
    HTMLLIElement: [['value', 'l'], ['type', 's']],
    HTMLLinkElement: [['href', 'u'], ['crossOrigin', 'e', 'crossorigin', CORS], ['rel', 's'], ['relList', 't', 'rel'], ['media', 's'], ['integrity', 's'], ['hreflang', 's'],
      ['type', 's'], ['sizes', 't'], ['referrerPolicy', 'e', 0, REF], ['charset', 's'], ['rev', 's'], ['target', 's'], ['imageSrcset', 's', 'imagesrcset'],
      ['imageSizes', 's', 'imagesizes'], ['blocking', 't'],
      ['as', 'e', 0, { k: ['fetch', 'audio', 'document', 'embed', 'font', 'image', 'manifest', 'object', 'report', 'script', 'sharedworker', 'style', 'track', 'video', 'worker', 'xslt'], m: '', i: '' }]],
    HTMLMapElement: [['name', 's']],
    HTMLMetaElement: [['name', 's'], ['httpEquiv', 's', 'http-equiv'], ['content', 's'], ['media', 's'], ['scheme', 's']],
    HTMLObjectElement: [['data', 'u'], ['type', 's'], ['name', 's'], ['useMap', 's', 'usemap'], ['width', 's'], ['height', 's'], ['align', 's'], ['archive', 's'], ['code', 's'],
      ['declare', 'b'], ['hspace', 'ul'], ['standby', 's'], ['vspace', 'ul'], ['codeBase', 'u', 'codebase'], ['codeType', 's', 'codetype'], ['border', 'sn']],
    HTMLOListElement: [['reversed', 'b'], ['start', 'l', 0, 1], ['type', 's'], ['compact', 'b']],
    HTMLOptGroupElement: [['disabled', 'b'], ['label', 's']],
    HTMLOptionElement: [['disabled', 'b'], ['defaultSelected', 'b', 'selected']],
    HTMLProgressElement: [['max', 'dp', 0, 1]],
    HTMLMeterElement: ['value', 'min', 'max', 'low', 'high', 'optimum'].map(p => [p, 'dm']),
    HTMLOutputElement: [['htmlFor', 't', 'for'], ['name', 's']],
    HTMLParagraphElement: [['align', 's']],
    HTMLParamElement: [['name', 's'], ['value', 's'], ['type', 's'], ['valueType', 's', 'valuetype']],
    HTMLPreElement: [['width', 'l']],
    HTMLScriptElement: [['src', 'u'], ['type', 's'], ['noModule', 'b', 'nomodule'], ['defer', 'b'], ['crossOrigin', 'e', 'crossorigin', CORS], ['integrity', 's'],
      ['referrerPolicy', 'e', 0, REF], ['charset', 's'], ['event', 's'], ['htmlFor', 's', 'for'], ['blocking', 't']],
    HTMLSelectElement: [['disabled', 'b'], ['multiple', 'b'], ['name', 's'], ['required', 'b'], ['size', 'ul', 0, 0]],
    HTMLSlotElement: [['name', 's']],
    HTMLSourceElement: [['src', 'u'], ['type', 's'], ['srcset', 's'], ['sizes', 's'], ['media', 's'], ['width', 'ul'], ['height', 'ul']],
    HTMLStyleElement: [['media', 's'], ['type', 's'], ['blocking', 't']],
    HTMLTableElement: [['align', 's'], ['border', 's'], ['frame', 's'], ['rules', 's'], ['summary', 's'], ['width', 's'], ['bgColor', 'sn', 'bgcolor'],
      ['cellPadding', 'sn', 'cellpadding'], ['cellSpacing', 'sn', 'cellspacing']],
    HTMLTableCaptionElement: [['align', 's']],
    HTMLTableColElement: [['span', 'cl', 0, [1, 1000, 1]], ['width', 's']].concat(CELL),
    HTMLTableSectionElement: CELL,
    HTMLTableRowElement: CELL.concat([['bgColor', 'sn', 'bgcolor']]),
    HTMLTableCellElement: [['colSpan', 'cl', 'colspan', [1, 1000, 1]], ['rowSpan', 'cl', 'rowspan', [0, 65534, 1]], ['headers', 's'], ['abbr', 's'],
      ['scope', 'e', 0, { k: ['row', 'col', 'rowgroup', 'colgroup'] }], ['axis', 's'], ['height', 's'], ['width', 's'], ['noWrap', 'b', 'nowrap'],
      ['bgColor', 'sn', 'bgcolor']].concat(CELL),
    HTMLTextAreaElement: [['cols', 'lul', 0, 20], ['dirName', 's', 'dirname'], ['disabled', 'b'], ['name', 's'], ['placeholder', 's'], ['readOnly', 'b', 'readonly'],
      ['required', 'b'], ['rows', 'lul', 0, 2], ['wrap', 's']],
    HTMLTimeElement: [['dateTime', 's', 'datetime']],
    HTMLTrackElement: [['kind', 'e', 0, { k: ['subtitles', 'captions', 'descriptions', 'chapters', 'metadata'], m: 'subtitles', i: 'metadata' }], ['src', 'u'],
      ['srclang', 's'], ['label', 's'], ['default', 'b']],
    HTMLUListElement: [['compact', 'b'], ['type', 's']],
    HTMLVideoElement: [['width', 'ul'], ['height', 'ul'], ['poster', 'u'], ['playsInline', 'b', 'playsinline']],
  }
  for (const m of ['HTMLVideoElement', 'HTMLAudioElement']) REFLECT[m] = (REFLECT[m] || []).concat([['src', 'u'], ['crossOrigin', 'e', 'crossorigin', CORS],
    ['autoplay', 'b'], ['loop', 'b'], ['controls', 'b'], ['defaultMuted', 'b', 'muted'],
    ['preload', 'e', 0, { k: ['none', 'metadata', 'auto'], m: 'metadata', i: 'metadata', a: { '': 'auto' } }], ['loading', 'e', 0, LOADING]])
  {
    const MAX = 2147483647
    const lower = v => v.replace(/[A-Z]/g, c => c.toLowerCase())
    // HTML's rules for parsing integers (and non-negative ones), and floating-point numbers.
    const int = v => { const m = /^[\t\n\f\r ]*([-+]?)([0-9]+)/.exec(v); return m ? (m[1] === '-' ? -1 : 1) * Number(m[2]) + 0 : null }
    const float = v => { const m = /^[\t\n\f\r ]*(-?(?:[0-9]+(?:\.[0-9]+)?|\.[0-9]+)(?:[eE][-+]?[0-9]+)?)/.exec(v); if (!m) return null; const n = Number(m[1]); return isFinite(n) ? (n === 0 ? 0 : n) : null }
    const str = (el, a) => { const v = el.getAttribute(a); return v === null ? '' : v }
    const kinds = {
      s: (a) => ({ get() { return str(this, a) }, set(v) { this.setAttribute(a, String(v)) } }),
      sn: (a) => ({ get() { return str(this, a) }, set(v) { this.setAttribute(a, v === null ? '' : String(v)) } }),
      u: (a) => ({
        get() { const v = this.getAttribute(a); if (v === null) return ''; try { return new URL(v, document.baseURI).href } catch (e) { return v } },
        set(v) { this.setAttribute(a, String(v)) },
      }),
      b: (a) => ({ get() { return this.hasAttribute(a) }, set(v) { if (v) this.setAttribute(a, ''); else this.removeAttribute(a) } }),
      l: (a, def = 0) => ({
        get() { const n = int(str(this, a)); return n === null || n < -MAX - 1 || n > MAX ? def : n },
        set(v) { this.setAttribute(a, String(+v | 0)) },
      }),
      ul: (a, def = 0) => ({
        get() { const n = int(str(this, a)); return n === null || n < 0 || n > MAX ? def : n },
        set(v) { let n = +v >>> 0; if (n > MAX) n = def; this.setAttribute(a, String(n)) },
      }),
      lul: (a, def = 1) => ({
        get() { const n = int(str(this, a)); return n === null || n <= 0 || n > MAX ? def : n },
        set(v) { let n = +v >>> 0; if (n === 0) throw new DOMException('the value must be greater than zero', 'IndexSizeError'); if (n > MAX) n = def; this.setAttribute(a, String(n)) },
      }),
      cl: (a, [min, max, def]) => ({
        get() { const n = int(str(this, a)); return n === null || n < 0 ? def : Math.min(max, Math.max(min, n)) },
        set(v) { let n = +v >>> 0; if (n > MAX) n = def; this.setAttribute(a, String(n)) },
      }),
      d: (a, def = 0) => ({
        get() { const n = float(str(this, a)); return n === null ? def : n },
        set(v) { const n = +v; if (!isFinite(n)) throw new TypeError('the value must be finite'); this.setAttribute(a, String(n)) },
      }),
      // A double limited to positive numbers: others are ignored on setting.
      dp: (a, def = 1) => ({
        get() { const n = float(str(this, a)); return n === null || n <= 0 ? def : n },
        set(v) { const n = +v; if (!isFinite(n)) throw new TypeError('the value must be finite'); if (n > 0) this.setAttribute(a, String(n)) },
      }),
      // A meter's numbers, each kept within the others as HTML says.
      dm: (a) => ({
        get() {
          const num = (k, d) => { const n = float(str(this, k)); return n === null ? d : n }
          const min = num('min', 0), max = Math.max(min, num('max', 1))
          const within = n => Math.min(max, Math.max(min, n))
          if (a === 'min') return min
          if (a === 'max') return max
          if (a === 'value') return within(num('value', 0))
          if (a === 'optimum') return within(num('optimum', (min + max) / 2))
          const low = within(num('low', min))
          return a === 'low' ? low : Math.max(low, within(num('high', max)))
        },
        set(v) { const n = +v; if (!isFinite(n)) throw new TypeError('the value must be finite'); this.setAttribute(a, String(n)) },
      }),
      e: (a, spec) => ({
        get() {
          const v = this.getAttribute(a)
          if (v === null) return spec.m === undefined ? '' : spec.m
          const k = lower(v)
          if (spec.a && k in spec.a) return spec.a[k]
          if (spec.k.includes(k)) return k
          return spec.i === undefined ? '' : spec.i
        },
        set(v) { if (spec.n && v == null) this.removeAttribute(a); else this.setAttribute(a, String(v)) },
      }),
      t: (a) => ({ get() { return __tokenList(this, a) }, set(v) { this.setAttribute(a, String(v)) } }),
      // A long limited to non-negative numbers (maxLength, minLength).
      ll: (a, def = -1) => ({
        get() { const n = int(str(this, a)); return n === null || n < 0 || n > MAX ? def : n },
        set(v) { const n = +v | 0; if (n < 0) throw new DOMException('the value must not be negative', 'IndexSizeError'); this.setAttribute(a, String(n)) },
      }),
      // A nullable DOMString (role and the ARIA attributes).
      ns: (a) => ({ get() { return this.getAttribute(a) }, set(v) { if (v == null) this.removeAttribute(a); else this.setAttribute(a, String(v)) } }),
    }
    // tabIndex: 0 for elements that take focus by default, -1 for the rest.
    const focusable = el => {
      const t = el.localName
      if (el.namespaceURI === 'http://www.w3.org/2000/svg') return t === 'a' && (el.hasAttribute('href') || el.hasAttribute('xlink:href'))
      if ((t === 'a' || t === 'area') && el.hasAttribute('href')) return true
      if (['button', 'frame', 'iframe', 'input', 'object', 'select', 'textarea'].includes(t)) return true
      if (t === 'summary' && el.parentNode && el.parentNode.localName === 'details' && Array.prototype.find.call(el.parentNode.children, c => c.localName === 'summary') === el) return true
      return el.isContentEditable === true
    }
    const tabIndex = {
      get() { const n = int(str(this, 'tabindex')); return n === null || n < -MAX - 1 || n > MAX ? (focusable(this) ? 0 : -1) : n },
      set(v) { this.setAttribute('tabindex', String(+v | 0)) },
    }
    for (const C of [g.HTMLElement, g.SVGElement, g.MathMLElement]) if (C) Object.defineProperty(C.prototype, 'tabIndex', { get: tabIndex.get, set: tabIndex.set, configurable: true, enumerable: true })
    for (const C of ['HTMLInputElement', 'HTMLTextAreaElement']) REFLECT[C] = (REFLECT[C] || []).concat([['maxLength', 'll'], ['minLength', 'll']])
    // ARIA reflection (ARIAMixin), on every element.
    REFLECT.Element = [['role', 'ns'], ...('ActiveDescendant Atomic AutoComplete BrailleLabel BrailleRoleDescription Busy Checked ColCount ColIndex ColIndexText ColSpan Current ' +
      'Description Disabled Expanded HasPopup Hidden Invalid KeyShortcuts Label Level Live Modal MultiLine MultiSelectable Orientation Placeholder PosInSet Pressed ReadOnly ' +
      'Relevant Required RoleDescription RowCount RowIndex RowIndexText RowSpan Selected SetSize Sort ValueMax ValueMin ValueNow ValueText').split(' ')
      .filter(n => n !== 'ActiveDescendant').map(n => ['aria' + n, 'ns', 'aria-' + n.toLowerCase()])]
    // Native accessors that already reflect the attribute exactly stay as they
    // are (not a native width or height, which is a number where these are strings).
    const plain = { s: 1, u: 1, b: 1 }
    for (const iface in REFLECT) {
      const C = g[iface]
      if (!C || !C.prototype) continue
      for (const [prop, type, attrName, extra] of REFLECT[iface]) {
        if (plain[type] && prop !== 'width' && prop !== 'height' && Object.getOwnPropertyDescriptor(C.prototype, prop)) continue
        const d = kinds[type](attrName || prop.toLowerCase(), extra)
        Object.defineProperty(C.prototype, prop, { get: d.get, set: d.set, configurable: true, enumerable: true })
      }
    }
    // text: script's and title's child text, a link's text content, an
    // option's text with its white space collapsed; setting it replaces the text.
    {
      const childText = el => Array.prototype.filter.call(el.childNodes, n => n.nodeType === 3).map(n => n.data).join('')
      const text = (C, get) => { if (C) Object.defineProperty(C.prototype, 'text', { get, set(v) { this.textContent = String(v) }, configurable: true, enumerable: true }) }
      text(g.HTMLScriptElement, function () { return childText(this) })
      text(g.HTMLTitleElement, function () { return childText(this) })
      text(g.HTMLAnchorElement, function () { return this.textContent })
      text(g.HTMLOptionElement, function () { return this.textContent.replace(/[\t\n\f\r ]+/g, ' ').replace(/^ | $/g, '') })
    }
    // An option's label: its label attribute, or else its text.
    Object.defineProperty(g.HTMLOptionElement.prototype, 'label', {
      get() { const v = this.getAttribute('label'); return v === null ? this.text : v },
      set(v) { this.setAttribute('label', String(v)) },
      configurable: true, enumerable: true,
    })
    // nonce: setting it keeps the value away from the attribute (so style
    // selectors can't read it back); changing the attribute takes over again.
    const nonces = new WeakMap()
    const nonce = {
      get() { const e = nonces.get(this), at = this.getAttribute('nonce'); return e && e[1] === at ? e[0] : at === null ? '' : at },
      set(v) { nonces.set(this, [String(v), this.getAttribute('nonce')]) },
    }
    for (const C of [g.HTMLElement, g.SVGElement, g.MathMLElement]) if (C) Object.defineProperty(C.prototype, 'nonce', { get: nonce.get, set: nonce.set, configurable: true, enumerable: true })
  }

  // ---------------------------------------------------------------- performance
  // High Resolution Time, User Timing (marks and measures), Navigation Timing
  // (both levels), paint entries and PerformanceObserver. The document arrives
  // whole before scripts run, so the network phases take no time.
  {
    const t0 = Date.now()
    const now = () => Date.now() - t0
    const illegal = () => { throw new TypeError('Illegal constructor') }
    const json = (o, keys) => { const r = {}; for (const k of keys) r[k] = o[k]; return r }
    const ENTRY = ['name', 'entryType', 'startTime', 'duration']
    class PerformanceEntry {
      constructor() { illegal() }
      get name() { return this._n } get entryType() { return this._t } get startTime() { return this._s } get duration() { return this._d }
      toJSON() { return json(this, ENTRY) }
    }
    const entry = (C, name, type, start, dur, extra) => Object.assign(Object.create(C.prototype), { _n: name, _t: type, _s: start, _d: dur }, extra)
    const entries = [] // marks and measures, in the order made
    const observers = new Set()
    const queueTo = (o, e) => {
      o._queue.push(e)
      if (!o._due) { o._due = true; setTimeout(() => { o._due = false; const q = o._queue.splice(0); if (q.length && o._on) o._cb.call(o, new PerformanceObserverEntryList(q), o) }, 0) }
    }
    const report = e => { for (const o of observers) if (o._types.has(e.entryType)) queueTo(o, e) }
    const dict = (v, what) => {
      if (v === undefined || v === null) return {}
      if (typeof v !== 'object' && typeof v !== 'function') throw new TypeError(`${what} must be an object`)
      return v
    }
    const time = (v, what) => {
      const n = Number(v)
      if (!Number.isFinite(n)) throw new TypeError(`${what} must be a finite number`)
      if (n < 0) throw new TypeError(`${what} can't be negative`)
      return n
    }
    class PerformanceMark extends PerformanceEntry {
      constructor(name, opts = {}) {
        if (!arguments.length) throw new TypeError("PerformanceMark: 1 argument required, but only 0 present.")
        name = String(name)
        if (name in TIMING_KEYS) throw new DOMException(`'${name}' is part of the PerformanceTiming interface, and cannot be used as a mark name.`, 'SyntaxError')
        const o = dict(opts, 'PerformanceMark: the options')
        const start = o.startTime === undefined ? now() : time(o.startTime, 'startTime')
        const detail = o.detail === undefined ? null : structuredClone(o.detail)
        return entry(new.target || PerformanceMark, name, 'mark', start, 0, { _detail: detail })
      }
      get detail() { return this._detail }
    }
    class PerformanceMeasure extends PerformanceEntry { get detail() { return this._detail } }
    class PerformanceNavigationTiming extends PerformanceEntry {}
    class PerformancePaintTiming extends PerformanceEntry {}
    class PerformanceResourceTiming extends PerformanceEntry {}
    Object.setPrototypeOf(PerformanceNavigationTiming.prototype, PerformanceResourceTiming.prototype)
    Object.setPrototypeOf(PerformanceNavigationTiming, PerformanceResourceTiming)

    // Navigation Timing: when each phase happened (0 while still to come).
    const at = { navigationStart: t0, fetchStart: t0, domainLookupStart: t0, domainLookupEnd: t0, connectStart: t0, connectEnd: t0, secureConnectionStart: 0,
      requestStart: t0, responseStart: t0, responseEnd: t0, domLoading: t0, domInteractive: 0, domContentLoadedEventStart: 0, domContentLoadedEventEnd: 0,
      domComplete: 0, loadEventStart: 0, loadEventEnd: 0, unloadEventStart: 0, unloadEventEnd: 0, redirectStart: 0, redirectEnd: 0 }
    const TIMING_KEYS = Object.setPrototypeOf(Object.fromEntries(Object.keys(at).map(k => [k, 1])), null)
    class PerformanceTiming { constructor() { illegal() } toJSON() { return json(this, Object.keys(at)) } }
    for (const k of Object.keys(at)) Object.defineProperty(PerformanceTiming.prototype, k, { get() { return at[k] }, enumerable: true, configurable: true })
    class PerformanceNavigation { constructor() { illegal() } get type() { return 0 } get redirectCount() { return 0 } toJSON() { return { type: 0, redirectCount: 0 } } }
    Object.assign(PerformanceNavigation, { TYPE_NAVIGATE: 0, TYPE_RELOAD: 1, TYPE_BACK_FORWARD: 2, TYPE_RESERVED: 255 })
    Object.assign(PerformanceNavigation.prototype, { TYPE_NAVIGATE: 0, TYPE_RELOAD: 1, TYPE_BACK_FORWARD: 2, TYPE_RESERVED: 255 })
    const timing = Object.create(PerformanceTiming.prototype), navigation = Object.create(PerformanceNavigation.prototype)
    const rel = k => (at[k] ? at[k] - t0 : 0)
    const NAV = ['initiatorType', 'nextHopProtocol', 'workerStart', 'redirectStart', 'redirectEnd', 'fetchStart', 'domainLookupStart', 'domainLookupEnd', 'connectStart',
      'connectEnd', 'secureConnectionStart', 'requestStart', 'responseStart', 'responseEnd', 'transferSize', 'encodedBodySize', 'decodedBodySize',
      'unloadEventStart', 'unloadEventEnd', 'domInteractive', 'domContentLoadedEventStart', 'domContentLoadedEventEnd', 'domComplete', 'loadEventStart', 'loadEventEnd',
      'type', 'redirectCount']
    const nav = entry(PerformanceNavigationTiming, String(location.href), 'navigation', 0, 0, {})
    const fixed = { initiatorType: 'navigation', nextHopProtocol: '', workerStart: 0, transferSize: 0, encodedBodySize: 0, decodedBodySize: 0, type: 'navigate', redirectCount: 0,
      renderBlockingStatus: 'non-blocking', deliveryType: '', responseStatus: 200, activationStart: 0, criticalCHRestart: 0, firstInterimResponseStart: 0 }
    for (const k of NAV.concat(Object.keys(fixed))) {
      if (k in fixed) Object.defineProperty(PerformanceResourceTiming.prototype, k, { get() { return fixed[k] }, configurable: true, enumerable: true })
    }
    for (const k of NAV) if (!(k in fixed)) Object.defineProperty(PerformanceNavigationTiming.prototype, k, { get() { return rel(k) }, configurable: true, enumerable: true })
    Object.defineProperty(PerformanceNavigationTiming.prototype, 'duration', { get() { return rel('loadEventEnd') }, configurable: true, enumerable: true })
    PerformanceNavigationTiming.prototype.toJSON = function () { return json(this, ENTRY.concat(NAV)) }
    Object.defineProperty(PerformanceResourceTiming.prototype, 'serverTiming', { get() { return [] }, configurable: true, enumerable: true })
    const paints = []
    const mark = (k, both) => { at[k] = Date.now(); if (both) at[both] = at[k] }
    document.addEventListener('readystatechange', () => { if (!at.domInteractive) mark('domInteractive') })
    document.addEventListener('DOMContentLoaded', () => { mark('domContentLoadedEventStart'); setTimeout(() => mark('domContentLoadedEventEnd'), 0) })
    g.addEventListener('load', () => {
      mark('domComplete', 'loadEventStart')
      if (!at.domInteractive) mark('domInteractive')
      setTimeout(() => {
        mark('loadEventEnd')
        if (!at.domContentLoadedEventEnd) at.domContentLoadedEventEnd = at.loadEventEnd
        report(nav)
        // The page is first painted once it has loaded.
        if (!paints.length) for (const n of ['first-paint', 'first-contentful-paint']) { const p = entry(PerformancePaintTiming, n, 'paint', at.domComplete - t0, 0, {}); paints.push(p); report(p) }
      }, 0)
    })

    const all = () => {
      const out = [nav, ...paints, ...entries]
      return out.sort((a, b) => a.startTime - b.startTime)
    }
    const named = (name, type) => all().filter(e => (name === undefined || e.name === name) && (type === undefined || e.entryType === type))
    const pointOf = (v, what) => {
      if (typeof v === 'number') return time(v, what)
      const k = String(v)
      if (k in TIMING_KEYS) {
        if (k === 'navigationStart') return 0
        if (!at[k]) throw new DOMException(`'${k}' is empty: either the event hasn't happened yet, or it would provide cross-origin timing information.`, 'InvalidAccessError')
        return at[k] - t0
      }
      for (let i = entries.length - 1; i >= 0; i--) if (entries[i].entryType === 'mark' && entries[i].name === k) return entries[i].startTime
      throw new DOMException(`The mark '${k}' does not exist.`, 'SyntaxError')
    }
    class Performance extends EventTarget {
      constructor() { illegal() }
      get timeOrigin() { return t0 }
      now() { return now() }
      get timing() { return timing }
      get navigation() { return navigation }
      get eventCounts() { return new Map() }
      toJSON() { return { timeOrigin: t0, timing: timing.toJSON(), navigation: navigation.toJSON() } }
      mark(name, opts) {
        if (!arguments.length) throw new TypeError("Performance.mark: 1 argument required, but only 0 present.")
        const m = new PerformanceMark(name, opts)
        entries.push(m); report(m)
        return m
      }
      measure(name, start, end) {
        if (!arguments.length) throw new TypeError("Performance.measure: 1 argument required, but only 0 present.")
        name = String(name)
        let s, e, detail = null, dur
        if (start === null) start = {}
        if (typeof start === 'object' && ['start', 'end', 'duration', 'detail'].every(k => start[k] === undefined)) start = undefined
        if (start !== undefined && typeof start === 'object') {
          const o = start
          if (end !== undefined) throw new TypeError("Performance.measure: an options object can't be followed by an end mark")
          if (o.start === undefined && o.end === undefined && (o.duration !== undefined || o.detail !== undefined)) throw new TypeError("Performance.measure: the options need a start or an end")
          if (o.start !== undefined && o.end !== undefined && o.duration !== undefined) throw new TypeError("Performance.measure: start, end and duration can't all be given")
          if (o.duration !== undefined) dur = time(o.duration, 'duration')
          e = o.end !== undefined ? pointOf(o.end, 'end') : o.start !== undefined && dur !== undefined ? pointOf(o.start, 'start') + dur : now()
          s = o.start !== undefined ? pointOf(o.start, 'start') : dur !== undefined ? e - dur : 0
          detail = o.detail === undefined ? null : structuredClone(o.detail)
        } else {
          // Marks given directly are names, even numbers ("1" is a mark's name).
          e = end === undefined ? now() : pointOf(String(end), 'end')
          s = start === undefined ? 0 : pointOf(String(start), 'start')
        }
        const m = entry(PerformanceMeasure, name, 'measure', s, e - s, { _detail: detail })
        entries.push(m); report(m)
        return m
      }
      clearMarks(name) { for (let i = entries.length - 1; i >= 0; i--) if (entries[i].entryType === 'mark' && (name === undefined || entries[i].name === String(name))) entries.splice(i, 1) }
      clearMeasures(name) { for (let i = entries.length - 1; i >= 0; i--) if (entries[i].entryType === 'measure' && (name === undefined || entries[i].name === String(name))) entries.splice(i, 1) }
      clearResourceTimings() {}
      setResourceTimingBufferSize() {}
      getEntries() { return all() }
      getEntriesByType(type) { return named(undefined, String(type)) }
      getEntriesByName(name, type) { return named(String(name), type === undefined ? undefined : String(type)) }
    }
    class PerformanceObserverEntryList {
      constructor(list) { if (!Array.isArray(list)) illegal(); this._l = list.slice().sort((a, b) => a.startTime - b.startTime) }
      getEntries() { return this._l.slice() }
      getEntriesByType(t) { return this._l.filter(e => e.entryType === String(t)) }
      getEntriesByName(n, t) { return this._l.filter(e => e.name === String(n) && (t === undefined || e.entryType === String(t))) }
    }
    const SUPPORTED = ['mark', 'measure', 'navigation', 'paint', 'resource']
    class PerformanceObserver {
      constructor(cb) {
        if (typeof cb !== 'function') throw new TypeError("PerformanceObserver: parameter 1 is not of type 'PerformanceObserverCallback'.")
        Object.defineProperties(this, { _cb: { value: cb }, _types: { value: new Set() }, _queue: { value: [] }, _due: { value: false, writable: true }, _on: { value: false, writable: true }, _mode: { value: 0, writable: true } })
      }
      static get supportedEntryTypes() { return Object.freeze(SUPPORTED.slice()) }
      observe(opts = {}) {
        const o = opts || {}
        if (o.entryTypes === undefined && o.type === undefined) throw new TypeError('PerformanceObserver.observe: entryTypes or type is needed')
        if (o.entryTypes !== undefined && o.type !== undefined) throw new TypeError("PerformanceObserver.observe: entryTypes can't be used with type")
        if (o.entryTypes !== undefined && (typeof o.entryTypes !== 'object' || o.entryTypes === null)) throw new TypeError('PerformanceObserver.observe: entryTypes must be a sequence')
        const mode = o.entryTypes !== undefined ? 1 : 2
        if (this._mode && this._mode !== mode) throw new DOMException('PerformanceObserver.observe: entryTypes and type modes cannot be mixed', 'InvalidModificationError')
        this._mode = mode
        const types = (mode === 1 ? Array.from(o.entryTypes, String) : [String(o.type)]).filter(t => SUPPORTED.includes(t))
        if (!types.length) return
        if (mode === 1) this._types.clear()
        for (const t of types) this._types.add(t)
        this._on = true
        observers.add(this)
        if (mode === 2 && o.buffered) for (const e of named(undefined, types[0])) queueTo(this, e)
      }
      disconnect() { observers.delete(this); this._on = false; this._types.clear(); this._queue.length = 0; this._mode = 0 }
      takeRecords() { return this._queue.splice(0) }
    }
    const perf = Object.create(Performance.prototype)
    for (const C of [Performance, PerformanceEntry, PerformanceMark, PerformanceMeasure, PerformanceNavigationTiming, PerformancePaintTiming, PerformanceResourceTiming,
      PerformanceTiming, PerformanceNavigation, PerformanceObserver, PerformanceObserverEntryList]) {
      Object.defineProperty(C.prototype, Symbol.toStringTag, { value: C.name, configurable: true })
      g[C.name] = C
    }
    g.performance = perf
  }

  // ---------------------------------------------------------------- tables
  // HTML's table model for scripts: rows, cells and sections, with the spec's
  // insert and delete algorithms. Collections are snapshots taken when read.
  {
    const HTML = 'http://www.w3.org/1999/xhtml'
    const is = (n, ...names) => n && n.nodeType === 1 && n.namespaceURI === HTML && names.includes(n.localName)
    const kids = (el, ...names) => { const out = []; for (let c = el.firstChild; c; c = c.nextSibling) if (is(c, ...names)) out.push(c); return out }
    // A live HTMLCollection, the same object every time it's read: its items are
    // worked out again once the document has changed, and elements are also found
    // by id and (HTML ones) by name.
    const isIndex = k => typeof k === 'string' && /^(0|[1-9][0-9]*)$/.test(k) && +k < 4294967295
    const lives = new WeakMap()
    const live = (el, what, compute) => {
      let m = lives.get(el)
      if (!m) lives.set(el, (m = {}))
      if (m[what]) return m[what]
      let at = -1, items = []
      const sync = () => { const n = g.__generation(); if (n !== at) { at = n; items = compute(el) } return items }
      const names = () => {
        const out = []
        for (const e of sync()) {
          const id = e.getAttribute('id'), nm = e.namespaceURI === HTML ? e.getAttribute('name') : null
          if (id && !out.includes(id)) out.push(id)
          if (nm && !out.includes(nm)) out.push(nm)
        }
        return out
      }
      const named = k => sync().find(e => e.getAttribute('id') === k) || sync().find(e => e.namespaceURI === HTML && e.getAttribute('name') === k) || null
      const target = Object.create(g.HTMLCollection.prototype)
      const own = (t, k) => typeof k === 'string' && !isIndex(k) && !(k in t) && k !== '' ? named(k) : null
      const methods = {
        item(i) { return sync()[Number(i) >>> 0] ?? null },
        namedItem(k) { return k === '' ? null : named(String(k)) },
        [Symbol.iterator]() { return sync().slice()[Symbol.iterator]() },
        forEach(f, t) { sync().slice().forEach((e, i) => f.call(t, e, i, proxy)) },
      }
      const proxy = new Proxy(target, {
        get(t, k, r) {
          if (isIndex(k)) return sync()[+k]
          if (k === 'length') return sync().length
          if (Object.prototype.hasOwnProperty.call(methods, k)) return methods[k]
          const e = own(t, k)
          return e || Reflect.get(t, k, r)
        },
        has(t, k) { if (isIndex(k)) return +k < sync().length; if (k === 'length') return true; return !!own(t, k) || k in t },
        ownKeys(t) { return sync().map((_, i) => String(i)).concat(names().filter(n => !(n in t)), Reflect.ownKeys(t)) },
        getOwnPropertyDescriptor(t, k) {
          if (isIndex(k)) { const e = sync()[+k]; return e ? { value: e, writable: false, enumerable: true, configurable: true } : undefined }
          const e = own(t, k)
          if (e) return { value: e, writable: false, enumerable: false, configurable: true }
          return Reflect.getOwnPropertyDescriptor(t, k)
        },
        set(t, k, v, r) { if (isIndex(k) || own(t, k)) return false; return Reflect.set(t, k, v, r) },
        defineProperty(t, k, d) { if (isIndex(k)) return false; return Reflect.defineProperty(t, k, d) },
        deleteProperty(t, k) { if (isIndex(k)) return !(+k < sync().length); if (own(t, k)) return false; return Reflect.deleteProperty(t, k) },
      })
      return (m[what] = proxy)
    }
    const make = (el, name) => el.ownerDocument.createElementNS(HTML, name)
    const range = () => new DOMException('the index is out of range', 'IndexSizeError')
    const index = v => { const n = Math.trunc(Number(v)); return Number.isFinite(n) ? (n | 0) : 0 }
    const tableRows = t => {
      const out = []
      for (const h of kids(t, 'thead')) out.push(...kids(h, 'tr'))
      for (let c = t.firstChild; c; c = c.nextSibling) {
        if (is(c, 'tr')) out.push(c)
        else if (is(c, 'tbody')) out.push(...kids(c, 'tr'))
      }
      for (const f of kids(t, 'tfoot')) out.push(...kids(f, 'tr'))
      return out
    }
    const define = (C, props) => {
      if (!C) return
      for (const k of Object.keys(props)) {
        const d = Object.getOwnPropertyDescriptor(props, k)
        Object.defineProperty(C.prototype, k, Object.assign(d, { configurable: true, enumerable: true }, 'value' in d ? { writable: true } : {}))
      }
    }
    const first = (el, name) => kids(el, name)[0] || null
    const setChild = (t, name, v, place) => {
      if (v !== null) {
        const iface = name === 'caption' ? g.HTMLTableCaptionElement : g.HTMLTableSectionElement
        if (!(v instanceof iface)) throw new TypeError(`the value must be an ${iface.name} or null`)
        if (!is(v, name)) throw new DOMException(`the value must be a ${name} element or null`, 'HierarchyRequestError')
      }
      const old = first(t, name)
      if (old) old.remove()
      if (v !== null) place(v)
    }
    const beforeHead = t => { let c = t.firstChild; while (c && (c.nodeType !== 1 || is(c, 'caption', 'colgroup'))) c = c.nextSibling; return c }
    define(g.HTMLTableElement, {
      get caption() { return first(this, 'caption') },
      set caption(v) { setChild(this, 'caption', v, c => this.insertBefore(c, this.firstChild)) },
      createCaption() { return first(this, 'caption') || this.insertBefore(make(this, 'caption'), this.firstChild) },
      deleteCaption() { const c = first(this, 'caption'); if (c) c.remove() },
      get tHead() { return first(this, 'thead') },
      set tHead(v) { setChild(this, 'thead', v, h => this.insertBefore(h, beforeHead(this))) },
      createTHead() { return first(this, 'thead') || this.insertBefore(make(this, 'thead'), beforeHead(this)) },
      deleteTHead() { const h = first(this, 'thead'); if (h) h.remove() },
      get tFoot() { return first(this, 'tfoot') },
      set tFoot(v) { setChild(this, 'tfoot', v, f => this.appendChild(f)) },
      createTFoot() { return first(this, 'tfoot') || this.appendChild(make(this, 'tfoot')) },
      deleteTFoot() { const f = first(this, 'tfoot'); if (f) f.remove() },
      get tBodies() { return live(this, 'tBodies', t => kids(t, 'tbody')) },
      createTBody() {
        const b = make(this, 'tbody'), bodies = kids(this, 'tbody'), last = bodies[bodies.length - 1]
        return this.insertBefore(b, last ? last.nextSibling : null)
      },
      get rows() { return live(this, 'rows', tableRows) },
      insertRow(i = -1) {
        i = index(i)
        const rows = tableRows(this)
        if (i < -1 || i > rows.length) throw range()
        const tr = make(this, 'tr')
        if (!rows.length) {
          const bodies = kids(this, 'tbody')
          if (bodies.length) return bodies[bodies.length - 1].appendChild(tr)
          this.appendChild(make(this, 'tbody')).appendChild(tr)
          return tr
        }
        if (i === -1 || i === rows.length) return rows[rows.length - 1].parentNode.appendChild(tr)
        return rows[i].parentNode.insertBefore(tr, rows[i])
      },
      deleteRow(i) {
        i = index(i)
        const rows = tableRows(this)
        if (i === -1) { if (rows.length) rows[rows.length - 1].remove(); return }
        if (i < 0 || i >= rows.length) throw range()
        rows[i].remove()
      },
    })
    define(g.HTMLTableSectionElement, {
      get rows() { return live(this, 'rows', s => kids(s, 'tr')) },
      insertRow(i = -1) {
        i = index(i)
        const rows = kids(this, 'tr')
        if (i < -1 || i > rows.length) throw range()
        return this.insertBefore(make(this, 'tr'), i === -1 || i === rows.length ? null : rows[i])
      },
      deleteRow(i) {
        i = index(i)
        const rows = kids(this, 'tr')
        if (i === -1) { if (rows.length) rows[rows.length - 1].remove(); return }
        if (i < 0 || i >= rows.length) throw range()
        rows[i].remove()
      },
    })
    define(g.HTMLTableRowElement, {
      get rowIndex() {
        const p = this.parentNode
        const t = is(p, 'table') ? p : is(p, 'thead', 'tbody', 'tfoot') && is(p.parentNode, 'table') ? p.parentNode : null
        return t ? tableRows(t).indexOf(this) : -1
      },
      get sectionRowIndex() {
        const p = this.parentNode
        if (is(p, 'table')) return tableRows(p).indexOf(this)
        if (is(p, 'thead', 'tbody', 'tfoot')) return kids(p, 'tr').indexOf(this)
        return -1
      },
      get cells() { return live(this, 'cells', r => kids(r, 'td', 'th')) },
      insertCell(i = -1) {
        i = index(i)
        const cells = kids(this, 'td', 'th')
        if (i < -1 || i > cells.length) throw range()
        return this.insertBefore(make(this, 'td'), i === -1 || i === cells.length ? null : cells[i])
      },
      deleteCell(i) {
        i = index(i)
        const cells = kids(this, 'td', 'th')
        if (i === -1) { if (cells.length) cells[cells.length - 1].remove(); return }
        if (i < 0 || i >= cells.length) throw range()
        cells[i].remove()
      },
    })
    define(g.HTMLTableCellElement, {
      get cellIndex() { const p = this.parentNode; return is(p, 'tr') ? kids(p, 'td', 'th').indexOf(this) : -1 },
    })
  }

  // ---------------------------------------------------------------- frames
  // Each iframe gets a document of its own: about:blank, its srcdoc, or its
  // src when that's same-origin. Its window is a realm of its own: the frame's
  // scripts run with it as their global (built-ins are shared with this one).
  {
    const frames = new WeakMap(), docOf = new WeakMap()
    const makeWin = f => {
      const win = Object.create(g)
      const loc = {
        get href() { return f.url },
        set href(v) { navigate(f, v) },
        get origin() { const p = __urlParse(f.url); return p ? p[1] : 'null' },
        get protocol() { const p = __urlParse(f.url); return p ? p[2] : '' },
        get host() { const p = __urlParse(f.url); return p ? p[1].replace(/^[a-z]+:\/\//, '') : '' },
        get hostname() { const p = __urlParse(f.url); return p ? p[1].replace(/^[a-z]+:\/\//, '').replace(/:\d+$/, '') : '' },
        get pathname() { const p = __urlParse(f.url); return p ? p[8] : '' },
        get search() { const p = __urlParse(f.url); return p ? p[9] : '' },
        get hash() { const p = __urlParse(f.url); return p ? p[10] : '' },
        assign(v) { navigate(f, v) }, replace(v) { navigate(f, v) }, reload() {},
        toString() { return f.url },
      }
      const own = v => ({ value: v, writable: true, configurable: true })
      Object.defineProperties(win, {
        document: { get: () => (f.blocked && f.win === win ? null : docOf.get(win)), configurable: true },
        window: { get: () => win, configurable: true },
        self: { get: () => win, set(v) { Object.defineProperty(win, 'self', own(v)) }, configurable: true },
        globalThis: own(win),
        frames: { get: () => win, configurable: true },
        parent: { get: () => g, configurable: true },
        top: { get: () => g.top, configurable: true },
        frameElement: { get: () => f.el, configurable: true },
        location: { get: () => loc, set: v => navigate(f, v), configurable: true },
        length: { get: () => win.document ? win.document.getElementsByTagName('iframe').length : 0, configurable: true },
        onload: own(null), onerror: own(null), onmessage: own(null),
        customElements: own(g.__newRegistry()),
      })
      return win
    }
    // `f.doc` is now the frame's document: the window that goes with it (a new
    // one, except that the first document after the initial about:blank keeps it).
    const attach = f => {
      if (!f.win || !f.initial) f.win = makeWin(f)
      f.initial = false
      docOf.set(f.win, f.doc)
      f.realm = __frameWindow(f.win, f.doc, f.el)
    }
    const frameOf = el => {
      let f = frames.get(el)
      if (f) return f
      f = { el, url: 'about:blank', doc: __parseDocument(''), blocked: false, gen: 0, win: null, initial: false }
      frameFonts(f.doc)
      attach(f)
      f.initial = true
      frames.set(el, f)
      return f
    }
    // Runs the document's scripts in order (fetching external ones), then its
    // DOMContentLoaded, its window's load and the iframe's load.
    const finish = async (f, gen) => {
      const doc = f.doc, win = f.win
      for (const s of Array.from(doc.getElementsByTagName('script'))) {
        if (gen !== f.gen) return
        __runFrameScript(f.realm, s)
      }
      if (gen !== f.gen) return
      doc.dispatchEvent(new Event('DOMContentLoaded', { bubbles: true }))
      setTimeout(() => {
        if (gen !== f.gen) return
        win.dispatchEvent(new Event('load'))
        f.el.dispatchEvent(new Event('load'))
      }, 0)
    }
    const fireLoad = f => { const gen = f.gen; setTimeout(() => { if (gen === f.gen) f.el.dispatchEvent(new Event('load')) }, 0) }
    const navigate = (f, v) => {
      v = String(v)
      const p = __urlParse(v, document.baseURI)
      if (!p) throw new DOMException(v + ' is not a valid URL.', 'SyntaxError')
      load(f, p[0])
    }
    // A frame's document has fonts of its own; what it needs is loaded with the page's.
    const frameFonts = doc => { if (doc && g.FontFaceSet) Object.defineProperty(doc, 'fonts', { value: new FontFaceSet(), configurable: true, enumerable: true }) }
    const show = (f, doc, url, gen) => { f.url = url; f.blocked = false; f.doc = doc; frameFonts(doc); attach(f); finish(f, gen) }
    const load = (f, href) => {
      const gen = ++f.gen
      if (href === 'about:blank') { show(f, __parseDocument(''), href, gen); return }
      const p = __urlParse(href)
      if (!p || p[1] !== location.origin) { f.url = href; f.blocked = true; fireLoad(f); return }
      fetch(href).then(r => r.text().then(t => {
        if (gen !== f.gen) return
        const ty = (r.headers.get('content-type') || 'text/html').split(';')[0].trim().toLowerCase()
        const url = r.url || href
        show(f, __parseDocument(t, ty, url, true), url, gen)
      })).catch(() => { if (gen === f.gen) fireLoad(f) })
    }
    const start = el => {
      const f = frameOf(el)
      const sd = el.getAttribute('srcdoc')
      if (sd !== null) { show(f, __parseDocument(sd, 'text/html', 'about:srcdoc', true), 'about:srcdoc', ++f.gen); return }
      const src = el.getAttribute('src')
      const p = src && src.trim() ? __urlParse(src, document.baseURI) : null
      load(f, p ? p[0] : 'about:blank')
    }
    g.__frameInserted = el => { frames.delete(el); start(el) }
    const IF = g.HTMLIFrameElement && g.HTMLIFrameElement.prototype
    if (IF) {
      Object.defineProperty(IF, 'contentDocument', { get() { if (!this.isConnected) return null; const f = frameOf(this); return f.blocked ? null : f.doc }, configurable: true, enumerable: true })
      Object.defineProperty(IF, 'contentWindow', { get() { return this.isConnected ? frameOf(this).win : null }, configurable: true, enumerable: true })
      for (const a of ['src', 'srcdoc']) {
        const d = Object.getOwnPropertyDescriptor(IF, a)
        if (d && d.set) Object.defineProperty(IF, a, { get: d.get, set(v) { d.set.call(this, v); if (this.isConnected) start(this) }, configurable: true, enumerable: true })
      }
    }
    // Frames already in the page when it was parsed: they load before the window's load event.
    g.__startFrames = () => { for (const el of document.getElementsByTagName('iframe')) if (!frames.has(el)) start(el) }
  }
  // el.style = 'color: red' sets its cssText ([PutForwards=cssText]).
  {
    const seen = new Set()
    for (const I of ['HTMLElement', 'SVGElement', 'MathMLElement', 'Element']) {
      for (let P = g[I] && g[I].prototype; P && !seen.has(P); P = Object.getPrototypeOf(P)) {
        seen.add(P)
        const d = Object.getOwnPropertyDescriptor(P, 'style')
        if (d && d.get && !d.set) Object.defineProperty(P, 'style', { get: d.get, set(v) { this.style.cssText = v }, configurable: true, enumerable: d.enumerable })
      }
    }
  }
  // ---------------------------------------------------------------- shadow trees
  {
    const SR = g.ShadowRoot.prototype, EP = g.Element.prototype
    const info = new WeakMap() // shadow root -> its options
    const rootOf = { get: h => shadowGet.call(h), set() {} } // host -> shadow root (closed ones too)
    const attach = EP.attachShadow
    const valid = new Set(['article', 'aside', 'blockquote', 'body', 'div', 'footer', 'h1', 'h2', 'h3', 'h4', 'h5', 'h6', 'header', 'main', 'nav', 'p', 'section', 'span'])
    let watching = false
    EP.attachShadow = { attachShadow(init) {
      if (!arguments.length) throw new TypeError("Failed to execute 'attachShadow' on 'Element': 1 argument required, but only 0 present.")
      if (init === null || typeof init !== 'object') throw new TypeError("Failed to execute 'attachShadow' on 'Element': The provided value is not of type 'ShadowRootInit'.")
      const mode = init.mode
      if (mode !== 'open' && mode !== 'closed') throw new TypeError("Failed to execute 'attachShadow' on 'Element': The provided value '" + mode + "' is not a valid enum value of type ShadowRootMode.")
      const name = this.localName
      if (this.namespaceURI !== 'http://www.w3.org/1999/xhtml' || !(valid.has(name) || (name.includes('-') && /^[a-z]/.test(name)))) {
        throw new DOMException("Failed to execute 'attachShadow' on 'Element': This element does not support attachShadow", 'NotSupportedError')
      }
      const old = shadowGet.call(this)
      if (old) {
        if (getAttr.call(old, 'declarative') === null || infoOf(old).mode !== mode) throw new DOMException("Failed to execute 'attachShadow' on 'Element': Shadow root cannot be created on a host which already hosts a shadow tree.", 'NotSupportedError')
        return attach.call(this)
      }
      const r = attach.call(this, mode, !!init.delegatesFocus, !!init.clonable, !!init.serializable, init.slotAssignment === 'manual')
      info.set(r, { mode, delegatesFocus: !!init.delegatesFocus, slotAssignment: init.slotAssignment === 'manual' ? 'manual' : 'named', clonable: !!init.clonable, serializable: !!init.serializable, sheets: [] })
      rootOf.set(this, r)
      if (!watching) { watching = true; __ceWatch() }
      return r
    } }.attachShadow
    const shadowGet = Object.getOwnPropertyDescriptor(EP, 'shadowRoot').get
    const getAttr = EP.getAttribute
    // (A root the parser made from a <template shadowrootmode> has its options as attributes.)
    const infoOf = r => {
      let o = info.get(r)
      if (!o && r) {
        const has = k => getAttr.call(r, k) !== null
        o = { mode: getAttr.call(r, 'mode') === 'closed' ? 'closed' : 'open', delegatesFocus: has('delegatesfocus'), slotAssignment: has('slotassignment') ? 'manual' : 'named', clonable: has('clonable'), serializable: has('serializable'), sheets: [] }
        info.set(r, o)
        if (!watching) { watching = true; __ceWatch() }
      }
      return o
    }
    Object.defineProperty(EP, 'shadowRoot', { configurable: true, enumerable: true, get() { const r = shadowGet.call(this); return r && infoOf(r).mode === 'open' ? r : null } })
    const opt = k => ({ configurable: true, enumerable: true, get() { const o = infoOf(this); return o ? o[k] : undefined } })
    for (const k of ['mode', 'delegatesFocus', 'slotAssignment', 'clonable', 'serializable']) Object.defineProperty(SR, k, opt(k))
    const inner = Object.getOwnPropertyDescriptor(EP, 'innerHTML') || Object.getOwnPropertyDescriptor(g.HTMLElement.prototype, 'innerHTML')
    if (inner) Object.defineProperty(SR, 'innerHTML', { configurable: true, enumerable: true, get() { return inner.get.call(this) }, set(v) { inner.set.call(this, v) } })
    // <template shadowrootmode> and friends, reflected.
    const TP = g.HTMLTemplateElement && g.HTMLTemplateElement.prototype
    if (TP) {
      const acc = (name, get, set) => Object.defineProperty(TP, name, { configurable: true, enumerable: true, get, set })
      acc('shadowRootMode', function () { const v = (this.getAttribute('shadowrootmode') || '').toLowerCase(); return v === 'open' || v === 'closed' ? v : '' }, function (v) { this.setAttribute('shadowrootmode', v) })
      for (const [p, a] of [['shadowRootDelegatesFocus', 'shadowrootdelegatesfocus'], ['shadowRootClonable', 'shadowrootclonable'], ['shadowRootSerializable', 'shadowrootserializable']]) {
        acc(p, function () { return this.hasAttribute(a) }, function (v) { if (v) this.setAttribute(a, ''); else this.removeAttribute(a) })
      }
      acc('shadowRootSlotAssignment', function () { return (this.getAttribute('shadowrootslotassignment') || '').toLowerCase() === 'manual' ? 'manual' : 'named' }, function (v) { this.setAttribute('shadowrootslotassignment', v) })
    }
    Object.defineProperty(g.Document, 'parseHTMLUnsafe', { configurable: true, writable: true, value: function parseHTMLUnsafe(html) {
      if (!arguments.length) throw new TypeError("Failed to execute 'parseHTMLUnsafe' on 'Document': 1 argument required, but only 0 present.")
      return __parseDocument(String(html), 'text/html', undefined, true)
    } })
    const getHTML = function getHTML(o) {
      const roots = o && o.shadowRoots ? Array.from(o.shadowRoots) : []
      return this.__getHTML(!!(o && o.serializableShadowRoots), ...roots)
    }
    for (const P of [SR, EP]) {
      Object.defineProperty(P, 'getHTML', { value: getHTML, writable: true, configurable: true })
      Object.defineProperty(P, '__getHTML', { enumerable: false })
      Object.defineProperty(P, 'setHTMLUnsafe', { enumerable: false })
    }
    Object.defineProperty(SR, 'activeElement', { configurable: true, enumerable: true, get() {
      let a = document.activeElement
      while (a) { const r = a.getRootNode(); if (r === this) return a; if (!(r instanceof g.ShadowRoot)) return null; a = r.host }
      return null
    } })
    Object.defineProperty(SR, 'styleSheets', { configurable: true, enumerable: true, get() {
      const list = Array.from(this.querySelectorAll('style'), el => el.sheet).filter(Boolean)
      list.item = i => list[i] || null
      return list
    } })
    // Adopted sheets: their texts go to the engine with the root's scope.
    const push = r => { const o = infoOf(r); if (o) __setAdopted(r, o.sheets.filter(s => !s.disabled).map(s => s.cssRules ? Array.from(s.cssRules, x => x.cssText).join('\n') : '')) }
    g.__adoptedChanged = push
    Object.defineProperty(SR, 'adoptedStyleSheets', { configurable: true, enumerable: true,
      get() { const o = infoOf(this); return o ? o.sheets : [] },
      set(list) {
        const o = infoOf(this)
        if (!o) return
        const l = Array.from(list)
        for (const s of l) if (!(s instanceof g.CSSStyleSheet)) throw new TypeError("Failed to set the 'adoptedStyleSheets' property on 'ShadowRoot': Failed to convert value to 'CSSStyleSheet'.")
        for (const s of o.sheets) if (s._roots && !l.includes(s)) s._roots.delete(this)
        for (const s of l) { if (!s._roots) Object.defineProperty(s, '_roots', { value: new Set() }); s._roots.add(this) }
        o.sheets = l
        push(this)
      } })
    Object.defineProperty(SR, 'onslotchange', { configurable: true, enumerable: true, writable: true, value: null })

    // Slots: a host's children go in the first slot of their slot name.
    const slotName = n => n.nodeType === 1 ? (n.getAttribute('slot') || '') : n.nodeType === 3 ? '' : null
    const hostRoot = n => { const r = n.getRootNode(); return r instanceof g.ShadowRoot ? r : null }
    const slotsOf = r => Array.from(r.querySelectorAll('slot'))
    const assigned = slot => {
      const r = hostRoot(slot)
      if (!r) return []
      const name = slot.getAttribute('name') || ''
      if (slotsOf(r).find(s => (s.getAttribute('name') || '') === name) !== slot) return []
      return Array.from(r.host.childNodes).filter(n => slotName(n) === name)
    }
    const flat = (slot, out) => {
      const a = assigned(slot)
      const list = a.length ? a : Array.from(slot.childNodes)
      for (const n of list) { if (n.localName === 'slot' && hostRoot(n)) flat(n, out); else out.push(n) }
      return out
    }
    const Slot = g.HTMLSlotElement
    if (Slot) {
      const P = Slot.prototype
      P.assignedNodes = function assignedNodes(o) { return o && o.flatten ? flat(this, []).filter(n => !(n.parentNode === this && !assigned(this).length) || true) : assigned(this) }
      P.assignedElements = function assignedElements(o) { return this.assignedNodes(o).filter(n => n.nodeType === 1) }
      P.assign = function assign() {}
      if (!Object.getOwnPropertyDescriptor(P, 'name')) Object.defineProperty(P, 'name', { configurable: true, enumerable: true, get() { return this.getAttribute('name') || '' }, set(v) { this.setAttribute('name', v) } })
    }
    const slotOf = n => {
      const host = n.parentNode
      if (!host || host.nodeType !== 1) return null
      const r = rootOf.get(host)
      if (!r || infoOf(r).mode !== 'open') return null
      const name = slotName(n)
      if (name === null) return null
      return slotsOf(r).find(s => (s.getAttribute('name') || '') === name) || null
    }
    // ElementInternals: custom elements' states and ARIA (form participation is not drawn).
    {
      const had = new WeakSet()
      class CustomStateSet extends Set {}
      class ElementInternals {
        constructor(el) { Object.defineProperties(this, { _el: { value: el }, states: { value: new CustomStateSet(), enumerable: true } }) }
        get shadowRoot() { const r = rootOf.get(this._el); return r || null }
        get form() { return this._el.closest('form') }
        get labels() { return [] }
        get willValidate() { return false }
        get validity() { return { valid: true, valueMissing: false, typeMismatch: false, patternMismatch: false, tooLong: false, tooShort: false, rangeUnderflow: false, rangeOverflow: false, stepMismatch: false, badInput: false, customError: false } }
        get validationMessage() { return '' }
        setFormValue() {}
        setValidity() {}
        checkValidity() { return true }
        reportValidity() { return true }
      }
      g.ElementInternals = ElementInternals; g.CustomStateSet = CustomStateSet
      g.HTMLElement.prototype.attachInternals = function attachInternals() {
        if (!this.localName.includes('-')) throw new DOMException("Failed to execute 'attachInternals' on 'HTMLElement': Unable to attach ElementInternals to non-custom elements.", 'NotSupportedError')
        if (had.has(this)) throw new DOMException("Failed to execute 'attachInternals' on 'HTMLElement': ElementInternals for the specified element was already attached.", 'NotSupportedError')
        had.add(this)
        return new ElementInternals(this)
      }
    }
    Object.defineProperty(EP, 'assignedSlot', { configurable: true, enumerable: true, get() { return slotOf(this) } })
    Object.defineProperty(g.Text.prototype, 'assignedSlot', { configurable: true, enumerable: true, get() { return slotOf(this) } })
    if (!Object.getOwnPropertyDescriptor(EP, 'slot')) Object.defineProperty(EP, 'slot', { configurable: true, enumerable: true, get() { return this.getAttribute('slot') || '' }, set(v) { this.setAttribute('slot', v) } })

    // slotchange: when a slot's assigned nodes change (checked at the next microtask).
    const last = new WeakMap(), dirty = new Set()
    let queued = false
    const flush = () => {
      queued = false
      const roots = [...dirty]
      dirty.clear()
      for (const r of roots) for (const s of slotsOf(r)) {
        const now = assigned(s), was = last.get(s) || []
        if (now.length === was.length && now.every((n, k) => n === was[k])) continue
        last.set(s, now)
        s.dispatchEvent(new Event('slotchange', { bubbles: true }))
      }
    }
    const mark = r => { if (!r) return; dirty.add(r); if (!queued) { queued = true; queueMicrotask(flush) } }
    g.__slotsChanged = list => {
      if (!watching) return
      for (let j = 0; j < list.length; j++) {
        const r = list[j], k = r[0]
        if (k === 0 || k === 1) { mark(rootOf.get(r[1])); if (r[2].nodeType === 1 && (r[2].localName === 'slot' || r[2].firstElementChild)) mark(hostRoot(r[1])) }
        else if (k === 2) { if (r[2] === 'slot' && r[1].parentNode) mark(rootOf.get(r[1].parentNode)); else if (r[2] === 'name') mark(hostRoot(r[1])) }
      }
    }
  }

  // ---------------------------------------------------------------- Web Animations
  // element.animate() and friends: timing, play states, events and promises.
  // (What an effect would draw isn't: pages are drawn at rest.)
  {
    eventClass('AnimationPlaybackEvent', 'Event', { currentTime: null, timelineTime: null })
    const now = () => performance.now()
    class AnimationTimeline { get currentTime() { return now() } }
    class DocumentTimeline extends AnimationTimeline {
      constructor(o) { super(); this.originTime = (o && +o.originTime) || 0 }
      get currentTime() { return now() - this.originTime }
    }
    const timeline = new DocumentTimeline()
    Object.defineProperty(g.Document.prototype, 'timeline', { configurable: true, enumerable: true, get() { return timeline } })

    const EASING = /^(linear|ease|ease-in|ease-out|ease-in-out|step-start|step-end|(steps|cubic-bezier|linear)\(.*\))$/
    const timings = new WeakMap(), frames = new WeakMap()
    // An options argument (a duration, or a dictionary) as timing.
    const timingOf = (o, base) => {
      const t = Object.assign({ delay: 0, endDelay: 0, fill: 'auto', iterationStart: 0, iterations: 1, duration: 'auto', direction: 'normal', easing: 'linear' }, base)
      if (typeof o === 'number') t.duration = o
      else if (o && typeof o === 'object') {
        for (const k of ['delay', 'endDelay', 'iterationStart', 'iterations']) if (o[k] !== undefined) t[k] = Number(o[k])
        if (o.duration !== undefined) t.duration = typeof o.duration === 'string' ? o.duration : Number(o.duration)
        for (const k of ['fill', 'direction', 'easing']) if (o[k] !== undefined) t[k] = String(o[k])
      }
      if (t.duration !== 'auto' && (typeof t.duration !== 'number' || !(t.duration >= 0))) throw new TypeError('duration must be non-negative or auto')
      if (!(t.iterations >= 0)) throw new TypeError('iterations must be non-negative')
      if (!(t.iterationStart >= 0) || !Number.isFinite(t.delay) || !Number.isFinite(t.endDelay)) throw new TypeError('invalid timing')
      if (!EASING.test(t.easing.trim())) throw new TypeError(`'${t.easing}' is not a valid value for easing`)
      if (!['none', 'forwards', 'backwards', 'both', 'auto'].includes(t.fill)) throw new TypeError(`'${t.fill}' is not a valid value for fill`)
      if (!['normal', 'reverse', 'alternate', 'alternate-reverse'].includes(t.direction)) throw new TypeError(`'${t.direction}' is not a valid value for direction`)
      return t
    }
    const durationOf = t => typeof t.duration === 'number' ? t.duration : 0
    const activeOf = t => t.iterations === 0 ? 0 : durationOf(t) * t.iterations
    const endOf = t => Math.max(t.delay + activeOf(t) + t.endDelay, 0)
    // Keyframes as a list of objects (from a list, or an object of value lists).
    const framesOf = k => {
      if (k == null) return []
      let list
      if (typeof k[Symbol.iterator] === 'function') list = Array.from(k, f => Object.assign({}, f))
      else {
        const props = Object.keys(k).filter(p => p !== 'offset' && p !== 'easing' && p !== 'composite')
        const n = Math.max(1, ...props.map(p => Array.isArray(k[p]) ? k[p].length : 1))
        list = []
        for (let i = 0; i < n; i++) {
          const f = {}
          for (const p of props) { const v = Array.isArray(k[p]) ? k[p][i] : (i === n - 1 || n === 1 ? k[p] : undefined); if (v !== undefined) f[p] = v }
          if (Array.isArray(k.offset) ? k.offset[i] != null : (k.offset != null && n === 1)) f.offset = Array.isArray(k.offset) ? k.offset[i] : k.offset
          list.push(f)
        }
      }
      let last = -Infinity
      for (const f of list) {
        if (f.offset != null) {
          f.offset = Number(f.offset)
          if (!(f.offset >= 0 && f.offset <= 1)) throw new TypeError('Offsets must be null or in the range [0,1].')
          if (f.offset < last) throw new TypeError('Offsets must be monotonically non-decreasing.')
          last = f.offset
        }
        f.easing = f.easing === undefined ? 'linear' : String(f.easing)
        if (!EASING.test(f.easing.trim())) throw new TypeError(`'${f.easing}' is not a valid value for easing`)
        f.composite = f.composite === undefined ? 'auto' : f.composite
        for (const p of Object.keys(f)) if (p !== 'offset' && p !== 'easing' && p !== 'composite') f[p] = String(f[p])
      }
      // Computed offsets: given ones kept, the rest spread evenly between them.
      const off = list.map(f => f.offset == null ? null : f.offset)
      if (off.length > 1 && off[0] == null) off[0] = 0
      if (off.length && off[off.length - 1] == null) off[off.length - 1] = off.length > 1 ? 1 : 1
      for (let i = 0; i < off.length;) {
        if (off[i] != null) { i++; continue }
        let j = i; while (off[j] == null) j++
        const a = off[i - 1], b = off[j]
        for (let k2 = i; k2 < j; k2++) off[k2] = a + (b - a) * (k2 - i + 1) / (j - i + 1)
        i = j
      }
      list.forEach((f, i) => { f.computedOffset = off[i] })
      return list
    }

    class AnimationEffect {
      constructor() { if (new.target === AnimationEffect) throw new TypeError('Illegal constructor'); timings.set(this, timingOf(undefined)) }
      getTiming() { return Object.assign({}, timings.get(this)) }
      updateTiming(o) { timings.set(this, timingOf(o, timings.get(this))); const a = owner.get(this); if (a) schedule(a) }
      getComputedTiming() {
        const t = timings.get(this), a = owner.get(this), local = a ? a.currentTime : null
        const active = activeOf(t), d = durationOf(t)
        const out = Object.assign({}, t, { duration: d, activeDuration: active, endTime: endOf(t), localTime: local, progress: null, currentIteration: null })
        if (local == null) return out
        const fill = t.fill === 'auto' ? 'none' : t.fill
        const before = local < t.delay, after = local >= t.delay + active
        if ((before && !(fill === 'backwards' || fill === 'both')) || (after && !(fill === 'forwards' || fill === 'both'))) return out
        let at = Math.min(Math.max(local - t.delay, 0), active)
        let iter = d > 0 ? at / d + t.iterationStart : t.iterationStart + (after ? t.iterations : 0)
        let cur = Math.floor(iter), p = iter - cur
        if (p === 0 && after && iter > 0) { cur -= 1; p = 1 }
        if (cur === Infinity) cur = Infinity
        const back = t.direction === 'reverse' || (t.direction === 'alternate' && cur % 2 === 1) || (t.direction === 'alternate-reverse' && cur % 2 === 0)
        out.progress = back ? 1 - p : p
        out.currentIteration = cur
        return out
      }
    }
    const owner = new WeakMap()
    class KeyframeEffect extends AnimationEffect {
      constructor(target, keyframes, options) {
        super()
        if (target instanceof KeyframeEffect) {
          const src = target
          timings.set(this, Object.assign({}, timings.get(src)))
          frames.set(this, frames.get(src).map(f => Object.assign({}, f)))
          this.target = src.target; this.pseudoElement = src.pseudoElement; this.composite = src.composite
          return
        }
        timings.set(this, timingOf(options))
        frames.set(this, framesOf(keyframes))
        this.target = target == null ? null : target
        this.pseudoElement = (options && typeof options === 'object' && options.pseudoElement) || null
        this.composite = (options && typeof options === 'object' && options.composite) || 'replace'
        this.iterationComposite = 'replace'
      }
      getKeyframes() { return frames.get(this).map(f => Object.assign({}, f)) }
      setKeyframes(k) { frames.set(this, framesOf(k)) }
    }

    // An animation's state: start time (on the timeline) or held time, rate,
    // paused, its timer, and its promises.
    const states = new WeakMap(), live = new Set()
    const deferred = () => { let resolve, reject; const p = new Promise((a, b) => { resolve = a; reject = b }); p.catch(() => {}); return { p, resolve, reject } }
    const endTime = a => a.effect ? endOf(timings.get(a.effect)) : 0
    const fire = (a, type) => {
      const s = states.get(a)
      const e = new g.AnimationPlaybackEvent(type, { currentTime: type === 'cancel' ? null : a.currentTime, timelineTime: a.timeline ? a.timeline.currentTime : null })
      queueMicrotask(() => a.dispatchEvent(e))
      return s
    }
    const schedule = a => {
      const s = states.get(a)
      clearTimeout(s.timer)
      s.timer = 0
      if (s.paused || s.start == null || s.rate === 0) return
      const end = endTime(a), cur = a.currentTime
      const left = s.rate > 0 ? end - cur : cur
      if (left === Infinity) return
      s.timer = setTimeout(() => finished(a), Math.max(left / Math.abs(s.rate), 0))
    }
    const finished = a => {
      const s = states.get(a)
      clearTimeout(s.timer)
      s.timer = 0
      s.hold = s.rate < 0 ? 0 : endTime(a)
      s.start = null
      s.done = true
      const t = a.effect && timings.get(a.effect)
      if (!t || !(t.fill === 'forwards' || t.fill === 'both')) live.delete(a)
      s.finished.resolve(a)
      fire(a, 'finish')
    }
    class Animation extends EventTarget {
      constructor(effect = null, tl = timeline) {
        super()
        states.set(this, { start: null, hold: null, rate: 1, paused: false, done: false, timer: 0, finished: deferred(), ready: Promise.resolve(this) })
        states.get(this).ready = Promise.resolve(this)
        this.id = ''
        this.onfinish = null; this.oncancel = null; this.onremove = null
        this.replaceState = 'active'
        this.timeline = tl === undefined ? timeline : tl
        this.effect = effect
        if (effect) owner.set(effect, this)
      }
      get startTime() { const s = states.get(this); return s.start }
      set startTime(v) {
        const s = states.get(this)
        if (v == null) { s.hold = this.currentTime; s.start = null } else { s.start = Number(v); s.hold = null; s.paused = false; s.done = false; live.add(this) }
        schedule(this)
      }
      get currentTime() {
        const s = states.get(this)
        if (s.hold != null) return s.hold
        if (s.start == null || !this.timeline) return null
        const t = (this.timeline.currentTime - s.start) * s.rate
        return s.rate > 0 ? Math.min(t, endTime(this)) : Math.max(t, 0)
      }
      set currentTime(v) {
        const s = states.get(this)
        if (v == null) { if (s.hold != null || s.start != null) throw new TypeError('currentTime may not be changed from resolved to unresolved'); return }
        v = Number(v)
        s.done = false
        if (s.paused || s.start == null) s.hold = v
        else s.start = this.timeline.currentTime - v / s.rate
        schedule(this)
      }
      get playbackRate() { return states.get(this).rate }
      set playbackRate(r) {
        const s = states.get(this), cur = this.currentTime
        s.rate = Number(r)
        if (cur != null && s.start != null) s.start = this.timeline.currentTime - (s.rate ? cur / s.rate : 0)
        schedule(this)
      }
      updatePlaybackRate(r) { this.playbackRate = r }
      get playState() {
        const s = states.get(this), cur = this.currentTime
        if (cur == null && !s.paused) return 'idle'
        if (s.paused) return 'paused'
        if (s.done || (s.rate > 0 && cur >= endTime(this)) || (s.rate < 0 && cur <= 0)) return 'finished'
        return 'running'
      }
      get pending() { return false }
      get ready() { return states.get(this).ready }
      get finished() { return states.get(this).finished.p }
      play() {
        const s = states.get(this), cur = this.currentTime, end = endTime(this)
        if (s.rate < 0 && end === Infinity && (cur == null || cur <= 0)) throw new DOMException("Failed to execute 'play' on 'Animation': Cannot play reversed Animation with infinite target effect end.", 'InvalidStateError')
        let t = cur
        if (s.rate > 0 && (cur == null || cur < 0 || cur >= end)) t = 0
        else if (s.rate < 0 && (cur == null || cur <= 0 || cur > end)) t = end
        else if (cur == null) t = 0
        if (s.done) { s.done = false; s.finished = deferred() }
        s.paused = false
        s.hold = null
        s.start = this.timeline ? this.timeline.currentTime - (s.rate ? t / s.rate : 0) : null
        if (s.rate === 0) s.hold = t
        live.add(this)
        schedule(this)
      }
      pause() {
        const s = states.get(this)
        if (s.paused) return
        const cur = this.currentTime
        s.hold = cur == null ? (s.rate < 0 ? endTime(this) : 0) : cur
        s.start = null
        s.paused = true
        s.done = false
        live.add(this)
        schedule(this)
      }
      finish() {
        const s = states.get(this), end = endTime(this)
        if (s.rate === 0 || (s.rate > 0 && end === Infinity)) throw new DOMException("Failed to execute 'finish' on 'Animation': Cannot finish Animation with a playbackRate of 0 or an infinite target effect end.", 'InvalidStateError')
        s.paused = false
        finished(this)
      }
      cancel() {
        const s = states.get(this)
        if (this.playState === 'idle') return
        clearTimeout(s.timer)
        s.timer = 0
        s.hold = null; s.start = null; s.paused = false; s.done = false
        live.delete(this)
        s.finished.reject(new DOMException('The user aborted a request.', 'AbortError'))
        s.finished = deferred()
        fire(this, 'cancel')
      }
      reverse() {
        const s = states.get(this), cur = this.currentTime
        s.rate = -s.rate
        if (cur != null && s.start != null) s.start = this.timeline.currentTime - (s.rate ? cur / s.rate : 0)
        this.play()
      }
      persist() { this.replaceState = 'persisted' }
      // The values the effect has now, into the element's style attribute.
      commitStyles() {
        const e = this.effect, el = e && e.target
        if (!el || !el.style) return
        const p = e.getComputedTiming().progress
        if (p == null) return
        const list = frames.get(e)
        let f = list[0]
        for (const k of list) if (k.computedOffset <= p + 1e-9) f = k
        for (const prop of Object.keys(f)) {
          if (prop === 'offset' || prop === 'computedOffset' || prop === 'easing' || prop === 'composite') continue
          el.style.setProperty(prop.startsWith('--') ? prop : prop.replace(/[A-Z]/g, c => '-' + c.toLowerCase()), f[prop])
        }
      }
    }
    Object.defineProperty(Animation.prototype, Symbol.toStringTag, { value: 'Animation', configurable: true })
    Object.assign(g, { Animation, AnimationEffect, KeyframeEffect, AnimationTimeline, DocumentTimeline })

    const animate = function animate(keyframes, options) {
      const effect = new KeyframeEffect(this, keyframes, options)
      const a = new Animation(effect, timeline)
      if (options && typeof options === 'object' && options.id !== undefined) a.id = String(options.id)
      a.play()
      return a
    }
    const relevant = a => a.effect && a.effect.target && a.playState !== 'idle'
    // CSS animations: one CSSAnimation per element and animation name, from when a script
    // first asks (in document order, before those scripts made).
    const cssAnimations = g.__cssAnimations; delete g.__cssAnimations
    const cssNames = new WeakMap(), cssMade = new WeakMap()
    class CSSAnimation extends Animation {
      get animationName() { return cssNames.get(this) }
    }
    g.CSSAnimation = CSSAnimation
    const css = () => {
      const out = []
      for (const [el, name, duration, delay, iterations, elapsed] of cssAnimations()) {
        let m = cssMade.get(el)
        if (!m) cssMade.set(el, m = new Map())
        let a = m.get(name)
        if (!a) {
          a = new CSSAnimation(new KeyframeEffect(el, null, { duration, delay, iterations }), timeline)
          cssNames.set(a, name)
          a.play()
          a.startTime = timeline.currentTime - elapsed
          m.set(name, a)
        }
        if (a.playState !== 'idle') out.push(a)
      }
      return out
    }
    Object.defineProperty(g.Element.prototype, 'animate', { configurable: true, writable: true, value: animate })
    Object.defineProperty(g.Element.prototype, 'getAnimations', { configurable: true, writable: true, value: function getAnimations(o) {
      const sub = !!(o && o.subtree)
      const mine = a => a.effect.target === this || (sub && this.contains(a.effect.target))
      return [...css().filter(mine), ...[...live].filter(a => relevant(a) && !(a instanceof CSSAnimation) && mine(a))]
    } })
    for (const P of [g.Document.prototype, g.ShadowRoot && g.ShadowRoot.prototype].filter(Boolean)) {
      Object.defineProperty(P, 'getAnimations', { configurable: true, writable: true, value: function getAnimations() {
        const mine = a => a.effect.target.isConnected && (P !== g.Document.prototype ? this.contains(a.effect.target) : a.effect.target.ownerDocument === this)
        return [...css().filter(mine), ...[...live].filter(a => relevant(a) && !(a instanceof CSSAnimation) && mine(a))]
      } })
    }
  }
})(window)
