//! A history, and the data it belongs to -- **the pile, with no document in it**.
//!
//! [`log`](crate::log) placed the tree's undo beside the tree,
//! and gave the reason: a history that sees only one editor's gestures
//! describes data that has moved on. This module is that argument made
//! structural and made general. Nothing here knows what an edit *is*: a
//! [`History`] holds identities it minted, an ordered pile of [`Entry`]s over
//! them, and a cursor. The verbs are the domain's.
//!
//! # The registry is the scope
//!
//! One history is **one editing context**: one ordered pile, one cursor, and
//! however many structures were registered in it. That single sentence is what
//! the three shapes this has to serve come out of:
//!
//! - an **independent structure** -- a curve, a buffer, a roll the caller built
//!   with no multitrack behind it -- is a history with one structure in it, and
//!   has a working undo without a [`Document`](crate::Document) existing
//!   anywhere;
//! - a **combination** -- an application composing several editable views -- is
//!   one history with several structures in it, and the interleaved order its
//!   undo walks *is* the pile, with no second mechanism to produce it;
//! - **two views of one structure** are two views of one history, which is the
//!   arrangement this whole module exists to make the only expressible one.
//!
//! What decides what shares a history is therefore which history a structure
//! was registered in, never which view is looking at it. A structure belongs to
//! **exactly one** history, and that is enforced rather than asked for:
//! [`History::register`] mints the identity, and [`History::record`] refuses an
//! entry naming an identity this history did not mint.
//!
//! The alternative -- a pile per structure, and a view filtering one shared
//! order down to the structures it shows -- is *selective undo*: inverting an
//! entry that touched A and B while a later entry over B stands, which writes a
//! state nobody was in. A history is one order or it is not a history.
//!
//! # An entry's payload is opaque, and that is what buys one pile
//!
//! One pile holds entries from several domains, so it cannot hold any domain's
//! type: a payload is an [`Opaque`], the same JSON the crate already carries a
//! leaf's configuration in and never interprets. Each leg names the structure
//! it belongs to, so a caller routes what comes back to whatever reads that
//! vocabulary.
//!
//! It has a price worth stating: an edit whose payload is bulk -- a span of
//! samples -- is held as JSON rather than as its own bytes. The boundary already
//! pays that (an intent crosses the C ABI and the wasm seam as JSON), so what
//! is new is only the in-process case, and it buys the property the whole
//! module is for. What keeps it from being paid twice is [`Spill`]: above a
//! threshold a payload leaves the pile for a content-addressed store, so an
//! undo/redo pair naming the same bytes holds one copy.
//!
//! # A source outlives the edit that stopped naming it
//!
//! An edit over a take made of parts leaves a new list and keeps the takes
//! the old one read, because an undo reads them again -- so an entry states
//! the sources each of its halves reaches ([`Entry::holding`]), and the
//! history is what knows when none can be reached any more: an entry trimmed
//! by the budget, dropped by an edit after an undo, merged away or cleared lets
//! its sources go, and [`History::released_sources`] reports the ones no entry
//! left holds. Freeing them stays the caller's, whose document and clipboard
//! are the other roots. The entry count is one budget; the samples those takes
//! cost are the other, and [`History::trim_to_bytes`] is it.
//!
//! # What the history does not do
//!
//! It never applies anything. [`History::undo`] hands back the inverses and
//! [`History::redo`] the steps, and the caller applies them through whatever
//! door its domain has -- which for the tree is
//! [`intent::apply`](crate::intent::apply), the one door. Two things that edit
//! is exactly what this crate exists to prevent, and a history that edited
//! would be the second.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};

use crate::{Opaque, SourceId};

/// A structure's identity within one history.
///
/// **Minted by the history**, not carried by the data: the tree has node
/// ids only because whoever wrote the document stamped them, and a curve or a buffer a caller
/// built has none and is not going to be given a stable one for this. So the
/// caller registers what it is about to edit and keeps the handle -- which is
/// also the read-back path, since the identity that opened an editable view is
/// the one its edited state is read out through.
///
/// **Unique across histories**, not only within one, and that is not a nicety:
/// "a structure belongs to exactly one history" is enforced by a history
/// refusing an identity it did not mint, and a per-history counter would hand
/// the second history's first structure the same number as the first's -- so
/// the check would pass on exactly the arrangement it exists to refuse.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct StructureId(pub u64);

/// The source of [`StructureId`]s, shared by every history in the process. See
/// the type's own note on why it cannot be per-history.
static NEXT_STRUCTURE: AtomicU64 = AtomicU64::new(1);

/// A blob in a [`Spill`] store, named by its content.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SpillId(pub u64);

/// Somewhere to put an inverse whose content is data rather than parameters.
///
/// Content-addressed: [`Spill::put`] of the same bytes twice returns the same
/// id and holds one copy, which is what keeps an undo/redo pair -- the same span
/// named from both sides -- from doubling. Each `put` takes a reference and each
/// [`Spill::release`] drops one, so a store is free to discard a blob once the
/// history has forgotten it.
pub trait Spill {
    /// Store these bytes and take a reference to them.
    fn put(&mut self, bytes: &[u8]) -> SpillId;
    /// Read them back, or `None` if the store has lost them.
    fn get(&self, id: SpillId) -> Option<Vec<u8>>;
    /// Drop one reference.
    fn release(&mut self, id: SpillId);
}

/// The store the crate ships: blobs in memory, refcounted.
///
/// What a page uses, and what a test uses. A native deployment that wants a
/// temporary directory implements [`Spill`] over one -- the trait exists so that
/// choice is not the crate's, which has no business picking a directory policy.
#[derive(Debug, Default)]
pub struct MemorySpill {
    blobs: HashMap<SpillId, (Vec<u8>, usize)>,
    next: u64,
}

impl MemorySpill {
    /// An empty store.
    pub fn new() -> Self {
        Self::default()
    }

    /// How many distinct blobs are held.
    pub fn len(&self) -> usize {
        self.blobs.len()
    }

    /// Whether it holds none.
    pub fn is_empty(&self) -> bool {
        self.blobs.is_empty()
    }
}

impl Spill for MemorySpill {
    fn put(&mut self, bytes: &[u8]) -> SpillId {
        if let Some((id, (_, refs))) = self
            .blobs
            .iter_mut()
            .find(|(_, (held, _))| held.as_slice() == bytes)
        {
            *refs += 1;
            return *id;
        }
        self.next += 1;
        let id = SpillId(self.next);
        self.blobs.insert(id, (bytes.to_vec(), 1));
        id
    }

    fn get(&self, id: SpillId) -> Option<Vec<u8>> {
        self.blobs.get(&id).map(|(bytes, _)| bytes.clone())
    }

    fn release(&mut self, id: SpillId) {
        let Some((_, refs)) = self.blobs.get_mut(&id) else {
            return;
        };
        *refs -= 1;
        if *refs == 0 {
            self.blobs.remove(&id);
        }
    }
}

