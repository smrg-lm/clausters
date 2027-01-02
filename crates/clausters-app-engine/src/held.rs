//! **The engine's take readers, held by its application**: what an
//! application's members ask of an engine in its own process
//! ([`clausters_apps::editing::held::HeldEngine`]), answered over an
//! [`AppEngine`] with the take reader of [`crate::take`].
//!
//! Each reader a member sounds (an audio editor's file) has a [`TakeFeed`]:
//! a fed stream per channel and the thread that reads its list into them. A
//! list handed over again (an edit, an undo) is put in place in its feed,
//! and the readers fade into it from where they are; a list of another
//! length puts the buffers in the pool again at that length, over the same
//! streams, so the readers keep their rings.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use clausters_apps::editing::MemberId;
use clausters_apps::editing::held::{Came, HeldEngine};
use clausters_apps::takes::HeldTake;
use clausters_core::timing::tempomap::TempoMap;
use clausters_core::wire::ids::{IdError, IdSpaces, Space};
use clausters_document::multitrack::presets::{ByDef, Preset, Presets};
use clausters_editing::apply::Medium;

use crate::take::{Counts, Headers, PlacedRead, ReadList, TakeFeed, TakeRead};
use crate::{AppEngine, EngineMedium};
use clausters_apps::takes::HeldList;

/// One reader's reading: its feed, the buffers its readers play, and the list
/// it reads.
struct Reading {
    feed: TakeFeed,
    buffers: Vec<i32>,
    revision: u64,
    frames: u64,
    /// Times as fast as it was recorded.
    speed: f64,
}

/// **The take readers of an engine, in its application's process.**
pub struct Readers {
    engine: Arc<Mutex<AppEngine>>,
    headers: Headers,
    /// By member and the member's own name for the reader.
    readings: HashMap<(MemberId, u64), Reading>,
    /// What the nodes of the takes it reads fill at its rate, kept across
    /// the takes an edit hands it.
    counts: Arc<Counts>,
    /// The rate they were counted at.
    counted_at: f64,
    /// How many presets it kept, which the defs' stamp counts.
    presets_kept: u64,
}

impl std::fmt::Debug for Readers {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Readers")
            .field("files", &self.readings.len())
            .finish()
    }
}

impl Readers {
    /// The readers over `engine`, reading nothing yet.
    pub fn new(engine: Arc<Mutex<AppEngine>>) -> Readers {
        Readers {
            engine,
            headers: Headers::default(),
            readings: HashMap::new(),
            counts: Arc::default(),
            counted_at: 0.0,
            presets_kept: 0,
        }
    }

    fn engine(&self) -> std::sync::MutexGuard<'_, AppEngine> {
        self.engine.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Frees what `reading` put in the pool and gives its buffers back.
    fn free(&self, reading: Reading, ids: &mut IdSpaces) {
        let cmds = reading
            .buffers
            .iter()
            .map(|&bufnum| clausters::server::engine::Cmd::SetBuffer {
                index: bufnum as usize,
                buffer: None,
            })
            .collect();
        self.engine().push(cmds);
        for bufnum in reading.buffers {
            let _ = ids.release(Space::Buffers, i64::from(bufnum), 1);
        }
        // the feed's thread stops and is joined as it drops
        drop(reading.feed);
    }
}

/// Why a take has no buffers, in the words of who may give the engine more.
fn no_buffers(e: IdError) -> String {
    match e {
        IdError::Exhausted(_) => "out of buffers: close what is not needed, or choose more in \
                                  the preferences, under Audio engine"
            .into(),
        e => e.to_string(),
    }
}

impl HeldEngine for Readers {
    fn read_defs(&mut self, names: Option<&[String]>) {
        let mut engine = self.engine();
        match names {
            Some(names) => {
                let _ = engine.server.refresh_defs(names);
            }
            None => engine.server.refresh_store(),
        }
    }

    fn def_sends(
        &self,
        names: &[String],
    ) -> (Vec<clausters_core::wire::osc::OscMessage>, Vec<String>) {
        self.engine().server.def_sends(names)
    }

    fn defs(&self) -> Vec<serde_json::Value> {
        let engine = self.engine();
        let translator = engine.server.translator();
        translator
            .def_entries()
            .into_iter()
            .filter(|entry| !clausters_core::graphs::is_wiring(&entry.name))
            .map(|entry| {
                let mut row = entry.to_entry();
                row["controls"] = serde_json::to_value(
                    translator
                        .def_controls_named(&entry.name)
                        .unwrap_or_default(),
                )
                .unwrap_or_default();
                // a plugin's def, with what makes it again where it is missing
                if let Some(reference) = translator.plugin_reference(&entry.name) {
                    row["reference"] = serde_json::to_value(reference).unwrap_or_default();
                }
                row
            })
            .collect()
    }

