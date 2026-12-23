//! Proxy and Reflect. A proxy's traps (get, set, has, deleteProperty,
//! ownKeys, apply, construct) are consulted by the interpreter's own property
//! operations, so code like Vue's reactivity sees every read and write.

use crate::builtins::{arg, def};
use crate::interp::{Interp, Kind, Obj, Res, Slot, Value};
use std::rc::Rc;

impl Interp {
    /// `Object.getPrototypeOf(v)`.
    pub fn prototype_of(&mut self, v: &Value) -> Res<Value> {
        if let Some((target, handler)) = Self::proxy_parts(v) {
            let trap = self.get(&handler, "getPrototypeOf")?;
            if !Self::is_callable(&trap) {
                return self.prototype_of(&target);
            }
            let p = self.call(&trap, handler, vec![target])?;
            if !matches!(p, Value::Obj(_) | Value::Null) {
                return self.throw("TypeError", "the getPrototypeOf trap gave neither an object nor null");
            }
            return Ok(p);
        }
        let own = matches!(v, Value::Obj(_));
        let v = self.to_object(v)?;
        let Value::Obj(o) = &v else { return Ok(Value::Null) };
        debug_assert!(own || o.borrow().proto().is_some());
        let p = o.borrow().proto().clone();
        Ok(p.map_or(Value::Null, Value::Obj))
    }