/// One move in the forward direction.
///
/// Only the forward direction has two shapes: going **back** is always data --
/// undoing a normalize means writing the old samples, and no algorithm
/// reconstructs them -- while going forward need not be, since a deterministic
/// operation can store its *parameters* and be re-run. That is what makes a
/// redo of an edit over a million samples cost a few bytes.
///
/// On the wire it is externally tagged -- `{"edit": <payload>}`,
/// `{"recompute": <params>}` -- rather than internally, because a domain's own
/// payload is already tagged however that domain tags it, and two tags in one
/// object is how a format grows a bug nobody can read.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Step {
    /// An ordinary edit, in the structure's own vocabulary.
    Edit(Opaque),
    /// A deterministic operation to **re-run**, carried as the owner's own
    /// parameters and never interpreted here. The crate holds no algorithms, so
    /// a caller that stores these must be ready to perform them on redo.
    Recompute(Opaque),
}

impl Step {
    /// The edit's payload, for the ordinary case.
    pub fn payload(&self) -> Option<&Opaque> {
        match self {
            Step::Edit(payload) => Some(payload),
            Step::Recompute(_) => None,
        }
    }
}

/// What applying a payload did, and what the structure now says.
///
/// [`Outcome`](crate::intent::Outcome) with the vocabulary taken out of it:
/// there is no success-or-error split, and a refusal is simply the previous
/// value handed back. Only [`History::apply`] reads [`Applied::applied`],
/// because only a history cares whether there is something to invert.
#[derive(Debug, Clone, PartialEq)]
pub struct Applied {
    /// The edit describing the structure as it now stands -- the payload as
    /// given when it applied verbatim, the transformed one when the owner
    /// snapped or clamped it, and the **previous** value when it was refused.
    pub effective: Opaque,
    /// Whether the structure changed.
    pub applied: bool,
    /// Why it was refused, or why it was transformed.
    pub reason: Option<String>,
    /// Whether the refusal was **staleness** rather than a rule.
    pub stale: bool,
}

impl Applied {
    /// A refusal that changed nothing, with a reason.
    pub fn refused(effective: Opaque, reason: impl Into<String>) -> Self {
        Self {
            effective,
            applied: false,
            reason: Some(reason.into()),
            stale: false,
        }
    }
}

/// A structure a history can log edits to: something that applies a payload in
/// its own vocabulary, and can say what that payload's inverse would be.
///
/// The whole of what a domain has to bring, and the seam the pile is generic
/// across. The two methods are one rule read in two directions: `current` is
/// the inverse of `payload`, read **before** anything is applied, which is what
/// makes an absolute vocabulary invertible for nothing -- an edit states the
/// resulting value, so the edit stating the *previous* value is its inverse and
/// the owner already knows it.
///
/// What is deliberately *not* here is anything the tree needs and a
/// curve does not: a version to check against, a grid to snap to. Those are the
/// implementor's own state, carried by whatever it is that implements this
/// (`log::Tree` carries both, for one call), so the trait stays the size of the
/// idea.
pub trait Editable {
    /// Applies a payload written in this structure's vocabulary.
    fn apply(&mut self, payload: &Opaque) -> Applied;

    /// The payload that would put this structure back the way it is -- read
    /// before `payload` is applied. `None` when the structure cannot describe
    /// it, which is what makes an edit unloggable rather than uninvertible.
    fn current(&self, payload: &Opaque) -> Option<Opaque>;

    /// What makes two of this domain's edits *the same thing done the same
    /// way* -- see [`Entry::keyed`]. `None`, the default, never coalesces, which
    /// is right for a domain whose edits are not comparable.
    fn coalesce_key(&self, payload: &Opaque) -> Option<String> {
        let _ = payload;
        None
    }
}

/// One half of a change, with a bulk payload lifted out of it.
#[derive(Debug, Clone, PartialEq)]
struct Half {
    step: Step,
    /// The hash of the payload as it was recorded, wherever it is kept now:
    /// what tells whether two halves say the same.
    said: u64,
    blob: Option<SpillId>,
    /// The sources this half reaches -- what applying it would make something
    /// read. See [`Entry::holding`].
    holds: Vec<SourceId>,
}

/// One structure's share of a transaction: how to redo it there, and how to
/// undo it there.
#[derive(Debug, Clone, PartialEq)]
struct Change {
    structure: StructureId,
    key: Option<String>,
    forward: Half,
    /// How to put this leg back, or `None` when nothing can -- a normalize whose
    /// old samples nobody kept, an edit to data that has since been deleted.
    /// The entry is still recorded; see [`Entry::invertible`].
    backward: Option<Half>,
}

/// One transaction in the pile: a gesture, and what it takes to reverse it.
///
/// The unit is the **gesture**, not the edit, because that is what a person
/// means by "the last thing I did". A gesture may touch more than one structure
/// -- a drag that moves a clip and rewrites the curve it carries -- so an entry
/// is a list of legs, each naming its structure, applied in order forward and
/// inverted in reverse.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    /// What to call this in a menu. The history never reads it.
    ///
    /// It stops being decoration the moment several structures are on screen:
    /// with one pile over all of them, the label is how a person knows what a
    /// keystroke is about to move.
    pub label: String,
    /// Whether this may merge into the entry before it when they touch the same
    /// thing the same way -- a run of small adjustments becoming one undo
    /// instead of two hundred. The caller decides when a run is continuous,
    /// because only the caller knows where the hand stopped. An entry the
    /// work was saved at is never merged into: it is what the file holds.
    pub coalesce: bool,
    /// Whether it goes on with the gesture the entry before it is of, whatever
    /// it touches: a drag whose step reaches one thing more is one gesture yet.
    pub gesture: bool,
    changes: Vec<Change>,
}

impl Entry {
    /// One edit over one structure, and its inverse.
    pub fn new(
        label: impl Into<String>,
        structure: StructureId,
        forward: Step,
        backward: Opaque,
    ) -> Self {
        Self {
            label: label.into(),
            coalesce: false,
            gesture: false,
            changes: vec![change(structure, forward, Some(backward))],
        }
    }

    /// Adds a leg over another structure -- or the same one -- to the same
    /// transaction. Applied in order forward, in reverse order backward.
    pub fn and(mut self, structure: StructureId, forward: Step, backward: Opaque) -> Self {
        self.changes
            .push(change(structure, forward, Some(backward)));
        self
    }

    /// One act with **no inverse**, and its label.
    ///
    /// Not every act has one the owner can write, and recording it beats
    /// dropping it: a hole in the history that announces itself is what lets a
    /// person understand why an undo did not go where they expected. An entry
    /// like this is kept, marked, and **skipped in both directions** -- skipped
    /// going back because nothing can revert it, and going forward for the same
    /// reason, since a state that was never reverted must not be applied twice.
    pub fn uninvertible(label: impl Into<String>, structure: StructureId, forward: Step) -> Self {
        Self {
            label: label.into(),
            coalesce: false,
            gesture: false,
            changes: vec![change(structure, forward, None)],
        }
    }

    /// Adds a leg with no inverse. One such leg makes the whole entry
    /// non-invertible: a transaction that half unwinds is the failure atomicity
    /// exists to prevent.
    pub fn and_uninvertible(mut self, structure: StructureId, forward: Step) -> Self {
        self.changes.push(change(structure, forward, None));
        self
    }