    fn presets(&self) -> ByDef {
        Presets::over(&self.engine().server.data_folders())
            .map(|presets| presets.all())
            .unwrap_or_default()
    }

    fn keep_preset(&mut self, preset: &Preset) -> Result<(), String> {
        let presets = Presets::over(&self.engine().server.data_folders())
            .ok_or("the engine has no data folder to keep the preset in")?;
        presets
            .keep(preset)
            .map_err(|e| format!("the preset was not kept: {e}"))?;
        self.presets_kept += 1;
        Ok(())
    }

    fn medium(&mut self) -> Box<dyn Medium + Send> {
        Box::new(EngineMedium::new(Arc::clone(&self.engine)))
    }

    fn rate(&self) -> f64 {
        f64::from(self.engine().sample_rate())
    }

    fn outputs(&self) -> Option<usize> {
        Some(self.engine().channels())
    }

    fn take(
        &mut self,
        member: MemberId,
        take: &HeldTake,
        ids: &mut IdSpaces,
    ) -> Result<Vec<i32>, String> {
        let key = (member, take.reader);
        let channels = take.channels.max(1) as usize;
        // an engine booted again at another rate counts them again
        if self.counted_at != take.rate {
            self.counted_at = take.rate;
            self.counts = Arc::default();
        }
        let list: TakeRead = match &take.list {
            // read at its own rate, which the reading at a speed crosses
            HeldList::Parts(list) if take.speed != 1.0 => {
                let read = ReadList::over(list, list.rate, &mut self.headers, &self.counts)?;
                let read = read.heard_through(take.gain.clone());
                Arc::new(PlacedRead::at_speed(read, take.speed, take.rate)).into()
            }
            HeldList::Parts(list) => {
                ReadList::over(list, take.rate, &mut self.headers, &self.counts)
                    .map(|list| Arc::new(list.heard_through(take.gain.clone())))?
                    .into()
            }
            HeldList::Placed(list) => {
                PlacedRead::over(list, channels, &mut self.headers, &self.counts)
                    .map(Arc::new)?
                    .into()
            }
        };
        let frames = list.frames();
        // **in place of what plays**: read ahead into rings of its own, and
        // put there with what the application asks after it
        let ahead = (take.lands_on)
            .and_then(|transport| usize::try_from(transport).ok())
            .and_then(|transport| self.engine().read_ahead(transport, frames));
        // a take of another width is read anew, on buffers of its own
        let same_width = (self.readings.get(&key)).is_some_and(|r| r.feed.channels() == channels);
        if let Some(ahead) = ahead {
            let feed = TakeFeed::ahead(channels, list, ahead);
            self.engine().wait_for_take(&feed);
            let held = if same_width {
                None
            } else {
                self.readings.remove(&key)
            };
            if let Some(was) = held {
                self.free(was, ids);
            }
            let buffers = match self.readings.remove(&key) {
                Some(was) => was.buffers,
                None => AppEngine::alloc_take(channels, ids).map_err(no_buffers)?,
            };
            self.engine().install_take(&feed, frames, &buffers);
            self.readings.insert(
                key,
                Reading {
                    feed,
                    buffers: buffers.clone(),
                    revision: take.revision,
                    frames,
                    speed: take.speed,
                },
            );
            return Ok(buffers);
        }
        if !same_width && let Some(was) = self.readings.remove(&key) {
            self.free(was, ids);
        }
        let new = !self.readings.contains_key(&key);
        if new {
            let buffers = AppEngine::alloc_take(channels, ids).map_err(no_buffers)?;
            self.readings.insert(
                key,
                Reading {
                    feed: TakeFeed::start(channels),
                    buffers,
                    revision: take.revision,
                    frames,
                    speed: take.speed,
                },
            );
        }
        let engine = Arc::clone(&self.engine);
        let Some(reading) = self.readings.get_mut(&key) else {
            return Err("the take is not read".into());
        };
        // at another speed the readers change over where the transport is
        // recounted, in the batch that puts the take in the pool again
        let recounted = reading.speed != take.speed;
        if recounted {
            reading.feed.hand(list);
        } else {
            reading.feed.set(list);
        }
        if new || recounted || reading.frames != frames {
            let mut engine = engine.lock().unwrap_or_else(|e| e.into_inner());
            engine.install_take(&reading.feed, frames, &reading.buffers);
        }
        reading.revision = take.revision;
        reading.frames = frames;
        reading.speed = take.speed;
        Ok(reading.buffers.clone())
    }