    /// Changes an object's prototype (to an object or null); false if it can't be.
    pub fn set_prototype(&mut self, v: &Value, p: &Value) -> Res<bool> {
        let Value::Obj(o) = v else { return Ok(true) };
        if let Some((target, handler)) = Self::proxy_parts(v) {
            let trap = self.get(&handler, "setPrototypeOf")?;
            if !Self::is_callable(&trap) {
                return self.set_prototype(&target, p);
            }
            let r = self.call(&trap, handler, vec![target, p.clone()])?;
            return Ok(Self::truthy(&r));
        }
        let new = match p {
            Value::Obj(p) => Some(p.clone()),
            _ => None,
        };
        let same = match (o.borrow().proto(), &new) {
            (Some(a), Some(b)) => Rc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        if same {
            return Ok(true);
        }
        if o.borrow().lock != 0 {
            return Ok(false);
        }
        // Not in a circle.
        let mut up = new.clone();
        while let Some(x) = up {
            if Rc::ptr_eq(&x, o) {
                return Ok(false);
            }
            if matches!(x.borrow().kind, Kind::Proxy(..)) {
                break;
            }
            up = x.borrow().proto().clone();
        }
        o.borrow_mut().set_proto(new);
        Ok(true)
    }

    /// The (target, handler) of a proxy.
    pub fn proxy_parts(v: &Value) -> Option<(Value, Value)> {
        match v {
            Value::Obj(o) => match &o.borrow().kind {
                Kind::Proxy(t, h) => Some(((**t).clone(), h.clone())),
                _ => None,
            },
            _ => None,
        }
    }

    /// The handler's trap `name`, if it has one.
    fn trap(&mut self, handler: &Value, name: &str) -> Res<Option<Value>> {
        if matches!(handler, Value::Null | Value::Undefined) {
            return self.throw("TypeError", "the proxy was revoked");
        }
        let t = self.get(handler, name)?;
        Ok(Self::is_callable(&t).then_some(t))
    }

    pub(crate) fn proxy_get(&mut self, target: Value, handler: Value, k: &str, receiver: &Value) -> Res<Value> {
        match self.trap(&handler, "get")? {
            Some(t) => self.call(&t, handler, vec![target, key_value(k), receiver.clone()]),
            None => self.get_for(&target, k, receiver),
        }
    }

    pub(crate) fn proxy_set(&mut self, target: Value, handler: Value, k: &str, v: Value, receiver: &Value) -> Res<()> {
        match self.trap(&handler, "set")? {
            Some(t) => {
                self.call(&t, handler, vec![target, key_value(k), v, receiver.clone()])?;
                Ok(())
            }
            None => self.set(&target, k, v),
        }
    }

    /// The `in` operator (and `with`): a proxy's `has` trap decides.
    pub fn has(&mut self, v: &Value, k: &str) -> Res<bool> {
        let Value::Obj(o) = v else { return Ok(false) };
        if let Some((target, handler)) = Self::proxy_parts(v) {
            return match self.trap(&handler, "has")? {
                Some(t) => {
                    let r = self.call(&t, handler, vec![target, key_value(k)])?;
                    Ok(Self::truthy(&r))
                }
                None => self.has(&target, k),
            };
        }
        Ok(self.has_property(o, k))
    }

    /// Whether `v` has `k` as an own property (`hasOwnProperty`, `Object.hasOwn`).
    pub fn has_own(&mut self, v: &Value, k: &str) -> Res<bool> {
        if let Some((target, handler)) = Self::proxy_parts(v) {
            return match self.trap(&handler, "getOwnPropertyDescriptor")? {
                Some(t) => {
                    let r = self.call(&t, handler, vec![target, key_value(k)])?;
                    Ok(!matches!(r, Value::Undefined))
                }
                None => self.has_own(&target, k),
            };
        }
        Ok(match v {
            Value::Obj(o) => {
                // A function's name, length and prototype are made when first asked about.
                if o.borrow().get_own(k).is_none() && crate::vm::lazy_function_prop(self, o, k).is_some() {
                    return Ok(true);
                }
                let b = o.borrow();
                b.get_own(k).is_some()
                    || matches!(&b.kind, Kind::Array(arr) if k.parse::<usize>().map(|x| x < arr.len()).unwrap_or(false) || k == "length")
                    || matches!(&b.kind, Kind::Typed(t) if !t.data_view && k.parse::<usize>().map(|x| x < t.len).unwrap_or(false))
                    || matches!(&b.kind, Kind::Boxed(Value::Str(s)) if k == "length" || (crate::interp::is_index(k) && k.parse::<usize>().is_ok_and(|x| x < s.chars().count())))
            }
            Value::Str(s) => k.parse::<usize>().map(|x| x < s.chars().count()).unwrap_or(false) || k == "length",
            _ => false,
        })
    }

    /// `delete v[k]`.
    pub fn delete_property(&mut self, v: &Value, k: &str) -> Res<bool> {
        let Value::Obj(o) = v else { return Ok(true) };
        if let Some((target, handler)) = Self::proxy_parts(v) {
            return match self.trap(&handler, "deleteProperty")? {
                Some(t) => {
                    let r = self.call(&t, handler, vec![target, key_value(k)])?;
                    Ok(Self::truthy(&r))
                }
                None => self.delete_property(&target, k),
            };
        }
        let mut b = o.borrow_mut();
        if !b.is_configurable(k) {
            return Ok(false);
        }
        let sealed = b.lock >= crate::interp::SEALED;
        if let Kind::Array(a) = &mut b.kind {
            if let Ok(i) = k.parse::<usize>() {
                if sealed && i < a.len() {
                    return Ok(false);
                }
                if i < a.len() {
                    a[i] = Value::Undefined;
                }
                return Ok(true);
            }
        }
        b.delete(k);
        Ok(true)
    }

    /// An object's own enumerable string keys (a proxy's `ownKeys` trap decides).
    /// Own enumerable string keys (`Object.keys`, `for in`, spread): a
    /// proxy's `ownKeys`, less those its `getOwnPropertyDescriptor` says
    /// aren't enumerable or aren't there.
    pub fn enumerable_keys_of(&mut self, v: &Value) -> Res<Vec<Rc<str>>> {
        let keys = self.keys_of(v)?;
        let Some((target, handler)) = Self::proxy_parts(v) else { return Ok(keys) };
        let Some(t) = self.trap(&handler, "getOwnPropertyDescriptor")? else { return Ok(keys) };
        let mut out = Vec::new();
        for k in keys {
            let d = self.call(&t, handler.clone(), vec![target.clone(), key_value(&k)])?;
            if matches!(d, Value::Obj(_)) && Interp::truthy(&self.get(&d, "enumerable")?) {
                out.push(k);
            }
        }
        Ok(out)
    }

    /// Makes a function's length, name and prototype, which are otherwise made when
    /// first asked about, so a listing of its keys has them.
    pub fn make_function_props(&mut self, o: &Obj) {
        if matches!(o.borrow().kind, Kind::Function(_)) {
            for k in ["length", "name", "prototype"] {
                if o.borrow().get_own(k).is_none() {
                    crate::vm::lazy_function_prop(self, o, k);
                }
            }
        }
    }

    /// [[OwnPropertyKeys]]: every own key, enumerable or not, strings then symbols
    /// (internal slots stay hidden); a proxy answers through its ownKeys trap.
    pub fn own_property_keys(&mut self, v: &Value) -> Res<Vec<Value>> {
        let Value::Obj(o) = v else { return Ok(Vec::new()) };
        if let Some((target, handler)) = Self::proxy_parts(v) {
            return match self.trap(&handler, "ownKeys")? {
                Some(t) => {
                    let r = self.call(&t, handler, vec![target])?;
                    self.iterate(&r)
                }
                None => self.own_property_keys(&target),
            };
        }
        self.make_function_props(o);
        let b = o.borrow();
        let mut keys = b.all_keys();
        if let Kind::Boxed(Value::Str(s)) = &b.kind {
            let n = s.chars().count();
            keys.splice(0..0, (0..n).map(|k| Rc::<str>::from(k.to_string())));
            // Integer keys first (the characters', then any added), then "length".
            let at = n + keys[n..].iter().take_while(|k| crate::interp::is_index(k)).count();
            keys.insert(at, "length".into());
        }
        let mut out: Vec<Value> = keys.into_iter().map(|s| Value::Str(s.into())).collect();
        out.extend(b.entries().filter(|(k, _, _)| k.starts_with("\0@")).map(|(k, _, _)| Value::Str(k.clone().into())));
        Ok(out)
    }

    pub fn keys_of(&mut self, v: &Value) -> Res<Vec<Rc<str>>> {
        match v {
            Value::Obj(o) => {
                if let Some((target, handler)) = Self::proxy_parts(v) {
                    return match self.trap(&handler, "ownKeys")? {
                        Some(t) => {
                            let r = self.call(&t, handler, vec![target])?;
                            let list = self.iterate(&r)?;
                            let mut out = Vec::new();
                            for k in list {
                                if let Value::Str(s) = k {
                                    if !s.starts_with('\0') {
                                        out.push(s.rc());
                                    }
                                }
                            }
                            Ok(out)
                        }
                        None => self.keys_of(&target),
                    };
                }
                Ok(o.borrow().own_keys())
            }
            Value::Str(s) => Ok((0..s.chars().count()).map(|k| k.to_string().into()).collect()),
            _ => Ok(Vec::new()),
        }
    }
}

/// A property key as a value for a trap (symbols stay as their hidden strings).
fn key_value(k: &str) -> Value {
    Value::Str(k.into())
}

pub fn install(i: &mut Interp) {
    let proxy = i.native(|i, _this, a| {
        let (target, handler) = (arg(&a, 0), arg(&a, 1));
        let (Value::Obj(t), Value::Obj(_)) = (&target, &handler) else {
            return i.throw("TypeError", "Proxy needs a target and a handler object");
        };
        let proto = t.borrow().proto().clone();
        let p = i.obj(Kind::Proxy(Box::new(target.clone()), handler));
        if let Value::Obj(po) = &p {
            po.borrow_mut().set_proto(proto);
        }
        Ok(p)
    });
    let revocable = i.native(|i, _this, a| {
        let ctor = i.get(&Value::Obj(i.realms[0].0.clone()), "Proxy")?;
        let p = i.construct(&ctor, a)?;
        let pc = p.clone();
        let revoke = i.native(move |_i, _t, _a| {
            if let Value::Obj(o) = &pc {
                if let Kind::Proxy(_, h) = &mut o.borrow_mut().kind {
                    *h = Value::Null;
                }
            }
            Ok(Value::Undefined)
        });
        let r = i.obj(Kind::Plain);
        i.set(&r, "proxy", p)?;
        i.set(&r, "revoke", revoke)?;
        Ok(r)
    });
    i.set(&proxy, "revocable", revocable).ok();
    if let Value::Obj(o) = &proxy {
        o.borrow_mut().set_hidden("\0ctor", Value::Bool(true));
    }
    i.global_obj.borrow_mut().set_own("Proxy", proxy);

    let reflect: Obj = match i.obj(Kind::Plain) {
        Value::Obj(o) => o,
        _ => unreachable!(),
    };
    def(i, &reflect, "get", |i, _t, a| {
        let k = i.key(&arg(&a, 1))?;
        let target = arg(&a, 0);
        if !matches!(target, Value::Obj(_)) {
            return i.throw("TypeError", "Reflect.get called on a non-object");
        }
        match a.get(2) {
            Some(r) => i.get_for(&target, &k, r),
            None => i.get(&target, &k),
        }
    });
    // Reflect.set(target, key, value, receiver?): whether the assignment took.
    def(i, &reflect, "set", |i, _t, a| {
        let target = arg(&a, 0);
        let Value::Obj(to) = &target else { return i.throw("TypeError", "Reflect.set called on a non-object") };
        let k = i.key(&arg(&a, 1))?;
        let v = arg(&a, 2);
        let receiver = if a.len() > 3 { arg(&a, 3) } else { target.clone() };
        let same = matches!(&receiver, Value::Obj(r) if Rc::ptr_eq(r, to));
        if same || matches!(to.borrow().kind, Kind::Proxy(..)) {
            let before = i.set_refused;
            i.set_refused = false;
            let r = i.set(&target, &k, v);
            let refused = std::mem::replace(&mut i.set_refused, before);
            r?;
            return Ok(Value::Bool(!refused));
        }
        // OrdinarySet with a separate receiver: the first `k` up target's chain
        // decides; a data property (or none) lands on the receiver itself.
        let mut cur = Some(to.clone());
        while let Some(c) = cur {
            let found = match c.borrow().get_own(&k) {
                Some(Slot::Accessor(a)) => Some(Err(a.set.clone())),
                Some(Slot::Data(_)) => Some(Ok(c.borrow().is_readonly(&k))),
                None => None,
            };
            match found {
                Some(Err(setter)) => {
                    let Some(setter) = setter else { return Ok(Value::Bool(false)) };
                    i.call(&Value::Obj(setter), receiver, vec![v])?;
                    return Ok(Value::Bool(true));
                }
                Some(Ok(true)) => return Ok(Value::Bool(false)),
                Some(Ok(false)) => break,
                None => cur = c.borrow().proto().clone(),
            }
        }
        let Value::Obj(ro) = &receiver else { return Ok(Value::Bool(false)) };
        if matches!(ro.borrow().kind, Kind::Proxy(..)) {
            // A proxy receiver is asked, through its traps, what it has and
            // to define the value (never to set it, which would come back here).
            let existing = crate::builtins::own_descriptor(i, &receiver, &k)?;
            let d = i.obj(Kind::Plain);
            if matches!(existing, Value::Obj(_)) {
                if i.has(&existing, "get")? || i.has(&existing, "set")? || !Interp::truthy(&i.get(&existing, "writable")?) {
                    return Ok(Value::Bool(false));
                }
                i.set(&d, "value", v)?;
            } else {
                i.set(&d, "value", v)?;
                for f in ["writable", "enumerable", "configurable"] {
                    i.set(&d, f, Value::Bool(true))?;
                }
            }
            let ro = ro.clone();
            return Ok(Value::Bool(crate::builtins::define_own(i, &ro, &k, &d)?));
        }
        if matches!(ro.borrow().kind, Kind::Array(_) | Kind::Typed(_)) {
            // Elements live outside the property list: the ordinary path.
            i.set(&receiver, &k, v)?;
            return Ok(Value::Bool(true));
        }
        let own = match ro.borrow().get_own(&k) {
            Some(Slot::Accessor(..)) => Some(false),
            Some(Slot::Data(_)) => Some(!ro.borrow().is_readonly(&k)),
            None => None,
        };
        match own {
            Some(false) => Ok(Value::Bool(false)),
            Some(true) => {
                ro.borrow_mut().set_own(&k, v);
                Ok(Value::Bool(true))
            }
            None if ro.borrow().lock != 0 => Ok(Value::Bool(false)),
            None => {
                ro.borrow_mut().set_own(&k, v);
                Ok(Value::Bool(true))
            }
        }
    });
    def(i, &reflect, "has", |i, _t, a| {
        let k = i.key(&arg(&a, 1))?;
        Ok(Value::Bool(i.has(&arg(&a, 0), &k)?))
    });
    def(i, &reflect, "deleteProperty", |i, _t, a| {
        let k = i.key(&arg(&a, 1))?;
        Ok(Value::Bool(i.delete_property(&arg(&a, 0), &k)?))
    });
    def(i, &reflect, "ownKeys", |i, _t, a| {
        let o = arg(&a, 0);
        if !matches!(o, Value::Obj(_)) {
            return i.throw("TypeError", "Reflect.ownKeys needs an object");
        }
        let keys = i.own_property_keys(&o)?;
        Ok(i.array(keys))
    });
    def(i, &reflect, "apply", |i, _t, a| {
        if !Interp::is_callable(&arg(&a, 0)) {
            return i.throw("TypeError", "Reflect.apply needs a function");
        }
        let args = crate::builtins::list_from_array_like(i, &arg(&a, 2))?;
        i.call(&arg(&a, 0), arg(&a, 1), args)
    });
    def(i, &reflect, "construct", |i, _t, a| {
        let args = crate::builtins::list_from_array_like(i, &arg(&a, 1))?;
        if a.len() > 2 {
            return i.construct_as(&arg(&a, 0), args, &arg(&a, 2));
        }
        i.construct(&arg(&a, 0), args)
    });
    def(i, &reflect, "getPrototypeOf", |i, _t, a| {
        let o = arg(&a, 0);
        if !matches!(o, Value::Obj(_)) {
            return i.throw("TypeError", "Reflect.getPrototypeOf needs an object");
        }
        i.prototype_of(&o)
    });
    def(i, &reflect, "setPrototypeOf", |i, _t, a| {
        let (o, p) = (arg(&a, 0), arg(&a, 1));
        if !matches!(o, Value::Obj(_)) || !matches!(p, Value::Obj(_) | Value::Null) {
            return i.throw("TypeError", "Reflect.setPrototypeOf needs an object, and an object or null for its prototype");
        }
        Ok(Value::Bool(i.set_prototype(&o, &p)?))
    });
    for (name, src) in [
        ("defineProperty", "(o, k, d) => { try { Object.defineProperty(o, k, d); return true } catch (e) { return false } }"),
        ("getOwnPropertyDescriptor", "(o, k) => Object.getOwnPropertyDescriptor(o, k)"),
        ("isExtensible", "o => Object.isExtensible(o)"),
        ("preventExtensions", "o => { Object.preventExtensions(o); return Object.isExtensible(o) === false }"),
    ] {
        if let Ok(f) = i.run(&format!("({src})")) {
            reflect.borrow_mut().set_own(name, f);
        }
    }
    reflect.borrow_mut().set_own("\0@toStringTag", Value::Str("Reflect".into()));
    i.global_obj.borrow_mut().set_own("Reflect", Value::Obj(reflect));
    // The legacy accessor methods of Object.prototype.
    let op = i.object_proto.clone();
    for (name, src) in [
        ("__defineGetter__", "function __defineGetter__(k, f) { 'use strict'; if (this == null) throw new TypeError('__defineGetter__ called on null or undefined'); if (typeof f !== 'function') throw new TypeError('the getter must be a function'); Object.defineProperty(Object(this), k, { get: f, enumerable: true, configurable: true }) }"),
        ("__defineSetter__", "function __defineSetter__(k, f) { 'use strict'; if (this == null) throw new TypeError('__defineSetter__ called on null or undefined'); if (typeof f !== 'function') throw new TypeError('the setter must be a function'); Object.defineProperty(Object(this), k, { set: f, enumerable: true, configurable: true }) }"),
        ("__lookupGetter__", "function __lookupGetter__(k) { 'use strict'; for (let o = Object(this); o; o = Object.getPrototypeOf(o)) { const d = Object.getOwnPropertyDescriptor(o, k); if (d) return d.get } }"),
        ("__lookupSetter__", "function __lookupSetter__(k) { 'use strict'; for (let o = Object(this); o; o = Object.getPrototypeOf(o)) { const d = Object.getOwnPropertyDescriptor(o, k); if (d) return d.set } }"),
    ] {
        if let Ok(f) = i.run(&format!("({src})")) {
            op.borrow_mut().set_hidden(name, f);
        }
    }
}
