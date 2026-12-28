//! `/transport_*`: the shared beat grid and the rolling state.
//!
//! The server stores and broadcasts the transport; it never schedules audio
//! from it. With a group bound it also enforces it -- stop freezes that subtree
//! and the transport clock -- which is the one command family with two
//! intensities, and why `docs/decisions.md` has an entry on it.
//!
//! A server has several transports, sized at boot (`--transports`), and every
//! command here names one by its id as its first argument. They are
//! independent: each has its own grid, rolling state, position, loop, end
//! mark and governed group.

use super::super::*;
use crate::server::engine::{Chain, EndMark};
use clausters_core::timing::tempomap::TempoMap;
use clausters_core::timing::transport_pass::Locate;

/// What the two commands that speak **beats** refuse with when no grid has been
/// defined: `/transport_locate`, and `/transport_play` given a position.
///
/// Nothing else here needs one. Rolling, stopping, saying where the transport is
/// and looping a span of it are all in samples, and an audio editor has no
/// tempo to declare -- asking it to invent one so that `/transport_play` will
/// answer is asking it to write down a number nobody reads.
const NO_GRID: &str = "no beat grid defined (/transport_set)";

impl OscServer {
    /// Reads the transport id every `/transport_*` command opens with, and
    /// refuses one the server was not booted with.
    ///
    /// The id is **always** there, never optional: a sample position may
    /// arrive as an `Int`, so a leading optional integer could not be told
    /// from the argument after it -- `/transport_end 5` would be a mark at 5
    /// or transport 5's mark cleared.
    pub(in crate::osc::server) fn transport_arg(&self, args: &mut Args) -> Result<usize, String> {
        self.translator.limits().transport(args.int()?)
    }

    /// The tempo of transport `k`'s own grid, from its first beat on; 120
    /// beats a minute where nobody defined one.
    pub(in crate::osc::server) fn own_tempo(&self, k: usize) -> TempoMap {
        let t = &self.transports[k];
        let tempo = if t.defined { t.tempo } else { 2.0 };
        TempoMap::try_new(tempo).unwrap_or_else(|_| TempoMap::new(2.0))
    }

    /// The `/transport_query.reply` payload for transport `k`: the grid plus
    /// the rolling state, `(origin_sample:int64, tempo:double, defined:int32,
    /// playing:int32, position:double, ...)`, with the transport's own id
    /// last, so a client listening to the pushes knows which one moved.
    fn transport_reply_args(&self, k: usize) -> Vec<OscType> {
        let t = self.transports[k];
        let (origin, tempo, defined, playing, position) = (
            t.origin_sample,
            t.tempo,
            t.defined as i32,
            t.playing as i32,
            t.position,
        );
        let group = t.group.unwrap_or(-1);
        let transport_sample = self.handle.current_transport_samples(k) as i64;
        // The position is read from the engine and the loop from here: the
        // first moves every block and only the audio thread knows it, the
        // second only changes when a client sets it.
        let position_sample = self.transport_position(k) as i64;
        // of a chain, the jump out of the step it is in
        let step = self.chains.get(&k).and_then(|chain| {
            let step = self.handle.reading().transport_step(k);
            chain.jump(chain.step_of(step, position_sample as u64, t.playing))
        });
        let step = step.map(|jump| (jump.start as i64, jump.end as i64));
        let (loop_start, loop_end) = step.or(t.loop_span).unwrap_or((0, 0));
        let (end, back) = match t.end_mark {
            Some((end, back)) => (end, back.unwrap_or(-1)),
            None => (-1, -1),
        };
        vec![
            OscType::Long(origin),
            OscType::Double(tempo),
            OscType::Int(defined),
            OscType::Int(playing),
            OscType::Double(position),
            OscType::Int(group),
            OscType::Long(transport_sample),
            OscType::Long(position_sample),
            OscType::Long(loop_start),
            OscType::Long(loop_end),
            OscType::Long(end),
            OscType::Long(back),
            OscType::Int(k as i32),
            OscType::Int(t.follow.unwrap_or(-1)),
            OscType::Long(t.fade),
        ]
    }

