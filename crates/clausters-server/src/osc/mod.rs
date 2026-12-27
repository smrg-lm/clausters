//! OSC layer: UDP/TCP server, parsing with rosc and translation into engine
//! commands.

pub(crate) mod args;
pub mod graph;
pub mod graphdef;
pub mod server;
pub mod translate;
pub mod wake;

use std::net::SocketAddr;

use rosc::OscPacket;

/// Where a request came from and where its replies go: the OSC
/// *encoding* is transport-independent, so client identity is too. `Udp` is
/// a remote socket; `Tcp(id)` is a connected TCP client (the per-connection id
/// from `clausters_net::tcp`); `Ring(peer)` is one of the shared-memory / in-process ring
/// clients of `server::ipc`, by the tag its frames carry.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum ClientId {
    Udp(SocketAddr),
    Tcp(u64),
    /// A connected WebSocket client (the per-connection id from `clausters_net::ws`).
    Ws(u64),
    /// A client on the shared-memory / in-process ring, by the peer tag its
    /// frames carry (`server::ipc`). One segment serves several -- a script and
    /// a GUI host in one page -- so this is what keeps their `/bus_stream`
    /// subscriptions and their replies apart; an embedder that never asks for a
    /// tag is `ipc::DEFAULT_PEER`.
    Ring(u32),
    /// A client in the server's own process with no carrier at all: a
    /// program that holds the server ([`server::OscServer::embedded`]) and
    /// hands it packets by call ([`server::OscServer::serve_local`]), its
    /// replies given to the sink it set for its tag
    /// ([`server::OscServer::set_local_sink`]). The GUI host that holds the
    /// applications' engine is one, beside a script on the engine's ring.
    Local(u32),
}

impl std::fmt::Display for ClientId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ClientId::Udp(addr) => write!(f, "{addr}"),
            ClientId::Tcp(id) => write!(f, "tcp client {id}"),
            ClientId::Ws(id) => write!(f, "ws client {id}"),
            ClientId::Ring(peer) => write!(f, "ring client {peer}"),
            ClientId::Local(tag) => write!(f, "local client {tag}"),
        }
    }
}

/// The stream-transport frame ceiling's default, shared with the GUI host
/// through the core so both ends of the wire agree (see the constant's own
/// docs for the rationale).
pub use clausters_core::wire::osc::DEFAULT_MAX_FRAME;

/// The least the frame ceiling can be: what the server receives a datagram
/// into, so that no transport carries less than UDP.
pub const LEAST_MAX_FRAME: usize = 65536;

/// The `/bus_stream` bus ceiling's default, shared with the GUI host through
/// the core for the same reason (see the constant's own docs).
pub use clausters_core::wire::osc::DEFAULT_MAX_STREAM_BUSES;

/// The stream carriers' client ceiling: its default, sized in the transport
/// crate, and the slots the TCP and WebSocket acceptors share so
/// `--max-clients` bounds both fronts together.
pub use clausters_net::{ClientSlots, DEFAULT_MAX_CLIENTS};

/// Decodes one OSC packet -- the single decode entry point every transport
/// funnels through (UDP datagrams and IPC ring contents alike), so decoding and
/// any future hardening live in one place. Delegates to
/// [`clausters_core::wire::osc::decode_packet`], the door shared with every client
/// (the GUI host included), so there is one decoder across the whole system.
pub fn decode_packet(bytes: &[u8]) -> Result<OscPacket, String> {
    clausters_core::wire::osc::decode_packet(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rosc::{OscBundle, OscMessage, OscTime, OscType, encoder};

    /// A blob whose length is a multiple of 4 round-trips -- at the top level
    /// and as an element inside a bundle.
    #[test]
    fn multiple_of_four_blob_round_trips() {
        let blob = || OscType::Blob(vec![1, 2, 3, 4]);
        let msg = OscPacket::Message(OscMessage {
            addr: "/b".into(),
            args: vec![blob()],
        });
        let bytes = encoder::encode(&msg).unwrap();
        let OscPacket::Message(m) = decode_packet(&bytes).unwrap() else {
            panic!("expected a message");
        };
        assert_eq!(m.args, vec![blob()]);

        let bundle = OscPacket::Bundle(OscBundle {
            timetag: OscTime {
                seconds: 0,
                fractional: 1,
            },
            content: vec![msg],
        });
        let bytes = encoder::encode(&bundle).unwrap();
        let OscPacket::Bundle(b) = decode_packet(&bytes).unwrap() else {
            panic!("expected a bundle");
        };
        assert_eq!(b.content.len(), 1, "the blob element must not be dropped");
    }
}
