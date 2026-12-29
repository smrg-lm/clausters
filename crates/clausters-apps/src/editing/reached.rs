//! **What a step of the history leaves to say and to sound**: a step puts back
//! edits, so it reaches what they reach
//! (`clausters_document::multitrack::reach::Reach`), whichever window asked for
//! it.
//!
//! A step whose legs are all edits of a multitrack or of a sequence is told and
//! heard as those edits are: the window over it hears the props that moved, a
//! window over another structure the version alone, and its playback what the
//! edits reach. A leg over anything else -- a take, a client's own structure --
//! does not say what it reaches of the windows beside it, so a step with one is
//! drawn and made whole.

use std::sync::Arc;

use clausters_core::wire::ids::IdSpaces;
use clausters_document::multitrack::reach::Reach;
use clausters_editing::conversation::Answer;
use serde_json::json;

use super::multitrack_runs::{Tracks, effect};
use super::{Caller, Corrected, Editing, Member, MemberId, Ran, Stepped};
use crate::notes::Shared;

/// What an edit of a sequence reaches of a multitrack with boxes of it: what
/// they play.
const NOTES: Reach = Reach {
    notes: true,
    ..Reach::NONE
};

/// What a step reached, by the windows it went through.
#[derive(Clone, Debug, Default)]
pub(crate) struct Reached {
    /// What it reached of each multitrack it went through.
    pub(super) multitracks: Vec<(MemberId, Reach)>,
    /// The sequences it went through: what shows one and what plays one are
    /// told it moved.
    pub(super) sequences: Vec<Shared>,
    /// **Whether it went through anything else**, whose reach is not known.
    pub(super) others: bool,
}

impl PartialEq for Reached {
    fn eq(&self, other: &Self) -> bool {
        let same = |(a, b): (&Shared, &Shared)| Arc::ptr_eq(a, b);
        self.multitracks == other.multitracks
            && self.others == other.others
            && self.sequences.len() == other.sequences.len()
            && self.sequences.iter().zip(&other.sequences).all(same)
    }
}

impl Reached {
    /// What it reached of member `member`'s window.
    pub(super) fn of(&self, member: MemberId) -> Reach {
        if self.others {
            return Reach::ALL;
        }
        self.multitracks
            .iter()
            .filter(|(at, _)| *at == member)
            .fold(Reach::NONE, |all, (_, reach)| all.with(*reach))
    }

    /// Whether every window of the context is drawn again for it.
    pub(super) fn whole(&self) -> bool {
        self.others || self.multitracks.iter().any(|(_, reach)| reach.picture)
    }
}

/// **What the windows are told of a step**, as effects of the window that
/// asked for it: every correction but that of `redrawn`, the member whose
/// window is drawn again after it.
fn say(corrections: &[Corrected], redrawn: Option<MemberId>, ran: &mut Ran) {
    for Corrected { member, answer } in corrections {
        if Some(*member) != redrawn {
            ran.effects.push(effect("echo", json!({"answer": answer})));
        }
    }
}

/// Why a step was not taken, said.
fn refused(stepped: &Stepped, ran: &mut Ran) {
    if let (false, Some(why)) = (stepped.stepped, &stepped.reason) {
        ran.effects.push(effect("say", json!({ "reason": why })));
    }
}

impl Editing {
    /// **What `reached` made heard**: each multitrack the step went through,
    /// as its edits are, what plays a sequence it went through, and every roll
    /// where it may have gone through another.
    pub(super) fn hear_step(&mut self, reached: &Reached, ids: &mut IdSpaces) {
        for (member, _) in &reached.multitracks {
            let Some(mut tracks) = self.tracks.remove(member) else {
                continue;
            };
            self.sound(*member, &mut tracks, reached.of(*member), ids);
            self.tracks.insert(*member, tracks);
        }
        for shared in &reached.sequences {
            self.hear_sequence(shared, ids);
        }
        if reached.others {
            self.sound_rolls(None, ids);
        }
    }

