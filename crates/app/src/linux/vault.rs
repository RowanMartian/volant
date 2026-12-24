//! The desktop's keyring (GNOME Keyring, KWallet, KeePassXC…), through
//! libsecret, which WebKitGTK brings along. Called off the main thread, as it
//! may wait for the person to unlock it.

use super::ffi::*;
use canard::logins::Login;
use std::ffi::{c_char, c_int};
use std::sync::OnceLock;

type Error = Result<(), String>;

#[repr(C)]
struct Schema {
    name: Str,
    flags: c_int,
    attributes: [(Str, c_int); 32],
    reserved: [P; 8],
}

/// What we use of libsecret.
struct Lib {
    store: unsafe extern "C" fn(*const Schema, P, Str, Str, Str, P, *mut *mut GError) -> c_int,
    lookup: unsafe extern "C" fn(*const Schema, P, P, *mut *mut GError) -> *mut c_char,
    clear: unsafe extern "C" fn(*const Schema, P, P, *mut *mut GError) -> c_int,
    search: unsafe extern "C" fn(*const Schema, P, c_int, P, *mut *mut GError) -> *mut GList,
    attributes: unsafe extern "C" fn(P) -> P,
    schema: Schema,
}
// SAFETY: functions, and constant strings.
unsafe impl Send for Lib {}
unsafe impl Sync for Lib {}

#[repr(C)]
struct GList {
    data: P,
    next: *mut GList,
    prev: *mut GList,
}

#[link(name = "glib-2.0")]
extern "C" {
    fn g_hash_table_new_full(hash: P, equal: P, k: P, v: P) -> P;
    fn g_hash_table_insert(t: P, k: *mut c_char, v: *mut c_char) -> c_int;
    fn g_hash_table_lookup(t: P, k: Str) -> P;
    fn g_hash_table_unref(t: P);
    fn g_str_hash(p: P) -> u32;
    fn g_str_equal(a: P, b: P) -> c_int;
    fn g_strdup(s: Str) -> *mut c_char;
    fn g_list_free(l: *mut GList);
    fn dlopen(name: Str, how: c_int) -> P;
    fn dlsym(lib: P, name: Str) -> P;
}

fn lib() -> Result<&'static Lib, String> {
    static LIB: OnceLock<Option<Lib>> = OnceLock::new();
    let load = || unsafe {
        let lib = dlopen(c"libsecret-1.so.0".as_ptr(), 2);
        let f = |name: Str| if lib.is_null() { None } else { Some(dlsym(lib, name)).filter(|p| !p.is_null()) };
        let mut attributes = [(std::ptr::null(), 0); 32];
        attributes[0].0 = c"site".as_ptr();
        attributes[1].0 = c"username".as_ptr();
        // SAFETY: these are their types in libsecret 1's headers.
        Some(Lib {
            store: std::mem::transmute::<P, _>(f(c"secret_password_storev_sync".as_ptr())?),
            lookup: std::mem::transmute::<P, _>(f(c"secret_password_lookupv_sync".as_ptr())?),
            clear: std::mem::transmute::<P, _>(f(c"secret_password_clearv_sync".as_ptr())?),
            search: std::mem::transmute::<P, _>(f(c"secret_password_searchv_sync".as_ptr())?),
            attributes: std::mem::transmute::<P, _>(f(c"secret_retrievable_get_attributes".as_ptr())?),
            schema: Schema { name: c"app.volant.Password".as_ptr(), flags: 0, attributes, reserved: [NULL; 8] },
        })
    };
    LIB.get_or_init(load).as_ref().ok_or_else(|| "libsecret isn’t installed".into())
}

/// A login as libsecret takes it.
struct Table(P);

impl Table {
    fn new(l: Option<&Login>) -> Self {
        unsafe {
            let free = g_free as *const () as P;
            let t = g_hash_table_new_full(g_str_hash as *const () as P, g_str_equal as *const () as P, free, free);
            for (k, v) in l.iter().flat_map(|l| [("site", &l.site), ("username", &l.name)]) {
                g_hash_table_insert(t, g_strdup(c(k).as_ptr()), g_strdup(c(v).as_ptr()));
            }
            Table(t)
        }
    }
}

impl Drop for Table {
    fn drop(&mut self) {
        unsafe { g_hash_table_unref(self.0) };
    }
}

fn why(err: *mut GError) -> Error {
    if err.is_null() { Ok(()) } else { Err(unsafe { take_error(err) }.2) }
}

/// Every account in the store. (It needn't be unlocked for that.)
pub fn list() -> Result<Vec<Login>, String> {
    let lib = lib()?;
    let (all, mut err) = (Table::new(None), std::ptr::null_mut());
    unsafe {
        let found = (lib.search)(&lib.schema, all.0, 2, NULL, &mut err);
        why(err)?;
        let (mut out, mut at) = (Vec::new(), found);
        while !at.is_null() {
            let item = Obj::own((*at).data);
            let have = Table((lib.attributes)(item.ptr()));
            let get = |k: Str| text(g_hash_table_lookup(have.0, k) as Str);
            out.push(Login { site: get(c"site".as_ptr()), name: get(c"username".as_ptr()) });
            at = (*at).next;
        }
        g_list_free(found);
        Ok(out)
    }
}

pub fn get(l: &Login) -> Result<String, String> {
    let lib = lib()?;
    let (which, mut err) = (Table::new(Some(l)), std::ptr::null_mut());
    unsafe {
        let secret = (lib.lookup)(&lib.schema, which.0, NULL, &mut err);
        why(err)?;
        if secret.is_null() { Err("The keyring doesn’t have it".into()) } else { Ok(take_text(secret)) }
    }
}

pub fn put(l: &Login, secret: &str) -> Error {
    let lib = lib()?;
    let (which, mut err) = (Table::new(Some(l)), std::ptr::null_mut());
    let label = if l.name.is_empty() { format!("{} (Volant)", l.site) } else { format!("{} on {} (Volant)", l.name, l.site) };
    unsafe { (lib.store)(&lib.schema, which.0, c"default".as_ptr(), c(&label).as_ptr(), c(secret).as_ptr(), NULL, &mut err) };
    why(err)
}

pub fn remove(l: &Login) -> Error {
    let lib = lib()?;
    let (which, mut err) = (Table::new(Some(l)), std::ptr::null_mut());
    unsafe { (lib.clear)(&lib.schema, which.0, NULL, &mut err) };
    why(err)
}
