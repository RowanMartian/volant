//! What a site keeps: `localStorage`, `sessionStorage` and the rows behind
//! IndexedDB (idb.js is its API), in the [`SiteData`] its tabs share.

use super::*;
use std::sync::{Arc, Mutex, MutexGuard};
use volant_core::sitedata::{Database, Index, Range, Refused, SiteData, Store, Undo, Walk};

pub type Site = Arc<Mutex<SiteData>>;

/// How to take an IndexedDB transaction back: its database, and its changes
/// (or, when it may change the stores themselves, all as it was).
pub(super) struct Open {
    db: String,
    undo: Vec<Undo>,
    before: Option<Option<Database>>,
}

fn lock(s: &Site) -> MutexGuard<'_, SiteData> {
    s.lock().unwrap_or_else(|e| e.into_inner())
}

const IDB: &str = include_str!("../idb.js");
const CACHES: &str = include_str!("../caches.js");

pub(super) fn install(i: &mut Interp, st: &S, local: Site, session: Site) {
    let hook = |i: &mut Interp, name: &str, f: Value| i.realms[0].0.borrow_mut().set_slot(name, Slot::Data(f));
    for (name, site) in [("__local", local.clone()), ("__session", session)] {
        let f = i.native(move |i, _t, a| {
            // __local(op, name, value): localStorage's work ("len", "key", "get", "set", "delete", "clear", "keys")
            let op = i.to_str(&arg(&a, 0))?.to_string();
            let mut s = lock(&site);
            Ok(match op.as_str() {
                "len" => Value::Num(s.local.len() as f64),
                "keys" => {
                    let keys: Vec<Value> = s.local.keys().map(str_val).collect();
                    i.array(keys)
                }
                "clear" => {
                    s.dirty |= !s.local.is_empty();
                    s.local.clear();
                    Value::Undefined
                }
                "key" => {
                    let n = i.to_number(&arg(&a, 1))?;
                    s.local.key(n as usize).map_or(Value::Null, str_val)
                }
                _ => {
                    let k = i.to_str(&arg(&a, 1))?;
                    match op.as_str() {
                        "get" => s.local.get(&k).map_or(Value::Null, str_val),
                        "delete" => {
                            let was = s.local.remove(&k);
                            s.dirty |= was;
                            Value::Bool(was)
                        }
                        _ => {
                            let v = i.to_str(&arg(&a, 2))?;
                            let ok = s.local.set(&k, &v);
                            s.dirty |= ok;
                            Value::Bool(ok)
                        }
                    }
                }
            })
        });
        hook(i, name, f);
    }
    let f = i.native(move |i, _t, _a| {
        // __idbLoad(): defines IndexedDB's and the Cache API (when a script first asks for one)
        i.lax_define = true;
        let r = i.run(IDB).and_then(|_| i.run(CACHES));
        i.lax_define = false;
        match r {
            Ok(_) => Ok(Value::Undefined),
            Err(e) => i.throw("Error", &format!("idb.js: {e}")),
        }
    });
    hook(i, "__idbLoad", f);
    let f = i.native(|i, _t, a| {
        // __idbKey(v): v as a key (a copy), or undefined if it can't be one
        let k = volant_js::serial::key(i, &arg(&a, 0))?;
        Ok(k.map_or(Value::Undefined, |k| volant_js::serial::read_key(i, &k)))
    });
    hook(i, "__idbKey", f);
    let f = i.native(|i, _t, a| {
        // __idbCmp(a, b): -1, 0 or 1, or undefined if either isn't a key
        let (x, y) = (volant_js::serial::key(i, &arg(&a, 0))?, volant_js::serial::key(i, &arg(&a, 1))?);
        Ok(match (x, y) {
            (Some(x), Some(y)) => Value::Num(x.cmp(&y) as i8 as f64),
            _ => Value::Undefined,
        })
    });
    hook(i, "__idbCmp", f);
    let st2 = st.clone();
    let f = i.native(move |i, _t, a| idb(i, &st2, &local, &a));
    hook(i, "__idb", f);
}

fn key(i: &mut Interp, v: &Value) -> Res<Vec<u8>> {
    match volant_js::serial::key(i, v)? {
        Some(k) => Ok(k),
        None => i.throw("Error", "not a key"),
    }
}

/// A range from [lower, upper, lowerOpen, upperOpen] (undefined where there's no end).
fn range(i: &mut Interp, v: &Value) -> Res<Range> {
    let mut r = Range::default();
    if !matches!(v, Value::Obj(_)) {
        return Ok(r);
    }
    let end = |i: &mut Interp, n: &str, open: &str| -> Res<Option<(Vec<u8>, bool)>> {
        let k = i.get(v, n)?;
        if matches!(k, Value::Undefined) {
            return Ok(None);
        }
        let open = i.get(v, open)?;
        Ok(Some((key(i, &k)?, Interp::truthy(&open))))
    };
    r.lower = end(i, "0", "2")?;
    r.upper = end(i, "1", "3")?;
    Ok(r)
}