    /// Whether every leg can state how to put itself back.
    pub fn invertible(&self) -> bool {
        self.changes.iter().all(|c| c.backward.is_some())
    }

    /// Marks this entry as continuing the one before it (see
    /// [`Entry::coalesce`]).
    pub fn continuing(mut self) -> Self {
        self.coalesce = true;
        self
    }

    /// Marks this entry as the next step of the gesture the one before it is of
    /// ([`Entry::gesture`]): its legs go on with the ones that entry ends with,
    /// where they are the same things done the same way, and are added to it
    /// where they are not. The caller answers for nothing having come between.
    pub fn of_gesture(mut self) -> Self {
        self.gesture = true;
        self.continuing()
    }

    /// What makes the last leg *the same thing done the same way* as another --
    /// the test a merge is decided by.
    ///
    /// The history cannot compute this: "the same thing" is a statement in the
    /// domain's vocabulary (for the tree it is the kind of edit and the
    /// node it names), and reading it here would be the pile knowing a
    /// vocabulary. A leg with no key never coalesces, which is what a
    /// [`Step::Recompute`] wants: its payload is parameters the crate cannot
    /// compare, and merging two operations into one is the caller's decision.
    pub fn keyed(mut self, key: impl Into<String>) -> Self {
        if let Some(last) = self.changes.last_mut() {
            last.key = Some(key.into());
        }
        self
    }

    /// **The sources the last leg's two halves reach**: what redoing it and
    /// what undoing it would make something read.
    ///
    /// The history never reads a payload, so it cannot find a source inside
    /// one; the caller that built the leg states them. It is what lets a take
    /// outlive the edit that stopped naming it -- a redo has to find what it
    /// left -- and be given back once no entry can reach it any more
    /// ([`History::released_sources`]). Stated per half because a merge keeps
    /// one half of each entry and lets the others go.
    pub fn holding(
        mut self,
        forward: impl IntoIterator<Item = SourceId>,
        backward: impl IntoIterator<Item = SourceId>,
    ) -> Self {
        if let Some(last) = self.changes.last_mut() {
            last.forward.holds = forward.into_iter().collect();
            if let Some(half) = &mut last.backward {
                half.holds = backward.into_iter().collect();
            }
        }
        self
    }

    /// How many legs this transaction holds.
    pub fn len(&self) -> usize {
        self.changes.len()
    }

    /// Whether it holds none.
    pub fn is_empty(&self) -> bool {
        self.changes.is_empty()
    }

    /// The structures this entry touches, in the order its legs name them.
    pub fn structures(&self) -> Vec<StructureId> {
        self.changes.iter().map(|c| c.structure).collect()
    }

    /// **Where this entry's last legs touch what `other` touches, the same
    /// way**: the place of the first of them. `None` where they do not.
    fn continued_by(&self, other: &Entry) -> Option<usize> {
        let at = self.changes.len().checked_sub(other.changes.len())?;
        self.changes[at..]
            .iter()
            .zip(&other.changes)
            .all(|(a, b)| a.structure == b.structure && a.key.is_some() && a.key == b.key)
            .then_some(at)
    }

    /// Whether every leg of it leaves what it found: a drag let go where it
    /// began.
    fn changes_nothing(&self) -> bool {
        self.changes.iter().all(|c| {
            let back = c.backward.as_ref();
            matches!(c.forward.step, Step::Edit(_))
                && back.is_some_and(|back| back.said == c.forward.said)
        })
    }

    /// Whether `other`'s legs may be added to this entry's: they are over the
    /// same structures, and both can be put back.
    fn takes(&self, other: &Entry) -> bool {
        let mine = self.structures();
        self.invertible()
            && other.invertible()
            && other.changes.iter().all(|c| mine.contains(&c.structure))
    }
}

fn change(structure: StructureId, forward: Step, backward: Option<Opaque>) -> Change {
    Change {
        structure,
        key: None,
        forward: Half {
            step: forward,
            said: 0,
            blob: None,
            holds: Vec::new(),
        },
        backward: backward.map(|payload| Half {
            step: Step::Edit(payload),
            said: 0,
            blob: None,
            holds: Vec::new(),
        }),
    }
}

/// What an undo hands back: the legs to apply, and what it had to pass over.
#[derive(Debug, Clone, PartialEq)]
pub struct Undone {
    /// What the entry that inverted was called. Empty when the walk found
    /// nothing to invert and only passed things over.
    pub label: String,
    /// The inverses, each with the structure it belongs to, **in the order they
    /// must be applied** -- a transaction unwinds the way it was laid down.
    pub legs: Vec<(StructureId, Opaque)>,
    /// The labels of the entries the walk passed over because nothing can
    /// invert them, oldest last. A hole in a history that announces itself is
    /// what lets a person understand why an undo did not go where they
    /// expected.
    pub skipped: Vec<String>,
    /// Where the cursor lands.
    to: usize,
}

/// What a redo hands back: the edits to apply, what only their owner can run,
/// and what it had to pass over.
#[derive(Debug, Clone, PartialEq)]
pub struct Redone {
    /// What the entry being redone was called. See [`Undone::label`].
    pub label: String,
    /// The leading run of ordinary edits, each with its structure, for the
    /// caller to apply **in order**.
    pub edits: Vec<(StructureId, Opaque)>,
    /// The steps from the first one the crate cannot describe as an edit
    /// onward -- a deterministic operation kept as its parameters, which the
    /// **owner** re-runs, because the crate holds no algorithms. It stops at
    /// the first rather than skipping it, so a later edit is never applied over
    /// a state the operation before it was meant to produce.
    pub remaining: Vec<(StructureId, Step)>,
    /// The labels of the entries the walk passed over. See [`Undone::skipped`].
    pub skipped: Vec<String>,
    /// Where the cursor lands.
    to: usize,
}

/// The word a walk to a state is asked by, with how many entries are done
/// there: `go_to_state:3` ([`Direction::To`]).
pub const GO_TO_STATE: &str = "go_to_state";

/// Which way a walk of the pile goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    /// Back over the last thing done.
    Undo,
    /// Forward into the last thing undone.
    Redo,
    /// To the state after this many entries, however many are between: back
    /// over them or forward through them, as one step.
    To(usize),
}

/// The word it is asked by: what [`Direction::parse`] reads.
impl std::fmt::Display for Direction {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Undo => f.write_str("undo"),
            Self::Redo => f.write_str("redo"),
            Self::To(state) => write!(f, "{GO_TO_STATE}:{state}"),
        }
    }
}

impl Serialize for Direction {
    fn serialize<S: serde::Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        to.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Direction {
    fn deserialize<D: serde::Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        let word = String::deserialize(from)?;
        Self::parse(&word)
            .ok_or_else(|| serde::de::Error::custom(format!("{word}: not a walk of the history")))
    }
}

