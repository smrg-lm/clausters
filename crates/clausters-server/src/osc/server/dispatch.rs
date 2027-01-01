//! Routing: packet to bundle to message to handler, and the two schedulers.
//!
//! [`OscServer::handle_message`] is the command table -- the one place that
//! maps an OSC address to the code that answers it. Around it sit the two ways
//! a message can arrive early: an NTP-timetagged bundle, which is converted to
//! samples here and queued on the engine, and the explicit `/sched_at` family,
//! which is already in samples on one of the two clock axes.

use super::*;

impl OscServer {
    pub(in crate::osc::server) fn handle_packet(
        &mut self,
        packet: OscPacket,
        from: ClientId,
    ) -> Flow {
        match packet {
            OscPacket::Message(msg) => self.handle_message(msg, from),
            OscPacket::Bundle(bundle) => self.handle_bundle(bundle, from),
        }
    }

    /// Bundles with the "immediately" timetag (or a past one -- scsynth also
    /// runs late bundles right away) execute now; future timetags are
    /// converted to a sample target and shipped to the engine's scheduler,
    /// which fires them sample-accurately.
    fn handle_bundle(&mut self, bundle: OscBundle, from: ClientId) -> Flow {
        match self.timetag_delta_secs(bundle.timetag) {
            Some(delta) if delta > 0.0 => {
                self.schedule_bundle(bundle, delta, from);
                Flow::Continue
            }
            Some(delta) => {
                warn!("late bundle ({:.3}s): executing immediately", -delta);
                self.run_bundle_now(bundle, from)
            }
            None => self.run_bundle_now(bundle, from),
        }
    }

    fn run_bundle_now(&mut self, bundle: OscBundle, from: ClientId) -> Flow {
        for packet in bundle.content {
            if let Flow::Quit = self.handle_packet(packet, from) {
                return Flow::Quit;
            }
        }
        Flow::Continue
    }

    /// Builds every message of a timed bundle into engine commands (synths
    /// boxed, names resolved -- all the allocating work happens now) and
    /// sends them as one atomic [`Cmd::Schedule`].
    fn schedule_bundle(&mut self, bundle: OscBundle, delta: f64, from: ClientId) {
        let counter = self.handle.current_samples();
        // Through the device's line when the backend publishes one, so the
        // relative timing the timetags carry survives. Never before the
        // counter: that block is already processed, and the engine fires a
        // past target at the next one, as it always has.
        // The exact time, in samples, places the node at the nearest sample
        // and tells its synths the fraction left (`SubsampleOffset`), as
        // scsynth rounds and reports it.
        let exact = timetag_unix(bundle.timetag)
            .and_then(|unix| self.device_time_at(unix))
            .unwrap_or(counter as f64 + delta * self.handle.sample_rate as f64);
        let time = (exact.round() as u64).max(counter);
        self.translator.set_subsample(Some(exact));
        let mut cmds = Vec::new();
        for packet in bundle.content {
            match packet {
                OscPacket::Message(msg) => {
                    tracing::trace!(target: crate::logging::OSC_TARGET, "{} {:?} (in {delta:.3}s)", msg.addr, msg.args);
                    if let Err(e) = self.schedule_message(&msg, &mut cmds) {
                        self.fail(from, &msg.addr, e);
                    }
                }
                // A nested bundle carries its own timetag: scheduled (or
                // executed) independently.
                OscPacket::Bundle(inner) => {
                    self.handle_bundle(inner, from);
                }
            }
        }
        self.translator.set_subsample(None);
        if !cmds.is_empty() && self.handle.send(Cmd::Schedule { time, cmds }).is_err() {
            self.translator.invalidate_compensation();
            self.fail(from, "#bundle", "command FIFO full");
        }
    }

    /// Translates one schedulable message into commands (shared with the NRT
    /// renderer). Nothing reaches the engine until the whole bundle is
    /// assembled.
    fn schedule_message(&mut self, msg: &OscMessage, cmds: &mut Vec<Cmd>) -> Result<(), String> {
        let busy = crate::server::meters::stamp();
        let translated = self.translator.translate(msg, cmds);
        self.profile
            .command(&msg.addr, busy.elapsed_nanos(), profile::message_size(msg));
        translated
    }