/// `__idb(op, …)`: IndexedDB's work on its rows.
fn idb(i: &mut Interp, st: &S, site: &Site, a: &[Value]) -> Res<Value> {
    fn text(i: &mut Interp, a: &[Value], k: usize) -> Res<String> {
        Ok(i.to_str(&arg(a, k))?.to_string())
    }
    let op = text(i, a, 0)?;
    let store_of = |i: &mut Interp| -> Res<(String, String)> { Ok((text(i, a, 1)?, text(i, a, 2)?)) };
    // Runs `f` on a store, if it's there.
    fn on(site: &Site, (db, store): &(String, String), f: impl FnOnce(&mut Store)) {
        let mut s = lock(site);
        if let Some(x) = s.databases.get_mut(db).and_then(|d| d.stores.get_mut(store)) {
            f(x);
            s.dirty = true;
        }
    }
    match op.as_str() {
        "list" => {
            let all: Vec<(String, u64)> = lock(site).databases.iter().map(|(n, d)| (n.clone(), d.version)).collect();
            let all = all.iter().map(|(n, v)| i.array(vec![str_val(n), Value::Num(*v as f64)])).collect();
            Ok(i.array(all))
        }
        "info" => {
            // [version, [[store, key path, auto, [[index, key path, unique, multi]…]]…]], or null
            let db = text(i, a, 1)?;
            let s = lock(site);
            let Some(d) = s.databases.get(&db) else { return Ok(Value::Null) };
            let stores = d
                .stores
                .iter()
                .map(|(n, x)| {
                    let ix = x.indexes.iter().map(|(n, x)| i.array(vec![str_val(n), str_val(&x.key_path), Value::Bool(x.unique), Value::Bool(x.multi)])).collect();
                    i.array(vec![str_val(n), str_val(&x.key_path), Value::Bool(x.auto_increment), i.array(ix)])
                })
                .collect();
            Ok(i.array(vec![Value::Num(d.version as f64), i.array(stores)]))
        }
        "begin" => {
            // begin(transaction, database, may it change the stores)
            let id = i.to_number(&arg(a, 1))? as u32;
            let db = text(i, a, 2)?;
            let before = Interp::truthy(&arg(a, 3)).then(|| lock(site).databases.get(&db).cloned());
            st.borrow_mut().idb.insert(id, Open { db, undo: Vec::new(), before });
            Ok(Value::Undefined)
        }
        "end" => {
            let id = i.to_number(&arg(a, 1))? as u32;
            let keep = Interp::truthy(&arg(a, 2));
            if let Some(o) = st.borrow_mut().idb.remove(&id).filter(|_| !keep) {
                let mut s = lock(site);
                match o.before {
                    Some(Some(d)) => {
                        s.databases.insert(o.db, d);
                    }
                    Some(None) => {
                        s.databases.remove(&o.db);
                    }
                    None => s.undo(&o.db, o.undo),
                }
                s.dirty = true;
            }
            Ok(Value::Undefined)
        }
        "create" => {
            let db = text(i, a, 1)?;
            let v = i.to_number(&arg(a, 2))? as u64;
            let mut s = lock(site);
            s.databases.entry(db).or_default().version = v;
            s.dirty = true;
            Ok(Value::Undefined)
        }
        "drop" => {
            let db = text(i, a, 1)?;
            let mut s = lock(site);
            s.databases.remove(&db);
            s.dirty = true;
            Ok(Value::Undefined)
        }
        "store+" | "store-" | "store=" => {
            let (db, name) = store_of(i)?;
            let more = text(i, a, 3)?;
            let auto = Interp::truthy(&arg(a, 4));
            let mut s = lock(site);
            if let Some(d) = s.databases.get_mut(&db) {
                match op.as_str() {
                    "store+" => {
                        d.stores.insert(name, Store::new(&more, auto));
                    }
                    "store-" => {
                        d.stores.remove(&name);
                    }
                    _ => {
                        if let Some(x) = d.stores.remove(&name) {
                            d.stores.insert(more, x);
                        }
                    }
                }
            }
            s.dirty = true;
            Ok(Value::Undefined)
        }
        "index+" | "index-" | "index=" => {
            let at = store_of(i)?;
            let (name, more) = (text(i, a, 3)?, text(i, a, 4)?);
            let (unique, multi) = (Interp::truthy(&arg(a, 5)), Interp::truthy(&arg(a, 6)));
            on(site, &at, |x| match op.as_str() {
                "index+" => {
                    x.indexes.insert(name, Index::new(&more, unique, multi));
                }
                "index-" => x.delete_index(&name),
                _ => x.rename_index(&name, &more),
            });
            Ok(Value::Undefined)
        }
        "entry" => {
            // entry(database, store, index, row's key, index key): false if a unique index has it
            let at = store_of(i)?;
            let ix = text(i, a, 3)?;
            let (k, ik) = (key(i, &arg(a, 4))?, key(i, &arg(a, 5))?);
            let mut ok = true;
            on(site, &at, |x| ok = x.add_entry(&ix, ik, &k));
            Ok(Value::Bool(ok))
        }
        "put" => {
            // put(database, store, transaction, key, value, [[index, key]…], only if new): 0, 1 (it's there) or 2 (full)
            let (db, store) = store_of(i)?;
            let id = i.to_number(&arg(a, 3))? as u32;
            let k = key(i, &arg(a, 4))?;
            let value = volant_js::serial::save(i, &arg(a, 5))?;
            let list = arg(a, 6);
            let n = i.get(&list, "length")?;
            let mut entries = Vec::new();
            for x in 0..i.to_number(&n)? as usize {
                let e = i.get(&list, &x.to_string())?;
                let (ix, ik) = (i.get(&e, "0")?, i.get(&e, "1")?);
                entries.push((i.to_str(&ix)?.to_string(), key(i, &ik)?));
            }
            let add = Interp::truthy(&arg(a, 7));
            let mut st = st.borrow_mut();
            let mut none = Vec::new();
            let undo = st.idb.get_mut(&id).map_or(&mut none, |o| &mut o.undo);
            Ok(Value::Num(match lock(site).put(&db, &store, k, value, entries, add, undo) {
                Ok(()) => 0.0,
                Err(Refused::Exists) => 1.0,
                Err(Refused::Full) => 2.0,
            }))
        }
        "delete" => {
            let (db, store) = store_of(i)?;
            let id = i.to_number(&arg(a, 3))? as u32;
            let r = range(i, &arg(a, 4))?;
            let mut st = st.borrow_mut();
            let mut none = Vec::new();
            let undo = st.idb.get_mut(&id).map_or(&mut none, |o| &mut o.undo);
            lock(site).delete(&db, &store, &r, undo);
            Ok(Value::Undefined)
        }
        "next" => {
            // next(database, store): the key generator's number; with (transaction, number), sets it
            let (db, store) = store_of(i)?;
            if a.len() > 3 {
                let id = i.to_number(&arg(a, 3))? as u32;
                let n = i.to_number(&arg(a, 4))?;
                let mut st = st.borrow_mut();
                let mut none = Vec::new();
                let undo = st.idb.get_mut(&id).map_or(&mut none, |o| &mut o.undo);
                lock(site).set_next(&db, &store, n, undo);
                return Ok(Value::Undefined);
            }
            Ok(Value::Num(lock(site).databases.get(&db).and_then(|d| d.stores.get(&store)).map_or(1.0, |x| x.next)))
        }
        "walk" => {
            // walk(database, store, index or null, range, backwards, unique, [key, row's key] to go on after, limit, no values)
            // gives [key, row's key, value]…
            let (db, store) = store_of(i)?;
            let ix = match arg(a, 3) {
                Value::Null => None,
                v => Some(i.to_str(&v)?.to_string()),
            };
            let r = range(i, &arg(a, 4))?;
            let after = match arg(a, 7) {
                v @ Value::Obj(_) => {
                    let (k, p) = (i.get(&v, "0")?, i.get(&v, "1")?);
                    Some((key(i, &k)?, key(i, &p)?))
                }
                _ => None,
            };
            let limit = i.to_number(&arg(a, 8))?;
            let w = Walk { range: &r, backwards: Interp::truthy(&arg(a, 5)), unique: Interp::truthy(&arg(a, 6)), after, limit: if limit > 0.0 && limit < 4e9 { limit as usize } else { usize::MAX } };
            let bare = Interp::truthy(&arg(a, 9));
            let found = lock(site).databases.get(&db).and_then(|d| d.stores.get(&store)).map(|x| x.walk(ix.as_deref(), &w)).unwrap_or_default();
            let mut out = Vec::with_capacity(found.len());
            for (k, p, v) in found {
                let mut row = vec![volant_js::serial::read_key(i, &k), volant_js::serial::read_key(i, &p)];
                if !bare {
                    row.push(volant_js::serial::load(i, &v)?);
                }
                out.push(i.array(row));
            }
            Ok(i.array(out))
        }
        "count" => {
            let (db, store) = store_of(i)?;
            let ix = match arg(a, 3) {
                Value::Null => None,
                v => Some(i.to_str(&v)?.to_string()),
            };
            let r = range(i, &arg(a, 4))?;
            Ok(Value::Num(lock(site).databases.get(&db).and_then(|d| d.stores.get(&store)).map_or(0, |x| x.count(ix.as_deref(), &r)) as f64))
        }
        _ => i.throw("Error", "__idb: no such operation"),
    }
}
