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
//!
//! **Notes are heard the same way**: a node of their own plays the event bus
//! what comes in is written on ([`Player`]) into a bus of its own, which is
//! then the track's input.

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

/// How many of the notes that come in one [`Player`] sounds at once.
const VOICES: usize = 32;

/// **What plays the notes that come in**, for a track of them.
#[derive(Clone, Debug, PartialEq)]
pub struct Player {
    /// The def.
    pub def: String,
    /// Whether one node of it plays every note, as a hosted plugin's does;
    /// otherwise each note is a voice of it.
    pub one_node: bool,
    /// How many channels it writes; none for a MIDI output, which is heard
    /// past the strips and has no level.
    pub channels: usize,
    /// The values its controls are given.
    pub controls: BTreeMap<String, f32>,
    /// The event bus it plays.
    pub notes: i32,
}

/// **One track's input**, metered and perhaps heard.
#[derive(Clone, Debug, PartialEq)]
pub struct Input {
    /// The track, by id.
    pub track: u64,
    /// The inputs, counted from the device's first; none where `player` is
    /// what it hears.
    pub inputs: Vec<usize>,
    /// What plays its notes, for a track of notes.
    pub player: Option<Player>,
    /// Whether it is heard.
    pub heard: bool,
    /// Whether it is heard as it comes, whatever an effect of another track
    /// makes late ([`Op::Live`]): one that is played by.
    pub live: bool,
    /// How wide its track is once it holds what comes in, where that is a
    /// sound: one channel wide and played on more, it is heard at the centre
    /// of the pan's law, as what is recorded of it will be.
    pub width: Option<usize>,
}

/// **What records and monitors for one editor**, and what it has made.
#[derive(Clone, Debug, Default)]
pub struct Recorder {
    /// The takes' lane, by its group's node, while they are written.
    lane: Option<i32>,
    /// Where they start, until they have ([`Self::started`]).
    starts: Option<u64>,
    /// The node ids the takes' synths have.
    nodes: Vec<i32>,
    /// The defs of the takes being written.
    defs: Vec<String>,
    /// How many takes it has written: what their defs are named by.
    written: u64,
    /// The defs of the inputs that went out.
    sent: Vec<String>,
    /// The inputs that stand, by their track.
    inputs: BTreeMap<u64, Standing>,
    /// The inputs' group is there.
    grouped: bool,
}

/// **An input as it stands**: its def, the ports it was given, and what plays
/// into it.
#[derive(Clone, Debug, PartialEq)]
struct Standing {
    def: String,
    ports: Ports,
    player: Option<Player>,
    /// Whether it has a meter.
    metered: bool,
    /// Whether it is heard as it comes.
    live: bool,
}

impl Standing {
    /// Whether it is heard through the server, and not out of a MIDI output.
    fn sounds(&self) -> bool {
        !self.def.is_empty()
    }

    /// Whether `now` is these nodes, told other values.
    fn stays(&self, now: &Standing) -> bool {
        let made = |s: &Standing| {
            let player = s.player.clone();
            player.map(|p| (p.def, p.one_node, p.channels, p.notes))
        };
        self.def == now.def && made(self) == made(now)
    }
}

/// Track `track`'s input heard as it comes, or in time with the rest.
fn heard_live(track: u64, live: bool) -> Op {
    let handle = input(track);
    Op::Live { handle, live }
}

/// The run of buses track `track`'s input writes its level on.
fn metered(track: u64) -> String {
    format!("{INPUTS}/{track}/meter")
}

/// The handle of track `track`'s input.
fn input(track: u64) -> String {
    format!("{INPUTS}/{track}")
}

/// The handle of what plays the notes of track `track`'s input.
fn player(track: u64) -> String {
    format!("{INPUTS}/{track}/player")
}

/// The handle of the bus it plays them into.
fn played(track: u64) -> String {
    format!("{INPUTS}/{track}/played")
}