    fn handle_message(&mut self, msg: OscMessage, from: ClientId) -> Flow {
        tracing::trace!(target: crate::logging::OSC_TARGET, "{} {:?}", msg.addr, msg.args);
        // The one command that answers by ending the loop, so it cannot be a
        // table row like the others.
        // An engine an application holds runs as long as the application
        // does, so a client asking it to stop is told it will not.
        if msg.addr == "/server_quit" {
            if self.handed.is_some() {
                self.fail(from, "/server_quit", HELD_QUIT);
                return Flow::Continue;
            }
            self.done(from, "/server_quit");
            return Flow::Quit;
        }
        let busy = crate::server::meters::stamp();
        match COMMANDS.binary_search_by_key(&msg.addr.as_str(), |(addr, _)| addr) {
            Ok(i) => {
                let (addr, run) = COMMANDS[i];
                if let Err(why) = run(self, addr, &msg, from) {
                    self.fail(from, &msg.addr, why);
                }
            }
            Err(_) => self.fail(from, &msg.addr, "unknown command"),
        }
        self.profile
            .command(&msg.addr, busy.elapsed_nanos(), profile::message_size(&msg));
        Flow::Continue
    }

    /// `/sched_at <int64 target> <blob packet>` -- a timed bundle whose time
    /// is an absolute position on the **sample clock** instead of an NTP
    /// timetag (the OSC timetag format is NTP by spec, so sample targets get
    /// a container message rather than a reinterpreted tag; both front-ends
    /// feed the same engine queue and coexist freely). The blob is a complete
    /// OSC packet; all its leaf messages execute atomically at the target
    /// sample -- nested bundle timetags inside the blob are **ignored**, one
    /// `/sched_at` is one instant. Past targets run at the start of the next
    /// block, like late NTP bundles.
    fn handle_sched_at(&mut self, mut args: Args, from: ClientId) -> Answer {
        // An `Int` is tolerated for hand-written clients; real targets outgrow
        // i32 in under 13 hours at 48 kHz.
        let target = args.long()?;
        if target < 0 {
            return Err("sample target must be >= 0".into());
        }
        let packet =
            crate::osc::decode_packet(args.blob()?).map_err(|e| format!("bad packet blob: {e}"))?;
        let mut cmds = Vec::new();
        self.sched_leaves(&packet, target, &mut cmds, from);
        if !cmds.is_empty()
            && self
                .handle
                .send(Cmd::Schedule {
                    time: target as u64,
                    cmds,
                })
                .is_err()
        {
            self.translator.invalidate_compensation();
            return Err("command FIFO full".into());
        }
        Ok(())
    }

    /// Translates every leaf message of a `/sched_at` blob, like
    /// [`Self::schedule_bundle`] does for NTP bundles: bad messages reply
    /// `/fail` individually, the rest still fire.
    fn sched_leaves(
        &mut self,
        packet: &OscPacket,
        target: i64,
        cmds: &mut Vec<Cmd>,
        from: ClientId,
    ) {
        match packet {
            OscPacket::Message(msg) => {
                tracing::trace!(target: crate::logging::OSC_TARGET, "{} {:?} (at sample {target})", msg.addr, msg.args);
                if let Err(e) = self.schedule_message(msg, cmds) {
                    self.fail(from, &msg.addr, e);
                }
            }
            OscPacket::Bundle(bundle) => {
                for inner in &bundle.content {
                    self.sched_leaves(inner, target, cmds, from);
                }
            }
        }
    }

