// The Cache API (`caches`): requests and the responses kept for them, in an
// IndexedDB database of its own that scripts don't see. Run with idb.js, when
// a script first asks for either.
(function (g) {
  'use strict'
  const NAME = '\0caches'
  const { Request, Response, Headers, fetch } = g
  const done = r => new Promise((ok, no) => { r.onsuccess = () => ok(r.result); r.onerror = () => no(r.error) })
  let opened
  const db = () => opened || (opened = new Promise((ok, no) => {
    const r = g.indexedDB.open(NAME, 1)
    // caches: { name, id }; entries: { cache, url, method, headers, response }, in the order they were put.
    r.onupgradeneeded = () => {
      r.result.createObjectStore('caches', { keyPath: 'id', autoIncrement: true }).createIndex('name', 'name', { unique: true })
      const s = r.result.createObjectStore('entries', { autoIncrement: true })
      s.createIndex('cache', 'cache')
      s.createIndex('url', ['cache', 'url'])
    }
    r.onsuccess = () => ok(r.result)
    r.onerror = () => { opened = null; no(r.error) }
  }))
  const store = async (name, mode) => (await db()).transaction(name, mode || 'readonly').objectStore(name)
  const bare = u => { const p = new URL(u); p.hash = ''; return p }
  const asRequest = r => (r instanceof Request ? r : new Request(r))
  const needs = (n, k, what) => { if (n < k) throw new TypeError(`Failed to execute ${what}: ${k} argument${k > 1 ? 's' : ''} required, but only ${n} present.`) }

  // Whether a kept entry answers `req`.
  const answers = (e, req, o) => {
    if (!o.ignoreMethod && req.method !== 'GET') return false
    const a = bare(e.url), b = bare(req.url)
    if (o.ignoreSearch) a.search = b.search = ''
    if (a.href !== b.href) return false
    if (o.ignoreVary) return true
    const vary = e.response.headers.find(h => h[0] === 'vary')
    if (!vary) return true
    const was = new Headers(e.headers)
    return vary[1].split(',').every(k => { k = k.trim(); return k !== '*' && was.get(k) === req.headers.get(k) })
  }
  const revive = e => {
    const { status, statusText, headers, url, type, redirected, body } = e.response
    const r = new Response(body, { status, statusText, headers, url })
    r['\0type'] = type
    r['\0redirected'] = redirected
    return r
  }
  const request = e => new Request(e.url, { method: e.method, headers: e.headers })
  // A cache's entries that answer `req` (all of them without one), with their keys.
  const find = async (id, req, o) => {
    const s = await store('entries')
    // By its address when that says enough, else each of them.
    const by = req && !o.ignoreSearch ? s.index('url').openCursor(g.IDBKeyRange.only([id, bare(req.url).href])) : s.index('cache').openCursor(g.IDBKeyRange.only(id))
    return new Promise((ok, no) => {
      const list = []
      by.onerror = () => no(by.error)
      by.onsuccess = () => {
        const c = by.result
        if (!c) return ok(list.sort((a, b) => a[0] - b[0]))
        if (!req || answers(c.value, req, o)) list.push([c.primaryKey, c.value])
        c.continue()
      }
    })
  }
  const kept = async (req, res) => {
    const url = new URL(req.url)
    if (!/^https?:$/.test(url.protocol)) throw new TypeError(`Failed to execute 'put' on 'Cache': Request scheme '${url.protocol.slice(0, -1)}' is unsupported`)
    if (req.method !== 'GET') throw new TypeError(`Failed to execute 'put' on 'Cache': Request method '${req.method}' is unsupported`)
    if (res.status === 206) throw new TypeError("Failed to execute 'put' on 'Cache': Partial response (status code 206) is unsupported")
    if ((res.headers.get('vary') || '').split(',').some(v => v.trim() === '*')) throw new TypeError("Failed to execute 'put' on 'Cache': Vary header contains *")
    if (res.bodyUsed) throw new TypeError("Failed to execute 'put' on 'Cache': Response body is already used")
    const body = await res.arrayBuffer()
    return { url: bare(req.url).href, method: req.method, headers: [...req.headers], response: { status: res.status, statusText: res.statusText, headers: [...res.headers], url: res.url, type: res.type, redirected: res.redirected, body: body.byteLength ? body : null } }
  }
  const write = async (id, entries) => {
    const olds = await Promise.all(entries.map(e => find(id, request(e), {})))
    const s = await store('entries', 'readwrite')
    for (const list of olds) for (const [k] of list) s.delete(k)
    await Promise.all(entries.map(e => done(s.add(Object.assign(e, { cache: id })))))
  }

  let making = false
  class Cache {
    constructor(id) { if (!making) throw new TypeError('Illegal constructor'); Object.defineProperty(this, '_id', { value: id }) }
    async match(request, options) { needs(arguments.length, 1, "'match' on 'Cache'"); const l = await find(this._id, asRequest(request), options || {}); return l.length ? revive(l[0][1]) : undefined }
    async matchAll(request, options) { return (await find(this._id, request === undefined ? null : asRequest(request), options || {})).map(e => revive(e[1])) }
    async keys(request_, options) { return (await find(this._id, request_ === undefined ? null : asRequest(request_), options || {})).map(e => request(e[1])) }
    async add(request) { needs(arguments.length, 1, "'add' on 'Cache'"); return this.addAll([request]) }
    async addAll(requests) {
      needs(arguments.length, 1, "'addAll' on 'Cache'")
      const list = Array.from(requests, asRequest)
      for (const r of list) if (!/^https?:/.test(r.url) || r.method !== 'GET') throw new TypeError("Failed to execute 'addAll' on 'Cache': Request scheme or method is unsupported")
      const got = await Promise.all(list.map(async r => {
        const res = await fetch(r.clone())
        if (!res.ok) throw new TypeError("Failed to execute 'addAll' on 'Cache': Request failed")
        return kept(r, res)
      }))
      await write(this._id, got)
    }
    async put(request, response) {
      needs(arguments.length, 2, "'put' on 'Cache'")
      if (!(response instanceof Response)) throw new TypeError("Failed to execute 'put' on 'Cache': parameter 2 is not of type 'Response'")
      await write(this._id, [await kept(asRequest(request), response)])
    }
    async delete(request, options) {
      needs(arguments.length, 1, "'delete' on 'Cache'")
      const list = await find(this._id, asRequest(request), options || {})
      const s = await store('entries', 'readwrite')
      await Promise.all(list.map(e => done(s.delete(e[0]))))
      return list.length > 0
    }
  }

  const idOf = async name => { const r = await done((await store('caches')).index('name').get(name)); return r && r.id }
  class CacheStorage {
    constructor() { if (!making) throw new TypeError('Illegal constructor') }
    async open(name) {
      needs(arguments.length, 1, "'open' on 'CacheStorage'")
      name = String(name)
      const s = await store('caches', 'readwrite'), had = await done(s.index('name').get(name))
      const id = had ? had.id : await done(s.add({ name }))
      making = true
      try { return new Cache(id) } finally { making = false }
    }
    async has(name) { needs(arguments.length, 1, "'has' on 'CacheStorage'"); return (await idOf(String(name))) !== undefined }
    async keys() { return (await done((await store('caches')).getAll())).map(c => c.name) }
    async delete(name) {
      needs(arguments.length, 1, "'delete' on 'CacheStorage'")
      const id = await idOf(String(name))
      if (id === undefined) return false
      const list = await find(id, null, {})
      await done((await store('caches', 'readwrite')).delete(id))
      const s = await store('entries', 'readwrite')
      await Promise.all(list.map(e => done(s.delete(e[0]))))
      return true
    }
    async match(request, options) {
      needs(arguments.length, 1, "'match' on 'CacheStorage'")
      const o = options || {}
      for (const name of o.cacheName !== undefined ? [String(o.cacheName)] : await this.keys()) {
        const id = await idOf(name), l = id === undefined ? [] : await find(id, asRequest(request), o)
        if (l.length) return revive(l[0][1])
      }
      return undefined
    }
  }
  making = true
  const caches = new CacheStorage()
  making = false
  for (const C of [Cache, CacheStorage]) {
    for (const k of Object.getOwnPropertyNames(C.prototype)) if (k !== 'constructor') Object.defineProperty(C.prototype, k, { enumerable: true })
    Object.defineProperty(C.prototype, Symbol.toStringTag, { value: C.name, configurable: true })
    Object.defineProperty(g, C.name, { value: C, writable: true, configurable: true, enumerable: false })
  }
  Object.defineProperty(g, 'caches', { get: () => caches, configurable: true, enumerable: true })
})(window)