    fn gather(&mut self) {
        self.engine().gather();
    }

    fn send_gathered(&mut self) {
        self.engine().send_gathered();
    }

    fn revision(&self, member: MemberId, reader: u64) -> Option<u64> {
        self.readings.get(&(member, reader)).map(|r| r.revision)
    }

    fn close(&mut self, member: MemberId, reader: u64, ids: &mut IdSpaces) {
        if let Some(reading) = self.readings.remove(&(member, reader)) {
            self.free(reading, ids);
        }
    }

    fn close_member(&mut self, member: MemberId, ids: &mut IdSpaces) {
        let gone: Vec<_> = self
            .readings
            .keys()
            .filter(|(m, _)| *m == member)
            .copied()
            .collect();
        for key in gone {
            if let Some(reading) = self.readings.remove(&key) {
                self.free(reading, ids);
            }
        }
    }

    fn control(&self, bus: usize) -> f32 {
        self.engine().reading().control(bus)
    }

    fn starved(&self) -> u64 {
        self.engine().handle().meters().starved()
    }

    fn rolling(&self, transport: i32) -> bool {
        usize::try_from(transport).is_ok_and(|t| self.engine().rolling(t))
    }

    fn open_input(&mut self) -> Result<usize, String> {
        self.engine().open_input()
    }

    fn inputs(&self) -> usize {
        self.engine().inputs()
    }

    fn round_trip(&self) -> u64 {
        self.engine().round_trip()
    }

    fn late(&self) -> u64 {
        self.engine().late()
    }

    fn midi_bus(&mut self, ids: &mut IdSpaces, only: Option<&str>) -> Option<i32> {
        self.engine().midi_bus(ids, only)
    }

    fn record_midi(
        &mut self,
        transport: i32,
        at: u64,
        only: Option<String>,
    ) -> Result<i64, String> {
        let transport = usize::try_from(transport).map_err(|e| e.to_string())?;
        self.engine().record_midi(transport, at, only)
    }

    fn recorded_midi(&mut self, id: i64, tempo: &TempoMap, lead: u64) -> Result<Vec<u8>, String> {
        self.engine().recorded_midi(id, tempo, lead)
    }

    fn midi_since(&self, id: i64, n: usize) -> Option<Came> {
        let came = self.engine().midi_since(id, n)?;
        Some(Came {
            now: came.now,
            messages: came.messages,
        })
    }

    fn drop_midi(&mut self, id: i64) {
        self.engine().drop_midi(id);
    }

    fn clock(&self) -> u64 {
        self.engine().handle().current_samples()
    }

    fn position(&self, transport: i32) -> Option<u64> {
        usize::try_from(transport)
            .ok()
            .map(|t| self.engine().transport_position(t))
    }

    fn unfound(&mut self, transport: i32) -> Vec<String> {
        usize::try_from(transport).map_or_else(|_| Vec::new(), |t| self.engine().take_unfound(t))
    }

    fn tree_revision(&self) -> u64 {
        self.engine().tree_revision()
    }

    fn def_stamp(&self) -> u64 {
        self.engine().def_stamp().wrapping_add(self.presets_kept)
    }

    fn make_plugin_def(
        &mut self,
        name: &str,
        reference: &clausters_core::graphs::plugin_catalog::PluginReference,
    ) {
        use clausters_core::wire::osc::{OscPacket, encode};
        let message = reference.def_send(name);
        if let Ok(bytes) = encode(&OscPacket::Message(message)) {
            self.engine().serve_local(&bytes, crate::OWN_TAG);
        }
    }

    fn open_plugin_editor(&mut self, node: i32) -> Result<(), String> {
        self.engine().open_plugin_editor(node);
        Ok(())
    }

    fn plugin_state(&mut self, node: i32) -> Result<Vec<u8>, String> {
        self.engine().plugin_state(node)
    }

    fn load_plugin_state(
        &mut self,
        node: i32,
        state: &[u8],
        values: &std::collections::BTreeMap<String, f64>,
    ) -> bool {
        self.engine().load_plugin_state(node, state, values)
    }

    fn plugin_news(&mut self) -> clausters_apps::editing::held::PluginNews {
        self.engine().take_plugin_news()
    }

    fn settle_freed(&mut self) {
        self.engine
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .settle_freed();
    }
}