    /// Beat `b` of the grid as a sample of the transport.
    ///
    /// Deliberately **not** through `origin_sample`: that origin anchors the
    /// beat grid on the *device* axis, which is what lets several clients
    /// phase-align on one running server. The transport's own axis starts at its
    /// own 0 by definition, so a song position in beats is just
    /// `b * rate / tempo`. Keeping the two apart also keeps the open question
    /// of that origin out of this conversion.
    fn beats_to_transport_samples(&self, k: usize, beats: f64) -> u64 {
        let t = self.transports[k];
        if !t.defined || t.tempo <= 0.0 || !beats.is_finite() || beats <= 0.0 {
            return 0;
        }
        (beats * self.info.actual_sample_rate / t.tempo).round() as u64
    }

    /// Sends the engine its half of a transport command, or fails the command.
    ///
    /// Every handler sends **before** it changes its mirror: a full command
    /// FIFO then leaves the mirror, the engine and the client's `/fail` all
    /// saying the same thing -- nothing changed.
    fn send_engine(&mut self, cmd: Cmd) -> Answer {
        self.handle
            .send(cmd)
            .map_err(|_| "command FIFO full".to_string())
    }

    /// Sends the engine a locate, so the transport moves and not only the number
    /// this server broadcasts.
    fn locate_engine(&mut self, k: usize, position: u64) -> Answer {
        let from = self
            .handle
            .reading()
            .transport_reading(k)
            .unwrap_or_default();
        // **The lanes first, built for where it lands**: an entry waits on the
        // engine for the position to reach it, so one queued before the locate
        // fires as it lands. Queued after, a block of a rolling transport may
        // pass between the two and leave the note it landed on behind.
        self.lanes_jumped_to(k, position);
        self.send_engine(Cmd::TransportLocate {
            transport: k,
            position,
        })?;
        self.transports[k].pending_locate = Some(Locate::new(position, from));
        Ok(())
    }

    /// Acknowledges a command that changed transport `k` and tells every
    /// `/server_notify` client, in that order: the asker hears `/done` first.
    fn changed(&self, from: ClientId, cmd: &str, k: usize) -> Answer {
        self.done(from, cmd);
        self.broadcast_transport(k);
        Ok(())
    }

    /// Pushes the current transport state to every `/server_notify` client, so a
    /// responder on `/transport_query.reply` re-aligns or rolls its playhead live when
    /// the conductor changes the grid, plays, stops or locates -- no polling.
    pub(in crate::osc::server) fn broadcast_transport(&self, k: usize) {
        self.notify("/transport_query.reply", self.transport_reply_args(k));
    }

    /// `/transport_query <transport:int32>` -- reads one transport's beat
    /// grid plus its rolling state. Replies `/transport_query.reply
    /// (origin_sample:int64, tempo:double, defined:int32, playing:int32,
    /// position:double, ...)`, all zeros (and `defined` 0) when no grid is set.
    pub(in crate::osc::server) fn handle_transport_query(
        &mut self,
        mut args: Args,
        from: ClientId,
    ) -> Answer {
        let k = self.transport_arg(&mut args)?;
        let args = self.transport_reply_args(k);
        self.reply(from, "/transport_query.reply", args);
        Ok(())
    }