/// The ports [`Player`] `of` is made with, on track `track`'s bus.
fn player_ports(track: u64, of: &Player) -> Ports {
    let mut ports: Ports = (of.controls.iter())
        .map(|(name, value)| (name.clone(), Port::from(*value)))
        .collect();
    if of.channels > 0 {
        let bus = played(track);
        ports.insert("out".into(), Port::Bus { bus, offset: 0 });
    }
    ports.insert("notes".into(), Port::from(of.notes as f32));
    ports
}

/// What makes the player and its bus, ahead of the input that reads them.
fn make_player(track: u64, of: &Player) -> impl Iterator<Item = Op> {
    let (handle, def, target) = (player(track), of.def.clone(), INPUTS.to_string());
    let ports = player_ports(track, of);
    let bus = (of.channels > 0).then(|| Op::AudioBus {
        handle: played(track),
        channels: of.channels,
    });
    let node = if of.one_node {
        Op::Synth {
            handle,
            def,
            target,
            ports,
        }
    } else {
        Op::Voices {
            handle,
            def,
            target,
            voices: VOICES,
            ports,
        }
    };
    bus.into_iter().chain([node])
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
        self.starts = Some(at);
        Ok(steps)
    }

    /// Where the takes asked for start, until they were said to have
    /// ([`Self::started`]).
    #[must_use]
    pub fn starts(&self) -> Option<u64> {
        self.starts
    }

    /// **The takes are being written**: the lane that made their synths is
    /// emptied, or a loop that comes round to it would ask for each again.
    pub fn started<M: Medium>(&mut self, medium: &mut M) -> Vec<Step> {
        let (Some(lane), Some(_)) = (self.lane, self.starts.take()) else {
            return Vec::new();
        };
        let data = EventLaneData::default().to_text();
        medium.apply_plain(vec![Op::LaneSet { lane, data }])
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
        self.starts = None;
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
    /// told what moved or freed. `meters` is how many channels a track's meter
    /// has. Their group goes at `place`, and each sounds on the buses `into`
    /// names for its track, from one on and how many, or on the device's
    /// outputs.
    ///
    /// **An input's level is on buses of its own** ([`Self::metered`]), which
    /// are what a view of the track reads while it stands: its strip goes on
    /// writing its own, and a bus with two writers reads as one or the other
    /// by when in a block it is looked at.
    #[allow(clippy::too_many_arguments)]
    pub fn hear<M: Medium>(
        &mut self,
        medium: &mut M,
        ids: &mut IdSpaces,
        place: &Place,
        inputs: &[Input],
        outputs: usize,
        meters: &dyn Fn(u64) -> usize,
        into: &dyn Fn(u64) -> Option<(i32, usize)>,
    ) -> Result<Vec<Step>, IdError> {
        let mut wanted: BTreeMap<u64, Standing> = BTreeMap::new();
        let (mut ops, mut made) = (Vec::new(), Vec::new());
        for one in inputs {
            let channels = match &one.player {
                Some(player) => player.channels,
                None => one.inputs.len(),
            };
            if channels == 0 {
                // a MIDI output is its player alone
                if one.player.is_some() && one.heard {
                    let standing = Standing {
                        def: String::new(),
                        ports: Ports::new(),
                        player: one.player.clone(),
                        metered: false,
                        live: false,
                    };
                    wanted.insert(one.track, standing);
                }
                continue;
            }
            let meters = meters(one.track);
            let into = into(one.track);
            let wide = (into.as_ref()).map_or_else(|| defs::width(outputs), |(_, wide)| *wide);
            let name = defs::input_name(channels, wide, meters);
            if !self.sent.contains(&name) {
                ops.extend([
                    Op::Def {
                        family: "synth".into(),
                        spec: defs::input_def(channels, wide, meters),
                    },
                    Op::Barrier,
                ]);
                self.sent.push(name.clone());
            }
            let amp = match one.width {
                _ if !one.heard => 0.0,
                Some(1) if into.is_some() && wide > 1 => std::f32::consts::FRAC_1_SQRT_2,
                _ => 1.0,
            };
            let mut ports = Ports::new();
            for k in 0..channels {
                let from = match &one.player {
                    Some(_) => Port::Bus {
                        bus: played(one.track),
                        offset: k,
                    },
                    None => Port::from((outputs + one.inputs[k]) as f32),
                };
                ports.insert(format!("in{k}"), from);
            }
            ports.insert("amp".into(), Port::from(amp));
            let level = match meters {
                0 => Port::from(0.0),
                _ => Port::Bus {
                    bus: metered(one.track),
                    offset: 0,
                },
            };
            ports.insert("level".into(), level);
            if let Some((bus, _)) = into {
                ports.insert("out".into(), Port::from(bus as f32));
            }
            let standing = Standing {
                def: name,
                ports,
                player: one.player.clone(),
                metered: meters > 0,
                live: one.heard && one.live,
            };
            if standing.metered
                && !self
                    .inputs
                    .get(&one.track)
                    .is_some_and(|h| h.stays(&standing))
            {
                made.push(Op::Bus {
                    handle: metered(one.track),
                    channels: 2 * meters,
                });
            }
            wanted.insert(one.track, standing);
        }
        if wanted == self.inputs {
            return Ok(Vec::new());
        }
        for (track, held) in &self.inputs {
            if wanted.get(track).is_some_and(|now| held.stays(now)) {
                continue;
            }
            if held.sounds() {
                ops.push(freed(&input(*track)));
            }
            if let Some(of) = &held.player {
                ops.push(freed(&player(*track)));
                if of.channels > 0 {
                    let handle = played(*track);
                    ops.push(Op::FreeBus { handle });
                }
            }
            if held.metered {
                let handle = metered(*track);
                ops.push(Op::FreeBus { handle });
            }
        }
        ops.extend(made);
        if !wanted.is_empty() && !self.grouped {
            ops.push(Op::Group {
                handle: INPUTS.into(),
                place: place.clone(),
            });
            self.grouped = true;
        }
        for (track, now) in &wanted {
            match self.inputs.get(track).filter(|held| held.stays(now)) {
                Some(held) => {
                    if held.live != now.live {
                        ops.push(heard_live(*track, now.live));
                    }
                    if held.ports != now.ports {
                        ops.push(Op::Set {
                            handle: input(*track),
                            ports: now.ports.clone(),
                        });
                    }
                    if let Some(of) = now.player.as_ref().filter(|_| held.player != now.player) {
                        ops.push(Op::Set {
                            handle: player(*track),
                            ports: player_ports(*track, of),
                        });
                    }
                }
                None => {
                    ops.extend(now.player.iter().flat_map(|of| make_player(*track, of)));
                    if now.sounds() {
                        ops.push(Op::Synth {
                            handle: input(*track),
                            def: now.def.clone(),
                            target: INPUTS.into(),
                            ports: now.ports.clone(),
                        });
                        if now.live {
                            ops.push(heard_live(*track, true));
                        }
                    }
                }
            }
        }
        if wanted.is_empty() && self.grouped {
            ops.push(freed(INPUTS));
            self.grouped = false;
        }
        self.inputs = wanted;
        medium.apply(ops, ids)
    }

    /// **Where the level of each input that stands is written**, in `medium`,
    /// by track: the first bus of a run as a track's own meter has.
    pub fn metered<M: Medium>(&self, medium: &M) -> BTreeMap<u64, i32> {
        (self.inputs.iter())
            .filter(|(_, held)| held.metered)
            .filter_map(|(track, _)| Some((*track, medium.bus(&metered(*track))?.0)))
            .collect()
    }

    /// **The nodes that sound each track's notes as they come in**, in
    /// `medium`, by track.
    pub fn players<M: Medium>(&self, medium: &M) -> Vec<(u64, i32)> {
        (self.inputs.iter())
            .filter(|(_, held)| held.player.is_some() && held.sounds())
            .filter_map(|(track, _)| Some((*track, medium.node(&player(*track))?)))
            .collect()
    }

    /// Frees all it made.
    pub fn clear<M: Medium>(
        &mut self,
        medium: &mut M,
        ids: &mut IdSpaces,
    ) -> Result<Vec<Step>, IdError> {
        let mut steps = self.close(medium, ids)?;
        steps.extend(self.hear(
            medium,
            ids,
            &Place::In(String::new()),
            &[],
            0,
            &|_| 0,
            &|_| None,
        )?);
        Ok(steps)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::apply::Applier;
    use clausters_core::wire::ids::{IdShare, ServerShape};

    /// **What comes in for a MIDI output goes to its node alone**: no bus, no
    /// input and no meter, and there only while it is heard.
    #[test]
    fn a_midi_output_hears_what_comes_in_with_no_strip() {
        let mut medium = Applier::new(crate::apply::Endpoint::default());
        let mut ids = IdSpaces::new(ServerShape::DEFAULT, IdShare::WHOLE);
        let stands = Op::Follow {
            handle: "g".into(),
            transport: 9,
        };
        medium.apply(vec![stands], &mut ids).unwrap();
        let mut recorder = Recorder::default();
        let input = |heard| Input {
            track: 1,
            inputs: Vec::new(),
            player: Some(Player {
                def: "midi_out:Rack".into(),
                one_node: true,
                channels: 0,
                controls: BTreeMap::new(),
                notes: 3,
            }),
            heard,
            live: false,
            width: None,
        };
        let mut hear = |inputs: &[Input]| -> Vec<String> {
            let after = Place::After("g".into());
            let steps = recorder.hear(&mut medium, &mut ids, &after, inputs, 2, &|_| 2, &|_| None);
            (steps.unwrap().iter())
                .map(|step| match step {
                    Step::Send(m) => m.addr.clone(),
                    other => format!("{other:?}"),
                })
                .collect()
        };
        assert_eq!(hear(&[input(true)]), ["/group_new", "/synth_new"]);
        assert!(hear(&[input(true)]).is_empty());
        assert_eq!(hear(&[input(false)]), ["/node_free", "/node_free"]);
        assert!(recorder.players(&medium).is_empty());
    }

    /// **What made the takes' synths is asked for once**: once they have
    /// started, a loop that comes round to it finds nothing to make.
    #[test]
    fn takes_that_started_are_not_made_again() {
        let (mut medium, mut ids) = (
            Applier::new(crate::apply::Endpoint::default()),
            IdSpaces::new(ServerShape::DEFAULT, IdShare::WHOLE),
        );
        let stands = Op::Follow {
            handle: "g".into(),
            transport: 9,
        };
        medium.apply(vec![stands], &mut ids).unwrap();
        let mut recorder = Recorder::default();
        assert!(recorder.started(&mut medium).is_empty());
        let take = TakeOut {
            inputs: vec![0],
            path: "/take.wav".into(),
        };
        let sets = |steps: &[Step]| -> Vec<bool> {
            (steps.iter())
                .filter_map(|step| match step {
                    Step::Send(m) if m.addr == "/lane_set" => {
                        Some(format!("{m:?}").contains("/synth_new"))
                    }
                    _ => None,
                })
                .collect()
        };
        let opened = recorder.open(&mut medium, &mut ids, 9, "g", 100, &[take], 2);
        assert_eq!(sets(&opened.unwrap()), [true]);
        assert_eq!(recorder.starts(), Some(100));
        assert_eq!(sets(&recorder.started(&mut medium)), [false]);
        assert!(recorder.writing() && recorder.starts().is_none());
        assert!(recorder.started(&mut medium).is_empty(), "once");
    }
}
