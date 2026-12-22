// Iterator helpers, as ECMA-262 has them: lazy helpers whose objects share
// %IteratorHelperPrototype%, Iterator.from's wrapper, Iterator.concat, and
// the eager consumers. Called once with (%IteratorPrototype%, %Iterator%).
(function (IP, Iterator) {
  'use strict'
  const DONE = {}
  const isObject = o => o !== null && (typeof o === 'object' || typeof o === 'function')
  const define = (o, k, v, len) => {
    Object.defineProperty(o, k, { value: v, writable: true, configurable: true, enumerable: false })
    if (typeof v === 'function') {
      Object.defineProperty(v, 'name', { value: typeof k === 'symbol' ? '[' + String(k).slice(7, -1) + ']' : k, configurable: true })
      if (len !== undefined) Object.defineProperty(v, 'length', { value: len, configurable: true })
    }
  }
  const thisObject = o => {
    if (!isObject(o)) throw new TypeError('Iterator helper called on a non-object')
    return o
  }
  // GetIteratorDirect: `next` is read once, here.
  const direct = it => ({ it, next: it.next, done: false })
  // IteratorStepValue: DONE at the end; errors leave the iterator open.
  const step = rec => {
    const r = rec.next.call(rec.it)
    if (!isObject(r)) throw new TypeError('iterator result ' + r + ' is not an object')
    if (r.done) { rec.done = true; return DONE }
    return r.value
  }
  const returnMethod = it => {
    const m = it.return
    if (m === undefined || m === null) return undefined
    if (typeof m !== 'function') throw new TypeError('iterator.return is not a function')
    return m
  }
  // IteratorClose after a normal completion: its result must be an object.
  const close = it => {
    const m = returnMethod(it)
    if (m === undefined) return
    const r = m.call(it)
    if (!isObject(r)) throw new TypeError('iterator.return() result is not an object')
  }
  // IteratorClose for a throw completion: the first error wins.
  const closeQuiet = it => {
    try { const m = returnMethod(it); if (m !== undefined) m.call(it) } catch (e) { /* the earlier error stands */ }
  }
  const callable = (o, f) => {
    if (typeof f !== 'function') { closeQuiet(o); throw new TypeError(f + ' is not a function') }
  }
  // take/drop's limit: a whole number of steps, or Infinity.
  const limitOf = (o, n) => {
    let x
    try { x = Number(n) } catch (e) { closeQuiet(o); throw e }
    if (x !== x) { closeQuiet(o); throw new RangeError(n + ' is not a number') }
    x = Math.trunc(x)
    if (x < 0 || (x > 9007199254740991 && x !== Infinity)) { closeQuiet(o); throw new RangeError(n + ' is out of range') }
    return x
  }
  // GetIteratorFlattenable.
  const flattenable = (o, strings) => {
    if (!isObject(o) && !(strings && typeof o === 'string')) throw new TypeError(o + ' is not an object')
    const m = o[Symbol.iterator]
    let it = o
    if (m !== undefined && m !== null) {
      if (typeof m !== 'function') throw new TypeError('Symbol.iterator is not a function')
      it = m.call(o)
    }
    if (!isObject(it)) throw new TypeError(it + ' is not an object')
    return direct(it)
  }

  // ------------------------------------------------------------ helpers
  // State: 0 not started, 1 suspended, 2 running, 3 done.
  const helpers = new WeakMap()
  const HelperProto = Object.create(IP)
  const state = h => {
    const s = isObject(h) ? helpers.get(h) : undefined
    if (s === undefined) throw new TypeError('not an Iterator Helper')
    if (s.state === 2) throw new TypeError('Iterator Helper is already running')
    return s
  }
  define(HelperProto, 'next', function next() {
    const s = state(this)
    if (s.state === 3) return { value: undefined, done: true }
    s.state = 2
    let v
    try { v = s.body() } catch (e) { s.state = 3; throw e }
    if (v === DONE) { s.state = 3; return { value: undefined, done: true } }
    s.state = 1
    return { value: v, done: false }
  }, 0)
  define(HelperProto, 'return', function () {
    const s = state(this)
    if (s.state === 3) return { value: undefined, done: true }
    s.state = 3
    s.stop()
    return { value: undefined, done: true }
  }, 0)
  Object.defineProperty(HelperProto, Symbol.toStringTag, { value: 'Iterator Helper', configurable: true })
  const helper = (body, stop) => {
    const h = Object.create(HelperProto)
    helpers.set(h, { state: 0, body, stop })
    return h
  }

  define(IP, 'map', function map(f) {
    const o = thisObject(this)
    callable(o, f)
    const rec = direct(o)
    let n = 0
    return helper(() => {
      const v = step(rec)
      if (v === DONE) return DONE
      try { return f(v, n++) } catch (e) { closeQuiet(o); throw e }
    }, () => close(o))
  }, 1)
  define(IP, 'filter', function filter(f) {
    const o = thisObject(this)
    callable(o, f)
    const rec = direct(o)
    let n = 0
    return helper(() => {
      for (;;) {
        const v = step(rec)
        if (v === DONE) return DONE
        let keep
        try { keep = f(v, n++) } catch (e) { closeQuiet(o); throw e }
        if (keep) return v
      }
    }, () => close(o))
  }, 1)
  define(IP, 'take', function take(limit) {
    const o = thisObject(this)
    let left = limitOf(o, limit)
    const rec = direct(o)
    return helper(() => {
      if (left === 0) { close(o); return DONE }
      if (left !== Infinity) left--
      return step(rec)
    }, () => close(o))
  }, 1)
  define(IP, 'drop', function drop(limit) {
    const o = thisObject(this)
    let skip = limitOf(o, limit)
    const rec = direct(o)
    return helper(() => {
      for (; skip > 0; skip !== Infinity && skip--) {
        if (step(rec) === DONE) return DONE
      }
      return step(rec)
    }, () => close(o))
  }, 1)
  define(IP, 'flatMap', function flatMap(f) {
    const o = thisObject(this)
    callable(o, f)
    const rec = direct(o)
    let n = 0
    let inner = null
    return helper(() => {
      for (;;) {
        if (inner !== null) {
          let v
          try { v = step(inner) } catch (e) { closeQuiet(o); throw e }
          if (v !== DONE) return v
          inner = null
        }
        const v = step(rec)
        if (v === DONE) return DONE
        try { inner = flattenable(f(v, n++), false) } catch (e) { closeQuiet(o); throw e }
      }
    }, () => {
      if (inner !== null) {
        try { close(inner.it) } catch (e) { closeQuiet(o); throw e }
      }
      close(o)
    })
  }, 1)

  // ------------------------------------------------------------ consumers
  define(IP, 'reduce', function reduce(f) {
    const o = thisObject(this)
    callable(o, f)
    const rec = direct(o)
    let acc
    let n = 0
    if (arguments.length < 2) {
      acc = step(rec)
      if (acc === DONE) throw new TypeError('Reduce of empty iterator with no initial value')
      n = 1
    } else {
      acc = arguments[1]
    }
    for (let v; (v = step(rec)) !== DONE; n++) {
      try { acc = f(acc, v, n) } catch (e) { closeQuiet(o); throw e }
    }
    return acc
  }, 1)
  define(IP, 'toArray', function toArray() {
    const rec = direct(thisObject(this))
    const out = []
    for (let v; (v = step(rec)) !== DONE;) out.push(v)
    return out
  }, 0)
  define(IP, 'forEach', function forEach(f) {
    const o = thisObject(this)
    callable(o, f)
    const rec = direct(o)
    for (let v, n = 0; (v = step(rec)) !== DONE; n++) {
      try { f(v, n) } catch (e) { closeQuiet(o); throw e }
    }
  }, 1)
  // some, every and find stop at their answer and close the iterator.
  const search = (name, hit, found, missed) => define(IP, name, {
    [name](f) {
      const o = thisObject(this)
      callable(o, f)
      const rec = direct(o)
      for (let v, n = 0; (v = step(rec)) !== DONE; n++) {
        let r
        try { r = f(v, n) } catch (e) { closeQuiet(o); throw e }
        if (!!r === hit) { close(o); return found(v) }
      }
      return missed
    },
  }[name], 1)
  search('some', true, () => true, false)
  search('every', false, () => false, true)
  search('find', true, v => v, undefined)

  define(IP, Symbol.dispose, function () {
    const m = this.return
    if (m !== undefined && m !== null) m.call(this)
  }, 0)

  // ------------------------------------------------------------ Iterator.from
  const wrapped = new WeakMap()
  const WrapProto = Object.create(IP)
  const wrapOf = w => {
    const rec = isObject(w) ? wrapped.get(w) : undefined
    if (rec === undefined) throw new TypeError('not a wrapped iterator')
    return rec
  }
  define(WrapProto, 'next', function next() {
    const rec = wrapOf(this)
    return rec.next.call(rec.it)
  }, 0)
  define(WrapProto, 'return', function () {
    const it = wrapOf(this).it
    const m = it.return
    if (m === undefined || m === null) return { value: undefined, done: true }
    return m.call(it)
  }, 0)
  define(Iterator, 'from', function from(o) {
    const rec = flattenable(o, true)
    let cur = Object.getPrototypeOf(rec.it)
    for (; cur !== null; cur = Object.getPrototypeOf(cur)) if (cur === IP) return rec.it
    const w = Object.create(WrapProto)
    wrapped.set(w, rec)
    return w
  }, 1)
  define(Iterator, 'concat', function concat(...items) {
    const list = items.map(o => {
      if (!isObject(o)) throw new TypeError(o + ' is not an object')
      const m = o[Symbol.iterator]
      if (typeof m !== 'function') throw new TypeError(o + ' is not iterable')
      return { m, o }
    })
    let at = 0
    let inner = null
    return helper(() => {
      for (;;) {
        if (inner === null) {
          if (at >= list.length) return DONE
          const { m, o } = list[at++]
          const it = m.call(o)
          if (!isObject(it)) throw new TypeError(it + ' is not an object')
          inner = direct(it)
        }
        const v = step(inner)
        if (v !== DONE) return v
        inner = null
      }
    }, () => { if (inner !== null) close(inner.it) })
  }, 0)
})
