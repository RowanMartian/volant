//! The Keychain. Volant's passwords are web passwords in the login keychain,
//! marked as Volant's, so it never lists (or asks for) anyone else's. Called
//! off the main thread, as it may wait for the person to allow it.

use super::ns;
use canard::logins::Login;
use objc2::rc::{autoreleasepool, Retained};
use objc2::runtime::AnyObject;
use objc2_foundation::{NSArray, NSData, NSDictionary, NSMutableDictionary, NSNumber, NSString};

type Found = *mut AnyObject;

#[link(name = "Security", kind = "framework")]
extern "C" {
    static kSecClass: &'static NSString;
    static kSecClassInternetPassword: &'static NSString;
    static kSecAttrServer: &'static NSString;
    static kSecAttrAccount: &'static NSString;
    static kSecAttrSecurityDomain: &'static NSString;
    static kSecAttrLabel: &'static NSString;
    static kSecValueData: &'static NSString;
    static kSecReturnData: &'static NSString;
    static kSecReturnAttributes: &'static NSString;
    static kSecMatchLimit: &'static NSString;
    static kSecMatchLimitAll: &'static NSString;
    fn SecItemAdd(item: &NSDictionary<NSString, AnyObject>, result: *mut Found) -> i32;
    fn SecItemCopyMatching(query: &NSDictionary<NSString, AnyObject>, result: *mut Found) -> i32;
    fn SecItemUpdate(query: &NSDictionary<NSString, AnyObject>, to: &NSDictionary<NSString, AnyObject>) -> i32;
    fn SecItemDelete(query: &NSDictionary<NSString, AnyObject>) -> i32;
    fn SecCopyErrorMessageString(status: i32, reserved: *const std::ffi::c_void) -> *mut NSString;
}

const NOT_FOUND: i32 = -25300;

type Query = Retained<NSMutableDictionary<NSString, AnyObject>>;

/// Volant's passwords, or the one for a login.
fn query(l: Option<&Login>) -> Query {
    let q = NSMutableDictionary::new();
    // SAFETY: constants of the Security framework, which are strings.
    unsafe {
        q.insert(kSecClass, kSecClassInternetPassword as &AnyObject);
        q.insert(kSecAttrSecurityDomain, &*ns("Volant") as &AnyObject);
        if let Some(l) = l {
            q.insert(kSecAttrServer, &*ns(&l.site) as &AnyObject);
            q.insert(kSecAttrAccount, &*ns(&l.name) as &AnyObject);
        }
    }
    q
}

fn why(status: i32) -> Result<(), String> {
    if status == 0 {
        return Ok(());
    }
    // SAFETY: hands over a string, or nothing.
    let text = unsafe { Retained::from_raw(SecCopyErrorMessageString(status, std::ptr::null())) };
    Err(text.map(|t| t.to_string()).unwrap_or_else(|| format!("Keychain error {status}")))
}

fn find(q: &Query) -> Result<Option<Retained<AnyObject>>, String> {
    let mut found: Found = std::ptr::null_mut();
    // SAFETY: gives an object of ours to release, if any.
    let status = unsafe { SecItemCopyMatching(q, &mut found) };
    if status == NOT_FOUND {
        return Ok(None);
    }
    why(status)?;
    Ok(unsafe { Retained::from_raw(found) })
}

/// Every account of Volant's. (Names only: that asks the person nothing.)
pub fn list() -> Result<Vec<Login>, String> {
    autoreleasepool(|_| {
        let q = query(None);
        // SAFETY: as above.
        let (site, name) = unsafe {
            q.insert(kSecReturnAttributes, &*NSNumber::new_bool(true) as &AnyObject);
            q.insert(kSecMatchLimit, kSecMatchLimitAll as &AnyObject);
            (kSecAttrServer, kSecAttrAccount)
        };
        let Some(found) = find(&q)?.and_then(|f| f.downcast::<NSArray>().ok()) else { return Ok(Vec::new()) };
        let word = |d: &NSDictionary, k: &NSString| d.objectForKey(k).and_then(|v| v.downcast::<NSString>().ok()).map(|s| s.to_string()).unwrap_or_default();
        Ok(found.iter().filter_map(|d| d.downcast::<NSDictionary>().ok()).map(|d| Login { site: word(&d, site), name: word(&d, name) }).collect())
    })
}

pub fn get(l: &Login) -> Result<String, String> {
    autoreleasepool(|_| {
        let q = query(Some(l));
        unsafe { q.insert(kSecReturnData, &*NSNumber::new_bool(true) as &AnyObject) };
        let data = find(&q)?.and_then(|f| f.downcast::<NSData>().ok()).ok_or("The Keychain doesn’t have it")?;
        String::from_utf8(data.to_vec()).map_err(|_| "It isn’t text".into())
    })
}

pub fn put(l: &Login, secret: &str) -> Result<(), String> {
    autoreleasepool(|_| {
        let new: Query = NSMutableDictionary::new();
        // SAFETY: as above.
        unsafe {
            new.insert(kSecValueData, &*NSData::with_bytes(secret.as_bytes()) as &AnyObject);
            let status = SecItemUpdate(&query(Some(l)), &new);
            if status != NOT_FOUND {
                return why(status);
            }
            let item = query(Some(l));
            item.insert(kSecValueData, &*NSData::with_bytes(secret.as_bytes()) as &AnyObject);
            item.insert(kSecAttrLabel, &*ns(&format!("{} (Volant)", l.site)) as &AnyObject);
            why(SecItemAdd(&item, std::ptr::null_mut()))
        }
    })
}

pub fn remove(l: &Login) -> Result<(), String> {
    match autoreleasepool(|_| unsafe { SecItemDelete(&query(Some(l))) }) {
        NOT_FOUND => Ok(()),
        status => why(status),
    }
}
