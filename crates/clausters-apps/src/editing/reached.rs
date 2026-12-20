//! **What a step of the history leaves to say and to sound**: a step puts back
//! edits, so it reaches what they reach
//! (`clausters_document::multitrack::reach::Reach`), whichever window asked for
//! it.
//!
//! A step whose legs are all edits of a multitrack is told and heard as those
//! edits are: the window over it hears the props that moved, a window over
//! another structure the version alone, and its playback what the edits reach.
//! A leg over anything else -- a sequence, a take, a client's own structure --
//! does not say what it reaches of the windows beside it, so a step with one is
//! drawn and made whole.

use clausters_core::wire::ids::IdSpaces;
use clausters_document::multitrack::reach::Reach;
use clausters_editing::conversation::Answer;
use serde_json::json;

use super::multitrack_runs::{Tracks, effect};
use super::{Caller, Corrected, Editing, MemberId, Ran, Stepped};

/// What a step reached, by the windows it went through.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Reached {
    /// What it reached of each multitrack it went through.
    pub(super) multitracks: Vec<(MemberId, Reach)>,
    /// **Whether it went through anything else**, whose reach is not known.
    pub(super) others: bool,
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

impl Editing {
    /// **What `reached` made heard**: each multitrack the step went through,
    /// as its edits are, and every roll where it may have gone through a
    /// sequence.
    pub(super) fn hear_step(&mut self, reached: &Reached, ids: &mut IdSpaces) {
        for (member, _) in &reached.multitracks {
            let Some(mut tracks) = self.tracks.remove(member) else {
                continue;
            };
            self.sound(*member, &mut tracks, reached.of(*member), ids);
            self.tracks.insert(*member, tracks);
        }
        if reached.others {
            self.sound_rolls(ids);
        }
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
        let corrections = std::mem::take(&mut stepped.corrections);
        let mut reached = std::mem::take(&mut stepped.reached);
        // **an operation's step is taken as it lands**, and says nothing here
        // of what it reached
        reached.others |= stepped.operation.is_some();
        for freed in self.carry_step(stepped, caller, ids, ran) {
            caller.delete(&freed.files);
        }
        let reach = reached.of(member);
        let stepped = self.version != before;
        let curves_moved = stepped && self.sound(member, tracks, reach, ids);
        if stepped {
            self.hear_step(&reached, ids);
        }
        let redrawn = stepped && (reach.picture || curves_moved);
        say(&corrections, redrawn.then_some(member), ran);
        if redrawn {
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
        let moved = stepped.stepped && stepped.reached.others;
        say(&stepped.corrections, moved.then_some(member), ran);
        if stepped.stepped {
            self.hear_step(&stepped.reached, ids);
        }
        if moved {
            ran.effects.push(effect("resync", json!({})));
            // the multitracks play the sequence again
            ran.effects.push(effect("notes", json!({})));
        }
        moved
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