    /// `/sched_clear ["transport" <int32 transport>]`: flushes pending timed
    /// bundles from the engine's schedule queues. The bundles' heap (boxed
    /// synths and the `Vec` shells) leaves through the garbage FIFO, so nothing
    /// is dropped on the audio thread. Replies `/done`.
    ///
    /// With no argument it is the panic button it always was: every queue, the
    /// device one and each transport's. With `"transport"` and an id it drops
    /// **that transport's queue alone**, which is what a client re-cueing a
    /// plan after a locate asks for -- a transport clock does not jump, so
    /// bundles queued for the position left behind would sound at it, and
    /// clearing everything would take every other client's score with them.
    fn handle_sched_clear(&mut self, mut args: Args, from: ClientId) -> Answer {
        let only = match args.opt_str()? {
            None => None,
            Some("transport") => Some(self.transport_arg(&mut args)?),
            Some(_) => {
                return Err("expected no argument or \"transport\" and a transport id".into());
            }
        };
        if self.handle.send(Cmd::ClearSched { only }).is_err() {
            self.translator.invalidate_compensation();
            return Err("command FIFO full".into());
        }
        self.done(from, "/sched_clear");
        Ok(())
    }

    /// `/sched_atTransport <int32 transport> <int64 target> <blob packet>` -- like
    /// [`Self::handle_sched_at`], but the target is a position on the
    /// **transport** clock rather than the device one.
    ///
    /// A client naming an absolute sample has to pick an axis before the server
    /// classifies the packet, and in the ordinary case it can: classification
    /// derives from the destination, which the client chose. So the value of
    /// declaring the axis is not disambiguation -- it is **verification**. The
    /// server compares the declaration against its own classification and fails
    /// when they disagree, instead of playing the bundle in the wrong place,
    /// which is what a silently mismatched axis would do.
    fn handle_sched_at_transport(&mut self, mut args: Args, from: ClientId) -> Answer {
        let k = self.transport_arg(&mut args)?;
        let Some(group) = self.transports[k].group else {
            return Err("no group bound".into());
        };
        let target = args.long()?;
        if target < 0 {
            return Err("sample target must be >= 0".into());
        }
        let packet =
            crate::osc::decode_packet(args.blob()?).map_err(|e| format!("bad packet blob: {e}"))?;
        let mut cmds = Vec::new();
        self.sched_leaves(&packet, target, &mut cmds, from);
        if cmds.is_empty() {
            return Ok(());
        }
        if !self.packet_targets_group(&cmds, group) {
            return Err("packet is not governed by the transport".into());
        }
        // The engine's queue speaks the device axis and converts on arrival, so
        // hand it the device time this transport target corresponds to and let
        // its own conversion round-trip it back unchanged.
        let frozen = self.handle.current_frozen_total(k);
        let device = TransportSample::new(target as u64).to_device(frozen).get();
        if self
            .handle
            .send(Cmd::Schedule { time: device, cmds })
            .is_err()
        {
            self.translator.invalidate_compensation();
            return Err("command FIFO full".into());
        }
        self.done(from, "/sched_atTransport");
        Ok(())
    }

    /// The network-side twin of the engine's bundle classifier: whether any
    /// command in `cmds` targets a node at or under `group`, walked on the
    /// **mirror** rather than the engine's tree (the engine's is not reachable
    /// from here). The walk is the mirror's own
    /// ([`TreeMirror::is_descendant_of`](crate::osc::graph::TreeMirror::is_descendant_of)),
    /// which a test holds to the engine's.
    fn packet_targets_group(&self, cmds: &[Cmd], group: i32) -> bool {
        cmds.iter().any(|cmd| {
            cmd_target_nodes(cmd)
                .iter()
                .flatten()
                .any(|id| self.translator.mirror.is_descendant_of(*id, group))
        })
    }
}