impl Direction {
    /// The direction a caller named -- `undo`, `redo` or
    /// `go_to_state:<entries>` -- or `None` for a word that is none.
    ///
    /// The two words cross every binding as text, so reading them is a rule
    /// like any other and belongs here rather than in each caller.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "undo" => Some(Self::Undo),
            "redo" => Some(Self::Redo),
            _ => name
                .strip_prefix(GO_TO_STATE)?
                .strip_prefix(':')?
                .parse()
                .ok()
                .map(Self::To),
        }
    }
}

/// One step of the pile, **routed**: what each structure has to apply, and what
/// only its owner can run.
///
/// [`Undone`] and [`Redone`] are what the two directions hand back; this is the
/// two of them said once, with the legs already gathered per structure. That
/// grouping is the whole of it, and it is here because it was the multitrack every
/// caller wrote for itself: pick the side the direction reads, then keep the
/// legs whose structure is mine. Four callers wrote those two lines -- two
/// editing clients and both document logs -- and neither line is a caller's
/// business.
///
/// **The order that is kept is the order within a structure.** A caller applies
/// through one vocabulary at a time, so an entry naming two structures is
/// unwound one structure at a time, each in its own order; between two
/// structures there is nothing to keep, because an entry's changes to different
/// structures are independent by construction.
#[derive(Debug, Clone, PartialEq)]
pub struct Walked {
    /// What the entry the walk lands on was called. Empty when the walk found
    /// nothing to apply and only passed things over.
    pub label: String,
    /// What each structure has to apply, in order, first-named first.
    pub legs: Vec<(StructureId, Vec<Opaque>)>,
    /// What each structure's **owner** has to re-run, in order -- a
    /// deterministic operation kept as its parameters, which the crate holds no
    /// algorithm for. Always empty going back: an inverse is always an edit.
    pub remaining: Vec<(StructureId, Vec<Step>)>,
    /// The labels of the entries the walk passed over because nothing can
    /// invert them, oldest last. See [`Undone::skipped`].
    pub skipped: Vec<String>,
}

/// Gathers legs per structure, keeping the order each was first named in and
/// the order within each.
fn per_structure<T>(legs: Vec<(StructureId, T)>) -> Vec<(StructureId, Vec<T>)> {
    let mut out: Vec<(StructureId, Vec<T>)> = Vec::new();
    for (structure, leg) in legs {
        match out.iter_mut().find(|(held, _)| *held == structure) {
            Some((_, held)) => held.push(leg),
            None => out.push((structure, vec![leg])),
        }
    }
    out
}

/// What a structure is, to a history: an identity and the name of the
/// vocabulary its payloads are written in.
#[derive(Debug, Clone, PartialEq)]
struct Structure {
    domain: String,
}

/// How many entries a history keeps before the oldest starts falling off.
pub const DEFAULT_BUDGET: usize = 256;

/// A payload at or above this many **bytes**, serialized, goes to the spill
/// store rather than staying in the pile. One kibibyte.
pub const DEFAULT_SPILL_ABOVE: usize = 1024;

/// One editing context's history: the structures it holds, and one order over
/// them.
///
/// Entries in the order they happened, plus a cursor: everything before it has
/// been applied, everything at or after it has been undone and is waiting to be
/// redone. Recording a new entry drops whatever the cursor was standing in
/// front of, which is what makes a new edit after an undo a fork rather than a
/// corruption.
pub struct History {
    structures: HashMap<StructureId, Structure>,
    /// Structures the caller has deleted, still named by an entry. Their data
    /// must stay alive until [`History::released`] hands the identity back.
    forgotten: Vec<StructureId>,
    /// Sources a half that is gone was holding, to be checked against what is
    /// still held before [`History::released_sources`] hands them back.
    let_go: Vec<SourceId>,
    entries: Vec<Entry>,
    cursor: usize,
    /// Whether the entry before the cursor is over: the one after it came back
    /// to where it began and was dropped, and what goes on with that one is
    /// not of this.
    ended: bool,
    /// Where the cursor stood when the work was last saved, or `None` when that
    /// state is no longer reachable from here.
    saved: Option<usize>,
    /// The same for each structure kept in a file of its own, once it is
    /// written: an order over several files has a mark for each.
    marks: HashMap<StructureId, Option<usize>>,
    budget: usize,
    spill_above: usize,
    spill: Box<dyn Spill>,
}

impl std::fmt::Debug for History {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("History")
            .field("structures", &self.structures.len())
            .field("entries", &self.entries.len())
            .field("cursor", &self.cursor)
            .field("budget", &self.budget)
            .finish_non_exhaustive()
    }
}

impl Default for History {
    fn default() -> Self {
        Self::new()
    }
}

impl History {
    /// An empty history spilling to memory.
    pub fn new() -> Self {
        Self::with_spill(Box::new(MemorySpill::new()))
    }

    /// An empty history over a store of the caller's own.
    pub fn with_spill(spill: Box<dyn Spill>) -> Self {
        Self {
            structures: HashMap::new(),
            forgotten: Vec::new(),
            let_go: Vec::new(),
            entries: Vec::new(),
            cursor: 0,
            ended: false,
            saved: Some(0),
            marks: HashMap::new(),
            budget: DEFAULT_BUDGET,
            spill_above: DEFAULT_SPILL_ABOVE,
            spill,
        }
    }

    /// Keeps at most `budget` entries, dropping the oldest past that.
    pub fn budget(mut self, budget: usize) -> Self {
        self.budget = budget.max(1);
        self
    }

    /// Spills a payload of at least this many serialized bytes.
    pub fn spill_above(mut self, bytes: usize) -> Self {
        self.spill_above = bytes;
        self
    }

    /// Takes a structure into this history and hands back its identity.
    ///
    /// `domain` names the vocabulary its payloads are written in -- `"tree"` for
    /// the tree -- and the history carries it so a caller routing what
    /// comes back knows which reader an entry's payload belongs to. Nothing
    /// here reads it.
    pub fn register(&mut self, domain: impl Into<String>) -> StructureId {
        let id = StructureId(NEXT_STRUCTURE.fetch_add(1, Ordering::Relaxed));
        self.structures.insert(
            id,
            Structure {
                domain: domain.into(),
            },
        );
        id
    }

    /// Whether this history minted that identity.
    pub fn holds(&self, structure: StructureId) -> bool {
        self.structures.contains_key(&structure)
    }

    /// The vocabulary a structure's payloads are written in.
    pub fn domain(&self, structure: StructureId) -> Option<&str> {
        self.structures.get(&structure).map(|s| s.domain.as_str())
    }

    /// Every structure registered here, in the order they were registered.
    pub fn structures(&self) -> Vec<StructureId> {
        let mut ids: Vec<StructureId> = self.structures.keys().copied().collect();
        ids.sort();
        ids
    }