    /// `/transport_set <transport:int32> <origin_sample:int64> <tempo:double>` -- sets the shared
    /// beat grid for phase-aligning several clients on the master sample clock
    /// (last writer wins), stopped at position 0, and replies `/done`. The grid
    /// is `beat b -> sample origin_sample + b*rate/tempo`; a client joins by
    /// reading it with [`Self::handle_transport_query`] and quantizing its start
    /// onto it. The server only stores/broadcasts it -- in-memory (resets on
    /// restart), never scheduling audio from it.
    ///
    /// The rolling state (play/stop/locate) rides on top: see
    /// [`Self::handle_transport_play`]. Any change is **pushed** to every
    /// `/server_notify` client (the responder path).
    pub(in crate::osc::server) fn handle_transport(
        &mut self,
        mut args: Args,
        from: ClientId,
    ) -> Answer {
        let k = self.transport_arg(&mut args)?;
        let (origin, tempo) = (args.long()?, args.double()?);
        if origin < 0 || !(tempo * 60.0).is_finite() || tempo <= 0.0 {
            return Err("originSample must be >= 0 and tempo > 0".into());
        }
        self.send_engine(Cmd::PluginTempo {
            transport: k,
            bpm: tempo * 60.0,
        })?;
        let previous = self.transports[k];
        // Redefining the grid puts the transport back at its start, which is what
        // "stopped at position 0" has always meant -- it just had nowhere to
        // say it before.
        self.locate_engine(k, 0)?;
        // Redefining the grid stops the transport, so a bound group freezes.
        if previous.group.is_some() || previous.follow.is_some() {
            self.send_engine(Cmd::TransportRun {
                transport: k,
                rolling: false,
            })?;
        }
        // Setting the grid resets the rolling state: stopped, at position 0.
        self.transports[k] = Transport {
            defined: true,
            origin_sample: origin,
            tempo,
            playing: false,
            position: 0.0,
            // The loop and the governed group survive: both are bindings to
            // samples and to the tree, not part of the grid, and dropping
            // either here would leave the engine holding something no client
            // could see.
            loop_span: previous.loop_span,
            group: previous.group,
            follow: previous.follow,
            end_mark: previous.end_mark,
            fade: previous.fade,
            // The locate to 0 above recorded itself.
            pending_locate: self.transports[k].pending_locate,
        };
        self.changed(from, "/transport_set", k)
    }

    /// `/transport_play <transport:int32> [position:double]` -- start the transport rolling. With a
    /// `position` argument, playback starts from that song-position beat;
    /// without one, from where it last stopped/located. Every client's playhead
    /// obeys the broadcast (starting from `position`, quantized to the shared
    /// grid).
    ///
    /// **Only the argument needs a grid.** `position` is a beat, so playing
    /// *from* one refuses until `/transport_set` has said what a beat is;
    /// playing from where the transport already stands needs no beats at all,
    /// which is how an audio editor drives it (with
    /// [`handle_transport_locate_sample`](Self::handle_transport_locate_sample)
    /// before it).
    pub(in crate::osc::server) fn handle_transport_play(
        &mut self,
        mut args: Args,
        from: ClientId,
    ) -> Answer {
        let k = self.transport_arg(&mut args)?;
        let located = args.opt_double()?;
        if located.is_some() && !self.transports[k].defined {
            return Err(NO_GRID.into());
        }
        // A play *from* a position is a locate and then a roll, in that order:
        // the engine must be standing at the right sample before time starts
        // moving, or the first block plays from wherever it was.
        if let Some(pos) = located {
            let sample = self.beats_to_transport_samples(k, pos);
            self.locate_engine(k, sample)?;
            self.transports[k].position = pos;
        }
        // With a group bound this is no longer an advisory: it thaws the
        // subtree and restarts the transport clock.
        if self.transports[k].group.is_some() || self.transports[k].follow.is_some() {
            self.send_engine(Cmd::TransportRun {
                transport: k,
                rolling: true,
            })?;
        }
        self.transports[k].playing = true;
        self.hand(Handed::Run(k, true));
        self.changed(from, "/transport_play", k)
    }

    /// `/transport_stop <transport:int32>` -- stop the transport. Every
    /// client's playhead halts at its current point; `position` holds for the
    /// next play.
    pub(in crate::osc::server) fn handle_transport_stop(
        &mut self,
        mut args: Args,
        from: ClientId,
    ) -> Answer {
        let k = self.transport_arg(&mut args)?;
        if self.transports[k].group.is_some() || self.transports[k].follow.is_some() {
            self.send_engine(Cmd::TransportRun {
                transport: k,
                rolling: false,
            })?;
        }
        self.transports[k].playing = false;
        self.hand(Handed::Run(k, false));
        self.changed(from, "/transport_stop", k)
    }