/// What every command handler looks like from the dispatcher's side. The
/// handlers themselves keep the shape that suits them -- some read through
/// [`Args`], some need only the client, some hand the whole message to the
/// translator -- and the row adapts.
///
/// The `&'static str` is the row's own address. A handler that needs to name
/// its command (the async buffer jobs, which carry it into the `/done` they
/// reply much later) takes it from here rather than being told it a second
/// time by its caller: the table is where the name is written once.
type Command = fn(&mut OscServer, &'static str, &OscMessage, ClientId) -> Answer;

/// What a client asking an engine an application holds to stop is told
/// (`/fail /server_quit`): the engine goes when the program holding it does.
pub(super) const HELD_QUIT: &str =
    "an application holds this engine, so it runs until the program holding it quits";

/// **The command set, as data.** Sorted by address, because the lookup is a
/// binary search and because a sorted list is one a human can scan.
///
/// A `match` over the same addresses would dispatch just as well. What a table
/// adds is that the set becomes *enumerable*: `tests/offline/schema.rs` walks it and
/// fails when a command the server answers is missing from `docs/schemas.md`,
/// which is the drift nothing could catch before -- a command is easy to add
/// and easy to forget to document, and the two lived in different files with
/// no way to compare them.
///
/// `/server_quit` is deliberately not here; see [`OscServer::handle_message`].
pub(super) static COMMANDS: &[(&str, Command)] = &[
    ("/buffer_alloc", OscServer::handle_buffer_cmd),
    ("/buffer_allocRead", OscServer::handle_buffer_cmd),
    ("/buffer_allocReadChannel", OscServer::handle_buffer_cmd),
    ("/buffer_attach", |s, _, m, f| {
        s.handle_buffer_attach(Args::new(m), f)
    }),
    ("/buffer_close", |s, _, m, f| {
        s.handle_buffer_close(Args::new(m), f)
    }),
    ("/buffer_export", |s, _, m, f| {
        s.handle_buffer_export(Args::new(m), f)
    }),
    ("/buffer_fill", OscServer::handle_buffer_cmd),
    ("/buffer_free", OscServer::handle_buffer_cmd),
    ("/buffer_gen", |s, _, m, f| {
        s.handle_buffer_gen(Args::new(m), f)
    }),
    ("/buffer_get", |s, _, m, f| {
        s.handle_buffer_get(Args::new(m), f)
    }),
    ("/buffer_getRange", |s, _, m, f| {
        s.handle_buffer_get_range(Args::new(m), f)
    }),
    ("/buffer_query", |s, _, m, f| {
        s.handle_buffer_query(Args::new(m), f)
    }),
    ("/buffer_read", OscServer::handle_buffer_cmd),
    ("/buffer_readChannel", OscServer::handle_buffer_cmd),
    ("/buffer_set", OscServer::handle_buffer_cmd),
    ("/buffer_setChannel", OscServer::handle_buffer_cmd),
    ("/buffer_setRange", OscServer::handle_buffer_cmd),
    ("/buffer_setRangeChannel", OscServer::handle_buffer_cmd),
    ("/buffer_spectral", OscServer::handle_buffer_cmd),
    ("/buffer_stream", |s, _, m, f| {
        s.handle_buffer_stream(Args::new(m), f)
    }),
    ("/buffer_touch", |s, _, m, f| {
        s.handle_buffer_touch(Args::new(m), f)
    }),
    ("/buffer_write", OscServer::handle_buffer_cmd),
    ("/buffer_zero", OscServer::handle_buffer_cmd),
    ("/bus_event", OscServer::handle_via_translate),
    ("/bus_fill", |s, _, m, _| s.handle_bus_write(m)),
    ("/bus_get", |s, _, m, f| s.handle_bus_get(Args::new(m), f)),
    ("/bus_getRange", |s, _, m, f| {
        s.handle_bus_get_range(Args::new(m), f)
    }),
    ("/bus_levelStream", |s, _, m, f| {
        s.handle_bus_level_stream(Args::new(m), f)
    }),
    ("/bus_set", |s, _, m, _| s.handle_bus_write(m)),
    ("/bus_setRange", |s, _, m, _| s.handle_bus_write(m)),
    ("/bus_stream", |s, _, m, f| {
        s.handle_bus_stream(Args::new(m), f)
    }),
    ("/bus_tap", |s, _, m, f| s.handle_bus_tap(Args::new(m), f)),
    ("/bus_tapStream", |s, _, m, f| {
        s.handle_bus_tap_stream(Args::new(m), f)
    }),
    ("/clock_query", |s, _, _, f| {
        s.handle_clock_query(f);
        Ok(())
    }),
    ("/def_free", |s, _, m, f| s.handle_def_free(Args::new(m), f)),
    ("/def_load", |s, _, m, f| s.handle_def_load(Args::new(m), f)),
    ("/def_loadDir", |s, _, m, f| {
        s.handle_def_load_dir(Args::new(m), f)
    }),
    ("/def_query", |s, _, m, f| {
        s.handle_def_query(Args::new(m), f)
    }),
    ("/def_send", |s, _, m, f| s.handle_def_send(Args::new(m), f)),
    ("/graph_addSlot", OscServer::handle_via_translate),
    ("/graph_map", OscServer::handle_via_translate),
    ("/graph_moveSlot", OscServer::handle_via_translate),
    ("/graph_new", OscServer::handle_via_translate),
    ("/graph_newVoice", OscServer::handle_via_translate),
    ("/group_deepFree", OscServer::handle_free),
    ("/group_dumpGraph", |s, _, m, f| {
        s.handle_group_dump_graph(Args::new(m), f)
    }),
    ("/group_freeAll", OscServer::handle_free),
    ("/group_head", OscServer::handle_via_translate),
    ("/group_name", OscServer::handle_via_translate),
    ("/group_new", OscServer::handle_via_translate),
    ("/group_parallel", OscServer::handle_via_translate),
    ("/group_query", |s, _, m, f| {
        s.handle_group_query(Args::new(m), f)
    }),
    ("/group_queryTree", |s, _, m, f| {
        s.handle_group_query_tree(Args::new(m), f)
    }),
    ("/group_sortMode", OscServer::handle_via_translate),
    ("/group_tail", OscServer::handle_via_translate),
    ("/lane_amend", |s, _, m, f| {
        s.handle_lane_amend(Args::new(m), f)
    }),
    ("/lane_free", |s, _, m, f| {
        s.handle_lane_free(Args::new(m), f)
    }),
    ("/lane_new", |s, _, m, f| s.handle_lane_new(Args::new(m), f)),
    ("/lane_set", |s, _, m, f| s.handle_lane_set(Args::new(m), f)),
    ("/midi_bind", |s, addr, m, f| {
        s.handle_via_translate(addr, m, f)?;
        s.persist_bindings();
        Ok(())
    }),
    ("/midi_bindZone", |s, addr, m, f| {
        s.handle_via_translate(addr, m, f)?;
        s.persist_bindings();
        Ok(())
    }),
    ("/midi_map", |s, addr, m, f| {
        s.handle_via_translate(addr, m, f)?;
        s.persist_bindings();
        Ok(())
    }),
    ("/midi_query", |s, _, m, f| {
        s.handle_midi_query(Args::new(m), f)
    }),
    ("/midi_record", |s, _, m, f| {
        s.handle_midi_record(Args::new(m), f)
    }),
    ("/midi_recordStop", |s, _, m, f| {
        s.handle_midi_record_stop(Args::new(m), f)
    }),
    ("/midi_ump", |s, addr, m, f| {
        s.record_ump(m);
        s.handle_via_translate(addr, m, f)
    }),
    ("/midi_unbind", |s, addr, m, f| {
        s.handle_via_translate(addr, m, f)?;
        s.persist_bindings();
        Ok(())
    }),
    ("/node_after", OscServer::handle_via_translate),
    ("/node_before", OscServer::handle_via_translate),
    ("/node_event", OscServer::handle_via_translate),
    ("/node_fill", OscServer::handle_via_translate),
    ("/node_free", OscServer::handle_free),
    ("/node_map", OscServer::handle_via_translate),
    ("/node_mapAudio", OscServer::handle_via_translate),
    ("/node_mapAudioRange", OscServer::handle_via_translate),
    ("/node_mapRange", OscServer::handle_via_translate),
    ("/node_order", OscServer::handle_via_translate),
    ("/node_query", |s, _, m, f| {
        s.handle_node_query(Args::new(m), f)
    }),
    ("/node_run", OscServer::handle_via_translate),
    ("/node_set", OscServer::handle_via_translate),
    ("/node_setRange", OscServer::handle_via_translate),
    ("/node_setText", |s, _, m, f| {
        s.handle_node_set_text(Args::new(m), f)
    }),
    ("/node_trace", |s, _, m, _| {
        s.handle_node_trace(Args::new(m))
    }),
    ("/node_ugenCmd", OscServer::handle_via_translate),
    ("/plugin_closeEditor", |s, _, m, f| {
        s.handle_plugin_editor(Args::new(m), f, "/plugin_closeEditor")
    }),
    ("/plugin_event", OscServer::handle_via_translate),
    ("/plugin_loadState", |s, _, m, f| {
        s.handle_plugin_state(Args::new(m), f, true)
    }),
    ("/plugin_openEditor", |s, _, m, f| {
        s.handle_plugin_editor(Args::new(m), f, "/plugin_openEditor")
    }),
    ("/plugin_queryEditor", |s, _, m, f| {
        s.handle_plugin_editor(Args::new(m), f, "/plugin_queryEditor")
    }),
    ("/plugin_resizeEditor", |s, _, m, f| {
        s.handle_plugin_editor(Args::new(m), f, "/plugin_resizeEditor")
    }),
    ("/plugin_restart", |s, _, m, f| {
        s.handle_plugin_restart(Args::new(m), f)
    }),
    ("/plugin_saveState", |s, _, m, f| {
        s.handle_plugin_state(Args::new(m), f, false)
    }),
    ("/plugin_scan", |s, _, m, f| {
        s.handle_plugin_scan(Args::new(m), f)
    }),
    ("/sched_at", |s, _, m, f| s.handle_sched_at(Args::new(m), f)),
    ("/sched_atTransport", |s, _, m, f| {
        s.handle_sched_at_transport(Args::new(m), f)
    }),
    ("/sched_clear", |s, _, m, f| {
        s.handle_sched_clear(Args::new(m), f)
    }),
    ("/server_cmd", |s, _, m, f| {
        s.handle_server_cmd(Args::new(m), f)
    }),
    ("/server_dumpOsc", |s, _, m, f| {
        s.handle_server_dump_osc(Args::new(m), f)
    }),
    ("/server_errorMode", |s, _, m, _| {
        s.handle_server_error_mode(Args::new(m))
    }),
    ("/server_load", |s, _, _, f| {
        s.send_server_load(f);
        Ok(())
    }),
    ("/server_notify", |s, _, m, f| {
        s.handle_server_notify(Args::new(m), f)
    }),
    ("/server_profile", |s, _, m, f| {
        s.handle_server_profile(Args::new(m), f)
    }),
    ("/server_query", |s, _, _, f| {
        s.send_server_query(f);
        Ok(())
    }),
    ("/server_seed", |s, _, m, f| s.handle_server_seed(m, f)),
    ("/server_status", |s, _, _, f| {
        s.send_server_status(f);
        Ok(())
    }),
    ("/server_sync", |s, _, m, f| {
        s.handle_server_sync(Args::new(m), f)
    }),
    ("/server_verbosity", |s, _, m, f| {
        s.handle_server_verbosity(Args::new(m), f)
    }),
    ("/synth_forgetId", |s, _, m, f| {
        s.handle_synth_forget_id(Args::new(m), f)
    }),
    ("/synth_get", |s, addr, m, f| {
        s.handle_synth_get(Args::new(m), f, addr.ends_with("Range"))
    }),
    ("/synth_getRange", |s, addr, m, f| {
        s.handle_synth_get(Args::new(m), f, addr.ends_with("Range"))
    }),
    ("/synth_getText", |s, _, m, f| {
        s.handle_synth_get_text(Args::new(m), f)
    }),
    ("/synth_new", OscServer::handle_via_translate),
    ("/transport_chain", |s, _, m, f| {
        s.handle_transport_chain(Args::new(m), f)
    }),
    ("/transport_end", |s, _, m, f| {
        s.handle_transport_end(Args::new(m), f)
    }),
    ("/transport_fade", |s, _, m, f| {
        s.handle_transport_fade(Args::new(m), f)
    }),
    ("/transport_follow", |s, _, m, f| {
        s.handle_transport_follow(Args::new(m), f)
    }),
    ("/transport_group", |s, _, m, f| {
        s.handle_transport_group(Args::new(m), f)
    }),
    ("/transport_locate", |s, _, m, f| {
        s.handle_transport_locate(Args::new(m), f)
    }),
    ("/transport_locateSample", |s, _, m, f| {
        s.handle_transport_locate_sample(Args::new(m), f)
    }),
    ("/transport_loop", |s, _, m, f| {
        s.handle_transport_loop(Args::new(m), f)
    }),
    ("/transport_play", |s, _, m, f| {
        s.handle_transport_play(Args::new(m), f)
    }),
    ("/transport_query", |s, _, m, f| {
        s.handle_transport_query(Args::new(m), f)
    }),
    ("/transport_set", |s, _, m, f| {
        s.handle_transport(Args::new(m), f)
    }),
    ("/transport_stop", |s, _, m, f| {
        s.handle_transport_stop(Args::new(m), f)
    }),
    ("/ugen_query", |s, _, m, f| {
        s.handle_ugen_query(Args::new(m), f)
    }),
    ("/voices_map", OscServer::handle_via_translate),
    ("/voices_new", OscServer::handle_via_translate),
];

#[cfg(test)]
mod tests {
    use super::COMMANDS;

    /// The table is searched with `binary_search_by_key`, so an entry in the
    /// wrong place is not a style problem: the command becomes **unreachable**,
    /// answering `unknown command` while sitting right there in the list. A
    /// misfiled command is what this test was written for, and nothing
    /// else would have caught it -- the row exists, the handler compiles, and
    /// only the lookup fails.
    #[test]
    fn the_command_table_is_sorted() {
        let addrs: Vec<&str> = COMMANDS.iter().map(|(addr, _)| *addr).collect();
        for pair in addrs.windows(2) {
            assert!(
                pair[0] < pair[1],
                "{} must come before {} in the command table",
                pair[1],
                pair[0]
            );
        }
    }

    /// A duplicate would shadow silently: binary search finds one of the two
    /// and the other is dead code that still reads as wired up.
    #[test]
    fn no_command_is_listed_twice() {
        let mut addrs: Vec<&str> = COMMANDS.iter().map(|(addr, _)| *addr).collect();
        let before = addrs.len();
        addrs.sort_unstable();
        addrs.dedup();
        assert_eq!(before, addrs.len(), "a command is listed twice");
    }

    /// The offline renderer runs the commands of `BUFFER_JOBS` and the live
    /// server the rows of this table: a job in the list with no row would be
    /// offline-only.
    #[test]
    fn every_buffer_job_has_a_row() {
        for job in crate::osc::translate::BUFFER_JOBS {
            assert!(
                COMMANDS.iter().any(|(addr, _)| addr == job),
                "{job} is a buffer job with no row in the command table"
            );
        }
    }

    /// And the other way: a row the parse takes for a job is in the list, or
    /// the renderer would refuse it.
    #[test]
    fn every_parsed_buffer_command_is_a_buffer_job() {
        use crate::osc::translate::{BUFFER_JOBS, parse_buffer_msg};
        for (addr, _) in COMMANDS.iter().filter(|(a, _)| a.starts_with("/buffer_")) {
            let parsed = match parse_buffer_msg(addr, &[], &Vec::new(), 48_000.0) {
                Ok(_) => true,
                Err(e) => !e.contains("is not a buffer command"),
            };
            assert!(
                !parsed || BUFFER_JOBS.contains(addr),
                "{addr} parses as a buffer job and is missing from BUFFER_JOBS"
            );
        }
    }
}