    /// The data behind a structure is gone: drop it from the registry, and say
    /// when its memory may actually go.
    ///
    /// Deleting has to be **deferred**, because undoing the deletion must be
    /// able to give the data back: a structure that is out of the tree stays
    /// alive while an entry can still restore what referred to it, and is
    /// really freed when that entry retires. So this hands back `true` when
    /// nothing in the pile names it any more and the caller may free now, and
    /// `false` when it must wait for [`History::released`].
    ///
    /// It also **invalidates the entries that name it**: they cannot be applied
    /// to data that is gone, so they become non-invertible by the rule
    /// [`Entry::uninvertible`] states -- kept, marked, and walked past with the
    /// walk saying so. And it is written down as a rule a person will meet:
    /// *undoing a deletion returns the data, not its history*. A history is
    /// transient and history is not data.
    pub fn forget(&mut self, structure: StructureId) -> bool {
        self.marks.remove(&structure);
        if self.structures.remove(&structure).is_none() {
            return !self.names(structure);
        }
        let mut orphaned = Vec::new();
        for entry in &mut self.entries {
            for change in &mut entry.changes {
                if change.structure == structure
                    && let Some(half) = change.backward.take()
                {
                    self.let_go.extend(half.holds);
                    if let Some(blob) = half.blob {
                        orphaned.push(blob);
                    }
                }
            }
        }
        for blob in orphaned {
            self.spill.release(blob);
        }
        if self.names(structure) {
            self.forgotten.push(structure);
            return false;
        }
        true
    }

    /// The forgotten structures no entry names any more, without draining --
    /// what a binding whose protocol sizes a buffer before filling it needs, so
    /// the sizing pass does not consume the answer.
    pub fn pending_release(&self) -> Vec<StructureId> {
        self.forgotten
            .iter()
            .copied()
            .filter(|structure| !self.names(*structure))
            .collect()
    }

    /// The forgotten structures no entry names any more -- the caller may free
    /// their data now. Drains: each is reported once.
    ///
    /// What the budget decides is *when* an entry stops existing; this is the
    /// hook that says the last one holding a deleted structure has gone.
    pub fn released(&mut self) -> Vec<StructureId> {
        let (free, held): (Vec<_>, Vec<_>) = std::mem::take(&mut self.forgotten)
            .into_iter()
            .partition(|structure| !self.names(*structure));
        self.forgotten = held;
        free
    }

    /// **Whether any entry can still reach `source`**, undoing or redoing.
    pub fn holds_source(&self, source: SourceId) -> bool {
        self.entries.iter().any(|entry| {
            entry.changes.iter().any(|c| {
                c.forward.holds.contains(&source)
                    || c.backward
                        .as_ref()
                        .is_some_and(|b| b.holds.contains(&source))
            })
        })
    }

    /// **Every source an entry can still reach**, once each.
    pub fn held_sources(&self) -> Vec<SourceId> {
        let mut out: Vec<SourceId> = Vec::new();
        for change in self.entries.iter().flat_map(|e| &e.changes) {
            let halves = std::iter::once(&change.forward).chain(change.backward.as_ref());
            for source in halves.flat_map(|half| &half.holds) {
                if !out.contains(source) {
                    out.push(*source);
                }
            }
        }
        out
    }

    /// Sources retained by entries over one structure, including both halves.
    /// This lets a service resolve local source ids on the structure's endpoint.
    pub fn held_sources_for(&self, structure: StructureId) -> Vec<SourceId> {
        let mut sources = Vec::new();
        for change in self
            .entries
            .iter()
            .flat_map(|entry| &entry.changes)
            .filter(|change| change.structure == structure)
        {
            for source in std::iter::once(&change.forward)
                .chain(change.backward.as_ref())
                .flat_map(|half| &half.holds)
            {
                if !sources.contains(source) {
                    sources.push(*source);
                }
            }
        }
        sources
    }

    /// The sources an entry that left was holding and none still holds,
    /// without draining -- [`History::pending_release`]'s reason, for sources.
    pub fn pending_sources(&self) -> Vec<SourceId> {
        let mut out: Vec<SourceId> = Vec::new();
        for source in &self.let_go {
            if !out.contains(source) && !self.holds_source(*source) {
                out.push(*source);
            }
        }
        out
    }

    /// **The sources this history has let go of**: held by an entry that is
    /// gone -- trimmed by a budget, dropped by a new edit after an undo, merged
    /// away, cleared -- and held by no entry left. Drains: each is reported
    /// once.
    ///
    /// Not yet free to go, only no longer the history's: the document and a
    /// clipboard may still name one, and those are the caller's roots, so the
    /// caller frees what none of them reaches either.
    pub fn released_sources(&mut self) -> Vec<SourceId> {
        let out = self.pending_sources();
        self.let_go.clear();
        out
    }

    /// **Trims the pile until what only it holds fits in `bytes`**, and says how
    /// many entries went.
    ///
    /// The entry count is one budget and this is the other: a hundred cuts
    /// cost nothing and a hundred takes drawn over a long file cost their
    /// samples. `size_of` answers a source's size and `rooted` whether
    /// something besides the history reaches it -- the document, a clipboard --
    /// since a take the document reads costs the history nothing to keep
    /// naming. The oldest entry goes first; with nothing left to undo, the
    /// farthest redo does, so what is dropped is always what is furthest from
    /// where the person stands.
    pub fn trim_to_bytes(
        &mut self,
        bytes: u64,
        size_of: &dyn Fn(SourceId) -> u64,
        rooted: &dyn Fn(SourceId) -> bool,
    ) -> usize {
        let only_mine = |history: &Self| -> u64 {
            history
                .held_sources()
                .into_iter()
                .filter(|source| !rooted(*source))
                .map(size_of)
                .sum()
        };
        self.trim_to_bytes_with(bytes, &only_mine)
    }

    /// Trim whole entries using an endpoint-aware byte accounting policy.
    /// The policy may distinguish equal local ids on different endpoints and
    /// exclude sources retained by consumers outside this history.
    pub fn trim_to_bytes_with(&mut self, bytes: u64, held_bytes: &dyn Fn(&Self) -> u64) -> usize {
        let mut dropped = 0;
        while !self.entries.is_empty() && held_bytes(self) > bytes {
            if self.cursor > 0 {
                self.drop_oldest();
            } else {
                self.drop_farthest_redo();
            }
            dropped += 1;
        }
        dropped
    }

    /// Whether any entry names this structure.
    fn names(&self, structure: StructureId) -> bool {
        self.entries
            .iter()
            .any(|entry| entry.changes.iter().any(|c| c.structure == structure))
    }

    /// Stamps the pile where it stands: this is what is on disk.
    ///
    /// A save is an event of the whole editing context and the mark is the
    /// pile's, so one save stamps one mark, and a structure registered later
    /// starts behind it.
    pub fn mark_saved(&mut self) {
        self.saved = Some(self.cursor);
    }

    /// **The file of `structure` was written**: with the state the pile stands
    /// at when `current`, else with one it has left since, which no walk is
    /// known to reach. The pile's own mark says the same, of whatever was
    /// written last.
    pub fn mark_saved_of(&mut self, structure: StructureId, current: bool) {
        self.saved = current.then_some(self.cursor);
        self.marks.insert(structure, self.saved);
    }

