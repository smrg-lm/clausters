//! The outbox: what the host emitted, and what the owner said about it.
//!
//! The host owns no data, so every edit it produces is a proposal it hands to
//! whoever does -- and between the gesture and the answer there is a gap the
//! host has to draw across. This module is the bookkeeping that makes that gap
//! resolvable rather than a guess.
//!
//! # The mechanism, not the picture
//!
//! Two halves, and only the first is here. **This** half is the sequence
//! number stamped on every emitted `/gui_event`, the set of edits still in
//! flight, and the one rule that retires them: *drop every pending at or below
//! the stamp, and adopt what arrived*. The other half -- what a pending edit
//! **looks like** while it is in flight -- belongs to whichever widget drew it,
//! because a pending sample and a pending clip do not look alike.
//!
//! # Why a sequence number and not a version
//!
//! They answer different questions and the design carries both. The sequence
//! says *which of my gestures is this an answer to*, which is what a host with
//! two edits in flight needs and what nothing else can supply. The versions --
//! the document's, and each source's generation -- say *are we talking about the
//! same state*, which is what catches the document moving by a route that was
//! not a gesture at all: a script editing the document, a second editor, a
//! re-render.
//!
//! # One conversation an owner
//!
//! A host's windows may belong to several owners: the applications it holds
//! and each client that defined one. An answer is an owner's, to its own
//! edits, and names its own document's version; so the pending edits, the
//! version and the generations are kept [by owner](Owner), and only the
//! stamps are one sequence.
//!
//! # There is no branch for a refusal
//!
//! An owner answers an intent by pushing the state that now holds, stamped with
//! the last sequence it processed. Applied verbatim, applied transformed and
//! refused are the same message: the value is what the document says, and a
//! refusal is simply the previous value. So nothing here asks whether an edit
//! succeeded -- it retires what the stamp covers and lets the pushed state be
//! the truth. The optional reason exists for the *interface*, not for the
//! mechanism: an edit that springs back with no explanation teaches "sometimes
//! it does not work" rather than "not here".

use std::collections::HashMap;

use clausters_editing::parameter::Waiting;

use super::protocol::ClientId;

/// **Who answers a window's edits.**
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Owner {
    /// The applications this host holds, which are one editing context.
    Apps,
    /// The client that defined it.
    Client(ClientId),
}

/// One edit the host emitted and has not heard back about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pending {
    /// The stamp it went out with.
    pub seq: i32,
    /// The window it came from.
    pub def_id: i32,
    /// The widget the gesture was on.
    pub widget_id: i32,
    /// Who is to answer it.
    pub owner: Owner,
    /// What it is of: a value of a parameter, or an act.
    pub about: Waiting<i32>,
    /// Whether it says what a hand left in the picture. A report of what is
    /// selected or of where a view stands leaves nothing that an answer has to
    /// come to.
    pub edits: bool,
    /// Whether it only told that the window came back, so what the answer
    /// says is news and no refusal.
    pub news: bool,
}

/// What an owner said: how far it has processed, and what state that left.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Acked {
    /// The last stamp the owner processed. Monotonic, so one number retires
    /// everything at or below it -- which is what makes a dropped or reordered
    /// acknowledgement harmless.
    pub seq: i32,
    /// The document's version after it.
    pub doc_version: i64,
    /// The generation of each source that moved, by source id. A destructive
    /// edit changes a source's content while its identity stays put, so this is
    /// the only thing that can tell a reader its copy is stale.
    pub generations: HashMap<i32, i64>,
    /// Why an edit was refused or transformed, when the owner had something to
    /// say. Informational: nothing in the mechanism reads it.
    pub reason: Option<String>,
}

/// The host's outbox: the stamps it issues, the edits still in flight, and
/// what each owner last said.
#[derive(Debug, Default)]
pub struct Outbox {
    next: i32,
    pending: Vec<Pending>,
    last: HashMap<Owner, Acked>,
}

impl Outbox {
    /// Stamps an outgoing edit, to be answered by `owner`, and records it as
    /// in flight: an act, until [`Self::note`] says otherwise.
    ///
    /// Stamps start at 1, so a zero on the wire reads as *unstamped* rather
    /// than as the first edit of the session.
    pub fn stamp(&mut self, owner: Owner, def_id: i32, widget_id: i32) -> i32 {
        self.next = self.next.wrapping_add(1).max(1);
        let seq = self.next;
        self.pending.push(Pending {
            seq,
            def_id,
            widget_id,
            owner,
            about: Waiting::Act(None),
            edits: true,
            news: false,
        });
        seq
    }

