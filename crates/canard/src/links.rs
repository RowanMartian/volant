//! Clean links: addresses without the parts that only track who followed them.
//! Everything else about an address stays exactly as it was.

use std::borrow::Cow;
use volant_core::json;
use volant_core::store::Settings;

/// Words after the `?` that are there to follow people around, on any site.
/// (`utm_…` too.) Only ones no site needs to show its page.
const NAMES: &[&str] = &[
    "fbclid", "gclid", "gclsrc", "dclid", "gbraid", "wbraid", "srsltid", "msclkid", "twclid", "ttclid", "li_fat_id", "igshid", "igsh", "yclid", "ysclid", "_openstat",
    "epik", "mc_eid", "mkt_tok", "_hsenc", "_hsmi", "__hssc", "__hstc", "__hsfp", "hsctatracking", "vero_id", "vero_conv", "oly_anon_id", "oly_enc_id", "wickedid",
    "rb_clickid", "ml_subscriber", "ml_subscriber_hash",
];

/// Ones that mean something else elsewhere: (site, name).
const SITES: &[(&str, &str)] = &[
    ("youtube.com", "si"), ("youtu.be", "si"), ("open.spotify.com", "si"), ("youtube.com", "pp"), ("twitter.com", "ref_src"), ("x.com", "ref_src"), ("reddit.com", "share_id"),
    ("aliexpress.com", "spm"), ("tiktok.com", "_t"), ("tiktok.com", "_r"),
];

pub fn clean(url: &str) -> Cow<'_, str> {
    let web = url.get(..8).is_some_and(|s| s.eq_ignore_ascii_case("https://")) || url.get(..7).is_some_and(|s| s.eq_ignore_ascii_case("http://"));
    let (front, hash) = url.find('#').map_or((url, ""), |i| url.split_at(i));
    let Some((base, query)) = front.split_once('?').filter(|(base, q)| web && !q.is_empty() && !base.to_ascii_lowercase().contains("unsubscribe")) else { return url.into() };
    let host = format!(".{}", base.split('/').nth(2).unwrap_or("").to_ascii_lowercase());
    let tracks = |part: &&str| {
        let name = part.split('=').next().unwrap_or("").to_ascii_lowercase();
        name.starts_with("utm_") || NAMES.contains(&name.as_str()) || SITES.iter().any(|(site, n)| *n == name && host.ends_with(&format!(".{site}")))
    };
    if !query.split('&').any(|p| tracks(&p)) {
        return url.into();
    }
    let keep: Vec<&str> = query.split('&').filter(|p| !tracks(p)).collect();
    format!("{base}{}{}{hash}", if keep.is_empty() { "" } else { "?" }, keep.join("&")).into()
}

/// [`clean`], if the person wants that.
pub fn cleaned(s: &Settings, url: &str) -> String {
    if s.clean_links { clean(url).into_owned() } else { url.to_string() }
}

/// The same for the page's own address and the links in it, as they're used.
pub fn script() -> String {
    let names = json::array(NAMES.iter().map(|n| json::string(n)));
    let sites = json::array(SITES.iter().map(|(site, n)| json::array([json::string(site), json::string(n)])));
    include_str!("../../../assets/canard/links.js").replacen("__NAMES__", &names, 1).replacen("__SITES__", &sites, 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_off_only_what_tracks() {
        for (from, to) in [
            ("https://a.example/x?utm_source=n&id=7&fbclid=IwAR#part", "https://a.example/x?id=7#part"),
            ("https://a.example/?utm_source=n", "https://a.example/"),
            ("HTTPS://a.example/?q=a%20b+c&&UTM_Medium=m", "HTTPS://a.example/?q=a%20b+c&"),
            ("https://youtu.be/abc?si=xyz&t=30", "https://youtu.be/abc?t=30"),
            ("https://www.youtube.com/watch?v=abc&si=xyz", "https://www.youtube.com/watch?v=abc"),
        ] {
            assert_eq!(clean(from), to);
        }
        for same in [
            "https://a.example/?si=xyz", "https://notyoutube.com/?si=1", "https://a.example/#?utm_source=n", "https://a.example/?q=utm_source", "https://a.example/?",
            "https://a.example/unsubscribe?mkt_tok=1", "volant://newtab?utm_source=1", "http", "",
        ] {
            assert!(matches!(clean(same), Cow::Borrowed(s) if s == same), "{same}");
        }
        assert!(!script().contains("__NAMES__") && !script().contains("__SITES__"));
    }
}
