//! **What the `midi_out` nodes send**, on its way to whoever holds the ports.
//!
//! A server has no output port of its own: an application that holds one
//! ([`crate::osc::server::OscServer`] in its process) offers them
//! ([`crate::osc::translate::CmdTranslator::offer_midi_outputs`]), makes a node
//! of the def [`out_def`](clausters_core::wire::midi::out_def) names for each it plays, and takes the messages here
//! ([`Outs::take`]), each with the sample it falls on.
//!
//! A node that is freed can end nothing itself, so what it left sounding is
//! kept here and ended when its end is told.

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

/// One message for a port, and the engine's sample it is heard at.
#[derive(Debug, Clone, PartialEq)]
pub struct Sent {
    pub port: Arc<str>,
    pub sample: u64,
    pub bytes: Vec<u8>,
}

/// A node's port and the keys it left sounding, by channel.
type Node = (Arc<str>, BTreeSet<(u8, u8)>);

#[derive(Debug, Default)]
pub struct Outs {
    nodes: HashMap<i32, Node>,
    ended: Vec<Node>,
    sent: Vec<Sent>,
}

impl Outs {
    /// Node `id` sends to `port` from here on.
    pub fn made(&mut self, id: i32, port: &str) {
        self.ended(id);
        self.nodes.insert(id, (Arc::from(port), BTreeSet::new()));
    }

    /// Node `id` sent `bytes`, as a reply packs them, at `sample`.
    pub fn took(&mut self, id: i32, packed: i32, sample: u64) {
        let [status, d1, d2, _] = packed.to_le_bytes();
        let Some((port, on)) = self.nodes.get_mut(&id) else {
            return;
        };
        match status >> 4 {
            9 => drop(on.insert((status & 15, d1))),
            8 => drop(on.remove(&(status & 15, d1))),
            _ => {}
        }
        let len = clausters_core::wire::midi::data_len(status).unwrap_or(0);
        self.sent.push(Sent {
            port: Arc::clone(port),
            sample,
            bytes: [status, d1, d2][..=len].to_vec(),
        });
    }

    /// Node `id` is no more: what it left sounding ends at the next
    /// [`Self::settle`], after what it said before its end.
    pub fn ended(&mut self, id: i32) {
        self.ended.extend(self.nodes.remove(&id));
    }

    /// Every node is no more, with the engine that ran them.
    pub fn all_ended(&mut self) {
        self.ended.extend(self.nodes.drain().map(|(_, node)| node));
    }

    /// Ends what the nodes that ended left sounding, at `sample`.
    pub fn settle(&mut self, sample: u64) {
        for (port, on) in self.ended.drain(..) {
            for (channel, key) in on {
                self.sent.push(Sent {
                    port: Arc::clone(&port),
                    sample,
                    bytes: vec![0x80 | channel, key, 64],
                });
            }
        }
    }

    /// What was sent since this was last asked.
    pub fn take(&mut self) -> Vec<Sent> {
        std::mem::take(&mut self.sent)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_node_that_ends_lets_go_what_it_left_sounding() {
        let mut outs = Outs::default();
        let on = i32::from_le_bytes([0x91, 60, 100, 0]);
        outs.took(7, on, 1);
        assert!(outs.take().is_empty(), "of no port, it goes nowhere");
        outs.made(7, "Synth");
        outs.took(7, on, 10);
        outs.took(7, i32::from_le_bytes([0xC1, 3, 0, 0]), 11);
        outs.ended(7);
        outs.settle(20);
        let sent: Vec<_> = (outs.take().into_iter())
            .map(|one| (one.port.to_string(), one.sample, one.bytes))
            .collect();
        let port = || "Synth".to_string();
        assert_eq!(
            sent,
            [
                (port(), 10, vec![0x91, 60, 100]),
                (port(), 11, vec![0xC1, 3]),
                (port(), 20, vec![0x81, 60, 64])
            ]
        );
    }
}