    /// Stamps a report that is no edit ([`Pending::edits`]).
    pub fn stamp_report(&mut self, owner: Owner, def_id: i32, widget_id: i32) -> i32 {
        let seq = self.stamp(owner, def_id, widget_id);
        if let Some(pending) = self.pending.last_mut() {
            pending.edits = false;
        }
        seq
    }

    /// The report stamped `seq` told that the window came back.
    pub fn note_news(&mut self, seq: i32) {
        if let Some(pending) = self.pending.iter_mut().rev().find(|p| p.seq == seq) {
            pending.news = true;
        }
    }

    /// Says what the edit stamped `seq` is of.
    pub fn note(&mut self, seq: i32, about: Waiting<i32>) {
        if let Some(pending) = self.pending.iter_mut().rev().find(|p| p.seq == seq) {
            pending.about = about;
        }
    }

    /// What the edit stamped `seq` is of: an act of the whole window where
    /// nothing said.
    pub fn about(&self, seq: i32) -> Waiting<i32> {
        self.pending
            .iter()
            .rev()
            .find(|p| p.seq == seq)
            .map_or(Waiting::Act(None), |p| p.about)
    }

    /// Takes an acknowledgement of `owner`: retires every pending edit of
    /// its own at or below its stamp and returns them, newest last.
    ///
    /// Returning them rather than swallowing them is what lets a front drop the
    /// right overlays -- the host core knows *which* edits are settled, and only
    /// the front knows what they were drawn as.
    pub fn ack(&mut self, owner: Owner, acked: Acked) -> Vec<Pending> {
        let (settled, still_open): (Vec<_>, Vec<_>) = self
            .pending
            .drain(..)
            .partition(|p| p.owner == owner && p.seq <= acked.seq);
        self.pending = still_open;
        self.last.insert(owner, acked);
        settled
    }

    /// **`owner`'s document moved by a route no gesture took**, to
    /// `doc_version`: adopted as the version an outgoing edit names, and
    /// nothing retired, since no stamp of this host's was answered. What a
    /// script's edit leaves when it answers nothing.
    pub fn moved(&mut self, owner: Owner, doc_version: i64) {
        self.last.entry(owner).or_default().doc_version = doc_version;
    }

    /// The edits still in flight, oldest first.
    pub fn pending(&self) -> &[Pending] {
        &self.pending
    }

    /// Whether this widget has an edit in flight -- what a front asks before it
    /// decides whether it is drawing a pending value or the owner's. A report
    /// that is no edit is none.
    pub fn is_pending(&self, def_id: i32, widget_id: i32) -> bool {
        self.pending
            .iter()
            .any(|p| p.edits && p.def_id == def_id && p.widget_id == widget_id)
    }

    /// The last thing `owner` said, or `None` before it has said anything.
    pub fn last(&self, owner: Owner) -> Option<&Acked> {
        self.last.get(&owner)
    }

    /// The version of `owner`'s document this host is drawing -- what an
    /// outgoing edit names as the state it was made against.
    ///
    /// Zero until the owner has said otherwise, and zero is *unstated* rather
    /// than a version: an owner that never speaks of versions gets its edits
    /// applied unchecked, which is the behavior it had before there were any.
    pub fn version(&self, owner: Owner) -> i64 {
        self.last(owner).map_or(0, |a| a.doc_version)
    }

    /// The generation `owner` last reported for a source, if any.
    pub fn generation(&self, owner: Owner, source: i32) -> Option<i64> {
        self.last(owner)?.generations.get(&source).copied()
    }

