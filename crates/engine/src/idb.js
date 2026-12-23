// IndexedDB's API, over the rows script/storage.rs keeps (__idb). Run when a
// page first touches `indexedDB` or one of its classes (see prelude.js).
(function (g) {
  'use strict'
  const { setTimeout, queueMicrotask } = g
  const firePath = g.__firePath
  const err = (name, message) => new DOMException(message, name)
  const hidden = (o, props) => { for (const k of Object.keys(props)) Object.defineProperty(o, k, { value: props[k], writable: true, configurable: true }); return o }
  const task = f => setTimeout(f, 0)
  const own = Object.prototype.hasOwnProperty
  const needs = (n, k, what) => { if (n < k) throw new TypeError(`Failed to execute ${what}: ${k} argument${k > 1 ? 's' : ''} required, but only ${n} present.`) }
  // Objects only this file makes.
  let making = false
  const make = (C, ...a) => { making = true; try { return new C(...a) } finally { making = false } }
  const guard = () => { if (!making) throw new TypeError('Illegal constructor'); making = false }

  class DOMStringList {
    constructor(list) { guard(); list = [...list].sort((a, b) => (a < b ? -1 : a > b ? 1 : 0)); list.forEach((v, i) => Object.defineProperty(this, i, { value: v, enumerable: true, configurable: true })); hidden(this, { _l: list }) }
    get length() { return this._l.length }
    item(i) { return this._l[i >>> 0] ?? null }
    contains(s) { return this._l.includes(String(s)) }
    [Symbol.iterator]() { return this._l[Symbol.iterator]() }
  }
  const names = list => make(DOMStringList, list)

  // ------------------------------------------------------------ keys
  const toKey = v => {
    let k
    try { k = __idbKey(v) } catch (e) { throw e }
    if (k === undefined) throw err('DataError', 'The parameter is not a valid key.')
    return k
  }
  const isRange = r => r instanceof IDBKeyRange
  class IDBKeyRange {
    constructor(lower, upper, lowerOpen, upperOpen) { guard(); hidden(this, { _r: [lower, upper, lowerOpen, upperOpen] }) }
    get lower() { return this._r[0] }
    get upper() { return this._r[1] }
    get lowerOpen() { return this._r[2] }
    get upperOpen() { return this._r[3] }
    includes(key) {
      needs(arguments.length, 1, "'includes' on 'IDBKeyRange'")
      const k = toKey(key), [l, u, lo, uo] = this._r
      const a = l === undefined ? 1 : __idbCmp(k, l), b = u === undefined ? -1 : __idbCmp(k, u)
      return (lo ? a > 0 : a >= 0) && (uo ? b < 0 : b <= 0)
    }
    static only(v) { needs(arguments.length, 1, "'only' on 'IDBKeyRange'"); const k = toKey(v); return make(IDBKeyRange, k, k, false, false) }
    static lowerBound(v, open) { needs(arguments.length, 1, "'lowerBound' on 'IDBKeyRange'"); return make(IDBKeyRange, toKey(v), undefined, !!open, true) }
    static upperBound(v, open) { needs(arguments.length, 1, "'upperBound' on 'IDBKeyRange'"); return make(IDBKeyRange, undefined, toKey(v), true, !!open) }
    static bound(l, u, lo, uo) {
      needs(arguments.length, 2, "'bound' on 'IDBKeyRange'")
      l = toKey(l); u = toKey(u)
      const c = __idbCmp(l, u)
      if (c > 0 || (c === 0 && (lo || uo))) throw err('DataError', c > 0 ? 'The lower key is greater than the upper key.' : 'The lower key and upper key are equal and one of the bounds is open.')
      return make(IDBKeyRange, l, u, !!lo, !!uo)
    }
  }
  // A query as a range: undefined for everything, unless there has to be one.
  const rangeOf = (q, must) => {
    if (isRange(q)) return q._r
    if (q === undefined || q === null) { if (must) throw err('DataError', 'No key or key range specified.'); return undefined }
    const k = toKey(q)
    return [k, k, false, false]
  }

  // Key paths: a string of dotted names, or a list of them.
  const NAME = /^[A-Za-z_$\u00aa-\uffff][\w$\u00aa-\uffff]*$/
  const PATH = { test: p => p === '' || p.split('.').every(k => NAME.test(k)) }
  const checkPath = p => {
    if (Array.isArray(p)) { p = p.map(String); if (!p.length || p.some(x => !PATH.test(x))) throw err('SyntaxError', 'The keyPath argument contains an invalid key path.'); return p }
    p = String(p)
    if (!PATH.test(p)) throw err('SyntaxError', 'The keyPath argument contains an invalid key path.')
    return p
  }
  // The value at a path, or undefined if there's none.
  const at = (v, path) => {
    if (Array.isArray(path)) { const out = []; for (const p of path) { const x = at(v, p); if (x === undefined) return undefined; out.push(x) } return out }
    if (path === '') return v
    for (const k of path.split('.')) {
      if (typeof v === 'string' && k === 'length') v = v.length
      else if (v === null || typeof v !== 'object') return undefined
      else if (own.call(v, k)) v = v[k]
      else if (g.Blob && v instanceof g.Blob && ['size', 'type', 'name', 'lastModified'].includes(k)) v = v[k]
      else return undefined
    }
    return v
  }
  const canInject = (v, path) => {
    const ks = path.split('.')
    for (const k of ks) { if (v === null || typeof v !== 'object') return false; if (!own.call(v, k)) return true; v = v[k] }
    return true
  }
  const inject = (v, path, key) => {
    const ks = path.split('.'), last = ks.pop()
    for (const k of ks) { if (!own.call(v, k)) v[k] = {}; v = v[k] }
    v[last] = key
  }
  // What an index holds for a value: [] if it has no (valid) key there.
  const indexKeys = (ix, v) => {
    let k
    try { k = at(v, ix.keyPath) } catch (_) { return [] }
    if (k === undefined) return []
    if (!ix.multiEntry || !Array.isArray(k)) { const x = safeKey(k); return x === undefined ? [] : [x] }
    const out = []
    for (const e of k) { const x = safeKey(e); if (x !== undefined && !out.some(o => __idbCmp(o, x) === 0)) out.push(x) }
    return out
  }
  const safeKey = v => { try { return __idbKey(v) } catch (_) { return undefined } }

  // ------------------------------------------------------------ events
  const handlers = (C, list) => {
    for (const k of list) Object.defineProperty(C.prototype, 'on' + k, { get() { return (this._on && this._on[k]) || null }, set(f) { if (!this._on) hidden(this, { _on: {} }); this._on[k] = typeof f === 'function' ? f : null }, configurable: true, enumerable: true })
  }
  class IDBVersionChangeEvent extends Event {
    constructor(type, init) { super(type, init); hidden(this, { _o: (init && init.oldVersion) || 0, _n: init && init.newVersion !== undefined ? init.newVersion : null }) }
    get oldVersion() { return this._o }
    get newVersion() { return this._n }
  }

  class IDBRequest extends EventTarget {
    constructor(source, tx) { guard(); super(); hidden(this, { _source: source, _tx: tx, _done: false, _result: undefined, _error: null }) }
    get result() { if (!this._done) throw err('InvalidStateError', "Failed to read the 'result' property from 'IDBRequest': The request has not finished."); return this._result }
    get error() { if (!this._done) throw err('InvalidStateError', "Failed to read the 'error' property from 'IDBRequest': The request has not finished."); return this._error }
    get source() { return this._source }
    get transaction() { return this._tx }
    get readyState() { return this._done ? 'done' : 'pending' }
  }
  handlers(IDBRequest, ['success', 'error'])
  class IDBOpenDBRequest extends IDBRequest {}
  handlers(IDBOpenDBRequest, ['blocked', 'upgradeneeded'])

  // ------------------------------------------------------------ transactions
  let txId = 0
  // Each database's unfinished transactions, in the order they were made.
  const live = new Map()
  const clash = (a, b) => (a._mode !== 'readonly' || b._mode !== 'readonly') && a._scope.some(s => b._scope.includes(s))
  class IDBTransaction extends EventTarget {
    constructor(db, scope, mode, durability) {
      guard()
      super()
      // state: active, inactive, committing, finished
      hidden(this, { _db: db, _scope: scope, _mode: mode, _dur: durability, _state: 'active', _error: null, _queue: [], _started: false, _stores: new Map(), _id: ++txId, _open: null, _busy: false })
      const l = live.get(db._name) || (live.set(db._name, []), live.get(db._name))
      l.push(this)
    }
    get objectStoreNames() { return names(this._mode === 'versionchange' ? this._db._meta.keys() : this._scope) }
    get mode() { return this._mode }
    get durability() { return this._dur }
    get db() { return this._db }
    get error() { return this._error }
    objectStore(name) {
      needs(arguments.length, 1, "'objectStore' on 'IDBTransaction'")
      name = String(name)
      if (this._state === 'finished') throw err('InvalidStateError', "Failed to execute 'objectStore' on 'IDBTransaction': The transaction has finished.")
      const s = this._stores.get(name)
      if (s) return s
      const meta = (this._mode === 'versionchange' || this._scope.includes(name)) && this._db._meta.get(name)
      if (!meta) throw err('NotFoundError', "Failed to execute 'objectStore' on 'IDBTransaction': The specified object store was not found.")
      const o = make(IDBObjectStore, this, name, meta)
      this._stores.set(name, o)
      return o
    }
    abort() {
      if (this._state === 'finished' || this._state === 'committing') throw err('InvalidStateError', "Failed to execute 'abort' on 'IDBTransaction': The transaction has finished.")
      abort(this, null)
    }
    commit() {
      if (this._state !== 'active') throw err('InvalidStateError', "Failed to execute 'commit' on 'IDBTransaction': The transaction is not active.")
      this._state = 'committing'
      if (!this._busy) go(this)
    }
  }
  handlers(IDBTransaction, ['abort', 'complete', 'error'])
  const active = (tx, what) => { if (tx._state !== 'active') throw err('TransactionInactiveError', `Failed to execute '${what}': The transaction is ${tx._state === 'finished' ? 'finished' : 'inactive or finished'}.`) }

  // Starts the transactions that nothing before them is in the way of.
  const startAll = name => {
    const l = live.get(name) || []
    l.forEach((tx, i) => { if (!tx._started && !l.slice(0, i).some(o => clash(o, tx))) { tx._started = true; __idb('begin', tx._id, name, tx._mode === 'versionchange'); go(tx) } })
  }
  // The transaction's next step, as a task of its own: its next request, or its end. (It stays
  // active until then, so what a handler's promises go on to do still belongs to it.)
  const go = tx => {
    if (!tx._started || tx._busy || tx._state === 'finished') return
    tx._busy = true
    task(() => {
      tx._busy = false
      if (tx._state === 'finished') return
      if (tx._state === 'active') tx._state = 'inactive'
      const next = tx._queue.shift()
      if (next) step(tx, ...next)
      else finish(tx)
    })
  }
  const step = (tx, req, work) => {
    let error = null, result
    try { result = work() } catch (e) { error = e }
    // (The next step goes in line before anything the handlers set going.)
    go(tx)
    settle(tx, req, error, result)
  }
  const settle = (tx, req, error, result) => {
    req._done = true
    req._result = error ? undefined : result
    req._error = error
    const e = new Event(error ? 'error' : 'success', { bubbles: !!error, cancelable: !!error })
    const was = tx._state
    if (was === 'inactive') tx._state = 'active'
    const threw = firePath(e, [req, tx, tx._db])
    if (tx._state === 'finished' || tx._state === 'committing') return
    if (threw) abort(tx, err('AbortError', 'An event handler threw an exception.'))
    else if (error && !e.defaultPrevented) abort(tx, error)
  }
  const done = tx => {
    const l = live.get(tx._db._name)
    const k = l ? l.indexOf(tx) : -1
    if (k >= 0) l.splice(k, 1)
    startAll(tx._db._name)
    if (tx._db._closing) closeNow(tx._db)
  }
  const finish = tx => {
    tx._state = 'finished'
    if (tx._started) __idb('end', tx._id, true)
    if (tx._open) tx._db._up = null
    firePath(new Event('complete'), [tx, tx._db])
    if (tx._open) tx._open(null)
    done(tx)
  }
  const abort = (tx, error) => {
    tx._state = 'finished'
    tx._error = error
    if (tx._started) __idb('end', tx._id, false)
    if (tx._mode === 'versionchange') revert(tx)
    const left = tx._queue.splice(0)
    task(() => {
      for (const [req] of left) {
        req._done = true; req._result = undefined; req._error = err('AbortError', 'The transaction was aborted, so the request cannot be fulfilled.')
        firePath(new Event('error', { bubbles: true, cancelable: true }), [req, tx, tx._db])
      }
      if (tx._open) tx._db._up = null
      firePath(new Event('abort', { bubbles: true }), [tx, tx._db])
      if (tx._open) tx._open(err('AbortError', 'The version change transaction was aborted.'))
      done(tx)
    })
  }
  const ask = (tx, source, work, req) => {
    if (req) { req._done = false; req._result = undefined; req._error = null }
    else req = make(IDBRequest, source, tx)
    tx._queue.push([req, work])
    go(tx)
    return req
  }

  // ------------------------------------------------------------ databases
  const connections = new Map() // name → its open connections (in this page)
  const readMeta = name => {
    const info = __idb('info', name)
    const meta = new Map()
    if (info) for (const [n, path, auto, list] of info[1]) {
      const indexes = new Map()
      for (const [m, p, unique, multiEntry] of list) indexes.set(m, { keyPath: JSON.parse(p), unique, multiEntry })
      meta.set(n, { keyPath: JSON.parse(path), auto, indexes })
    }
    return meta
  }
  const revert = tx => {
    const db = tx._db
    db._meta = tx._before.meta
    db._version = tx._before.version
    for (const s of tx._stores.values()) { s._deleted = !db._meta.has(s._first); if (s._deleted) s._meta = Object.assign({}, s._meta, { indexes: new Map() }); if (!s._deleted) { s._name = s._first; s._meta = db._meta.get(s._first) } for (const x of s._ix.values()) { x._deleted = s._deleted || !s._meta.indexes.has(x._first); if (!x._deleted) x._name = x._first } }
  }
  class IDBDatabase extends EventTarget {
    constructor(name, version) {
      guard()
      super()
      hidden(this, { _name: name, _version: version, _meta: readMeta(name), _closing: false, _closed: false, _up: null })
      const l = connections.get(name) || (connections.set(name, new Set()), connections.get(name))
      l.add(this)
    }
    get name() { return this._name }
    get version() { return this._version }
    get objectStoreNames() { return names(this._meta.keys()) }
    transaction(scope, mode, opts) {
      needs(arguments.length, 1, "'transaction' on 'IDBDatabase'")
      const list = [...new Set(typeof scope === 'object' && scope !== null && typeof scope[Symbol.iterator] === 'function' ? [...scope].map(String) : [String(scope)])]
      mode = mode === undefined ? 'readonly' : String(mode)
      const dur = opts && opts.durability !== undefined ? String(opts.durability) : 'default'
      if (!['default', 'strict', 'relaxed'].includes(dur)) throw new TypeError(`Failed to execute 'transaction' on 'IDBDatabase': '${dur}' is not a valid durability.`)
      if (!['readonly', 'readwrite', 'versionchange'].includes(mode)) throw new TypeError(`Failed to execute 'transaction' on 'IDBDatabase': '${mode}' is not a valid IDBTransactionMode.`)
      if (this._up) throw err('InvalidStateError', "Failed to execute 'transaction' on 'IDBDatabase': A version change transaction is running.")
      if (this._closing) throw err('InvalidStateError', "Failed to execute 'transaction' on 'IDBDatabase': The database connection is closing.")
      if (list.some(n => !this._meta.has(n))) throw err('NotFoundError', "Failed to execute 'transaction' on 'IDBDatabase': One of the specified object stores was not found.")
      if (!list.length) throw err('InvalidAccessError', "Failed to execute 'transaction' on 'IDBDatabase': The storeNames parameter was empty.")
      if (mode === 'versionchange') throw new TypeError("Failed to execute 'transaction' on 'IDBDatabase': The mode provided ('versionchange') is not one of 'readonly' or 'readwrite'.")
      const tx = make(IDBTransaction, this, list, mode, dur)
      startAll(this._name)
      if (!tx._started) task(() => { if (!tx._started && tx._state === 'active') tx._state = 'inactive' })
      return tx
    }
    close() { this._closing = true; closeNow(this) }
    createObjectStore(name, opts) {
      needs(arguments.length, 1, "'createObjectStore' on 'IDBDatabase'")
      name = String(name)
      const tx = upgrading(this, 'createObjectStore')
      const path = opts && opts.keyPath !== undefined && opts.keyPath !== null ? checkPath(opts.keyPath) : null
      const auto = !!(opts && opts.autoIncrement)
      if (this._meta.has(name)) throw err('ConstraintError', "Failed to execute 'createObjectStore' on 'IDBDatabase': An object store with the specified name already exists.")
      if (auto && (path === '' || Array.isArray(path))) throw err('InvalidAccessError', "Failed to execute 'createObjectStore' on 'IDBDatabase': The autoIncrement option was set but the keyPath option was empty or an array.")
      const meta = { keyPath: path, auto, indexes: new Map() }
      this._meta.set(name, meta)
      __idb('store+', this._name, name, JSON.stringify(path), auto)
      const s = make(IDBObjectStore, tx, name, meta)
      tx._stores.set(name, s)
      return s
    }
    deleteObjectStore(name) {
      needs(arguments.length, 1, "'deleteObjectStore' on 'IDBDatabase'")
      name = String(name)
      const tx = upgrading(this, 'deleteObjectStore')
      if (!this._meta.has(name)) throw err('NotFoundError', "Failed to execute 'deleteObjectStore' on 'IDBDatabase': The specified object store was not found.")
      this._meta.delete(name)
      const s = tx._stores.get(name)
      if (s) { s._deleted = true; for (const x of s._ix.values()) x._deleted = true; tx._stores.delete(name) }
      // (After the requests made before it.)
      const n = this._name
      later(tx, () => __idb('store-', n, name))
    }
  }
  handlers(IDBDatabase, ['abort', 'close', 'error', 'versionchange'])
  // Work with no request of its own, in turn with the transaction's requests.
  const later = (tx, work) => { if (!tx._queue.length) work(); else { const last = tx._queue[tx._queue.length - 1], f = last[1]; last[1] = () => { try { return f() } finally { work() } } } }
  const upgrading = (db, what) => {
    const tx = db._up
    if (!tx) throw err('InvalidStateError', `Failed to execute '${what}' on 'IDBDatabase': The database is not running a version change transaction.`)
    active(tx, what + "' on 'IDBDatabase")
    return tx
  }
  const closeNow = db => {
    if (db._closed || (live.get(db._name) || []).some(tx => tx._db === db)) return
    db._closed = true
    const l = connections.get(db._name)
    if (l) l.delete(db)
    const w = waiting.get(db._name)
    if (w) w()
  }

  // ------------------------------------------------------------ opening and deleting
  const waiting = new Map() // name → who waits for its connections to close
  const queues = new Map() // name → opens and deletes to come
  const enqueue = (name, work) => {
    let q = queues.get(name)
    if (!q) queues.set(name, (q = { list: [], busy: false }))
    q.list.push(work)
    const next = () => { if (q.busy || !q.list.length) return; q.busy = true; const w = q.list.shift(); task(() => w(() => { q.busy = false; next() })) }
    next()
  }
  // Asks the others using a database to close it, and goes on once they have.
  const alone = (name, req, old, version, then) => {
    const others = [...(connections.get(name) || [])]
    for (const c of others) if (!c._closing) firePath(new IDBVersionChangeEvent('versionchange', { oldVersion: old, newVersion: version }), [c])
    const left = () => others.some(c => !c._closed)
    task(() => {
      if (!left()) { then(); return }
      waiting.set(name, () => { if (!left()) { waiting.delete(name); task(then) } })
      firePath(new IDBVersionChangeEvent('blocked', { oldVersion: old, newVersion: version }), [req])
    })
  }
  const answer = (req, error, result, e) => { req._done = true; req._result = error ? undefined : result; req._error = error; firePath(e || new Event(error ? 'error' : 'success', { bubbles: !!error, cancelable: !!error }), [req]) }
  const changing = new Map() // databases being upgraded → the version they had
  class IDBFactory {
    constructor() { guard() }
    open(name, version) {
      needs(arguments.length, 1, "'open' on 'IDBFactory'")
      name = String(name)
      if (version !== undefined) { version = Number(version); if (!(version >= 1 && version <= Number.MAX_SAFE_INTEGER)) throw new TypeError("Failed to execute 'open' on 'IDBFactory': The version provided must be between 1 and 2^53 - 1."); version = Math.floor(version) }
      if (location.origin === 'null' && !/^file:/.test(location.href)) throw err('SecurityError', "Failed to execute 'open' on 'IDBFactory': access to the Indexed Database API is denied in this context.")
      const req = make(IDBOpenDBRequest, null, null)
      enqueue(name, next => {
        const info = __idb('info', name), old = info ? info[0] : 0
        const want = version === undefined ? old || 1 : version
        if (old > want) { answer(req, err('VersionError', `The requested version (${want}) is less than the existing version (${old}).`)); next(); return }
        if (old === want) { answer(req, null, make(IDBDatabase, name, want)); next(); return }
        alone(name, req, old, want, () => {
          const before = { meta: readMeta(name), version: old }
          const db = make(IDBDatabase, name, want)
          const tx = make(IDBTransaction, db, [], 'versionchange', 'default')
          tx._before = before
          db._up = tx
          tx._started = true
          tx._busy = true
          __idb('begin', tx._id, name, true)
          __idb('create', name, want)
          changing.set(name, old)
          tx._open = error => {
            req._tx = null
            changing.delete(name)
            if (!error && db._closing) error = err('AbortError', 'The connection was closed.')
            if (error) { db._closing = true; if (!db._closed) { db._closed = true; connections.get(name).delete(db) } }
            // (After the transaction's own event.)
            task(() => { answer(req, error, db); next() })
          }
          req._done = true; req._result = db; req._tx = tx
          const threw = firePath(new IDBVersionChangeEvent('upgradeneeded', { oldVersion: old, newVersion: want }), [req])
          tx._busy = false
          if (threw && tx._state !== 'finished') abort(tx, err('AbortError', 'An event handler threw an exception.'))
          else go(tx)
        })
      })
      return req
    }
    deleteDatabase(name) {
      needs(arguments.length, 1, "'deleteDatabase' on 'IDBFactory'")
      name = String(name)
      const req = make(IDBOpenDBRequest, null, null)
      enqueue(name, next => {
        const info = __idb('info', name), old = info ? info[0] : 0
        const gone = () => { __idb('drop', name); answer(req, null, undefined, new IDBVersionChangeEvent('success', { oldVersion: old, newVersion: null })); next() }
        if (info) alone(name, req, old, null, gone); else gone()
      })
      return req
    }
    databases() { return new Promise(r => task(() => r(__idb('list').filter(d => d[0][0] !== '\0').map(([name, version]) => ({ name, version: changing.has(name) ? changing.get(name) : version })).filter(d => d.version)))) }
    cmp(a, b) { needs(arguments.length, 2, "'cmp' on 'IDBFactory'"); return __idbCmp(toKey(a), toKey(b)) }
  }

  // ------------------------------------------------------------ stores and indexes
  const DIRECTIONS = ['next', 'nextunique', 'prev', 'prevunique']
  const direction = d => { d = d === undefined ? 'next' : String(d); if (!DIRECTIONS.includes(d)) throw new TypeError(`'${d}' is not a valid IDBCursorDirection.`); return d }
  const usable = (s, what) => {
    if (s._deleted || (s._store && s._store._deleted)) throw err('InvalidStateError', `Failed to execute '${what}': The object store or index has been deleted.`)
    active(s._tx, what)
  }
  const writable = (s, what) => { usable(s, what); if (s._tx._mode === 'readonly') throw err('ReadOnlyError', `Failed to execute '${what}': The transaction is read-only.`) }
  const limitOf = n => { if (n === undefined) return 0; n = Number(n); if (!(n >= 0 && n <= 4294967295)) throw new TypeError('The count is outside the range of an unsigned long.'); return Math.trunc(n) }
  // What stores and indexes both do. `_ixn` is an index's name (null for a store).
  const walk = (s, r, o) => __idb('walk', s._tx._db._name, s._store ? s._store._name : s._name, s._store ? s._name : null, r, o.back, o.unique, o.after, o.limit, o.bare)
  class Source {
    get name() { return this._name }
    get keyPath() { const p = (this._meta).keyPath; if (!Array.isArray(p)) return p; return this._path || (hidden(this, { _path: p.slice() }), this._path) }
    get(q) { needs(arguments.length, 1, `'get' on '${this._kind}'`); return one(this, 'get', q, false) }
    getKey(q) { needs(arguments.length, 1, `'getKey' on '${this._kind}'`); return one(this, 'getKey', q, true) }
    getAll(q, n) { return many(this, 'getAll', q, n, 'value') }
    getAllKeys(q, n) { return many(this, 'getAllKeys', q, n, 'key') }
    getAllRecords(o) { return many(this, 'getAllRecords', o === undefined ? {} : o, undefined, 'record') }
    count(q) {
      usable(this, 'count')
      const r = rangeOf(q)
      return ask(this._tx, this, () => __idb('count', this._tx._db._name, this._store ? this._store._name : this._name, this._store ? this._name : null, r))
    }
    openCursor(q, d) { return cursor(this, 'openCursor', q, d, IDBCursorWithValue) }
    openKeyCursor(q, d) { return cursor(this, 'openKeyCursor', q, d, IDBCursor) }
  }
  const one = (s, what, q, bare) => {
    usable(s, what)
    const r = rangeOf(q, true)
    return ask(s._tx, s, () => { const f = walk(s, r, { limit: 1, bare })[0]; return f ? (bare ? f[1] : f[2]) : undefined })
  }
  class IDBRecord {
    constructor(k, p, v) { guard(); hidden(this, { _k: k, _p: p, _v: v }) }
    get key() { return this._k }
    get primaryKey() { return this._p }
    get value() { return this._v }
  }
  const many = (s, what, q, n, kind) => {
    usable(s, what)
    // (getAll({ query, count, direction }) too.)
    let d = 'next'
    if (q !== null && typeof q === 'object' && !isRange(q) && !Array.isArray(q) && !(q instanceof Date) && !(q instanceof ArrayBuffer) && !ArrayBuffer.isView(q)) { d = direction(q.direction); n = q.count; q = q.query }
    const r = rangeOf(q), limit = limitOf(n)
    return ask(s._tx, s, () => walk(s, r, { limit, back: d.startsWith('prev'), unique: d.endsWith('unique'), bare: kind === 'key' }).map(f => (kind === 'value' ? f[2] : kind === 'key' ? f[1] : make(IDBRecord, f[0], f[1], f[2]))))
  }
  const put = (s, v, key, given, add, cursor) => {
    const what = add ? 'add' : 'put', m = s._meta, tx = s._tx
    writable(s, `${what}' on 'IDBObjectStore`)
    if (m.keyPath !== null && given) throw err('DataError', `Failed to execute '${what}' on 'IDBObjectStore': The object store uses in-line keys and the key parameter was provided.`)
    if (m.keyPath === null && !m.auto && !given) throw err('DataError', `Failed to execute '${what}' on 'IDBObjectStore': The object store uses out-of-line keys and has no key generator and the key parameter was not provided.`)
    let k = given ? toKey(key) : undefined
    // (Getters in the value can't use the transaction.)
    tx._state = 'inactive'
    try { v = structuredClone(v) } finally { if (tx._state === 'inactive') tx._state = 'active' }
    if (m.keyPath !== null) {
      const x = at(v, m.keyPath)
      if (x !== undefined) k = toKey(x)
      else if (!m.auto) throw err('DataError', `Failed to execute '${what}' on 'IDBObjectStore': Evaluating the object store's key path did not yield a value.`)
      else if (!canInject(v, m.keyPath)) throw err('DataError', `Failed to execute '${what}' on 'IDBObjectStore': A generated key could not be inserted into the value.`)
      if (cursor !== undefined && (k === undefined || __idbCmp(k, cursor) !== 0)) throw err('DataError', "Failed to execute 'update' on 'IDBCursor': The effective object store of this cursor uses in-line keys and evaluating the key path of the value parameter results in a different value than the cursor's effective key.")
    }
    const indexes = [...m.indexes]
    return [() => {
      const db = tx._db._name, name = s._name
      let after
      if (m.auto) {
        const next = __idb('next', db, name)
        if (k === undefined) {
          if (next > 9007199254740992) throw err('ConstraintError', 'The key generator has reached its maximum.')
          k = next
          if (m.keyPath !== null) inject(v, m.keyPath, k)
          after = next + 1
        } else if (typeof k === 'number' && k >= next) after = (k >= 9007199254740992 ? 9007199254740994 : Math.floor(k) + 1)
      }
      const entries = []
      for (const [n, ix] of indexes) for (const x of indexKeys(ix, v)) entries.push([n, x])
      const r = __idb('put', db, name, tx._id, k, v, entries, add)
      if (r === 1) throw err('ConstraintError', add ? 'Key already exists in the object store, or in one of its unique indexes.' : 'A unique index already has the key.')
      if (r === 2) throw err('QuotaExceededError', 'The site has no storage left.')
      if (after !== undefined) __idb('next', db, name, tx._id, after)
      return k
    }]
  }
  class IDBObjectStore extends Source {
    constructor(tx, name, meta) { guard(); super(); hidden(this, { _tx: tx, _name: name, _first: name, _meta: meta, _deleted: false, _ix: new Map(), _kind: 'IDBObjectStore' }) }
    set name(n) {
      n = String(n)
      if (this._deleted) throw err('InvalidStateError', 'The object store has been deleted.')
      if (this._tx._mode !== 'versionchange') throw err('InvalidStateError', 'The transaction is not a version change transaction.')
      active(this._tx, 'name')
      if (n === this._name) return
      const db = this._tx._db, old = this._name
      if (db._meta.has(n)) throw err('ConstraintError', 'An object store with the specified name already exists.')
      db._meta.delete(old); db._meta.set(n, this._meta)
      this._tx._stores.delete(old); this._tx._stores.set(n, this)
      // (At once: requests made before it look for the store by the name it has when they run.)
      __idb('store=', db._name, old, n)
      this._name = n
    }
    get name() { return this._name }
    get indexNames() { return names(this._meta.indexes.keys()) }
    get transaction() { return this._tx }
    get autoIncrement() { return this._meta.auto }
    put(v, k) { needs(arguments.length, 1, "'put' on 'IDBObjectStore'"); return ask(this._tx, this, ...put(this, v, k, k !== undefined, false)) }
    add(v, k) { needs(arguments.length, 1, "'add' on 'IDBObjectStore'"); return ask(this._tx, this, ...put(this, v, k, k !== undefined, true)) }
    delete(q) {
      needs(arguments.length, 1, "'delete' on 'IDBObjectStore'")
      writable(this, "delete' on 'IDBObjectStore")
      const r = rangeOf(q, true)
      return ask(this._tx, this, () => __idb('delete', this._tx._db._name, this._name, this._tx._id, r))
    }
    clear() { writable(this, "clear' on 'IDBObjectStore"); return ask(this._tx, this, () => __idb('delete', this._tx._db._name, this._name, this._tx._id, undefined)) }
    index(name) {
      needs(arguments.length, 1, "'index' on 'IDBObjectStore'")
      name = String(name)
      if (this._deleted) throw err('InvalidStateError', "Failed to execute 'index' on 'IDBObjectStore': The object store has been deleted.")
      if (this._tx._state === 'finished') throw err('InvalidStateError', "Failed to execute 'index' on 'IDBObjectStore': The transaction has finished.")
      const x = this._ix.get(name)
      if (x) return x
      const meta = this._meta.indexes.get(name)
      if (!meta) throw err('NotFoundError', "Failed to execute 'index' on 'IDBObjectStore': The specified index was not found.")
      const ix = make(IDBIndex, this, name, meta)
      this._ix.set(name, ix)
      return ix
    }
    createIndex(name, path, opts) {
      needs(arguments.length, 2, "'createIndex' on 'IDBObjectStore'")
      name = String(name)
      const tx = this._tx
      if (tx._mode !== 'versionchange') throw err('InvalidStateError', "Failed to execute 'createIndex' on 'IDBObjectStore': The database is not running a version change transaction.")
      if (this._deleted) throw err('InvalidStateError', "Failed to execute 'createIndex' on 'IDBObjectStore': The object store has been deleted.")
      active(tx, "createIndex' on 'IDBObjectStore")
      if (this._meta.indexes.has(name)) throw err('ConstraintError', "Failed to execute 'createIndex' on 'IDBObjectStore': An index with the specified name already exists.")
      path = checkPath(path)
      const unique = !!(opts && opts.unique), multiEntry = !!(opts && opts.multiEntry)
      if (Array.isArray(path) && multiEntry) throw err('InvalidAccessError', "Failed to execute 'createIndex' on 'IDBObjectStore': The keyPath argument was an array and the multiEntry option is true.")
      const meta = { keyPath: path, unique, multiEntry }
      this._meta.indexes.set(name, meta)
      const db = tx._db._name
      // The rows there already, once it's this one's turn (a key twice in a unique index ends the transaction).
      const fill = () => {
        const s = this._name
        __idb('index+', db, s, name, JSON.stringify(path), unique, multiEntry)
        for (const [, k, v] of __idb('walk', db, s, null, undefined, false, false, undefined, 0, false)) {
          for (const x of indexKeys(meta, v)) if (!__idb('entry', db, s, name, k, x)) { task(() => { if (tx._state !== 'finished') abort(tx, err('ConstraintError', 'A unique index would hold a key twice.')) }); return }
        }
      }
      later(tx, fill)
      const ix = make(IDBIndex, this, name, meta)
      this._ix.set(name, ix)
      return ix
    }
    deleteIndex(name) {
      needs(arguments.length, 1, "'deleteIndex' on 'IDBObjectStore'")
      name = String(name)
      const tx = this._tx
      if (tx._mode !== 'versionchange') throw err('InvalidStateError', "Failed to execute 'deleteIndex' on 'IDBObjectStore': The database is not running a version change transaction.")
      if (this._deleted) throw err('InvalidStateError', "Failed to execute 'deleteIndex' on 'IDBObjectStore': The object store has been deleted.")
      active(tx, "deleteIndex' on 'IDBObjectStore")
      if (!this._meta.indexes.has(name)) throw err('NotFoundError', "Failed to execute 'deleteIndex' on 'IDBObjectStore': The specified index was not found.")
      this._meta.indexes.delete(name)
      const x = this._ix.get(name)
      if (x) { x._deleted = true; this._ix.delete(name) }
      later(tx, () => __idb('index-', tx._db._name, this._name, name))
    }
  }
  class IDBIndex extends Source {
    constructor(store, name, meta) { guard(); super(); hidden(this, { _tx: store._tx, _store: store, _name: name, _first: name, _meta: meta, _deleted: false, _kind: 'IDBIndex' }) }
    set name(n) {
      n = String(n)
      if (this._deleted || this._store._deleted) throw err('InvalidStateError', 'The index has been deleted.')
      if (this._tx._mode !== 'versionchange') throw err('InvalidStateError', 'The transaction is not a version change transaction.')
      active(this._tx, 'name')
      if (n === this._name) return
      const m = this._store._meta.indexes, old = this._name
      if (m.has(n)) throw err('ConstraintError', 'An index with the specified name already exists.')
      m.delete(old); m.set(n, this._meta)
      this._store._ix.delete(old); this._store._ix.set(n, this)
      __idb('index=', this._tx._db._name, this._store._name, old, n)
      this._name = n
    }
    get name() { return this._name }
    get objectStore() { return this._store }
    get multiEntry() { return this._meta.multiEntry }
    get unique() { return this._meta.unique }
  }

  // ------------------------------------------------------------ cursors
  const cursor = (s, what, q, d, C) => {
    usable(s, what)
    const r = rangeOf(q)
    d = direction(d)
    const c = make(C, s, d, r)
    c._req = ask(s._tx, s, () => move(c, undefined, 1))
    return c._req
  }
  // On to the next row (or the nth, or the first at a key): the cursor, or null at the end.
  const move = (c, to, n, pk) => {
    const back = c._dir.startsWith('prev')
    let r = c._range
    if (to !== undefined) {
      r = r ? r.slice() : [undefined, undefined, false, false]
      if (back) { if (r[1] === undefined || __idbCmp(to, r[1]) < 0) { r[1] = to; r[3] = false } } else if (r[0] === undefined || __idbCmp(to, r[0]) > 0) { r[0] = to; r[2] = false }
    }
    let after = c._pos, f
    for (;;) {
      const l = walk(c._src, r, { back, unique: c._dir.endsWith('unique'), after, limit: n, bare: !(c instanceof IDBCursorWithValue) })
      f = l.length === n ? l[n - 1] : undefined
      if (!f || pk === undefined) break
      const k = __idbCmp(f[0], to), p = __idbCmp(f[1], pk)
      if (back ? k < 0 || p <= 0 : k > 0 || p >= 0) break
      after = [f[0], f[1]]
    }
    if (!f) { c._pos = undefined; c._got = false; c._key = c._pk = c._value = undefined; return null }
    c._pos = [f[0], f[1]]; c._key = f[0]; c._pk = f[1]; c._value = f[2]; c._got = true
    return c
  }
  class IDBCursor {
    constructor(src, dir, range) { guard(); hidden(this, { _src: src, _dir: dir, _range: range, _pos: undefined, _key: undefined, _pk: undefined, _value: undefined, _got: false, _req: null }) }
    get source() { return this._src }
    get direction() { return this._dir }
    get key() { return this._key }
    get primaryKey() { return this._pk }
    get request() { return this._req }
    advance(n) {
      needs(arguments.length, 1, "'advance' on 'IDBCursor'")
      n = Number(n)
      if (!(n >= 0 && n <= 4294967295)) throw new TypeError("Failed to execute 'advance' on 'IDBCursor': Value is outside the 'unsigned long' value range.")
      n = Math.trunc(n)
      if (!n) throw new TypeError("Failed to execute 'advance' on 'IDBCursor': A count argument with value 0 (zero) was supplied, must be greater than 0.")
      ready(this, 'advance')
      this._got = false
      ask(this._src._tx, this._src, () => move(this, undefined, n), this._req)
    }
    continue(key) {
      ready(this, 'continue')
      if (key !== undefined) {
        key = toKey(key)
        const c = __idbCmp(key, this._key), back = this._dir.startsWith('prev')
        if (back ? c >= 0 : c <= 0) throw err('DataError', `Failed to execute 'continue' on 'IDBCursor': The parameter is ${back ? 'greater' : 'less'} than or equal to this cursor's position.`)
      }
      this._got = false
      ask(this._src._tx, this._src, () => move(this, key, 1), this._req)
    }
    continuePrimaryKey(key, pk) {
      needs(arguments.length, 2, "'continuePrimaryKey' on 'IDBCursor'")
      active(this._src._tx, "continuePrimaryKey' on 'IDBCursor")
      if (this._src._deleted || (this._src._store && this._src._store._deleted)) throw err('InvalidStateError', "Failed to execute 'continuePrimaryKey' on 'IDBCursor': The cursor's source or effective object store has been deleted.")
      if (!this._src._store) throw err('InvalidAccessError', "Failed to execute 'continuePrimaryKey' on 'IDBCursor': The cursor's source is not an index.")
      if (this._dir.endsWith('unique')) throw err('InvalidAccessError', "Failed to execute 'continuePrimaryKey' on 'IDBCursor': The cursor's direction is not 'next' or 'prev'.")
      ready(this, 'continuePrimaryKey')
      key = toKey(key); pk = toKey(pk)
      const back = this._dir === 'prev', c = __idbCmp(key, this._key), p = __idbCmp(pk, this._pk)
      if (back ? c > 0 || (c === 0 && p >= 0) : c < 0 || (c === 0 && p <= 0)) throw err('DataError', "Failed to execute 'continuePrimaryKey' on 'IDBCursor': The parameter is not past this cursor's position.")
      this._got = false
      ask(this._src._tx, this._src, () => move(this, key, 1, pk), this._req)
    }
    update(v) {
      needs(arguments.length, 1, "'update' on 'IDBCursor'")
      const s = this._src._store || this._src
      writable(s, "update' on 'IDBCursor")
      ready(this, 'update')
      if (!(this instanceof IDBCursorWithValue)) throw err('InvalidStateError', "Failed to execute 'update' on 'IDBCursor': The cursor is a key cursor.")
      const inline = s._meta.keyPath !== null
      return ask(s._tx, this, ...put(s, v, inline ? undefined : this._pk, !inline, false, inline ? this._pk : undefined))
    }
    delete() {
      const s = this._src._store || this._src
      writable(s, "delete' on 'IDBCursor")
      ready(this, 'delete')
      if (!(this instanceof IDBCursorWithValue)) throw err('InvalidStateError', "Failed to execute 'delete' on 'IDBCursor': The cursor is a key cursor.")
      const k = this._pk
      return ask(s._tx, this, () => __idb('delete', s._tx._db._name, s._name, s._tx._id, [k, k, false, false]))
    }
  }
  class IDBCursorWithValue extends IDBCursor { get value() { return this._value } }
  const ready = (c, what) => {
    active(c._src._tx, `${what}' on 'IDBCursor`)
    if (c._src._deleted || (c._src._store && c._src._store._deleted)) throw err('InvalidStateError', `Failed to execute '${what}' on 'IDBCursor': The cursor's source or effective object store has been deleted.`)
    if (!c._got) throw err('InvalidStateError', `Failed to execute '${what}' on 'IDBCursor': The cursor is being iterated or has iterated past its end.`)
  }

  for (const [C, list] of [[IDBObjectStore, ['get', 'getKey', 'getAll', 'getAllKeys', 'getAllRecords', 'count', 'openCursor', 'openKeyCursor']], [IDBIndex, ['get', 'getKey', 'getAll', 'getAllKeys', 'getAllRecords', 'count', 'openCursor', 'openKeyCursor']]]) {
    for (const k of [...list, 'keyPath']) Object.defineProperty(C.prototype, k, Object.getOwnPropertyDescriptor(Source.prototype, k))
    Object.setPrototypeOf(C.prototype, Object.prototype)
  }
  const all = { DOMStringList, IDBCursor, IDBCursorWithValue, IDBDatabase, IDBFactory, IDBIndex, IDBKeyRange, IDBObjectStore, IDBOpenDBRequest, IDBRecord, IDBRequest, IDBTransaction, IDBVersionChangeEvent }
  for (const k of Object.keys(all)) {
    const P = all[k].prototype
    Object.defineProperty(P, Symbol.toStringTag, { value: k, configurable: true })
    for (const m of Object.getOwnPropertyNames(P)) { const d = Object.getOwnPropertyDescriptor(P, m); if (m !== 'constructor' && m[0] !== '_' && !d.enumerable) Object.defineProperty(P, m, Object.assign(d, { enumerable: true })) }
    Object.defineProperty(g, k, { value: all[k], writable: true, configurable: true, enumerable: false })
  }
  const factory = make(IDBFactory)
  Object.defineProperty(g, 'indexedDB', { get: () => factory, configurable: true, enumerable: true })
})(window)
