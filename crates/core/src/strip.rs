//! Where tabs go: one under another at the side, or beside each other along the
//! top. There they share the room, down to a width that still says something,
//! and after that the row scrolls. Pinned ones are only as wide as their icon.
//! Here too is where a tab belongs that's being dragged.

/// Between one tab and the next, and after the pinned ones.
pub const GAP: f64 = 2.0;
pub const APART: f64 = 8.0;
/// How wide a tab along the top is at most and at least, and a pinned one.
pub const WIDEST: f64 = 224.0;
pub const NARROWEST: f64 = 76.0;
pub const PINNED: f64 = 40.0;
/// Narrower than this, only the tab in front has its close button.
const ROOMY: f64 = 108.0;

/// From where, and how far, along the way the tabs go.
pub type Slot = (f64, f64);

/// Beside each other in `room`. None is wider than `most`, if that's said: while
/// tabs are being closed one after another, the next one's close button comes to
/// be where the last one's was.
pub fn beside(pinned: &[bool], room: f64, most: Option<f64>) -> Vec<Slot> {
    let n = pinned.iter().filter(|p| !**p).count();
    let pins = pinned.len() - n;
    let taken = pins as f64 * (PINNED + GAP) + if pins > 0 && n > 0 { APART } else { 0.0 };
    let each = ((room - taken + GAP) / n.max(1) as f64 - GAP).floor().clamp(NARROWEST, WIDEST);
    let each = most.map_or(each, |m| each.min(m.max(NARROWEST)));
    place(pinned, |p| if p { PINNED } else { each }, APART)
}

/// One under another, each this high.
pub fn under(pinned: &[bool], high: f64, apart: f64) -> Vec<Slot> {
    place(pinned, |_| high, apart)
}

fn place(pinned: &[bool], long: impl Fn(bool) -> f64, apart: f64) -> Vec<Slot> {
    let (mut at, mut before) = (0.0, false);
    pinned
        .iter()
        .map(|&p| {
            if before && !p {
                at += apart;
            }
            before = p;
            let slot = (at, long(p));
            at += slot.1 + GAP;
            slot
        })
        .collect()
}

/// How far they go together.
pub fn length(slots: &[Slot]) -> f64 {
    slots.last().map_or(0.0, |s| s.0 + s.1)
}

/// Whether there's room for the close button on a tab along the top.
pub fn can_close(wide: f64, front: bool) -> bool {
    front && wide > PINNED || wide >= ROOMY
}

/// Tab `i` is being dragged, and starts at `at` now: whose place that is. It
/// takes another's once it's over the middle of it, and never leaves its kind,
/// pinned or not.
pub fn over(slots: &[Slot], pinned: &[bool], i: usize, at: f64) -> usize {
    let Some(&(_, long)) = slots.get(i) else { return i };
    let mine = |j: &usize| pinned[*j] == pinned[i];
    let (mut to, end) = (i, at + long);
    for j in (0..i).rev().take_while(mine) {
        if at < slots[j].0 + slots[j].1 / 2.0 {
            to = j;
        }
    }
    for j in (i + 1..slots.len()).take_while(mine) {
        if end > slots[j].0 + slots[j].1 / 2.0 {
            to = j;
        }
    }
    to
}

/// How far tab `i` can be dragged: among its kind.
pub fn reach(slots: &[Slot], pinned: &[bool], i: usize) -> (f64, f64) {
    let kin: Vec<&Slot> = slots.iter().zip(pinned).filter(|(_, p)| **p == pinned[i]).map(|(s, _)| s).collect();
    let (first, last) = (kin[0], kin[kin.len() - 1]);
    (first.0, (last.0 + last.1 - slots[i].1).max(first.0))
}

/// How far a row that's `whole` long should be scrolled in `room` for `slot` to show, with a bit of what's beside it.
pub fn reveal(now: f64, slot: Slot, whole: f64, room: f64) -> f64 {
    let bit = 24.0;
    let most = (whole - room).max(0.0);
    now.min(slot.0 - bit).max(slot.0 + slot.1 + bit - room).clamp(0.0, most)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tabs_share_the_room() {
        // A few are as wide as they get.
        let few = beside(&[false; 3], 1000.0, None);
        assert_eq!(few, [(0.0, 224.0), (226.0, 224.0), (452.0, 224.0)]);
        // More share it, and fill it but for a pixel each.
        let more = beside(&[false; 9], 1000.0, None);
        assert!(length(&more) <= 1000.0 && length(&more) > 990.0, "{more:?}");
        // Too many keep a width that says something.
        let many = beside(&[false; 40], 1000.0, None);
        assert!(many.iter().all(|s| s.1 == NARROWEST) && length(&many) > 1000.0);
        // Pinned ones are small, and stand apart.
        let pins = beside(&[true, true, false], 1000.0, None);
        assert_eq!(pins, [(0.0, 40.0), (42.0, 40.0), (92.0, 224.0)]);
        assert!(beside(&[], 1000.0, None).is_empty());
    }

    #[test]
    fn closing_one_brings_the_next_to_the_pointer() {
        let before = beside(&[false; 9], 1000.0, None);
        let after = beside(&[false; 8], 1000.0, Some(before[0].1));
        assert_eq!(after[3], before[3]);
        assert!(beside(&[false; 8], 1000.0, None)[3].1 > before[3].1);
    }

    #[test]
    fn a_dragged_tab_takes_a_place_past_its_middle() {
        let pinned = [true, true, false, false, false];
        let s = beside(&pinned, 1000.0, None);
        assert_eq!(over(&s, &pinned, 2, s[2].0), 2);
        assert_eq!(over(&s, &pinned, 2, s[2].0 + 100.0), 2);
        assert_eq!(over(&s, &pinned, 2, s[2].0 + 130.0), 3);
        assert_eq!(over(&s, &pinned, 2, s[2].0 + 400.0), 4);
        assert_eq!(over(&s, &pinned, 4, 0.0), 2, "not among the pinned");
        assert_eq!(over(&s, &pinned, 0, 900.0), 1, "nor they among the others");
        assert_eq!(reach(&s, &pinned, 3), (s[2].0, s[4].0));
        assert_eq!(reach(&s, &pinned, 1), (0.0, 42.0));
        // Once it has another's place, it isn't thrown back from where it is.
        for at in 0..700 {
            let at = at as f64;
            let to = over(&s, &pinned, 2, at);
            assert_eq!(over(&s, &pinned, to, at), to, "at {at}");
        }
    }

    #[test]
    fn one_out_of_sight_is_scrolled_to() {
        assert_eq!(reveal(0.0, (100.0, 76.0), 2000.0, 500.0), 0.0);
        assert_eq!(reveal(0.0, (600.0, 76.0), 2000.0, 500.0), 200.0);
        assert_eq!(reveal(900.0, (600.0, 76.0), 2000.0, 500.0), 576.0);
        assert_eq!(reveal(900.0, (0.0, 76.0), 300.0, 500.0), 0.0);
        assert_eq!(reveal(0.0, (1924.0, 76.0), 2000.0, 500.0), 1500.0);
    }

    #[test]
    fn the_close_button_has_room() {
        assert!(can_close(200.0, false) && can_close(76.0, true) && !can_close(76.0, false) && !can_close(PINNED, true));
    }
}