    /// Forgets everything about a window -- what a `/gui_free` leaves behind.
    ///
    /// An edit naming a widget that no longer exists has nothing to resolve to,
    /// and keeping it would hold the pending set open forever against an
    /// acknowledgement that is never coming.
    pub fn forget(&mut self, def_id: i32) {
        self.pending.retain(|p| p.def_id != def_id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const APPS: Owner = Owner::Apps;

    #[test]
    fn a_stamp_is_monotonic_and_never_zero() {
        let mut outbox = Outbox::default();
        assert_eq!(outbox.stamp(APPS, 1, 10), 1);
        assert_eq!(outbox.stamp(APPS, 1, 11), 2);
        // Zero is reserved for "unstamped", which is what a message from an
        // older client looks like.
        assert!(outbox.pending().iter().all(|p| p.seq > 0));
    }

    #[test]
    fn one_acknowledgement_retires_everything_at_or_below_it() {
        // Which is what makes a dropped acknowledgement harmless: the next one
        // covers what the lost one would have.
        let mut outbox = Outbox::default();
        let a = outbox.stamp(APPS, 1, 10);
        let b = outbox.stamp(APPS, 1, 11);
        let c = outbox.stamp(APPS, 1, 12);

        let settled = outbox.ack(
            APPS,
            Acked {
                seq: b,
                ..Acked::default()
            },
        );
        assert_eq!(
            settled.iter().map(|p| p.seq).collect::<Vec<_>>(),
            vec![a, b]
        );
        assert_eq!(outbox.pending().len(), 1);
        assert_eq!(outbox.pending()[0].seq, c);
    }

    #[test]
    fn two_gestures_in_flight_resolve_independently() {
        // The case a sequence number exists for: without one, two edits on the
        // same window are indistinguishable to whatever comes back.
        let mut outbox = Outbox::default();
        let first = outbox.stamp(APPS, 1, 10);
        let second = outbox.stamp(APPS, 1, 11);

        assert!(outbox.is_pending(1, 10) && outbox.is_pending(1, 11));
        outbox.ack(
            APPS,
            Acked {
                seq: first,
                ..Acked::default()
            },
        );
        assert!(!outbox.is_pending(1, 10), "the first one settled");
        assert!(outbox.is_pending(1, 11), "the second one is still out");
        assert_eq!(outbox.pending()[0].seq, second);
    }

    #[test]
    fn an_acknowledgement_carries_the_state_it_left() {
        let mut outbox = Outbox::default();
        let seq = outbox.stamp(APPS, 1, 10);
        outbox.ack(
            APPS,
            Acked {
                seq,
                doc_version: 7,
                generations: HashMap::from([(4, 2)]),
                reason: Some("snapped to the grid".into()),
            },
        );
        assert_eq!(outbox.last(APPS).unwrap().doc_version, 7);
        assert_eq!(outbox.generation(APPS, 4), Some(2));
        assert_eq!(outbox.generation(APPS, 9), None);
    }

    #[test]
    fn the_version_an_edit_names_is_the_last_one_the_owner_reported() {
        // What rides as the third argument of every `/gui_event`: the state the
        // host was drawing when the hand let go, which is what makes an edit
        // against a superseded picture detectable rather than silent.
        let mut outbox = Outbox::default();
        assert_eq!(outbox.version(APPS), 0, "unstated until an owner speaks");
        let seq = outbox.stamp(APPS, 1, 10);
        outbox.ack(
            APPS,
            Acked {
                seq,
                doc_version: 12,
                ..Acked::default()
            },
        );
        assert_eq!(outbox.version(APPS), 12);
    }

    #[test]
    fn a_version_moved_by_no_gesture_is_adopted_and_retires_nothing() {
        // A script's step of the history answers no stamp, and the next edit
        // must still name the version it left.
        let mut outbox = Outbox::default();
        outbox.moved(APPS, 3);
        assert_eq!(outbox.version(APPS), 3, "told before any acknowledgement");
        let seq = outbox.stamp(APPS, 1, 10);
        outbox.moved(APPS, 5);
        assert_eq!(outbox.version(APPS), 5);
        assert_eq!(outbox.pending().len(), 1, "nothing of this host's answered");
        assert_eq!(
            outbox
                .ack(
                    APPS,
                    Acked {
                        seq,
                        doc_version: 6,
                        ..Acked::default()
                    }
                )
                .len(),
            1
        );
    }

    #[test]
    fn freeing_a_window_drops_what_it_had_in_flight() {
        // Otherwise the pending set stays open against an acknowledgement that
        // is never coming, and the host waits forever for a widget that is gone.
        let mut outbox = Outbox::default();
        outbox.stamp(APPS, 1, 10);
        let other = outbox.stamp(APPS, 2, 20);
        outbox.forget(1);
        assert_eq!(outbox.pending().len(), 1);
        assert_eq!(outbox.pending()[0].seq, other);
    }

    /// **An owner answers its own edits and no other's**, and an edit names
    /// the version of the document it goes to.
    #[test]
    fn two_owners_answer_each_its_own() {
        let (a, b) = (
            Owner::Client(ClientId::Web(1)),
            Owner::Client(ClientId::Web(2)),
        );
        let mut outbox = Outbox::default();
        let first = outbox.stamp(a, 1, 10);
        let second = outbox.stamp(b, 2, 20);
        outbox.ack(
            b,
            Acked {
                seq: second,
                doc_version: 9,
                ..Acked::default()
            },
        );
        assert!(outbox.is_pending(1, 10), "not b's to answer");
        assert!(!outbox.is_pending(2, 20));
        assert_eq!((outbox.version(a), outbox.version(b)), (0, 9));
        outbox.ack(
            a,
            Acked {
                seq: first,
                doc_version: 1,
                ..Acked::default()
            },
        );
        assert_eq!((outbox.version(a), outbox.version(b)), (1, 9));
    }
}