    /// **The sequence `shared` as it now is, heard by what plays it**: the
    /// rolls and pages over it and the boxes of it, on what each multitrack
    /// already made. One whose turn is running is out of the context, and
    /// hears itself.
    pub(super) fn hear_sequence(&mut self, shared: &Shared, ids: &mut IdSpaces) {
        self.sound_rolls(Some(shared), ids);
        let playing: Vec<MemberId> = self
            .tracks
            .keys()
            .copied()
            .filter(|member| self.plays(*member, shared))
            .collect();
        for member in playing {
            if let Some(mut tracks) = self.tracks.remove(&member) {
                self.sound(member, &mut tracks, NOTES, ids);
                self.tracks.insert(member, tracks);
            }
        }
    }

    /// Whether member `member` is a multitrack with a source that is the
    /// sequence `shared`.
    fn plays(&self, member: MemberId, shared: &Shared) -> bool {
        matches!(self.member(member), Some(Member::Multitrack(editor)) if editor.has_sequence(shared))
    }

    /// **A step asked for in a multitrack's window, carried out, heard and
    /// told**, taken at `before`: its own playback first, which is out of the
    /// context while its turn runs, then the rest; and its window drawn again
    /// where the step reached its whole picture, after the sound, whose buses
    /// and meters it shows.
    #[allow(clippy::too_many_arguments)] // a turn's own, as every run is handed
    pub(super) fn multitrack_walked(
        &mut self,
        member: MemberId,
        tracks: &mut Tracks,
        mut stepped: Stepped,
        before: i64,
        caller: &mut dyn Caller,
        ids: &mut IdSpaces,
        ran: &mut Ran,
    ) {
        refused(&stepped, ran);
        let corrections = std::mem::take(&mut stepped.corrections);
        let mut reached = std::mem::take(&mut stepped.reached);
        // **an operation's step is taken as it lands**, and says nothing here
        // of what it reached
        reached.others |= stepped.operation.is_some();
        for freed in self.carry_step(stepped, caller, ids, ran) {
            caller.delete(&freed.files);
        }
        let mut reach = reached.of(member);
        if reached
            .sequences
            .iter()
            .any(|shared| self.plays(member, shared))
        {
            reach = reach.with(NOTES);
        }
        let stepped = self.version != before;
        let curves_moved = stepped && self.sound(member, tracks, reach, ids);
        if stepped {
            self.hear_step(&reached, ids);
        }
        let redrawn = stepped && (reach.picture || curves_moved);
        say(&corrections, redrawn.then_some(member), ran);
        if redrawn {
            if let Some(Member::Multitrack(editor)) = self.member(member) {
                editor.untold();
            }
            ran.effects.push(effect("resync", json!({})));
            ran.effects.push(self.told_version());
        }
    }

    /// **A step asked for in a roll's window, or in a page's over a
    /// sequence, heard and told**, all but its own lane, which is out of the
    /// context while its turn runs. Whether its notes may have moved.
    pub(super) fn roll_stepped(
        &mut self,
        member: MemberId,
        stepped: &Stepped,
        ids: &mut IdSpaces,
        ran: &mut Ran,
    ) -> bool {
        refused(stepped, ran);
        // what it reached of other structures is not known, and may be this
        // window's
        let redrawn = stepped.stepped && stepped.reached.others;
        say(&stepped.corrections, redrawn.then_some(member), ran);
        if stepped.stepped {
            self.hear_step(&stepped.reached, ids);
        }
        if redrawn {
            ran.effects.push(effect("resync", json!({})));
        }
        stepped.stepped && (redrawn || !stepped.reached.sequences.is_empty())
    }

    /// The version, as a window that already draws what it names is told.
    pub(super) fn at_version(&self) -> Answer {
        Answer::Ack {
            seq: 0,
            doc_version: self.version,
            reason: None,
        }
    }
}