    /// `/transport_locate <transport:int32> <position:double>` -- set the song position **in
    /// beats** (where play starts or, while playing, seeks to). Every client's
    /// playhead locates to it; the `playing` flag is unchanged.
    ///
    /// This is the one locate that needs a grid, because a beat means nothing
    /// without one. The frame spelling is
    /// [`handle_transport_locate_sample`](Self::handle_transport_locate_sample)
    /// and it needs none.
    pub(in crate::osc::server) fn handle_transport_locate(
        &mut self,
        mut args: Args,
        from: ClientId,
    ) -> Answer {
        let k = self.transport_arg(&mut args)?;
        if !self.transports[k].defined {
            return Err(NO_GRID.into());
        }
        let beats = args.double()?;
        let sample = self.beats_to_transport_samples(k, beats);
        self.locate_engine(k, sample)?;
        self.transports[k].position = beats;
        self.changed(from, "/transport_locate", k)
    }

    /// `/transport_locateSample <transport:int32> <sample:int64>` -- locate on the transport's own
    /// **sample** axis, which is what an audio editor addresses.
    ///
    /// The sibling of [`Self::handle_transport_locate`] and not a replacement:
    /// a sequencer locates by beat and an editor by frame, and converting
    /// either into the other on the client is how a rounding error gets into
    /// a seek. A negative sample clamps to 0, the same floor the position
    /// itself has.
    ///
    /// **It needs no grid**: a frame is a frame. With one defined the beat
    /// reading follows, so the two spellings of the position never disagree;
    /// without one it stays 0, where the sample spelling is the whole truth.
    pub(in crate::osc::server) fn handle_transport_locate_sample(
        &mut self,
        mut args: Args,
        from: ClientId,
    ) -> Answer {
        let k = self.transport_arg(&mut args)?;
        let sample = args.long()?.max(0) as u64;
        self.locate_engine(k, sample)?;
        let t = self.transports[k];
        // The beat-position field follows, so a client reading either one sees
        // the same place: they are two spellings of one position, and letting
        // them disagree is the two-owner problem in miniature.
        self.transports[k].position =
            match t.defined && t.tempo > 0.0 && self.info.actual_sample_rate > 0.0 {
                true => sample as f64 * t.tempo / self.info.actual_sample_rate,
                false => 0.0,
            };
        self.changed(from, "/transport_locateSample", k)
    }

    /// `/transport_loop <transport:int32> [<start:int64> <end:int64>]` -- the span of the transport's axis
    /// the position wraps inside, in samples; **no arguments turns looping
    /// off**.
    ///
    /// Two forms rather than a third `enabled` argument: what a loop toggle
    /// needs to remember is the span it last used, and that is the client's to
    /// keep -- the server holding a disabled span would be a second copy of a
    /// number the client already has, which is the one thing this protocol
    /// avoids everywhere else.
    ///
    /// The span is **half-open**: the end sample is the first one not played,
    /// so a loop of `0..n` over an `n`-sample take plays every frame exactly
    /// once and joins its own start with no repeat. An empty or inverted span
    /// fails rather than being silently ignored -- it is always a mistake, and
    /// the engine's wrap would not terminate over one.
    ///
    /// Turning a loop on does **not** move the transport: it keeps playing from
    /// where it is and wraps when it first reaches the end.
    pub(in crate::osc::server) fn handle_transport_loop(
        &mut self,
        mut args: Args,
        from: ClientId,
    ) -> Answer {
        let k = self.transport_arg(&mut args)?;
        let span = match args.opt_long()? {
            None => None,
            Some(start) => {
                let end = args.long()?;
                if start < 0 || end <= start {
                    return Err("a loop needs 0 <= start < end".into());
                }
                Some((start, end))
            }
        };
        self.send_engine(Cmd::TransportLoop {
            transport: k,
            span: span.map(|(s, e)| s as u64..e as u64),
        })?;
        self.transports[k].loop_span = span;
        self.chains.remove(&k);
        self.lanes_jumped(k);
        self.changed(from, "/transport_loop", k)
    }