    /// The state the file of `structure` holds, once it was written over this
    /// pile ([`mark_saved_of`](Self::mark_saved_of)); `None` before, and
    /// `Some(None)` where no walk reaches it.
    pub fn saved_of(&self, structure: StructureId) -> Option<Option<usize>> {
        self.marks.get(&structure).copied()
    }

    /// Whether some structure's own file was written over this pile.
    pub fn has_marks(&self) -> bool {
        !self.marks.is_empty()
    }

    /// Every mark moved by `to`.
    fn move_marks(&mut self, to: impl Fn(usize) -> Option<usize>) {
        for mark in self.marks.values_mut().chain([&mut self.saved]) {
            *mark = mark.and_then(&to);
        }
    }

    /// Whether the work differs from what was last saved.
    ///
    /// Crossing the mark **backwards** is allowed, and this is the
    /// announcement -- which has to be accurate: nothing on disk changed, and
    /// the file still holds those edits until the next save. Crossing forward
    /// again returns to clean.
    pub fn dirty(&self) -> bool {
        self.saved != Some(self.cursor)
    }

    /// Whether the saved state can still be reached by walking this history.
    ///
    /// `false` after the case the warning earns its place for: undo past the
    /// mark and then edit, and the redo is truncated -- so the saved state stops
    /// being reachable, and [`History::dirty`] will never go quiet again on its
    /// own.
    pub fn saved_reachable(&self) -> bool {
        self.saved.is_some()
    }

    /// Records a transaction, dropping anything waiting to be redone.
    ///
    /// `false` when a leg names a structure this history did not mint -- which
    /// is the rule "a structure belongs to exactly one history", enforced where
    /// it can be rather than asked for. Nothing is recorded in that case: an
    /// entry is one transaction, and half of one is worse than none.
    pub fn record(&mut self, mut entry: Entry) -> bool {
        if entry.is_empty() {
            return false;
        }
        if !entry.changes.iter().all(|c| self.holds(c.structure)) {
            return false;
        }
        self.forget_redo();
        for change in &mut entry.changes {
            lift(&mut change.forward, self.spill_above, self.spill.as_mut());
            if let Some(backward) = &mut change.backward {
                lift(backward, self.spill_above, self.spill.as_mut());
            }
        }
        // an entry the file was saved at is never written over: the work
        // would read as saved with an edit the file does not hold
        let here = Some(self.cursor);
        let saved = self.saved == here || self.marks.values().any(|mark| *mark == here);
        let ended = std::mem::take(&mut self.ended);
        if entry.coalesce && !saved && !ended && self.merge(&entry) {
            // one that came back to where it began is no entry: an undo of it
            // would move nothing
            if self.entries.last().is_some_and(Entry::changes_nothing)
                && let Some(entry) = self.entries.pop()
            {
                self.release(&entry);
                self.cursor = self.entries.len();
                self.ended = true;
            }
            return true;
        }
        self.entries.push(entry);
        self.cursor = self.entries.len();
        self.enforce_budget();
        true
    }

    /// Applies an edit to `state` and records it, in one call -- the only way an
    /// entry gets into a history by itself.
    ///
    /// That is what makes the rule mechanical rather than a habit: the inverse
    /// is read out of the structure *before* the edit lands, and nothing is
    /// recorded unless the structure actually changed. A refusal leaves no
    /// entry, for the same reason it does not move a version.
    ///
    /// An edit whose inverse the structure cannot describe is applied and
    /// **not** recorded -- a destructive write, whose overwritten data is not in
    /// the structure to be read. A caller doing those reads what it is about to
    /// overwrite, applies, and records the pair itself with [`History::record`].
    pub fn apply(
        &mut self,
        structure: StructureId,
        state: &mut dyn Editable,
        payload: &Opaque,
        label: impl Into<String>,
    ) -> Applied {
        if !self.holds(structure) {
            return Applied::refused(payload.clone(), "this history did not mint that structure");
        }
        let before = state.current(payload);
        let applied = state.apply(payload);
        if !applied.applied {
            return applied;
        }
        if let Some(before) = before {
            let mut entry = Entry::new(
                label,
                structure,
                Step::Edit(applied.effective.clone()),
                before,
            );
            if let Some(key) = state.coalesce_key(payload) {
                entry = entry.keyed(key);
            }
            self.record(entry);
        }
        applied
    }

    /// Applies several edits as **one** entry -- a gesture that touches more
    /// than one structure, undone in one step.
    ///
    /// Each leg is `(structure, state, payload)`, applied in the order given
    /// and inverted in reverse. It is atomic in both directions: if any leg
    /// refuses, or names a structure this history did not mint, or cannot state
    /// its own inverse, the legs already applied are put back and **nothing is
    /// recorded**. Half a transaction is worse than none -- it would undo one
    /// structure and leave the other where the gesture put it.
    ///
    /// This is not coalescing, which merges *successive* entries over one
    /// structure. It is a single entry with several legs, and the two are kept
    /// apart so a merge cannot silently join two structures.
    ///
    /// Returns what each leg did, in the order given -- the outcome the caller
    /// adopts -- with `applied` false on every one of them when the transaction
    /// was rolled back.
    pub fn transact(
        &mut self,
        label: impl Into<String>,
        legs: &mut [(StructureId, &mut dyn Editable, Opaque)],
    ) -> Vec<Applied> {
        if legs.is_empty() {
            return Vec::new();
        }
        if !legs.iter().all(|(structure, _, _)| self.holds(*structure)) {
            return refuse(legs, "this history did not mint one of those structures");
        }

        // Each leg's inverse, read before it lands. A leg that cannot state one
        // is not loggable, and an entry that could only be half inverted is the
        // failure this is atomic to avoid -- so it stops the whole thing.
        let mut done: Vec<(usize, Opaque)> = Vec::new();
        let mut applied: Vec<Applied> = Vec::new();
        let mut refused = None;
        for (i, (_, state, payload)) in legs.iter_mut().enumerate() {
            let Some(before) = state.current(payload) else {
                refused = Some("this edit cannot state its own inverse".to_string());
                break;
            };
            let outcome = state.apply(payload);
            if !outcome.applied {
                refused = Some(
                    outcome
                        .reason
                        .clone()
                        .unwrap_or_else(|| "a leg of the transaction was refused".to_string()),
                );
                applied.push(outcome);
                break;
            }
            done.push((i, before));
            applied.push(outcome);
        }

        if let Some(reason) = refused {
            for (i, before) in done.into_iter().rev() {
                legs[i].1.apply(&before);
            }
            return refuse(legs, &reason);
        }

        let label = label.into();
        let mut entry: Option<Entry> = None;
        for ((i, before), (structure, state, payload)) in done.into_iter().zip(legs.iter()) {
            let forward = Step::Edit(applied[i].effective.clone());
            entry = Some(match entry {
                None => Entry::new(&label, *structure, forward, before),
                Some(entry) => entry.and(*structure, forward, before),
            });
            if let Some(key) = state.coalesce_key(payload) {
                entry = entry.map(|entry| entry.keyed(key));
            }
        }
        if let Some(entry) = entry {
            self.record(entry);
        }
        applied
    }

