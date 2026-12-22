// The generic RegExp protocol (ECMA-262 22.2.6): what RegExp.prototype's
// [Symbol.match], [Symbol.replace] and friends do when a regexp's `exec`
// isn't the built-in one, or a subclass or species is involved. Plain
// regexps take the native paths in regexp.rs instead.
(function (exec0) {
  'use strict'
  const ToLength = n => { n = Math.trunc(+n) || 0; return n <= 0 ? 0 : Math.min(n, 9007199254740991) }
  const advance = (S, i, u) => {
    if (!u || i + 1 >= S.length) return i + 1
    const c = S.charCodeAt(i)
    return c >= 0xD800 && c <= 0xDBFF && (S.charCodeAt(i + 1) & 0xFC00) === 0xDC00 ? i + 2 : i + 1
  }
  const run = (R, S) => {
    const exec = R.exec
    if (typeof exec === 'function') {
      const r = exec.call(R, S)
      if (r !== null && Object(r) !== r) throw new TypeError('exec must return an object or null')
      return r
    }
    return exec0.call(R, S)
  }
  const object = (R, what) => { if (Object(R) !== R) throw new TypeError('RegExp.prototype[' + what + '] called on a non-object'); return R }
  const speciesOf = (O, D) => {
    const C = O.constructor
    if (C === undefined) return D
    if (Object(C) !== C) throw new TypeError('the constructor is not an object')
    const S = C[Symbol.species]
    return S == null ? D : S
  }
  const unicode = fl => fl.includes('u') || fl.includes('v')

  function match(S) {
    const R = object(this, 'Symbol.match'); S = String(S)
    const fl = String(R.flags)
    if (!fl.includes('g')) return run(R, S)
    const u = unicode(fl), A = []
    R.lastIndex = 0
    for (;;) {
      const r = run(R, S)
      if (r === null) return A.length ? A : null
      const m = String(r[0])
      A.push(m)
      if (m === '') R.lastIndex = advance(S, ToLength(R.lastIndex), u)
    }
  }

  function search(S) {
    const R = object(this, 'Symbol.search'); S = String(S)
    const prev = R.lastIndex
    if (!Object.is(prev, 0)) R.lastIndex = 0
    const r = run(R, S)
    if (!Object.is(R.lastIndex, prev)) R.lastIndex = prev
    return r === null ? -1 : r.index
  }

  function substitution(matched, S, pos, caps, groups, t) {
    let out = ''
    const tail = pos + matched.length, n = caps.length
    for (let i = 0; i < t.length; i++) {
      const c = t[i]
      if (c !== '$' || i + 1 >= t.length) { out += c; continue }
      const d = t[i + 1]
      if (d === '$') { out += '$'; i++ }
      else if (d === '&') { out += matched; i++ }
      else if (d === '`') { out += S.slice(0, pos); i++ }
      else if (d === "'") { out += S.slice(tail); i++ }
      else if (d >= '0' && d <= '9') {
        const d2 = t[i + 2]
        const two = d2 >= '0' && d2 <= '9' ? +(d + d2) : NaN
        if (two >= 1 && two <= n) { const v = caps[two - 1]; if (v !== undefined) out += v; i += 2 }
        else if (+d >= 1 && +d <= n) { const v = caps[+d - 1]; if (v !== undefined) out += v; i++ }
        else out += '$'
      } else if (d === '<' && groups !== undefined) {
        const e = t.indexOf('>', i)
        if (e < 0) { out += '$<'; i++ }
        else { const v = groups[t.slice(i + 2, e)]; if (v !== undefined) out += String(v); i = e }
      } else out += '$'
    }
    return out
  }

  function replace(S, value) {
    const R = object(this, 'Symbol.replace'); S = String(S)
    const fn = typeof value === 'function'
    if (!fn) value = String(value)
    const fl = String(R.flags), global = fl.includes('g'), u = unicode(fl)
    if (global) R.lastIndex = 0
    const results = []
    for (;;) {
      const r = run(R, S)
      if (r === null) break
      results.push(r)
      if (!global) break
      if (String(r[0]) === '') R.lastIndex = advance(S, ToLength(R.lastIndex), u)
    }
    let acc = '', next = 0
    for (const r of results) {
      const n = Math.max(ToLength(r.length) - 1, 0)
      const matched = String(r[0])
      const pos = Math.max(Math.min(Math.trunc(+r.index) || 0, S.length), 0)
      const caps = []
      for (let k = 1; k <= n; k++) { const c = r[k]; caps.push(c === undefined ? undefined : String(c)) }
      let groups = r.groups, rep
      if (fn) {
        const args = [matched, ...caps, pos, S]
        if (groups !== undefined) args.push(groups)
        rep = String(value(...args))
      } else {
        if (groups !== undefined) groups = Object(groups)
        rep = substitution(matched, S, pos, caps, groups, value)
      }
      if (pos >= next) { acc += S.slice(next, pos) + rep; next = pos + matched.length }
    }
    return next >= S.length ? acc : acc + S.slice(next)
  }

  function split(S, limit) {
    const R = object(this, 'Symbol.split'); S = String(S)
    const C = speciesOf(R, RegExp)
    const fl = String(R.flags), u = unicode(fl)
    const splitter = new C(R, fl.includes('y') ? fl : fl + 'y')
    const A = [], L = limit === undefined ? 4294967295 : limit >>> 0
    if (L === 0) return A
    if (S === '') return run(splitter, S) !== null ? A : [S]
    let p = 0, q = 0
    while (q < S.length) {
      splitter.lastIndex = q
      const z = run(splitter, S)
      if (z === null) { q = advance(S, q, u); continue }
      const e = Math.min(ToLength(splitter.lastIndex), S.length)
      if (e === p) { q = advance(S, q, u); continue }
      A.push(S.slice(p, q))
      if (A.length === L) return A
      p = e
      const n = Math.max(ToLength(z.length) - 1, 0)
      for (let k = 1; k <= n; k++) { A.push(z[k]); if (A.length === L) return A }
      q = p
    }
    A.push(S.slice(p))
    return A
  }

  const IteratorProto = Object.getPrototypeOf(Object.getPrototypeOf([][Symbol.iterator]()))
  const RegExpStringIterator = Object.create(IteratorProto, { [Symbol.toStringTag]: { value: 'RegExp String Iterator', configurable: true } })
  function matchAll(S) {
    const R = object(this, 'Symbol.matchAll'); S = String(S)
    const C = speciesOf(R, RegExp)
    const fl = String(R.flags)
    const m = new C(R, fl)
    m.lastIndex = ToLength(R.lastIndex)
    const global = fl.includes('g'), u = unicode(fl)
    let done = false
    const it = Object.create(RegExpStringIterator)
    it.next = () => {
      if (done) return { value: undefined, done: true }
      const r = run(m, S)
      if (r === null) { done = true; return { value: undefined, done: true } }
      if (!global) { done = true; return { value: r, done: false } }
      if (String(r[0]) === '') m.lastIndex = advance(S, ToLength(m.lastIndex), u)
      return { value: r, done: false }
    }
    return it
  }

  function test(S) { return run(object(this, 'test'), String(S)) !== null }

  return { match, search, replace, split, matchAll, test }
})
