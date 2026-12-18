//! **The server leg under the one front**: what a front sends the audio
//! server, and what it gives the replies read once for both
//! ([`crate::host::replies`]), written once over where each platform keeps
//! a window's slots.
//!
//! The replies ask a front a dozen questions ([`replies::Front`]): the
//! host, the fetch machine, whether a window is open and how it is drawn
//! again, a window's slots and what its last frame owed, the widgets a hand
//! holds. Each shell answered them in an impl of its own, the two alike but
//! for where a slot lives; the one front already says where
//! ([`Front::slots`]), so they are answered here, for every front at once,
//! and a shell says only what is its platform's: where its fetch machine
//! is, how a resource lands in a slot (on a page, possibly before the
//! window's device is up) and a slot to let go of.
//!
//! What stays each platform's is the carrier and what only it reads back:
//! a desktop maps the server's segment and drains an embedded server, a
//! page streams the buses and the taps over its socket.

use clausters_core::wire::osc::OscMessage;

use super::{Front, SlotsMut};
use crate::host::Host;
use crate::host::fetch::BufferFetches;
use crate::host::frame::Owed;
use crate::host::replies;
use crate::host::widget::element::{Loaded, SlotKey};

/// **A front with a server leg**: what its platform keeps for the replies.
pub(crate) trait ServerLeg: Front {
    /// Why a message for the server is dropped when none is attached.
    const NO_SERVER: &'static str;

    /// The fetch machine the downloads walk through.
    fn fetches(&mut self) -> &mut BufferFetches;

    /// Puts `data` into the GPU slot `at` of window `def` claimed,
    /// answering the extent it loaded ([`crate::host::frame::place_in_slot`]),
    /// or `None` where it lands later.
    fn place_slot(&mut self, def: i32, at: (i32, SlotKey), data: Loaded) -> Option<usize>;

    /// Window `def`'s heavy views' slots, mutably.
    fn slots_mut(&mut self, def: i32) -> Option<SlotsMut<'_>>;

    /// **Sends one message to the server that holds the samples**
    /// (`/buffer_query`, `/buffer_getRange`), saying so instead of failing
    /// when no server is attached. A list's questions are the host's to
    /// answer, with or without a server.
    fn send_to_server(&self, msg: OscMessage) {
        let host = self.host();
        if crate::host::disk::list_key_of(&msg).is_some() {
            return host.ask_disk(msg);
        }
        let Some(server) = host.server() else {
            return self.warn(Self::NO_SERVER);
        };
        let addr = msg.addr.clone();
        if let Err(e) = server.send(msg) {
            self.warn(&format!("failed to send {addr} to the audio server: {e}"));
        }
    }
}

/// **The replies' questions, answered once for every front.**
impl<T: ServerLeg> replies::Front for T {
    fn host(&self) -> &Host {
        Front::host(self)
    }

    fn host_mut(&mut self) -> &mut Host {
        Front::host_mut(self)
    }

    fn fetches(&mut self) -> &mut BufferFetches {
        ServerLeg::fetches(self)
    }

    fn to_server(&self, msg: OscMessage) {
        self.send_to_server(msg);
    }

    fn redraw_window(&self, def_id: i32) {
        self.redraw(def_id);
    }

    fn redraw_window_live(&self, def_id: i32) {
        self.redraw_live(def_id);
    }

    fn window_open(&self, def_id: i32) -> bool {
        Front::window_open(self, def_id)
    }

    fn place_slot(&mut self, def_id: i32, at: (i32, SlotKey), data: Loaded) -> Option<usize> {
        ServerLeg::place_slot(self, def_id, at, data)
    }

    fn release_slot(&mut self, def_id: i32, widget_id: i32, key: SlotKey) {
        if let Some(slot) = self
            .slots_mut(def_id)
            .and_then(|(waveforms, _)| waveforms.get_mut(&(widget_id, key)))
        {
            slot.view.release_data();
        }
    }

    fn stale_columns(&self, def_id: i32, at: (i32, SlotKey), frames: usize) -> bool {
        self.slots(def_id)
            .and_then(|(_, spectrograms)| spectrograms.get(&at))
            .is_some_and(|slot| slot.keeps_columns(frames))
    }

    fn column_progress(&self, def_id: i32, at: (i32, SlotKey), fraction: f32) -> bool {
        self.slots(def_id)
            .and_then(|(_, spectrograms)| spectrograms.get(&at))
            .is_some_and(|slot| {
                slot.progress.set(Some(fraction));
                slot.empty()
            })
    }

    fn picture_frames(&self, def_id: i32, widget_id: i32) -> Option<usize> {
        let (waveforms, _) = self.slots(def_id)?;
        waveforms
            .get(&(widget_id, SlotKey::SELF))
            .map(|slot| slot.view.total_samples())
    }

    fn take_owed(&self, def_id: i32) -> Vec<(i32, SlotKey, Owed)> {
        let Some((waveforms, spectrograms)) = self.slots(def_id) else {
            return Vec::new();
        };
        waveforms
            .iter()
            .filter_map(|((widget_id, key), slot)| slot.owed.take().map(|o| (*widget_id, *key, o)))
            .chain(spectrograms.iter().filter_map(|((widget_id, key), slot)| {
                slot.owed.take().map(|o| (*widget_id, *key, o))
            }))
            .collect()
    }

    fn held(&self) -> Vec<i32> {
        self.hand_defs()
            .into_iter()
            .filter_map(|def| self.hand(def)?.gestures.holding())
            .collect()
    }
}
