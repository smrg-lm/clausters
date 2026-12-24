//! **A track's inputs recorded, metered and heard**: the nodes that write
//! what a device captures into files while a transport rolls, and those that
//! let a player hear themselves.
//!
//! **A take starts on a sample of the transport.** Its synth is made by a
//! message on an event lane of the editor's own transport, at the sample the
//! recording begins at, so the file's first frame is that place of the
//! timeline whether the pass starts there, comes to it after a pre-roll or a
//! count, or was already rolling. From there the file is written without a
//! stop, past the transport's own: what was played against the last sample
//! heard is still on its way in ([`Recorder::close`] is called once it has
//! arrived), and what the file holds is read by arithmetic
//! (`clausters_document::multitrack::recording`).
//!
//! **An input is heard straight from the device's own buses**, at its track's
//! level and pan and past its effects and the master: a stopped transport
//! runs none of the track's nodes, and it is then that a level is set.

use std::collections::BTreeMap;

use clausters_core::events::event::render::Arg;
use clausters_core::events::event_lane::{EventLaneData, EventLaneMessage};
use clausters_core::graphs::recorder as defs;
use clausters_core::wire::ids::{IdError, IdSpaces, Space};

use crate::apply::{Medium, Step};
use crate::instance::{Op, Place, Port, Ports};

/// The group the takes are written in, which names their lane.
const TAKES: &str = "recorder";

/// The group the inputs are heard in.
const INPUTS: &str = "recorder/inputs";

/// **One file to write**: the device's inputs that are its channels, and
/// where it goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TakeOut {
    /// The inputs, counted from the device's first.
    pub inputs: Vec<usize>,
    /// The file.
    pub path: String,
}

/// **One track's input**, metered and perhaps heard.
#[derive(Clone, Debug, PartialEq)]
pub struct Input {
    /// The track, by id.
    pub track: u64,
    /// The inputs, counted from the device's first.
    pub inputs: Vec<usize>,
    /// Whether it is heard.
    pub heard: bool,
    /// The track's gain.
    pub gain: f64,
    /// The track's pan.
    pub pan: f64,
}

/// **What records and monitors for one editor**, and what it has made.
#[derive(Clone, Debug, Default)]
pub struct Recorder {
    /// The takes' lane, by its group's node, while they are written.
    lane: Option<i32>,
    /// The node ids the takes' synths have.
    nodes: Vec<i32>,
    /// The defs of the takes being written.
    defs: Vec<String>,
    /// How many takes it has written: what their defs are named by.
    written: u64,
    /// The defs of the inputs that went out.
    sent: Vec<String>,
    /// The inputs that stand: each track's def, and the ports it was given.
    inputs: BTreeMap<u64, (String, Ports)>,
    /// The inputs' group is there.
    grouped: bool,
}

/// The handle of track `track`'s input.
fn input(track: u64) -> String {
    format!("{INPUTS}/{track}")
}

fn freed(handle: &str) -> Op {
    Op::Free {
        handle: handle.into(),
        forget: Vec::new(),
    }
}

impl Recorder {
    /// Whether takes are being written.
    #[must_use]
    pub fn writing(&self) -> bool {
        self.lane.is_some()
    }

    /// **Readies `takes` to be written from sample `at` of `transport`**, on
    /// a device of `outputs` outputs: a def each, and a lane that makes their
    /// synths there. Their group goes before node `before`.
    #[allow(clippy::too_many_arguments)]
    pub fn open<M: Medium>(
        &mut self,
        medium: &mut M,
        ids: &mut IdSpaces,
        transport: i32,
        before: &str,
        at: u64,
        takes: &[TakeOut],
        outputs: usize,
    ) -> Result<Vec<Step>, IdError> {
        let mut steps = self.close(medium, ids)?;
        let mut ops = Vec::new();
        for take in takes {
            self.written += 1;
            let name = format!("recorder.take.{transport}.{}", self.written);
            let buses: Vec<usize> = take.inputs.iter().map(|input| outputs + input).collect();
            ops.push(Op::Def {
                family: "synth".into(),
                spec: defs::take_def(&name, &buses, &take.path),
            });
            self.defs.push(name);
            self.nodes.push(ids.alloc(Space::Nodes, 1)? as i32);
        }
        ops.extend([
            Op::Barrier,
            Op::Group {
                handle: TAKES.into(),
                place: Place::Before(before.into()),
            },
        ]);
        steps.extend(medium.apply(ops, ids)?);
        let Some(lane) = medium.node(TAKES) else {
            return Ok(steps);
        };
        // **an id of its own for each synth, and not one the server picks**: a
        // loop that comes round to the message again names a node that is
        // there, and is refused, so no file is ever opened twice
        let messages = self
            .defs
            .iter()
            .zip(&self.nodes)
            .map(|(def, node)| EventLaneMessage {
                position: at,
                addr: "/synth_new".into(),
                args: vec![
                    Arg::Str(def.clone()),
                    Arg::Int(*node),
                    Arg::Int(1),
                    Arg::Int(lane),
                ],
            })
            .collect();
        let data = EventLaneData {
            messages,
            ..EventLaneData::default()
        };
        steps.extend(medium.apply_plain(vec![
            Op::Lane {
                transport,
                lane,
                target: lane,
            },
            Op::LaneSet {
                lane,
                data: data.to_text(),
            },
        ]));
        self.lane = Some(lane);
        Ok(steps)
    }

