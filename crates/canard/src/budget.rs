//! Keeps pages within a memory limit: when they're over it, the tabs you'd miss
//! least go to sleep, until they fit. Sleeping tabs come back as they were (see
//! [`crate::sleep`]), so this costs little more than the moment it takes.
//!
//! The tab in front is never touched, so one enormous page can still go over.

use volant_core::store::AUTO;

const MB: u64 = 1 << 20;

/// A tab just left is likely to be gone back to.
pub const JUST_LEFT_SECS: u64 = 20;

/// The limit in bytes for the setting `limit` (see `Settings::memory_limit`) on
/// a computer with `ram` bytes. `None`: there isn't one.
pub fn limit(limit: u32, ram: u64) -> Option<u64> {
    match limit {
        0 => None,
        AUTO => Some((ram / 4).clamp(1024 * MB, 8192 * MB)),
        mb => Some(mb as u64 * MB),
    }
}

/// A tab in the background that's awake.
#[derive(Clone, Copy, Debug)]
pub struct Candidate {
    pub id: u64,
    /// Seconds since it was in front.
    pub idle: u64,
    pub pinned: bool,
    /// What its pages take, if the system says.
    pub bytes: Option<u64>,
}

/// Which tabs should go to sleep, with pages taking `used` bytes of `limit`.
/// Where each one's size is known it's as many as it takes; otherwise the first
/// of them, and then it's time to look again.
pub fn to_sleep(used: u64, limit: u64, tabs: &[Candidate]) -> Vec<u64> {
    if used <= limit {
        return Vec::new();
    }
    // How little a tab would be missed for what it takes: an hour-old small
    // one goes before a big one from a minute ago.
    let worth = |c: &Candidate| {
        let mb = c.bytes.map_or(150, |b| b / MB).clamp(20, 2000);
        (!c.pinned, c.idle.min(7 * 86_400) * (50 + mb))
    };
    let mut order: Vec<&Candidate> = tabs.iter().filter(|c| c.idle >= JUST_LEFT_SECS).collect();
    order.sort_by_key(|c| std::cmp::Reverse(worth(c)));
    // A little under, or the next picture that loads would be over again.
    let mut over = used - limit + limit / 20;
    let mut out = Vec::new();
    for c in order {
        out.push(c.id);
        match c.bytes {
            Some(b) if b < over => over -= b,
            _ => break,
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tab(id: u64, idle: u64, mb: u64) -> Candidate {
        Candidate { id, idle, pinned: false, bytes: (mb > 0).then_some(mb * MB) }
    }

    #[test]
    fn limits() {
        assert_eq!(limit(0, 16384 * MB), None);
        assert_eq!(limit(2048, 0), Some(2048 * MB));
        assert_eq!(limit(AUTO, 16384 * MB), Some(4096 * MB));
        assert_eq!(limit(AUTO, 2048 * MB), Some(1024 * MB));
        assert_eq!(limit(AUTO, 128 * 1024 * MB), Some(8192 * MB));
    }

    #[test]
    fn as_many_as_it_takes_and_no_more() {
        let tabs = [tab(1, 60, 300), tab(2, 7200, 300), tab(3, 3600, 300), tab(4, 5, 900)];
        assert!(to_sleep(1000 * MB, 1000 * MB, &tabs).is_empty());
        assert_eq!(to_sleep(1100 * MB, 1000 * MB, &tabs), [2]);
        assert_eq!(to_sleep(1400 * MB, 1000 * MB, &tabs), [2, 3]);
        assert_eq!(to_sleep(9000 * MB, 1000 * MB, &tabs), [2, 3, 1], "never the one just left");
    }

    #[test]
    fn one_at_a_time_when_sizes_are_unknown() {
        assert_eq!(to_sleep(9000 * MB, 1000 * MB, &[tab(1, 60, 0), tab(2, 7200, 0)]), [2]);
    }

    #[test]
    fn pinned_tabs_go_last_and_big_ones_sooner() {
        let mut pin = tab(1, 90_000, 500);
        pin.pinned = true;
        assert_eq!(to_sleep(9000 * MB, 1000 * MB, &[pin, tab(2, 600, 60), tab(3, 400, 900)]), [3, 2, 1]);
    }
}
