// Set methods (union, intersection, ...) and Map/WeakMap getOrInsert, as
// ECMA-262 has them: the other operand is read through its size, has and
// keys (GetSetRecord), results are plain new Sets.
(function () {
  'use strict'
  const NativeSet = Set
  const SP = Set.prototype
  const MP = Map.prototype
  const WMP = WeakMap.prototype
  const setHas = SP.has
  const setAdd = SP.add
  const setDelete = SP.delete
  const setValues = SP.values
  const setSize = Object.getOwnPropertyDescriptor(SP, 'size').get
  const mapHas = MP.has
  const mapGet = MP.get
  const mapSet = MP.set
  const wmHas = WMP.has
  const wmGet = WMP.get
  const wmSet = WMP.set
  const isObject = o => o !== null && (typeof o === 'object' || typeof o === 'function')
  const define = (o, k, v, len) => {
    Object.defineProperty(o, k, { value: v, writable: true, configurable: true, enumerable: false })
    Object.defineProperty(v, 'name', { value: k, configurable: true })
    Object.defineProperty(v, 'length', { value: len, configurable: true })
  }
  // The receiver's own size (and brand check: not a Set throws).
  const sizeOf = o => setSize.call(o)
  const each = (o, f) => {
    const it = setValues.call(o)
    for (let r; !(r = it.next()).done;) if (f(r.value) === false) return false
    return true
  }
  const copy = o => {
    const out = new NativeSet()
    each(o, v => { setAdd.call(out, v) })
    return out
  }
  const canonical = v => (v === 0 ? 0 : v)
  function setRecord(obj) {
    if (!isObject(obj)) throw new TypeError(obj + ' is not a set-like object')
    const raw = obj.size
    const num = Number(raw)
    if (num !== num) throw new TypeError("the set-like object's size is not a number")
    const size = Math.trunc(num)
    if (size < 0) throw new RangeError("the set-like object's size is negative")
    const has = obj.has
    if (typeof has !== 'function') throw new TypeError("the set-like object's has is not a function")
    const keys = obj.keys
    if (typeof keys !== 'function') throw new TypeError("the set-like object's keys is not a function")
    return { obj, size, has, keys }
  }
  // GetIteratorFromMethod over rec.keys: `next` is read once, up front.
  function keysOf(rec) {
    const it = rec.keys.call(rec.obj)
    if (!isObject(it)) throw new TypeError('keys() did not return an object')
    return { it, next: it.next }
  }
  function step(k) {
    const r = k.next.call(k.it)
    if (!isObject(r)) throw new TypeError('iterator result is not an object')
    return r
  }
  function close(it) {
    const m = it.return
    if (m !== undefined && m !== null) {
      const r = m.call(it)
      if (!isObject(r)) throw new TypeError('iterator.return() result is not an object')
    }
  }

  define(SP, 'union', function union(other) {
    sizeOf(this)
    const rec = setRecord(other)
    const k = keysOf(rec)
    const out = copy(this)
    for (let r; !(r = step(k)).done;) setAdd.call(out, canonical(r.value))
    return out
  }, 1)
  define(SP, 'intersection', function intersection(other) {
    const size = sizeOf(this)
    const rec = setRecord(other)
    const out = new NativeSet()
    if (size <= rec.size) {
      each(this, v => { if (rec.has.call(rec.obj, v)) setAdd.call(out, v) })
    } else {
      const k = keysOf(rec)
      for (let r; !(r = step(k)).done;) {
        const v = canonical(r.value)
        if (setHas.call(this, v)) setAdd.call(out, v)
      }
    }
    return out
  }, 1)
  define(SP, 'difference', function difference(other) {
    const size = sizeOf(this)
    const rec = setRecord(other)
    const out = copy(this)
    if (size <= rec.size) {
      each(this, v => { if (rec.has.call(rec.obj, v)) setDelete.call(out, v) })
    } else {
      const k = keysOf(rec)
      for (let r; !(r = step(k)).done;) setDelete.call(out, canonical(r.value))
    }
    return out
  }, 1)
  define(SP, 'symmetricDifference', function symmetricDifference(other) {
    sizeOf(this)
    const rec = setRecord(other)
    const k = keysOf(rec)
    const out = copy(this)
    for (let r; !(r = step(k)).done;) {
      const v = canonical(r.value)
      if (setHas.call(this, v)) setDelete.call(out, v)
      else setAdd.call(out, v)
    }
    return out
  }, 1)
  define(SP, 'isSubsetOf', function isSubsetOf(other) {
    const size = sizeOf(this)
    const rec = setRecord(other)
    if (size > rec.size) return false
    return each(this, v => !!rec.has.call(rec.obj, v))
  }, 1)
  define(SP, 'isSupersetOf', function isSupersetOf(other) {
    const size = sizeOf(this)
    const rec = setRecord(other)
    if (size < rec.size) return false
    const k = keysOf(rec)
    for (let r; !(r = step(k)).done;) {
      if (!setHas.call(this, r.value)) { close(k.it); return false }
    }
    return true
  }, 1)
  define(SP, 'isDisjointFrom', function isDisjointFrom(other) {
    const size = sizeOf(this)
    const rec = setRecord(other)
    if (size <= rec.size) return each(this, v => !rec.has.call(rec.obj, v))
    const k = keysOf(rec)
    for (let r; !(r = step(k)).done;) {
      if (setHas.call(this, r.value)) { close(k.it); return false }
    }
    return true
  }, 1)

  // getOrInsert: the value under key, after storing `value` (or what
  // `callback(key)` gives) if there was none.
  define(MP, 'getOrInsert', function getOrInsert(key, value) {
    key = canonical(key)
    if (mapHas.call(this, key)) return mapGet.call(this, key)
    mapSet.call(this, key, value)
    return value
  }, 2)
  define(MP, 'getOrInsertComputed', function getOrInsertComputed(key, callback) {
    mapHas.call(this, undefined)
    if (typeof callback !== 'function') throw new TypeError(callback + ' is not a function')
    key = canonical(key)
    if (mapHas.call(this, key)) return mapGet.call(this, key)
    const value = callback(key)
    mapSet.call(this, key, value)
    return value
  }, 2)
  const weakKey = key => {
    if (!(isObject(key) || (typeof key === 'symbol' && Symbol.keyFor(key) === undefined))) {
      throw new TypeError('invalid value used as a weak map key')
    }
  }
  define(WMP, 'getOrInsert', function getOrInsert(key, value) {
    wmHas.call(this, {})
    weakKey(key)
    if (wmHas.call(this, key)) return wmGet.call(this, key)
    wmSet.call(this, key, value)
    return value
  }, 2)
  define(WMP, 'getOrInsertComputed', function getOrInsertComputed(key, callback) {
    wmHas.call(this, {})
    if (typeof callback !== 'function') throw new TypeError(callback + ' is not a function')
    weakKey(key)
    if (wmHas.call(this, key)) return wmGet.call(this, key)
    const value = callback(key)
    wmSet.call(this, key, value)
    return value
  }, 2)
})