    /// **The takes ended**: their synths freed, which closes their files.
    pub fn close<M: Medium>(
        &mut self,
        medium: &mut M,
        ids: &mut IdSpaces,
    ) -> Result<Vec<Step>, IdError> {
        let Some(lane) = self.lane.take() else {
            return Ok(Vec::new());
        };
        let names = std::mem::take(&mut self.defs);
        let steps = medium.apply(
            vec![Op::LaneFree { lane }, freed(TAKES), Op::FreeDef { names }],
            ids,
        )?;
        for node in self.nodes.drain(..) {
            ids.release(Space::Nodes, i64::from(node), 1)?;
        }
        Ok(steps)
    }

    /// **Meters and sounds `inputs`, and no other**: a node per track, made,
    /// told what moved or freed. `meter` is the run of buses a track's meter
    /// is on, and how many channels it has. Their group goes after node
    /// `after`, whose strips write the same meters: what comes in is what an
    /// armed track shows while it records, over a strip that plays nothing.
    #[allow(clippy::too_many_arguments)]
    pub fn hear<M: Medium>(
        &mut self,
        medium: &mut M,
        ids: &mut IdSpaces,
        after: &str,
        inputs: &[Input],
        outputs: usize,
        meter: &dyn Fn(u64) -> Option<(i32, usize)>,
    ) -> Result<Vec<Step>, IdError> {
        let mut wanted: BTreeMap<u64, (String, Ports)> = BTreeMap::new();
        let mut ops = Vec::new();
        for one in inputs.iter().filter(|one| !one.inputs.is_empty()) {
            let (level, meters) = meter(one.track).unwrap_or((0, 0));
            let name = defs::input_name(one.inputs.len(), outputs, meters);
            if !self.sent.contains(&name) {
                ops.extend([
                    Op::Def {
                        family: "synth".into(),
                        spec: defs::input_def(one.inputs.len(), outputs, meters),
                    },
                    Op::Barrier,
                ]);
                self.sent.push(name.clone());
            }
            let gain = if one.heard { one.gain } else { 0.0 };
            let (left, right) = defs::levels(one.inputs.len(), outputs, gain, one.pan);
            let mut ports = Ports::new();
            for (k, input) in one.inputs.iter().enumerate() {
                ports.insert(format!("in{k}"), Port::from((outputs + input) as f32));
            }
            ports.insert("amp0".into(), Port::from(left as f32));
            ports.insert("amp1".into(), Port::from(right as f32));
            ports.insert("level".into(), Port::from(level as f32));
            wanted.insert(one.track, (name, ports));
        }
        if wanted == self.inputs {
            return Ok(Vec::new());
        }
        for (track, (def, _)) in &self.inputs {
            if wanted.get(track).is_none_or(|(now, _)| now != def) {
                ops.push(freed(&input(*track)));
            }
        }
        if !wanted.is_empty() && !self.grouped {
            ops.push(Op::Group {
                handle: INPUTS.into(),
                place: Place::After(after.into()),
            });
            self.grouped = true;
        }
        for (track, (def, ports)) in &wanted {
            match self.inputs.get(track) {
                Some((was, held)) if was == def => {
                    if held != ports {
                        ops.push(Op::Set {
                            handle: input(*track),
                            ports: ports.clone(),
                        });
                    }
                }
                _ => ops.push(Op::Synth {
                    handle: input(*track),
                    def: def.clone(),
                    target: INPUTS.into(),
                    ports: ports.clone(),
                }),
            }
        }
        if wanted.is_empty() && self.grouped {
            ops.push(freed(INPUTS));
            self.grouped = false;
        }
        self.inputs = wanted;
        medium.apply(ops, ids)
    }

    /// Frees all it made.
    pub fn clear<M: Medium>(
        &mut self,
        medium: &mut M,
        ids: &mut IdSpaces,
    ) -> Result<Vec<Step>, IdError> {
        let mut steps = self.close(medium, ids)?;
        steps.extend(self.hear(medium, ids, "", &[], 0, &|_| None)?);
        Ok(steps)
    }
}