    /// `/transport_chain <transport:int32> [<repeat:int32> (<start:int64>
    /// <end:int64>)+]` -- the spans of the axis the position plays in their
    /// order, each half-open and as many times as it is listed; **no arguments
    /// is no chain**.
    ///
    /// Reaching the end of one, the position goes on at the start of the
    /// next, in the engine and on its sample, as a loop's wrap does. Past the
    /// last it starts over with `repeat`, or runs on to the end mark. A chain
    /// takes the place of a loop and a loop of a chain.
    ///
    /// Setting one does **not** move the transport: it is in the first step
    /// whose span holds its position, and a locate puts it in the next one
    /// that holds where it lands. In none of them, it plays on to the end of
    /// the step in hand, or past it.
    pub(in crate::osc::server) fn handle_transport_chain(
        &mut self,
        mut args: Args,
        from: ClientId,
    ) -> Answer {
        let k = self.transport_arg(&mut args)?;
        let mut spans = Vec::new();
        let repeats = match args.opt_int()? {
            None => false,
            Some(repeats) => {
                while let Some(start) = args.opt_long()? {
                    let end = args.long()?;
                    if start < 0 || end < 0 {
                        return Err("a chain's span needs 0 <= start < end".into());
                    }
                    spans.push((start as u64, end as u64));
                }
                if spans.is_empty() {
                    return Err("a chain needs a span".into());
                }
                repeats != 0
            }
        };
        let chain = Chain::new(&spans, repeats)?;
        self.send_engine(Cmd::TransportChain {
            transport: k,
            chain: chain.clone(),
        })?;
        self.transports[k].loop_span = None;
        self.keep_chain(k, chain);
        self.lanes_jumped(k);
        self.changed(from, "/transport_chain", k)
    }

    /// The chain transport `k` was sent, kept to feed its lanes by.
    pub(in crate::osc::server) fn keep_chain(&mut self, k: usize, chain: Chain) {
        match chain.is_empty() {
            true => self.chains.remove(&k),
            false => self.chains.insert(k, chain),
        };
    }

    /// `/transport_end <transport:int32> [<end:int64> [<return:int64>]]` -- the **end mark**: the
    /// sample of the transport's position a rolling transport stops on, and
    /// the position it is located to once it has; **no arguments clears it**.
    ///
    /// The stop is the engine's, on the mark's exact sample, and it is what a
    /// `/transport_stop` landing there would do: the governed group and the
    /// transport clock freeze. With no `return` the position rests on the
    /// mark. Every `/server_notify` client is told by the usual
    /// `/transport_query.reply`, so whoever holds readers learns the pass is
    /// over. The mark stays set, and the transport never rolls past it: a play
    /// from at or past it stops at once. **A loop wins** -- while one is set
    /// the position wraps and never reaches the mark.
    pub(in crate::osc::server) fn handle_transport_end(
        &mut self,
        mut args: Args,
        from: ClientId,
    ) -> Answer {
        let k = self.transport_arg(&mut args)?;
        let mark = match args.opt_long()? {
            None => None,
            Some(end) => {
                let back = args.opt_long()?;
                if end < 0 || back.is_some_and(|b| b < 0) {
                    return Err("an end mark and its return are >= 0".into());
                }
                Some((end, back))
            }
        };
        self.send_engine(Cmd::TransportEnd {
            transport: k,
            mark: mark.map(|(end, back)| EndMark {
                end: end as u64,
                back: back.map(|b| b as u64),
            }),
        })?;
        self.transports[k].end_mark = mark;
        self.changed(from, "/transport_end", k)
    }

    /// `/transport_fade <transport:int32> <samples:int64>` -- how long a stop
    /// and a play **ramp**, so an output reading `TransportFade` outside the
    /// governed group declicks both. `0`, the default, is no ramp.
    ///
    /// With a ramp a stop is a **stopping phase**: the governed group goes on
    /// running and the position goes on advancing while the level falls to
    /// zero, and then they freeze -- the position rests where the readers
    /// stopped reading. The end mark starts its ramp that long before the
    /// mark, so the pass still ends on it. A play thaws and ramps up; one
    /// during a stopping phase calls it off from the level it had reached. A
    /// loop's wrap and a locate are not stops and are not ramped.
    pub(in crate::osc::server) fn handle_transport_fade(
        &mut self,
        mut args: Args,
        from: ClientId,
    ) -> Answer {
        let k = self.transport_arg(&mut args)?;
        let samples = args.long()?;
        if samples < 0 {
            return Err("a ramp is >= 0 samples".into());
        }
        self.send_engine(Cmd::TransportFade {
            transport: k,
            samples: samples as u64,
        })?;
        self.transports[k].fade = samples;
        self.changed(from, "/transport_fade", k)
    }

