//! When the jet flies past the new tab page: now and then, never twice after the
//! same wait, and not while someone's busy there. Between flights there's one
//! timer that hasn't gone off yet, and nothing is drawn.

use crate::os::{actions, after, command, jet, with, Browser};
use volant_core::jet::Dice;

/// The least and the most time between two, in seconds.
const WAIT: (f64, f64) = (15.0, 60.0);
/// How long it leaves someone alone who's typing.
const TYPING: f64 = 4.0;

#[derive(Default)]
pub struct Flights {
    /// The wait that counts. (One that was called off still ends, and finds another number here.)
    wait: u64,
    waiting: bool,
    typed: u64,
}

/// Whether it's something for now: the page is there, someone's looking, and it's wanted.
fn wanted(b: &Browser) -> bool {
    b.settings.jet && b.tabs.active_tab().is_some_and(|t| t.url == actions::NEWTAB) && jet::in_view(b)
}

/// Something changed that it depends on: waits for the next one from now, if it should come and none is on its way.
pub fn look(b: &mut Browser) {
    if !wanted(b) {
        b.flights.waiting = false;
    } else if !b.flights.waiting {
        wait(b, Dice::now().between(WAIT.0, WAIT.1));
    }
}

/// Another tab is in front: the wait starts over.
pub fn front_changed(b: &mut Browser) {
    b.flights.waiting = false;
    look(b);
}

fn wait(b: &mut Browser, secs: f64) {
    b.flights.wait += 1;
    b.flights.waiting = true;
    let n = b.flights.wait;
    after(secs, move || {
        with(move |b| {
            if b.flights.waiting && b.flights.wait == n {
                b.flights.waiting = false;
                due(b);
            }
        })
    });
}

fn due(b: &mut Browser) {
    if !wanted(b) {
        return;
    }
    let busy = command::is_open(b) || crate::os::now().saturating_sub(b.flights.typed) < TYPING as u64;
    if busy {
        return wait(b, TYPING);
    }
    jet::pass(b, &mut Dice::now());
    look(b);
}

/// Something was typed on the page in front.
pub fn typed(b: &mut Browser) {
    b.flights.typed = crate::os::now();
}

/// Whether there's one on its way (for the smoke test).
pub fn is_waiting(b: &Browser) -> bool {
    b.flights.waiting
}