    /// What puts `entry` back: each leg's inverse, last first.
    fn backward(&self, entry: &Entry) -> Vec<(StructureId, Opaque)> {
        let mut legs = Vec::with_capacity(entry.changes.len());
        for change in entry.changes.iter().rev() {
            // A backward half is always an edit -- `Entry`'s constructors
            // take a payload for it, so `Recompute` cannot get in here.
            let Some(backward) = &change.backward else {
                continue;
            };
            if let Step::Edit(payload) = restore(backward, self.spill.as_ref()) {
                legs.push((change.structure, payload));
            }
        }
        legs
    }

    /// What does `entry` again, after what is in `edits` and `remaining`.
    ///
    /// The leading run of ordinary edits is the caller's to apply; from the
    /// first step only its owner can run, the rest is handed over untouched.
    /// It stops at the first rather than skipping it, so a later edit is never
    /// applied over a state the operation before it was meant to produce.
    fn forward(
        &self,
        entry: &Entry,
        edits: &mut Vec<(StructureId, Opaque)>,
        remaining: &mut Vec<(StructureId, Step)>,
    ) {
        for change in &entry.changes {
            let step = restore(&change.forward, self.spill.as_ref());
            match (&step, remaining.is_empty()) {
                (Step::Edit(payload), true) => edits.push((change.structure, payload.clone())),
                _ => remaining.push((change.structure, step)),
            }
        }
    }

    /// What a walk to the state after `to` entries would hand back: every
    /// entry between, as one, or `None` from where the cursor already is.
    fn peek_to(&self, to: usize) -> Option<Walked> {
        let to = to.min(self.entries.len());
        let back = to < self.cursor;
        let between = &self.entries[to.min(self.cursor)..to.max(self.cursor)];
        let (skipped, walked): (Vec<&Entry>, Vec<&Entry>) = if back {
            between.iter().rev().partition(|entry| !entry.invertible())
        } else {
            between.iter().partition(|entry| !entry.invertible())
        };
        if between.is_empty() {
            return None;
        }
        let (mut edits, mut remaining) = (Vec::new(), Vec::new());
        for entry in &walked {
            if back {
                edits.extend(self.backward(entry));
            } else {
                self.forward(entry, &mut edits, &mut remaining);
            }
        }
        Some(Walked {
            label: walked.last().map(|e| e.label.clone()).unwrap_or_default(),
            legs: per_structure(edits),
            remaining: per_structure(remaining),
            skipped: skipped.into_iter().map(|e| e.label.clone()).collect(),
        })
    }

    /// What an undo *would* hand back, without moving the cursor: each leg's
    /// inverse, **in reverse order** -- a transaction unwinds the way it was
    /// laid down.
    ///
    /// The pair [`History::peek_undo`]/[`History::step_back`] exists for callers
    /// that have to know the answer before committing to it -- a binding whose
    /// protocol sizes a buffer and then fills it, where doing the work on the
    /// sizing call would undo twice and hand back the second answer. Inside
    /// Rust, [`History::undo`] is the two together and is what you want.
    pub fn peek_undo(&self) -> Option<Undone> {
        let mut at = self.cursor;
        let mut skipped = Vec::new();
        while at > 0 {
            let entry = &self.entries[at - 1];
            if !entry.invertible() {
                skipped.push(entry.label.clone());
                at -= 1;
                continue;
            }
            return Some(Undone {
                label: entry.label.clone(),
                legs: self.backward(entry),
                skipped,
                to: at - 1,
            });
        }
        if skipped.is_empty() {
            return None;
        }
        // Everything left behind the cursor announces itself and inverts
        // nothing. The walk still moves, because a history that refused to
        // budge would say the same thing by saying nothing.
        Some(Undone {
            label: String::new(),
            legs: Vec::new(),
            skipped,
            to: 0,
        })
    }

    /// What a redo *would* hand back, without moving the cursor. See
    /// [`History::peek_undo`].
    pub fn peek_redo(&self) -> Option<Redone> {
        let mut at = self.cursor;
        let mut skipped = Vec::new();
        while at < self.entries.len() {
            let entry = &self.entries[at];
            if !entry.invertible() {
                skipped.push(entry.label.clone());
                at += 1;
                continue;
            }
            let mut edits = Vec::new();
            let mut remaining = Vec::new();
            self.forward(entry, &mut edits, &mut remaining);
            return Some(Redone {
                label: entry.label.clone(),
                edits,
                remaining,
                skipped,
                to: at + 1,
            });
        }
        if skipped.is_empty() {
            return None;
        }
        Some(Redone {
            label: String::new(),
            edits: Vec::new(),
            remaining: Vec::new(),
            skipped,
            to: self.entries.len(),
        })
    }

    /// What a step in `direction` *would* hand back, routed per structure and
    /// without moving the cursor -- [`History::peek_undo`] and
    /// [`History::peek_redo`] said once, with the two lines every caller was
    /// writing already done.
    ///
    /// The pair with [`History::step`] is the same one `peek_undo` explains: a
    /// binding that sizes a buffer and then fills it must be able to ask twice
    /// and get one answer.
    #[must_use]
    pub fn peek_walk(&self, direction: Direction) -> Option<Walked> {
        match direction {
            Direction::Undo => self.peek_undo().map(|undone| Walked {
                label: undone.label,
                legs: per_structure(undone.legs),
                remaining: Vec::new(),
                skipped: undone.skipped,
            }),
            Direction::Redo => self.peek_redo().map(|redone| Walked {
                label: redone.label,
                legs: per_structure(redone.edits),
                remaining: per_structure(redone.remaining),
                skipped: redone.skipped,
            }),
            Direction::To(state) => self.peek_to(state),
        }
    }

    /// Moves the cursor one step in `direction`, if it can -- the commit half of
    /// [`History::peek_walk`].
    pub fn step(&mut self, direction: Direction) -> bool {
        match direction {
            Direction::Undo => self.step_back(),
            Direction::Redo => self.step_forward(),
            Direction::To(state) => {
                let to = state.min(self.entries.len());
                std::mem::replace(&mut self.cursor, to) != to
            }
        }
    }

    /// One step of the pile, routed and taken: [`History::peek_walk`] and
    /// [`History::step`] together, which is what a caller inside Rust wants.
    pub fn walk(&mut self, direction: Direction) -> Option<Walked> {
        let walked = self.peek_walk(direction)?;
        self.step(direction);
        Some(walked)
    }

    /// Moves the cursor back one entry, if it can. The commit half of
    /// [`History::peek_undo`].
    pub fn step_back(&mut self) -> bool {
        match self.peek_undo() {
            Some(undone) => {
                self.cursor = undone.to;
                true
            }
            None => false,
        }
    }

    /// Moves the cursor forward past the next entry, if it can. The commit half
    /// of [`History::peek_redo`].
    pub fn step_forward(&mut self) -> bool {
        match self.peek_redo() {
            Some(redone) => {
                self.cursor = redone.to;
                true
            }
            None => false,
        }
    }

