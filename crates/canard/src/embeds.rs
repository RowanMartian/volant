//! Click-to-load embeds. Players, maps and posts that a page brings in from
//! other sites cost a lot (a YouTube player is over a megabyte of scripts) and
//! tell those sites you're there. Content rules stop them before they're asked
//! for; a card in their place loads one when it's pressed.

use volant_core::json;

struct Kind {
    name: &'static str,
    /// Its own sites, where it's not from elsewhere.
    own: &'static [&'static str],
    /// The frames, as content rules write addresses (a small part of what
    /// regular expressions can do, which JavaScript reads the same way).
    at: &'static [&'static str],
}

const KINDS: &[Kind] = &[
    Kind { name: "YouTube", own: &["youtube.com", "google.com"], at: &[r"^https?://(www\.)?youtube\.com/embed/", r"^https?://(www\.)?youtube-nocookie\.com/embed/"] },
    Kind { name: "Vimeo", own: &["vimeo.com"], at: &[r"^https?://player\.vimeo\.com/video/"] },
    Kind { name: "Dailymotion", own: &["dailymotion.com"], at: &[r"^https?://(www\.)?dailymotion\.com/embed/", r"^https?://geo\.dailymotion\.com/player"] },
    Kind {
        name: "Google Maps",
        own: &["google.com"],
        at: &[r"^https?://(www\.)?google\.[a-z.]+/maps/embed", r"^https?://(www\.)?google\.[a-z.]+/maps\?.*output=embed", r"^https?://maps\.google\.[a-z.]+/maps\?.*output=embed"],
    },
    Kind { name: "Spotify", own: &["spotify.com"], at: &[r"^https?://open\.spotify\.com/embed"] },
    Kind { name: "SoundCloud", own: &["soundcloud.com"], at: &[r"^https?://w\.soundcloud\.com/player"] },
    Kind {
        name: "Facebook",
        own: &["facebook.com"],
        at: &[r"^https?://(www\.)?facebook\.com/(v[0-9.]+/)?plugins/post\.php", r"^https?://(www\.)?facebook\.com/(v[0-9.]+/)?plugins/video\.php", r"^https?://(www\.)?facebook\.com/(v[0-9.]+/)?plugins/page\.php"],
    },
    Kind { name: "TikTok", own: &["tiktok.com"], at: &[r"^https?://(www\.)?tiktok\.com/embed/", r"^https?://(www\.)?tiktok\.com/player/"] },
];

/// Added to an address that was asked for, to get past the rules. (They don't
/// see what's after a `#`.) It says nothing about the browser.
const MARK: &str = "_load=1";

/// What the engine keeps the compiled rules as. Changes when they do.
pub const NAME: &str = "canard-embeds-1";

/// The content rules, for the engine to compile.
pub fn rules() -> String {
    let rule = |k: &Kind, at: &str| {
        let own = json::array(k.own.iter().map(|o| json::string(&format!("*{o}"))));
        format!("{{\"trigger\":{{\"url-filter\":{},\"resource-type\":[\"document\"],\"load-context\":[\"child-frame\"],\"unless-domain\":{own}}},\"action\":{{\"type\":\"block\"}}}}", json::string(at))
    };
    let asked = format!("{{\"trigger\":{{\"url-filter\":\"[?&]{MARK}\"}},\"action\":{{\"type\":\"ignore-previous-rules\"}}}}");
    json::array(KINDS.iter().flat_map(|k| k.at.iter().map(move |at| rule(k, at))).chain([asked]))
}

/// Puts the cards in. Only for pages that get the rules.
pub fn script() -> crate::Script {
    let kinds = KINDS.iter().map(|k| json::array([json::string(k.name), json::array(k.own.iter().map(|o| json::string(o)))].into_iter().chain(k.at.iter().map(|a| json::string(a)))));
    let source = include_str!("../../../assets/canard/embeds.js").replacen("__KINDS__", &json::array(kinds), 1).replacen("__MARK__", MARK, 1);
    crate::Script { source, world: crate::World::Own, frames: true }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rules_are_ones_an_engine_takes() {
        let r = json::parse(&rules()).unwrap();
        assert!(r.as_array().len() > 10);
        for f in KINDS.iter().flat_map(|k| k.at) {
            // Content rules know no alternatives, no counts and no classes like \d.
            assert!(f.starts_with("^https?://") && !f.contains(['|', '{']) && !f.contains(r"\d"), "{f}");
        }
        let last = r.as_array().last().unwrap();
        assert_eq!(last.get("action").unwrap().str_at("type"), Some("ignore-previous-rules"));
        assert!(!script().source.contains("__KINDS__") && !script().source.contains("__MARK__"));
    }
}