    /// The engine stopped transport `k` on its end mark: the mirror stops
    /// too, and every `/server_notify` client is told, as it is of any other
    /// stop.
    pub(in crate::osc::server) fn on_transport_ended(&mut self, k: usize) {
        let Some(t) = self.transports.get_mut(k) else {
            return;
        };
        t.playing = false;
        t.pending_locate = None;
        // A pass that went back to its mark jumped there.
        self.lanes_jumped(k);
        self.broadcast_transport(k);
    }

    /// A timed bundle or a lane's entry rolled or stopped transport `k` on its
    /// sample: the mirror follows, and every `/server_notify` client is told,
    /// as it is of any other play or stop.
    pub(in crate::osc::server) fn on_transport_ran(&mut self, k: usize, rolling: bool) {
        match self.transports.get_mut(k) {
            Some(t) if t.playing != rolling => t.playing = rolling,
            _ => return,
        }
        self.broadcast_transport(k);
    }

    /// Refuses group `id` a second transport: `except_governed` is the
    /// transport whose governed group it may already be (the one being
    /// rebound), `except_follow` the one it may already follow.
    fn one_transport_per_group(
        &self,
        id: i32,
        except_governed: Option<usize>,
        except_follow: Option<usize>,
    ) -> Answer {
        for (j, t) in self.transports.iter().enumerate() {
            if t.group == Some(id) && Some(j) != except_governed {
                return Err(format!("group {id} is governed by transport {j}"));
            }
            if t.follow == Some(id) && Some(j) != except_follow {
                return Err(format!("group {id} follows transport {j}"));
            }
        }
        Ok(())
    }

    /// `/transport_follow <int32 transport> <int32 group>` -- has a group
    /// **follow** the transport, or ends that with a negative id.
    ///
    /// Its nodes read the transport -- its position, whether it rolls -- as a
    /// governed group's do, and nothing freezes them: what it is for is the
    /// part of an application that must go on running while its transport is
    /// stopped (an output with its meter and its declick) and still has to
    /// know that transport. Its timed bundles stay on the device queue. A
    /// transport has one following group, as it has one governed group; the
    /// governed group may sit inside it, and a node reads the transport of
    /// the nearest bound group above it either way.
    pub(in crate::osc::server) fn handle_transport_follow(
        &mut self,
        mut args: Args,
        from: ClientId,
    ) -> Answer {
        let k = self.transport_arg(&mut args)?;
        let id = args.int()?;
        if id >= 0 {
            if self.translator.mirror.children(id).is_none() {
                return Err(format!("unknown group {id}"));
            }
            self.one_transport_per_group(id, None, Some(k))?;
        }
        self.send_engine(Cmd::TransportFollow { transport: k, id })?;
        self.transports[k].follow = if id >= 0 { Some(id) } else { None };
        self.changed(from, "/transport_follow", k)
    }

    /// `/transport_group <int32 transport> <int32 group>` -- binds the group the transport
    /// governs, or unbinds with a negative id.
    ///
    /// It is its own command rather than an argument of `/transport_set`
    /// because binding a group and defining the grid are independent decisions,
    /// and `/transport_set` redefines the whole rolling state.
    ///
    /// Unbinding **thaws** the group it governed: a frozen subtree with nobody
    /// left to resume it would be unreachable except by `/node_run`.
    pub(in crate::osc::server) fn handle_transport_group(
        &mut self,
        mut args: Args,
        from: ClientId,
    ) -> Answer {
        let k = self.transport_arg(&mut args)?;
        let id = args.int()?;
        if id >= 0 && self.translator.mirror.children(id).is_none() {
            return Err(format!("unknown group {id}"));
        }
        // A group has one transport: two would each freeze and thaw it on
        // their own, and it would play whenever the last one said.
        if id >= 0 {
            self.one_transport_per_group(id, Some(k), None)?;
        }
        self.send_engine(Cmd::TransportGroup { transport: k, id })?;
        self.transports[k].group = if id >= 0 { Some(id) } else { None };
        // Binding while the transport is stopped freezes the group at once, and
        // the engine's own `TransportGroup` arm does that. Binding while it
        // rolls needs nothing further.
        self.changed(from, "/transport_group", k)
    }
}