    /// Undoes the last thing done, in any structure: the inverses of the entry
    /// before the cursor, each with the structure it belongs to, plus whatever
    /// the walk had to pass over. `None` when there is nothing to undo.
    ///
    /// The caller applies them, through whatever door the domain has.
    pub fn undo(&mut self) -> Option<Undone> {
        let out = self.peek_undo()?;
        self.cursor = out.to;
        Some(out)
    }

    /// Redoes what was last undone, or `None` when there is nothing.
    ///
    /// [`Redone::remaining`] holds [`Step`]s rather than payloads: a
    /// deterministic operation stores its parameters instead of its result, and
    /// re-running it is the owner's to do.
    pub fn redo(&mut self) -> Option<Redone> {
        let out = self.peek_redo()?;
        self.cursor = out.to;
        Some(out)
    }

    /// What an undo would be called, for a menu -- the entry the walk would
    /// actually land on, not the one next to the cursor, since a run of
    /// non-invertible entries is passed over.
    pub fn undo_label(&self) -> Option<String> {
        self.peek_undo().map(|undone| undone.label)
    }

    /// What a redo would be called. See [`History::undo_label`].
    pub fn redo_label(&self) -> Option<String> {
        self.peek_redo().map(|redone| redone.label)
    }

    /// Whether there is anything to undo.
    pub fn can_undo(&self) -> bool {
        self.cursor > 0
    }

    /// Whether there is anything to redo.
    pub fn can_redo(&self) -> bool {
        self.cursor < self.entries.len()
    }

    /// **The entries, oldest first**, the undone ones after the
    /// [`position`](Self::position): what a list of the history shows.
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// How many entries are done: the state a walk
    /// [to a state](Direction::To) names.
    pub fn position(&self) -> usize {
        self.cursor
    }

    /// The state the work was last saved at, or `None` where no walk reaches
    /// it any more.
    pub fn saved_at(&self) -> Option<usize> {
        self.saved
    }

    /// How many entries are held.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether the history is empty.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Forgets every entry, releasing what was spilled -- what closing an
    /// editing context leaves behind. The structures stay registered: it is the
    /// order that is gone, not the identities the caller still holds.
    pub fn clear(&mut self) {
        let entries = std::mem::take(&mut self.entries);
        for entry in entries {
            self.release(&entry);
        }
        self.cursor = 0;
        self.ended = false;
        // Nothing is left to walk, so the mark is where the cursor is: an empty
        // history is at the state it holds, whatever that is.
        self.saved = Some(0);
        self.marks.clear();
        // The forgotten stay forgotten, and clearing is exactly what makes them
        // releasable: nothing names them any more. Dropping them here would
        // lose the one report the caller frees on.
    }

    fn merge(&mut self, entry: &Entry) -> bool {
        let Some(last) = self.entries.last_mut() else {
            return false;
        };
        let at = match last.continued_by(entry) {
            Some(at) if at == 0 || entry.gesture => at,
            _ if entry.gesture && last.takes(entry) => {
                last.changes.extend(entry.changes.iter().cloned());
                last.label = entry.label.clone();
                return true;
            }
            _ => return false,
        };
        // The merged entry keeps the **oldest** inverse and the **newest**
        // forward, which is what makes one undo of a hundred small adjustments
        // land where the run started rather than one step back into it.
        let mut released = Vec::new();
        for (old, new) in last.changes[at..].iter_mut().zip(&entry.changes) {
            if let Some(id) = std::mem::replace(&mut old.forward.blob, new.forward.blob) {
                released.push(id);
            }
            old.forward.step = new.forward.step.clone();
            old.forward.said = new.forward.said;
            let held = std::mem::replace(&mut old.forward.holds, new.forward.holds.clone());
            self.let_go.extend(held);
            if let Some(half) = &new.backward {
                self.let_go.extend(half.holds.iter().copied());
                if let Some(id) = half.blob {
                    released.push(id);
                }
            }
        }
        last.label = entry.label.clone();
        for id in released {
            self.spill.release(id);
        }
        true
    }

    fn forget_redo(&mut self) {
        if self.cursor >= self.entries.len() {
            return;
        }
        // The saved state was in what is about to go: it stops being reachable
        // by walking, which is the third case the save mark exists to say out
        // loud -- undo past the mark, then edit, and the file's state is no
        // longer anywhere in this history.
        let cursor = self.cursor;
        self.move_marks(|at| (at <= cursor).then_some(at));
        let dropped: Vec<Entry> = self.entries.drain(self.cursor..).collect();
        for entry in dropped {
            self.release(&entry);
        }
    }

    fn enforce_budget(&mut self) {
        while self.entries.len() > self.budget {
            self.drop_oldest();
        }
    }

    fn drop_oldest(&mut self) {
        let oldest = self.entries.remove(0);
        self.release(&oldest);
        self.cursor = self.cursor.saturating_sub(1);
        // The mark falls off with the entry it stood behind: past that point
        // the history can no longer walk back to what was saved.
        self.move_marks(|at| at.checked_sub(1));
    }

    fn drop_farthest_redo(&mut self) {
        let Some(last) = self.entries.pop() else {
            return;
        };
        self.release(&last);
        let len = self.entries.len();
        self.move_marks(|at| (at <= len).then_some(at));
    }

    fn release(&mut self, entry: &Entry) {
        for change in &entry.changes {
            self.let_go.extend(change.forward.holds.iter().copied());
            if let Some(half) = &change.backward {
                self.let_go.extend(half.holds.iter().copied());
            }
            for blob in [
                change.forward.blob,
                change.backward.as_ref().and_then(|half| half.blob),
            ]
            .into_iter()
            .flatten()
            {
                self.spill.release(blob);
            }
        }
    }
}

/// Every leg of a refused transaction, stating what still holds. The whole of
/// what a caller adopts when nothing happened.
fn refuse(legs: &[(StructureId, &mut dyn Editable, Opaque)], reason: &str) -> Vec<Applied> {
    legs.iter()
        .map(|(_, _, payload)| Applied::refused(payload.clone(), reason))
        .collect()
}

/// Moves a payload out of a half and into the store, when it is big enough to
/// be worth it.
fn lift(half: &mut Half, threshold: usize, spill: &mut dyn Spill) {
    let (Step::Edit(payload) | Step::Recompute(payload)) = &mut half.step;
    let Ok(bytes) = serde_json::to_vec(payload) else {
        return;
    };
    half.said = {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let mut hasher = DefaultHasher::new();
        bytes.hash(&mut hasher);
        hasher.finish()
    };
    if bytes.len() < threshold {
        return;
    }
    half.blob = Some(spill.put(&bytes));
    *payload = Opaque::none();
}

/// Puts a spilled payload back, giving the caller a step it can act on.
fn restore(half: &Half, spill: &dyn Spill) -> Step {
    let mut step = half.step.clone();
    let Some(id) = half.blob else {
        return step;
    };
    let (Step::Edit(payload) | Step::Recompute(payload)) = &mut step;
    if let Some(bytes) = spill.get(id)
        && let Ok(restored) = serde_json::from_slice::<Opaque>(&bytes)
    {
        *payload = restored;
    }
    step
}

#[cfg(test)]
mod tests;
