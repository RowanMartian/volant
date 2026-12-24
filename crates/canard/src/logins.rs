//! Passwords, kept by the system: the Keychain on macOS, the desktop's keyring
//! on Linux. Canard has no store of its own. This notices sign-in forms, says
//! which site a password is for, and fills it in there and nowhere else.

use volant_core::json;

/// Run beside the page as it starts, in its main frame.
pub const FORMS_JS: &str = include_str!("../../../assets/canard/logins.js");

/// The name of the handler it speaks to, which only Canard's own world has.
pub const HANDLER: &str = "canardLogins";

/// What a page's sign-in form tells.
#[derive(Debug, PartialEq, Eq)]
pub enum Said {
    /// There's a form to fill in on this site, or there no longer is.
    Form(String),
    None,
    /// This was entered and sent.
    Sent(Login, String),
}

/// An account: the site it's for (see [`site`]) and its name there.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Login {
    pub site: String,
    pub name: String,
}

impl Said {
    pub fn read(text: &str) -> Option<Said> {
        let parts: Vec<&str> = text.split('\n').collect();
        match parts[..] {
            ["none", _] => Some(Said::None),
            ["form", origin] => site(origin).map(Said::Form),
            ["sent", origin, name, secret] if !secret.is_empty() => Some(Said::Sent(Login { site: site(origin)?, name: name.into() }, secret.into())),
            _ => None,
        }
    }
}

/// The site an address belongs to, as passwords are kept by: its host without
/// `www.`, and its port if it has an odd one. `None` where a password could be
/// read on its way: only secure pages, and ones from this computer, will do.
pub fn site(url: &str) -> Option<String> {
    let rest = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://").filter(|r| is_here(r)))?;
    let host = rest.split(['/', '?', '#']).next()?.rsplit('@').next()?.to_ascii_lowercase();
    let host = host.strip_prefix("www.").unwrap_or(&host);
    let ok = !host.is_empty() && !host.contains(|c: char| c.is_whitespace() || c.is_control());
    ok.then(|| host.to_string())
}

fn is_here(rest: &str) -> bool {
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    host.split_once(':').map_or(host, |h| h.0) == "localhost" || host.split_once(':').map_or(host, |h| h.0) == "127.0.0.1"
}

/// Fills a form in, if the page is still at `origin`. (Runs in Canard's world.)
pub fn fill_js(origin: &str, name: &str, secret: &str) -> String {
    format!("window.canardFill ? canardFill({}, {}, {}) : 'none'", json::string(origin), json::string(name), json::string(secret))
}

/// Whether the page still asks for a password: then what was sent was wrong.
pub const STILL_ASKING_JS: &str = "String([...document.querySelectorAll('input[type=password]')].some((i) => i.getClientRects().length > 0))";

/// The origin of an address: what [`fill_js`] checks.
pub fn origin(url: &str) -> Option<&str> {
    let start = url.find("://")? + 3;
    let end = url[start..].find(['/', '?', '#']).map_or(url.len(), |i| start + i);
    Some(&url[..end])
}

/// Reads the passwords out of a CSV file, as Chrome, Firefox, Safari and most
/// password managers write them.
pub fn from_csv(text: &str) -> Vec<(Login, String)> {
    let mut rows = csv(text.trim_start_matches('\u{feff}')).into_iter();
    let Some(head) = rows.next() else { return Vec::new() };
    let col = |names: &[&str]| names.iter().find_map(|n| head.iter().position(|h| h.trim().eq_ignore_ascii_case(n)));
    let (Some(url), Some(secret)) = (col(&["url", "login_uri", "website", "web site"]), col(&["password", "login_password"])) else { return Vec::new() };
    let name = col(&["username", "login_username", "user", "login"]);
    rows.filter_map(|r| {
        let at = r.get(url)?.trim();
        let at = if at.contains("://") { at.to_string() } else { format!("https://{at}") };
        // An old entry from before a site was secure is for the same site.
        let site = site(&at.replacen("http://", "https://", 1))?;
        let secret = r.get(secret).filter(|s| !s.is_empty())?.clone();
        Some((Login { site, name: name.and_then(|n| r.get(n)).map(|n| n.trim().to_string()).unwrap_or_default() }, secret))
    })
    .collect()
}

fn csv(text: &str) -> Vec<Vec<String>> {
    let (mut rows, mut row, mut cell, mut quoted) = (Vec::new(), Vec::new(), String::new(), false);
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                chars.next();
                cell.push('"');
            }
            '"' if quoted => quoted = false,
            '"' if cell.is_empty() => quoted = true,
            ',' if !quoted => row.push(std::mem::take(&mut cell)),
            '\r' if !quoted => {}
            '\n' if !quoted => {
                row.push(std::mem::take(&mut cell));
                rows.push(std::mem::take(&mut row));
            }
            c => cell.push(c),
        }
    }
    if !cell.is_empty() || !row.is_empty() {
        row.push(cell);
        rows.push(row);
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn passwords_belong_to_one_site() {
        assert_eq!(site("https://www.Example.com/login?a#b").as_deref(), Some("example.com"));
        assert_eq!(site("https://example.com:8443/").as_deref(), Some("example.com:8443"));
        assert_eq!(site("https://example.com@evil.test/").as_deref(), Some("evil.test"));
        assert_eq!(site("http://127.0.0.1:80/x").as_deref(), Some("127.0.0.1:80"));
        for bad in ["http://example.com/", "http://localhost.evil.test/", "about:blank", "null", "https://", "file:///x"] {
            assert_eq!(site(bad), None, "{bad}");
        }
        assert_eq!(origin("https://a.example:1/b"), Some("https://a.example:1"));
    }

    #[test]
    fn reads_what_forms_say() {
        let ada = Login { site: "a.example".into(), name: "ada".into() };
        assert_eq!(Said::read("sent\nhttps://a.example\nada\npa ss"), Some(Said::Sent(ada, "pa ss".into())));
        assert_eq!(Said::read("form\nhttps://a.example"), Some(Said::Form("a.example".into())));
        assert_eq!(Said::read("none\nhttps://a.example"), Some(Said::None));
        for bad in ["", "form\nhttp://a.example", "sent\nhttps://a.example\nada\n", "sent\nhttps://a.example\nada\nx\ny"] {
            assert_eq!(Said::read(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn filling_cant_break_out() {
        let js = fill_js("https://a.example", "a\"b", "</script>\\\n");
        assert!(!js.contains('\n') && js.contains("a\\\"b"), "{js}");
    }

    #[test]
    fn imports_what_others_export() {
        let chrome = "name,url,username,password,note\na,https://www.a.example/login,ada,\"p,\"\"q\"\"\",\nold,http://b.example/,bob,x,\nnone,https://c.example/,cy,,\n";
        let got = from_csv(chrome);
        assert_eq!(got.len(), 2);
        assert_eq!((got[0].0.site.as_str(), got[0].0.name.as_str(), got[0].1.as_str()), ("a.example", "ada", "p,\"q\""));
        assert_eq!(got[1].0.site, "b.example");
        let safari = "\u{feff}Title,URL,Username,Password,Notes,OTPAuth\r\nA,https://a.example/,ada,\"two\nlines\",,\r\n";
        assert_eq!(from_csv(safari)[0].1, "two\nlines");
        assert_eq!(from_csv("\"url\",\"username\",\"password\"\n\"https://a.example\",\"x\",\"y\"").len(), 1);
        assert!(from_csv("just,some\nother,file").is_empty() && from_csv("").is_empty());
    }
}
