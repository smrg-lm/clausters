//! **Another engine under a server that goes on.**
//!
//! What an application does when its engine is to run on another device or at
//! another rate: the server keeps everything that is its own -- its clients,
//! their subscriptions and the ring they speak on, the defs, the buffers, the
//! MIDI bindings, what each transport was told -- and only the engine beneath
//! it is another. What was in the old one is gone and is said to be: every
//! node ends, and no transport rolls.

use super::*;

impl OscServer {
    /// **What the engine did last is taken in**: called once the engine is
    /// not processed any more and before another is made, so the clock the
    /// next one goes on from ([`EngineHandle::after`]) is where this one
    /// stopped and no node it freed is told of twice.
    pub fn engine_stopped(&mut self) {
        self.collect_garbage();
    }

    /// **Runs on the engine behind `handle` from here on**, the one before
    /// having stopped ([`Self::engine_stopped`]).
    ///
    /// Every node is told as ended and its id is free again; what was
    /// scheduled goes with it. The new engine is given the buffers, the audio
    /// buses being recorded for somebody who watches them, and each
    /// transport's loop or chain, its end mark, its fade and where it stood,
    /// stopped. **Everything counted in samples is counted at the new rate**,
    /// so it is where it was in time. `info` is the new engine's.
    ///
    /// # Errors
    /// When the new engine's command queue has no room for it, which a queue
    /// nobody has written to does.
    pub fn change_engine(&mut self, info: ServerInfo, handle: EngineHandle) -> Result<(), String> {
        let ratio = f64::from(handle.sample_rate) / f64::from(self.handle.sample_rate);
        let stood: Vec<u64> = (0..self.transports.len())
            .map(|k| self.transport_position(k))
            .collect();
        for (lane, _) in self.lanes.all() {
            // what it had queued was the old engine's
            let _ = self.lanes.clear(lane, true, &mut self.translator);
        }
        let bindings = self.translator.midi.persist();
        let ended = self.translator.renew(&handle);
        self.handle = handle;
        self.info = info;
        for (id, is_group, name) in ended {
            self.notify(
                "/node_end",
                vec![
                    OscType::Int(id),
                    OscType::Int(-1),
                    OscType::Int(-1),
                    OscType::Int(-1),
                    OscType::Int(is_group as i32),
                    OscType::String(name),
                ],
            );
        }
        self.tell_engine(ratio, &stood)?;
        self.bind_again(bindings);
        for k in 0..self.transports.len() {
            self.broadcast_transport(k);
        }
        self.tell_info();
        Ok(())
    }

    /// **The MIDI bindings again**, each making the node its notes play. One
    /// whose node was in a group is given up, since the group is gone.
    fn bind_again(&mut self, bindings: Vec<crate::midi::PersistedBinding>) {
        for bound in bindings {
            let channel = bound.channel;
            if bound.binding.route.is_none() && !self.has_node(bound.binding.target) {
                warn!("the MIDI binding of channel {channel} went with the group it played in");
                continue;
            }
            let mut cmds = Vec::new();
            let made = self.translator.restore_binding(bound, &mut cmds);
            if let Err(why) = made.and_then(|()| self.send_all(cmds)) {
                warn!("the MIDI binding of channel {channel} was not made again: {why}");
            }
        }
    }

    /// Tells every `/server_notify` client what the server is now, as a
    /// `/server_query` of its own would answer it: the rate its clock counts
    /// at, and the outputs and inputs its buses start after.
    fn tell_info(&mut self) {
        let clients: Vec<ClientId> = self.clients.iter().map(|(client, _)| *client).collect();
        for client in clients {
            self.send_server_query(client);
        }
    }

    /// Gives a new engine what the server holds for it.
    fn tell_engine(&mut self, ratio: f64, stood: &[u64]) -> Result<(), String> {
        let at = |samples: u64| (samples as f64 * ratio).round() as u64;
        let signed = |samples: i64| (samples as f64 * ratio).round() as i64;
        let buffers = self.translator.buffers.iter().enumerate();
        let mut cmds: Vec<Cmd> = buffers
            .filter_map(|(index, buffer)| {
                Some(Cmd::SetBuffer {
                    index,
                    buffer: Some(Arc::clone(buffer.as_ref()?)),
                })
            })
            .collect();
        let taps = self.tap_rings.iter().enumerate();
        cmds.extend(
            taps.filter(|(_, bus)| **bus >= 0)
                .map(|(tap, &bus)| Cmd::SetTap { tap, bus }),
        );
        for (k, t) in self.transports.iter_mut().enumerate() {
            t.playing = false;
            t.group = None;
            t.follow = None;
            t.pending_locate = None;
            t.origin_sample = signed(t.origin_sample);
            t.loop_span = t.loop_span.map(|(a, b)| (signed(a), signed(b)));
            t.end_mark = t
                .end_mark
                .map(|(end, back)| (signed(end), back.map(signed)));
            t.fade = signed(t.fade);
            if let Some((start, end)) = t.loop_span {
                cmds.push(Cmd::TransportLoop {
                    transport: k,
                    span: Some(start as u64..end as u64),
                });
            }
            if let Some((end, back)) = t.end_mark {
                cmds.push(Cmd::TransportEnd {
                    transport: k,
                    mark: Some(EndMark {
                        end: end as u64,
                        back: back.map(|back| back as u64),
                    }),
                });
            }
            if t.fade > 0 {
                cmds.push(Cmd::TransportFade {
                    transport: k,
                    samples: t.fade as u64,
                });
            }
        }
        for (&k, chain) in self.chains.iter_mut() {
            *chain = chain.at_rate(ratio);
            cmds.push(Cmd::TransportChain {
                transport: k,
                chain: chain.clone(),
            });
        }
        let from = self.handle.reading();
        for (k, &stood) in stood.iter().enumerate().filter(|(_, stood)| **stood > 0) {
            let position = at(stood);
            cmds.push(Cmd::TransportLocate {
                transport: k,
                position,
            });
            let from = from.transport_reading(k).unwrap_or_default();
            self.transports[k].pending_locate = Some(Locate::new(position, from));
        }
        self.handle
            .send_batch(cmds)
            .map_err(|_| "the new engine's command queue is full".to_string())
    }
}
