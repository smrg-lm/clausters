//! **What a front does with a device that is lost**, whichever platform took
//! it: whose surface it drew, and whether another is worth asking for.
//!
//! A driver restarted, a card taken out or one with no memory left ends the
//! device a window draws with, while the host, its windows and its documents
//! are all still in memory. Each front gives the surface another device and
//! builds what was on the card from the trees again (`gui::device`,
//! `web::device`); [`Gpu::watch`](crate::gpu::Gpu::watch) is what tells them.

use crate::host::dock::Which;

/// **Whose surface it is**: a window's own, or a shell's (the dock's, a
/// floating panel's), whose panes are inside it. What a device draws, and
/// what a browser's event came to: a paste lands as the window's, or as that
/// of the pane the shell's keyboard goes to; a drag is over the window, or
/// over the pane under it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SurfaceOf {
    Window(i32),
    Shell(Which),
}

/// How many devices may be lost within [`WITHIN_MS`] before asking for the
/// same again is no help.
const LOSSES: usize = 3;
const WITHIN_MS: f64 = 60_000.0;

/// **The devices lost of late**, by when.
#[derive(Default)]
pub(crate) struct Losses(Vec<f64>);

impl Losses {
    /// One more lost, at `now_ms`.
    pub(crate) fn lost(&mut self, now_ms: f64) {
        self.0.retain(|at| now_ms - at < WITHIN_MS);
        self.0.push(now_ms);
    }

    /// Whether another like the last is worth asking for: not where several
    /// went one after the other.
    pub(crate) fn another(&self) -> bool {
        self.0.len() <= LOSSES
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A few lost close together is the limit; the same few apart are not.
    #[test]
    fn devices_lost_one_after_another_are_not_asked_for_again() {
        let mut losses = Losses::default();
        for at in 0..LOSSES {
            losses.lost(at as f64);
            assert!(losses.another());
        }
        losses.lost(LOSSES as f64);
        assert!(!losses.another());
        losses.lost(WITHIN_MS * 2.0);
        assert!(losses.another());
    }
}
