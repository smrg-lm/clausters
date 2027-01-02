//! **Another engine under a server that goes on.**
//!
//! What an application does when its engine is to run on another device or at
//! another rate: the server keeps everything that is its own -- its clients,
//! their subscriptions and the ring they speak on, the defs, the buffers, the
//! MIDI bindings, what each transport was told -- and only the engine beneath
//! it is another. What was in the old one is gone and is said to be: every
//! node ends, and no transport rolls.

use super::*;
use crate::server::engine::{After, idle_pair};

/// **What holds the device a server's engine runs on**, and opens another where
/// that one is lost.
pub trait HoldsDevice: Send {
    /// Lets go of the device: once it answers, no block of the engine is
    /// processed any more.
    fn close(&mut self);
    /// Opens what there is, on an engine that goes on `after` the one before,
    /// answering the output's name.
    ///
    /// # Errors
    ///
    /// Why there is none.
    fn open_another(&mut self, after: After) -> Result<(String, EngineHandle), String>;
}

/// What is said where no device is left.
pub const NO_DEVICE: &str = "no audio device";

/// How long a device may ask for nothing before it is said to be gone.
const PATIENCE: Duration = Duration::from_secs(5);

/// The longest a turn of the loop counts for of it: one that was held up, by a
/// machine that slept or by a device being opened, says nothing of the device.
const TURN: Duration = Duration::from_millis(500);

/// **Whether a device asks for blocks**: a system with no device left may keep
/// the stream open and ask it for nothing, which is no error of the stream's.
pub(super) struct Asked {
    samples: u64,
    looked: Instant,
    still: Duration,
    stopped: bool,
}

impl Asked {
    fn from(samples: u64) -> Self {
        Self {
            samples,
            looked: Instant::now(),
            still: Duration::ZERO,
            stopped: false,
        }
    }

    /// Looked at `now`, the engine having processed `samples`: whether it
    /// stopped or goes on again, where that is news.
    fn turned(&mut self, samples: u64, now: Instant) -> Option<bool> {
        let turn = now.duration_since(self.looked).min(TURN);
        self.looked = now;
        if samples != self.samples {
            (self.samples, self.still) = (samples, Duration::ZERO);
            return std::mem::take(&mut self.stopped).then_some(true);
        }
        self.still += turn;
        if self.stopped || self.still < PATIENCE {
            return None;
        }
        self.stopped = true;
        Some(false)
    }
}

impl OscServer {
    /// **Says it when the device stops asking for sound**, and when it goes on:
    /// for an engine a machine's device processes, and not one driven by hand
    /// or by a page, which may rest.
    pub fn watch_clock(&mut self, watched: bool) {
        self.asked = watched.then(|| Asked::from(self.handle.current_samples()));
    }

    /// **Goes on over another device when the one `held` has is lost**: an
    /// interface unplugged costs what was sounding, never the server.
    pub fn hold_device(&mut self, held: Box<dyn HoldsDevice>) {
        self.device = Some(held);
        self.watch_clock(true);
    }

    /// The device lost since the last turn, if it was, and what is there opened
    /// in its place.
    pub(super) fn watch_device(&mut self) {
        let samples = self.handle.current_samples();
        let news = (self.asked.as_mut()).and_then(|asked| asked.turned(samples, Instant::now()));
        match news {
            Some(true) => self.say_device(true, "the audio device plays again"),
            Some(false) => {
                let what = format!("{NO_DEVICE}: nothing asks for sound, until there is one");
                self.say_device(false, &what);
            }
            None => {}
        }
        let Some(mut held) = self.device.take() else {
            return;
        };
        match self.handle.counters().take_lost() {
            [true, _] => self.go_on_over_another(held.as_mut()),
            [false, true] => self.say_device(
                true,
                "the audio input was lost: the inputs are silent until the server is \
                 started again",
            ),
            [false, false] => {}
        }
        self.device = Some(held);
    }

    fn go_on_over_another(&mut self, held: &mut dyn HoldsDevice) {
        held.close();
        self.engine_stopped();
        let (name, handle, idle) = match held.open_another(self.handle.after()) {
            Ok((name, handle)) => (Ok(name), handle, None),
            Err(why) => {
                let (engine, handle) = idle_pair(&self.handle, self.handle.after());
                (Err(why), handle, Some(engine))
            }
        };
        let changed = self.change_engine(handle);
        self.watch_clock(idle.is_none());
        self.idle = idle;
        match (name, changed) {
            (_, Err(why)) => self.say_device(false, &format!("{NO_DEVICE}: {why}")),
            (Ok(name), _) => self.say_device(
                true,
                &format!("the audio device was lost: going on over {name}, with every node freed"),
            ),
            (Err(why), _) => self.say_device(
                false,
                &format!("{NO_DEVICE}: the one there was is lost and no other opened ({why})"),
            ),
        }
    }

    /// **Says what became of the audio device**, on the log and to every
    /// `/server_notify` client (`/server_device`): whether there is one, and a
    /// sentence.
    pub fn say_device(&mut self, open: bool, what: &str) {
        match open {
            true => warn!("{what}"),
            false => tracing::error!("{what}"),
        }
        let args = vec![OscType::Int(open.into()), OscType::String(what.into())];
        self.notify("/server_device", args);
        if let Some(handed) = self.handed.as_mut() {
            let what = what.to_string();
            handed.push(Handed::Device { open, what });
        }
    }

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
    /// so it is where it was in time.
    ///
    /// # Errors
    /// When the new engine's command queue has no room for it, which a queue
    /// nobody has written to does.
    pub fn change_engine(&mut self, handle: EngineHandle) -> Result<(), String> {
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

#[cfg(test)]
mod tests {
    use super::*;

    /// **A device that asks for nothing is said once, and once when it goes on**;
    /// a loop held up is not the device's silence.
    #[test]
    fn a_device_that_stops_asking_is_told_from_a_loop_held_up() {
        let mut asked = Asked::from(64);
        let mut now = asked.looked;
        let mut after = |ms: u64, samples| {
            now += Duration::from_millis(ms);
            asked.turned(samples, now)
        };
        assert_eq!(after(100, 128), None);
        assert_eq!(after(60_000, 128), None, "the machine slept");
        let said: Vec<bool> = (0..60).filter_map(|_| after(100, 128)).collect();
        assert_eq!(said, [false]);
        assert_eq!(after(100, 192), Some(true));
        assert_eq!(after(100, 256), None);
    }
}
