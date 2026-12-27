//! **A MIDI file written again with what a reader changed in it**, and
//! everything else as it was.
//!
//! A reader of a file takes the notes, the streams (a controller, a bend, a
//! pressure), the programs and the tempo, and no file is only that: its tracks
//! and their names, its markers, lyrics and signatures, its system exclusive
//! messages, its registered and non-registered parameters, its resolution.
//! Writing the file anew from what was read loses all of it. So the file is
//! merged instead: what it plays is said twice, **as it was read and as it is
//! now**, both written by the one writer, and only the difference between the
//! two is carried into it.
//!
//! - **A note** goes or comes whole. One that comes goes to the track whose
//!   note is nearest to it on its channel, so a note moved or transposed stays
//!   where it was.
//! - **A stream that changed** is replaced whole, in the track it was in: the
//!   messages of one are each other's context, and a repeated value left
//!   behind would cut a curve drawn over it.
//! - **A track nothing was changed in is copied byte for byte**, and so is a
//!   chunk that is no track.
//!
//! A file whose ticks are too coarse for what was changed in it is made finer
//! first ([`finer_smf`], [`finer_clip`]): every tick of it a whole number of
//! the new ones, so nothing of it moves.
//!
//! A file played by other messages than the ones read back from it (an MPE
//! zone, whose channels a writer gives out) has what it plays taken out whole
//! and written from what it is now, what it does not play left as it was.

use std::collections::{HashMap, HashSet, VecDeque};

use clausters_core::wire::midi::{Message as Voice, data_len};
use midly::live::LiveEvent;
use midly::{Format, Header, MetaMessage, Smf, Timing, TrackEvent, TrackEventKind};

use crate::{Marks, MeterMark, TempoMark, key_event, ump_words};

/// What a message is to a merge.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Class {
    /// A note's start, on a channel and a key.
    On(u8, u8),
    /// A note's end.
    Off(u8, u8),
    /// A value that holds until the next of its kind: the channel and what it
    /// is of.
    Stream(u8, u32),
    /// A controller that addresses a parameter or carries its value.
    Parameter(u8),
    /// A message that is whole by itself (a program), and its channel.
    Once(u8),
    /// The tempo, from here on.
    Tempo,
    /// The meter, from here on.
    Meter,
    /// The key signature, from here on.
    Key,
}

impl Class {
    fn channel(self) -> Option<u8> {
        match self {
            Class::On(c, _)
            | Class::Off(c, _)
            | Class::Stream(c, _)
            | Class::Parameter(c)
            | Class::Once(c) => Some(c),
            Class::Tempo | Class::Meter | Class::Key => None,
        }
    }
}

/// A message of either kind of file, as far as a merge reads one.
trait Said: Clone + PartialEq {
    /// What it is, or `None` for what no reader takes.
    fn class(&self) -> Option<Class>;
    /// The parameter its channel's data is from then on, or that it carries
    /// data, for a message that is of a parameter's.
    fn parameter(&self) -> Option<Parameter>;
}

/// A controller of a parameter's, read.
#[derive(Clone, Copy, Debug)]
enum Parameter {
    /// The registered parameter's high or low number, or a non-registered
    /// one's, which selects another.
    High(u8),
    Low(u8),
    Other,
    Data,
}

/// **Whether the file sets no parameter but the ones a reader takes** (a bend
/// range, an MPE zone): only then can they be written again from what it is
/// now.
fn only_read_parameters<'a, M: Said + 'a>(
    messages: impl Iterator<Item = &'a M>,
    channel: Option<u8>,
) -> bool {
    let mut selected: HashMap<u8, (u8, u8)> = HashMap::new();
    for message in messages {
        let Some(Class::Parameter(on)) = message.class() else {
            continue;
        };
        if channel.is_some_and(|c| c != on) {
            continue;
        }
        let at = selected.entry(on).or_insert((127, 127));
        match message.parameter() {
            Some(Parameter::High(n)) => at.0 = n,
            Some(Parameter::Low(n)) => at.1 = n,
            Some(Parameter::Other) => return false,
            Some(Parameter::Data) if !matches!(*at, (0, 0) | (0, 6) | (127, 127)) => return false,
            _ => {}
        }
    }
    true
}

/// A note, its two messages paired.
#[derive(Clone, Debug)]
struct Note<M> {
    channel: u8,
    key: u8,
    start: u32,
    end: Option<u32>,
    on: M,
    off: Option<M>,
    /// Where its messages are in the list they were read from.
    at: (usize, Option<usize>),
}

/// The notes of a list of messages in the order of their ticks, each end the
/// oldest open start's on its channel and key, as every reader pairs them.
fn notes<'a, M: Said + 'a>(list: impl Iterator<Item = (u32, usize, &'a M)>) -> Vec<Note<M>> {
    let mut open: HashMap<(u8, u8), VecDeque<usize>> = HashMap::new();
    let mut out: Vec<Note<M>> = Vec::new();
    for (tick, index, message) in list {
        match message.class() {
            Some(Class::On(channel, key)) => {
                open.entry((channel, key)).or_default().push_back(out.len());
                out.push(Note {
                    channel,
                    key,
                    start: tick,
                    end: None,
                    on: message.clone(),
                    off: None,
                    at: (index, None),
                });
            }
            Some(Class::Off(channel, key)) => {
                if let Some(note) = open.get_mut(&(channel, key)).and_then(VecDeque::pop_front) {
                    out[note].end = Some(tick);
                    out[note].off = Some(message.clone());
                    out[note].at.1 = Some(index);
                }
            }
            _ => {}
        }
    }
    out
}

/// **One track of the file**, as a merge sees it: each message at its tick,
/// `None` for what no reader takes, which is never touched.
type Track<M> = Vec<(u32, Option<M>)>;

/// What is done to a track: which of its messages go, and what comes.
#[derive(Debug)]
struct Patch<M> {
    gone: HashSet<usize>,
    comes: Vec<Comes<M>>,
}

/// A message that comes to a track.
#[derive(Clone, Debug)]
struct Comes<M> {
    tick: u32,
    message: M,
    /// Whether it ends a note no longer than a tick, and so goes after its
    /// start and not before what starts there.
    late: bool,
}

impl<M> Default for Patch<M> {
    fn default() -> Self {
        Patch {
            gone: HashSet::new(),
            comes: Vec::new(),
        }
    }
}

impl<M> Patch<M> {
    fn is_empty(&self) -> bool {
        self.gone.is_empty() && self.comes.is_empty()
    }

    fn put(&mut self, tick: u32, message: M, late: bool) {
        self.comes.push(Comes {
            tick,
            message,
            late,
        });
    }
}

/// Where each note of the file is, to say which track one that comes is
/// nearest to.
struct Places {
    /// By channel and by tick: the tick, the key and the track.
    of: HashMap<u8, Vec<(u32, u8, usize)>>,
    all: Vec<(u32, u8, usize)>,
}

impl Places {
    fn new<M>(tracks: &[Vec<Note<M>>]) -> Self {
        let mut of: HashMap<u8, Vec<(u32, u8, usize)>> = HashMap::new();
        let mut all = Vec::new();
        for (track, notes) in tracks.iter().enumerate() {
            for note in notes {
                of.entry(note.channel)
                    .or_default()
                    .push((note.start, note.key, track));
                all.push((note.start, note.key, track));
            }
        }
        for list in of.values_mut() {
            list.sort_unstable();
        }
        all.sort_unstable();
        Places { of, all }
    }

    /// The nearest note's track among `list`, in time and then in pitch.
    fn nearest(list: &[(u32, u8, usize)], tick: u32, key: u8) -> Option<usize> {
        let at = list.partition_point(|(t, ..)| *t < tick);
        // the ticks on both sides, every note that starts on either
        let after = list.get(at).map(|(t, ..)| *t);
        let before = at.checked_sub(1).map(|i| list[i].0);
        let near = |t: u32| t.abs_diff(tick);
        let best = match (before, after) {
            (Some(a), Some(b)) if near(a) < near(b) => a,
            (_, Some(b)) => b,
            (Some(a), None) => a,
            (None, None) => return None,
        };
        let from = list.partition_point(|(t, ..)| *t < best);
        list[from..]
            .iter()
            .take_while(|(t, ..)| *t == best)
            .min_by_key(|(_, k, _)| k.abs_diff(key))
            .map(|(.., track)| *track)
    }

    /// The track a note goes to: the nearest note's of its channel (a
    /// zone's channels are given out, and say nothing), or of any.
    fn note(&self, channel: Option<u8>, tick: u32, key: u8) -> usize {
        channel
            .and_then(|c| self.of.get(&c))
            .and_then(|list| Self::nearest(list, tick, key))
            .or_else(|| Self::nearest(&self.all, tick, key))
            .unwrap_or(0)
    }

    /// The track what is of a channel goes to.
    fn channel(&self, channel: u8) -> usize {
        self.of
            .get(&channel)
            .unwrap_or(&self.all)
            .first()
            .map_or(0, |(.., track)| *track)
    }
}

/// **What is done to each track of `file`** so that what it plays goes from
/// `before` to `after`, both as one writer says them.
///
/// # Errors
/// A file that cannot be told it without losing something: why.
fn patches<M: Said>(
    file: &[Track<M>],
    before: &[(u32, M)],
    after: &[(u32, M)],
) -> Result<Vec<Patch<M>>, String> {
    let held: Vec<Vec<Note<M>>> = file
        .iter()
        .map(|track| {
            let said = track.iter().enumerate();
            notes(said.filter_map(|(i, (t, m))| m.as_ref().map(|m| (*t, i, m))))
        })
        .collect();
    let places = Places::new(&held);
    match difference(file, &held, &places, before, after)? {
        Some(patches) => Ok(patches),
        None => whole(file, &places, before, after),
    }
}

/// The difference alone, or `None` when the file says what was read from it
/// with other messages.
fn difference<M: Said>(
    file: &[Track<M>],
    held: &[Vec<Note<M>>],
    places: &Places,
    before: &[(u32, M)],
    after: &[(u32, M)],
) -> Result<Option<Vec<Patch<M>>>, String> {
    let mut patches: Vec<Patch<M>> = file.iter().map(|_| Patch::default()).collect();

    // -- the notes
    let listed = |list: &[(u32, M)]| {
        notes(list.iter().enumerate().map(|(i, (t, m))| (*t, i, m)))
            .into_iter()
            .map(Some)
            .collect::<Vec<_>>()
    };
    let (mut goes, mut comes) = (listed(before), listed(after));
    let place = |n: &Note<M>| (n.channel, n.key, n.start, n.end);
    let mut same: HashMap<_, Vec<usize>> = HashMap::new();
    for (i, note) in goes.iter().enumerate() {
        let note = note.as_ref().expect("a note just listed");
        same.entry(place(note)).or_default().push(i);
    }
    for note in &mut comes {
        let Some(now) = note.as_ref() else { continue };
        if let Some(there) = same.get_mut(&place(now))
            && let Some(at) =
                (there.iter()).position(|i| goes[*i].as_ref().is_some_and(|was| was.on == now.on))
        {
            goes[there.remove(at)] = None;
            *note = None;
        }
    }
    let mut starts: HashMap<(u8, u8, u32), Vec<(usize, usize)>> = HashMap::new();
    for (track, notes) in held.iter().enumerate() {
        for (i, note) in notes.iter().enumerate() {
            starts
                .entry((note.channel, note.key, note.start))
                .or_default()
                .push((track, i));
        }
    }
    for note in goes.iter().flatten() {
        let Some(there) = starts.get_mut(&(note.channel, note.key, note.start)) else {
            return Ok(None);
        };
        // the one that ends with it, of several that start there
        let at = (there.iter())
            .position(|(t, i)| {
                let own = &held[*t][*i];
                own.on == note.on && (own.end == note.end || own.end.is_none())
            })
            .or_else(|| there.iter().position(|(t, i)| held[*t][*i].on == note.on))
            // a level finer than a reader takes
            .or_else(|| there.iter().position(|(t, i)| held[*t][*i].end == note.end));
        let Some(at) = at else { return Ok(None) };
        let (track, i) = there.remove(at);
        let (on, off) = held[track][i].at;
        patches[track].gone.insert(on);
        patches[track].gone.extend(off);
    }
    for note in comes.iter().flatten() {
        let track = places.note(Some(note.channel), note.start, note.key);
        let patch = &mut patches[track];
        patch.put(note.start, note.on.clone(), false);
        if let (Some(end), Some(off)) = (note.end, &note.off) {
            patch.put(end, off.clone(), end == note.start);
        }
    }

    // -- what holds until the next of its kind: whole, when it changed
    let streams = |list: &[(u32, M)]| {
        let mut out: Vec<(Class, Vec<(u32, M)>)> = Vec::new();
        for (tick, message) in list {
            let class = match message.class() {
                Some(
                    class @ (Class::Stream(..)
                    | Class::Parameter(_)
                    | Class::Tempo
                    | Class::Meter
                    | Class::Key),
                ) => class,
                _ => continue,
            };
            match out.iter_mut().find(|(c, _)| *c == class) {
                Some((_, said)) => said.push((*tick, message.clone())),
                None => out.push((class, vec![(*tick, message.clone())])),
            }
        }
        out
    };
    let (were, are) = (streams(before), streams(after));
    let of = |list: &[(Class, Vec<(u32, M)>)], class: Class| {
        list.iter()
            .find(|(c, _)| *c == class)
            .map_or_else(Vec::new, |(_, said)| said.clone())
    };
    let mut classes: Vec<Class> = were.iter().map(|(c, _)| *c).collect();
    classes.extend(
        are.iter()
            .map(|(c, _)| *c)
            .filter(|c| of(&were, *c).is_empty()),
    );
    for class in classes {
        let now = of(&are, class);
        if of(&were, class) == now {
            continue;
        }
        if let Class::Parameter(channel) = class {
            let said = file.iter().flatten().filter_map(|(_, m)| m.as_ref());
            if !only_read_parameters(said, Some(channel)) {
                return Err("the parameters it sets".into());
            }
        }
        let mut home = None;
        for (track, messages) in file.iter().enumerate() {
            for (i, (_, message)) in messages.iter().enumerate() {
                if message.as_ref().and_then(Said::class) == Some(class) {
                    patches[track].gone.insert(i);
                    home.get_or_insert(track);
                }
            }
        }
        let home = home.unwrap_or_else(|| class.channel().map_or(0, |c| places.channel(c)));
        for (tick, message) in now {
            patches[home].put(tick, message, false);
        }
    }

    // -- the rest, each whole by itself
    let once = |list: &[(u32, M)]| -> Vec<(u32, M)> {
        list.iter()
            .filter(|(_, m)| matches!(m.class(), Some(Class::Once(_))))
            .cloned()
            .collect()
    };
    let (mut goes, mut comes) = (once(before), once(after));
    comes.retain(|said| match goes.iter().position(|was| was == said) {
        Some(at) => {
            goes.remove(at);
            false
        }
        None => true,
    });
    let mut home = HashMap::new();
    for (tick, message) in goes {
        let class = message.class();
        let found = file.iter().enumerate().find_map(|(track, messages)| {
            let from = messages.partition_point(|(t, _)| *t < tick);
            (from..messages.len())
                .take_while(|i| messages[*i].0 == tick)
                .find(|i| {
                    messages[*i].1.as_ref().and_then(Said::class) == class
                        && !patches[track].gone.contains(i)
                })
                .map(|i| (track, i))
        });
        let Some((track, i)) = found else {
            return Ok(None);
        };
        patches[track].gone.insert(i);
        home.insert(class.and_then(Class::channel), track);
    }
    for (tick, message) in comes {
        let channel = message.class().and_then(Class::channel);
        let track = home
            .get(&channel)
            .copied()
            .unwrap_or_else(|| places.channel(channel.unwrap_or(0)));
        patches[track].put(tick, message, false);
    }
    Ok(Some(patches))
}

/// **What the file plays taken out and written from what it is now**, the
/// rest left: each note in the track of the nearest it had.
fn whole<M: Said>(
    file: &[Track<M>],
    places: &Places,
    before: &[(u32, M)],
    after: &[(u32, M)],
) -> Result<Vec<Patch<M>>, String> {
    let changed = |class: Class| {
        let of = |list: &[(u32, M)]| -> Vec<(u32, M)> {
            let is = |m: &M| m.class() == Some(class);
            list.iter().filter(|(_, m)| is(m)).cloned().collect()
        };
        of(before) != of(after)
    };
    let (tempo, meter) = (changed(Class::Tempo), changed(Class::Meter));
    let key = changed(Class::Key);
    let plays = |m: &M| match m.class() {
        Some(Class::Tempo) => tempo,
        Some(Class::Meter) => meter,
        Some(Class::Key) => key,
        class => class.is_some(),
    };
    let said = file.iter().flatten().filter_map(|(_, m)| m.as_ref());
    if !only_read_parameters(said, None) {
        return Err("the parameters it sets".into());
    }
    let mut patches: Vec<Patch<M>> = (file.iter())
        .map(|track| Patch {
            gone: (track.iter().enumerate())
                .filter(|(_, (_, m))| m.as_ref().is_some_and(plays))
                .map(|(i, _)| i)
                .collect(),
            comes: Vec::new(),
        })
        .collect();
    let mut home: Vec<Option<(usize, bool)>> = vec![None; after.len()];
    for note in notes(after.iter().enumerate().map(|(i, (t, m))| (*t, i, m))) {
        let track = places.note(None, note.start, note.key);
        home[note.at.0] = Some((track, false));
        if let Some(off) = note.at.1 {
            home[off] = Some((track, note.end == Some(note.start)));
        }
    }
    let first = places.all.first().map_or(0, |(.., track)| *track);
    for ((tick, message), home) in after.iter().zip(home).filter(|((_, m), _)| plays(m)) {
        let (track, late) = match message.class() {
            Some(Class::Tempo | Class::Meter | Class::Key) => (0, false),
            _ => home.unwrap_or((first, false)),
        };
        patches[track].put(*tick, message.clone(), late);
    }
    Ok(patches)
}

/// **A track with its patch carried out**: what stays in its order, and what
/// comes at its tick where it does what it says -- an end and a tempo before
/// what sounds there, a value before the note it is for, a start after what
/// was there. `item` is each thing of the track by its number, and `said` a
/// message as one.
fn patched<M: Said, T>(
    track: &Track<M>,
    mut patch: Patch<M>,
    mut item: impl FnMut(usize) -> T,
    mut said: impl FnMut(&M) -> Option<T>,
) -> Vec<(u32, T)> {
    // stable: what one writer said at a tick keeps its order
    patch.comes.sort_by_key(|come| come.tick);
    let mut comes = patch.comes.iter().peekable();
    let mut out = Vec::with_capacity(track.len() + patch.comes.len());
    let mut at = 0;
    while at < track.len() || comes.peek().is_some() {
        let tick = match (track.get(at), comes.peek()) {
            (Some((a, _)), Some(b)) => (*a).min(b.tick),
            (Some((a, _)), None) => *a,
            (None, Some(b)) => b.tick,
            (None, None) => break,
        };
        let from = at;
        while track.get(at).is_some_and(|(t, _)| *t == tick) {
            at += 1;
        }
        let mut here: [Vec<&M>; 5] = Default::default();
        while let Some(come) = comes.next_if(|come| come.tick == tick) {
            let order = match come.message.class() {
                Some(Class::Tempo | Class::Meter | Class::Key) => 0,
                Some(Class::Off(..)) if come.late => 4,
                Some(Class::Off(..)) => 1,
                Some(Class::On(..)) => 3,
                _ => 2,
            };
            here[order].push(&come.message);
        }
        let class = |i: usize| track[i].1.as_ref().and_then(Said::class);
        let there: Vec<usize> = (from..at).filter(|i| !patch.gone.contains(i)).collect();
        let lead = (there.iter())
            .take_while(|i| track[**i].1.is_none())
            .count();
        // a value goes before the note it is for, and a bank before its
        // program
        let value = (there.iter().skip(lead))
            .position(|i| matches!(class(*i), Some(Class::On(..) | Class::Once(_))))
            .map_or(there.len(), |n| lead + n);
        let mut put = |list: &[&M], out: &mut Vec<(u32, T)>| {
            out.extend(list.iter().filter_map(|m| said(m)).map(|m| (tick, m)));
        };
        // a track's own first things (its name, its signatures) stay first
        out.extend(there[..lead].iter().map(|i| (tick, item(*i))));
        put(&here[0], &mut out);
        put(&here[1], &mut out);
        out.extend(there[lead..value].iter().map(|i| (tick, item(*i))));
        put(&here[2], &mut out);
        out.extend(there[value..].iter().map(|i| (tick, item(*i))));
        put(&here[3], &mut out);
        put(&here[4], &mut out);
    }
    out
}

// ---- a Standard MIDI File ----

/// A message of a Standard MIDI File that a reader takes.
#[derive(Clone, Debug, PartialEq)]
enum SmfSaid {
    Voice(Vec<u8>),
    Tempo(u32),
    Meter(MeterMark),
    Key(i8),
}

/// The controllers that select a parameter and carry its value.
const PARAMETER_CCS: [u8; 6] = [6, 38, 98, 99, 100, 101];

impl Said for SmfSaid {
    fn class(&self) -> Option<Class> {
        let bytes = match self {
            SmfSaid::Voice(bytes) => bytes,
            SmfSaid::Tempo(_) => return Some(Class::Tempo),
            SmfSaid::Meter(_) => return Some(Class::Meter),
            SmfSaid::Key(_) => return Some(Class::Key),
        };
        Some(match Voice::parse(bytes)?.played() {
            Voice::NoteOn { channel, key, .. } => Class::On(channel, key),
            Voice::NoteOff { channel, key, .. } => Class::Off(channel, key),
            Voice::Control {
                channel,
                controller,
                ..
            } if PARAMETER_CCS.contains(&controller) => Class::Parameter(channel),
            Voice::Control {
                channel,
                controller,
                ..
            } => Class::Stream(channel, u32::from(controller)),
            Voice::Bend { channel, .. } => Class::Stream(channel, 0x100),
            Voice::Pressure { channel, .. } => Class::Stream(channel, 0x101),
            Voice::PolyPressure { channel, key, .. } => {
                Class::Stream(channel, 0x200 | u32::from(key))
            }
            Voice::Program { channel, .. } => Class::Once(channel),
        })
    }

    fn parameter(&self) -> Option<Parameter> {
        let SmfSaid::Voice(bytes) = self else {
            return None;
        };
        let Some(Voice::Control {
            controller, value, ..
        }) = Voice::parse(bytes)
        else {
            return None;
        };
        Some(match controller {
            101 => Parameter::High(value),
            100 => Parameter::Low(value),
            98 | 99 => Parameter::Other,
            6 | 38 => Parameter::Data,
            _ => return None,
        })
    }
}

/// **What a Standard MIDI File plays**, as a sequence writes it: the
/// channel-voice messages at their ticks, in order, the tempo, and its markers,
/// its meters and its key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Played<'a> {
    pub events: &'a [(u32, Vec<u8>)],
    pub tempo: &'a [TempoMark],
    pub marks: &'a Marks,
}

impl Played<'_> {
    fn said(&self) -> Vec<(u32, SmfSaid)> {
        let tempo = (self.tempo.iter()).map(|m| (m.tick, SmfSaid::Tempo(m.micros)));
        let meters = (self.marks.meters.iter()).map(|m| (m.tick, SmfSaid::Meter(*m)));
        let key = (self.marks.key.iter()).map(|fifths| (0, SmfSaid::Key(*fifths)));
        let events = (self.events.iter()).map(|(t, b)| (*t, SmfSaid::Voice(b.clone())));
        let mut said: Vec<_> = tempo.chain(key).chain(meters).chain(events).collect();
        said.sort_by_key(|(tick, _)| *tick);
        said
    }
}

/// A chunk of a file: its name and where its body is.
type Chunk = ([u8; 4], std::ops::Range<usize>);

/// The chunks of a file.
fn chunks(bytes: &[u8]) -> Result<Vec<Chunk>, String> {
    let mut out = Vec::new();
    let mut at = 0;
    while at + 8 <= bytes.len() {
        let name = [bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]];
        let size = [bytes[at + 4], bytes[at + 5], bytes[at + 6], bytes[at + 7]];
        let from = at + 8;
        let to = from + u32::from_be_bytes(size) as usize;
        if to > bytes.len() {
            return Err("it is cut short".into());
        }
        out.push((name, from..to));
        at = to;
    }
    if at != bytes.len() {
        return Err("what follows its last track".into());
    }
    Ok(out)
}

/// **The Standard MIDI File at `times` its resolution**: the same file, each
/// tick `times` ticks.
///
/// # Errors
/// When it does not read whole, or no file has that resolution.
pub fn finer_smf(original: &[u8], times: u16) -> Result<Vec<u8>, String> {
    let smf = Smf::parse(original).map_err(|e| format!("not a MIDI file: {e}"))?;
    let chunks = chunks(original)?;
    let tracks = chunks.iter().filter(|(name, _)| name == b"MTrk").count();
    let resolution = match smf.header.timing {
        Timing::Metrical(ppq) => ppq.as_int().checked_mul(times).filter(|n| *n < 0x8000),
        Timing::Timecode(..) => None,
    };
    let Some(resolution) = resolution.filter(|_| tracks == smf.tracks.len()) else {
        return Err("a resolution no file has".into());
    };
    let mut out = Vec::with_capacity(original.len());
    let mut tracks = smf.tracks.iter();
    let mut at = 0;
    for (name, body) in chunks {
        match &name {
            b"MTrk" => {
                let finer = tracks.next().into_iter().flatten().map(|event| {
                    let delta = u64::from(event.delta.as_int()) * u64::from(times);
                    Some(TrackEvent {
                        delta: u32::try_from(delta).ok().filter(|d| *d < 1 << 28)?.into(),
                        kind: event.kind,
                    })
                });
                let track: Option<Vec<TrackEvent>> = finer.collect();
                out.extend(alone(track.ok_or("a wait no file holds")?)?);
            }
            b"MThd" if body.len() >= 6 => {
                out.extend_from_slice(&original[at..body.start + 4]);
                out.extend_from_slice(&resolution.to_be_bytes());
                out.extend_from_slice(&original[body.start + 6..body.end]);
            }
            _ => out.extend_from_slice(&original[at..body.end]),
        }
        at = body.end;
    }
    Ok(out)
}

/// The chunk of a track.
fn alone(track: Vec<TrackEvent>) -> Result<Vec<u8>, String> {
    let smf = Smf {
        header: Header::new(Format::SingleTrack, Timing::Metrical(96.into())),
        tracks: vec![track],
    };
    let mut file = Vec::new();
    smf.write(&mut file).map_err(|e| e.to_string())?;
    // past the header's chunk, which the file has its own of
    Ok(file.split_off(14))
}

/// **The Standard MIDI File `original` with what it plays gone from `before`
/// to `after`** (see the module), both at the file's own resolution.
///
/// # Errors
/// When something of the file would be lost: what.
pub fn merge_smf(original: &[u8], before: Played, after: Played) -> Result<Vec<u8>, String> {
    if before == after {
        return Ok(original.to_vec());
    }
    let smf = Smf::parse(original).map_err(|e| format!("not a MIDI file: {e}"))?;
    let chunks = chunks(original)?;
    let tracks = chunks.iter().filter(|(name, _)| name == b"MTrk").count();
    if tracks != smf.tracks.len() || tracks == 0 {
        return Err("a track that does not read".into());
    }
    let read: Vec<Track<SmfSaid>> = smf
        .tracks
        .iter()
        .map(|track| {
            let mut tick = 0u32;
            track
                .iter()
                .map(|event| {
                    tick = tick.saturating_add(event.delta.as_int());
                    let said = match event.kind {
                        TrackEventKind::Midi { channel, message } => {
                            let mut bytes = Vec::with_capacity(3);
                            (LiveEvent::Midi { channel, message })
                                .write(&mut bytes)
                                .is_ok()
                                .then_some(SmfSaid::Voice(bytes))
                        }
                        TrackEventKind::Meta(MetaMessage::Tempo(micros)) => {
                            Some(SmfSaid::Tempo(micros.as_int()))
                        }
                        TrackEventKind::Meta(MetaMessage::TimeSignature(count, power, ..)) => {
                            MeterMark::of(tick, count, power).map(SmfSaid::Meter)
                        }
                        TrackEventKind::Meta(MetaMessage::KeySignature(fifths, _)) => {
                            Some(SmfSaid::Key(fifths))
                        }
                        _ => None,
                    };
                    (tick, said)
                })
                .collect()
        })
        .collect();
    let patches = patches(&read, &before.said(), &after.said())?;

    let mut out = Vec::with_capacity(original.len());
    let mut patches = patches.into_iter().enumerate();
    let mut at = 0;
    for (name, body) in chunks {
        let next = if &name == b"MTrk" {
            patches.next()
        } else {
            None
        };
        if let Some((n, patch)) = next.filter(|(_, patch)| !patch.is_empty()) {
            out.extend(written(&smf.tracks[n], &read[n], patch)?);
        } else {
            out.extend_from_slice(&original[at..body.end]);
        }
        at = body.end;
    }
    if before.marks.markers != after.marks.markers {
        return remarked(&out, &after.marks.markers);
    }
    Ok(out)
}

/// **The file with `markers` for its markers**: every Marker event of every
/// track gone, and these in the first track, each ahead of what is at its
/// tick. A track that held none and is not the first is copied byte for
/// byte, and so is every chunk that is no track.
fn remarked(file: &[u8], markers: &[(u32, String)]) -> Result<Vec<u8>, String> {
    let smf = Smf::parse(file).map_err(|e| format!("not a MIDI file: {e}"))?;
    let is_marker =
        |kind: &TrackEventKind| matches!(kind, TrackEventKind::Meta(MetaMessage::Marker(_)));
    let ends =
        |kind: &TrackEventKind| matches!(kind, TrackEventKind::Meta(MetaMessage::EndOfTrack));
    let mut out = Vec::with_capacity(file.len());
    let mut at = 0;
    let mut n = 0;
    for (name, body) in chunks(file)? {
        let track = (&name == b"MTrk").then(|| &smf.tracks[n]);
        let first = n == 0;
        n += usize::from(track.is_some());
        let Some(track) = track.filter(|t| first || t.iter().any(|e| is_marker(&e.kind))) else {
            out.extend_from_slice(&file[at..body.end]);
            at = body.end;
            continue;
        };
        let mut tick = 0u32;
        let mut events: Vec<(u32, TrackEventKind)> = Vec::with_capacity(track.len());
        for event in track {
            tick = tick.saturating_add(event.delta.as_int());
            if !is_marker(&event.kind) {
                events.push((tick, event.kind));
            }
        }
        let end = tick;
        if first {
            for (tick, text) in markers {
                let i = events.partition_point(|(t, _)| t < tick);
                events.insert(
                    i,
                    (
                        *tick,
                        TrackEventKind::Meta(MetaMessage::Marker(text.as_bytes())),
                    ),
                );
            }
        }
        let end = end.max(events.last().map_or(0, |(tick, _)| *tick));
        let mut last = 0;
        let mut written: Vec<TrackEvent> = Vec::with_capacity(events.len() + 1);
        for (tick, kind) in events.into_iter().filter(|(_, kind)| !ends(kind)) {
            written.push(TrackEvent {
                delta: (tick - last).into(),
                kind,
            });
            last = tick;
        }
        written.push(TrackEvent {
            delta: (end - last).into(),
            kind: TrackEventKind::Meta(MetaMessage::EndOfTrack),
        });
        out.extend_from_slice(&file[at..body.start - 8]);
        out.extend(alone(written)?);
        at = body.end;
    }
    Ok(out)
}

/// A track's chunk, its patch carried out; it ends where it did, or where
/// what came does.
fn written(
    track: &[TrackEvent],
    read: &Track<SmfSaid>,
    patch: Patch<SmfSaid>,
) -> Result<Vec<u8>, String> {
    // none is left out in silence
    let holds = |come: &Comes<SmfSaid>| match &come.message {
        SmfSaid::Voice(bytes) => voice(bytes).is_some(),
        SmfSaid::Tempo(_) | SmfSaid::Key(_) => true,
        SmfSaid::Meter(meter) => meter.event().is_some(),
    };
    if !patch.comes.iter().all(holds) {
        return Err("a message no track holds".into());
    }
    let events = patched(
        read,
        patch,
        |i| track[i].kind,
        |message| match message {
            SmfSaid::Tempo(micros) => Some(TrackEventKind::Meta(MetaMessage::Tempo(
                (*micros).clamp(1, 0x00FF_FFFF).into(),
            ))),
            SmfSaid::Meter(meter) => meter.event(),
            SmfSaid::Key(fifths) => Some(key_event(*fifths)),
            SmfSaid::Voice(bytes) => voice(bytes),
        },
    );
    let end = events.last().map_or(0, |(tick, _)| *tick);
    let mut last = 0;
    let mut out: Vec<TrackEvent> = Vec::with_capacity(events.len() + 1);
    let ends =
        |kind: &TrackEventKind| matches!(kind, TrackEventKind::Meta(MetaMessage::EndOfTrack));
    for (tick, kind) in events.into_iter().filter(|(_, kind)| !ends(kind)) {
        out.push(TrackEvent {
            delta: (tick - last).into(),
            kind,
        });
        last = tick;
    }
    out.push(TrackEvent {
        delta: (end - last).into(),
        kind: TrackEventKind::Meta(MetaMessage::EndOfTrack),
    });
    alone(out)
}

/// A channel-voice message as a track holds it.
fn voice(bytes: &[u8]) -> Option<TrackEventKind<'static>> {
    let n = data_len(*bytes.first()?)?;
    match LiveEvent::parse(bytes.get(..1 + n)?) {
        Ok(LiveEvent::Midi { channel, message }) => Some(TrackEventKind::Midi { channel, message }),
        _ => None,
    }
}

// ---- a MIDI 2.0 Clip File ----

impl Said for Vec<u32> {
    fn class(&self) -> Option<Class> {
        let head = *self.first()?;
        if head >> 28 == 0xD && head & 0xFFFF == 0 {
            return Some(Class::Tempo);
        }
        if head >> 28 == 0xD && head & 0xFFFF == 1 {
            return Some(Class::Meter);
        }
        if head >> 28 == 0xD && head & 0xFFFF == 5 {
            return Some(Class::Key);
        }
        if head >> 28 != 0x4 {
            return None;
        }
        let group = ((head >> 24) & 0xF) as u8;
        let channel = (group << 4) | ((head >> 16) & 0xF) as u8;
        let index = (head >> 8) & 0xFF;
        let status = (head >> 20) & 0xF;
        let key = index as u8 & 0x7F;
        Some(match status {
            0x9 if self.get(1).is_some_and(|data| data >> 16 > 0) => Class::On(channel, key),
            0x8 | 0x9 => Class::Off(channel, key),
            0xC => Class::Once(channel),
            // a note's: its controllers, its bend, its pressure
            0x0 | 0x1 => Class::Stream(channel, (status << 16) | (head & 0xFFFF)),
            0x6 | 0xA | 0xB => Class::Stream(channel, (status << 16) | (index << 8)),
            0xD | 0xE => Class::Stream(channel, status << 16),
            // a registered or an assignable controller, a note's management
            _ => return None,
        })
    }

    fn parameter(&self) -> Option<Parameter> {
        None
    }
}

/// **The MIDI 2.0 Clip File `original` with what it plays gone from `before`
/// to `after`** (see the module): its packets as [`crate::read_clip`] answers
/// them, at the clip's own resolution. The framing, the clip's configuration
/// and every packet no reader takes stay as they were.
///
/// # Errors
/// When something of the clip would be lost: what.
pub fn merge_clip(
    original: &[u8],
    before: &[(u32, Vec<u32>)],
    after: &[(u32, Vec<u32>)],
) -> Result<Vec<u8>, String> {
    if before == after {
        return Ok(original.to_vec());
    }
    let packets = clip_packets(original)?;
    let file = [(packets.iter())
        .map(|(tick, said)| (*tick, said.class().is_some().then(|| said.clone())))
        .collect()];
    let patch = patches(&file, before, after)?
        .pop()
        .expect("a clip is one track");
    let is_end = |packet: &[u32]| packet[0] >> 28 == 0xF && (packet[0] >> 16) & 0x3FF == 0x21;
    let mut events = patched(
        &file[0],
        patch,
        |i| packets[i].1.clone(),
        |message| Some(message.clone()),
    );
    // the clip ends after whatever it plays now
    if let Some(end) = events.iter().position(|(_, packet)| is_end(packet)) {
        let (was, packet) = events.remove(end);
        let last = events.last().map_or(0, |(tick, _)| *tick);
        events.push((was.max(last), packet));
    }
    Ok(clip_of(&events))
}

/// **The MIDI 2.0 Clip File at `times` its resolution**, as [`finer_smf`].
///
/// # Errors
/// When it does not read, or no clip has that resolution.
pub fn finer_clip(original: &[u8], times: u16) -> Result<Vec<u8>, String> {
    let mut packets = clip_packets(original)?;
    let mut said = false;
    for (tick, packet) in &mut packets {
        *tick = (tick.checked_mul(u32::from(times))).ok_or("a wait no clip holds")?;
        // the ticks a quarter note is
        if packet[0] >> 28 == 0x0 && (packet[0] >> 20) & 0xF == 0x3 {
            let resolution = (packet[0] & 0xFFFF) * u32::from(times);
            if resolution > 0xFFFF {
                return Err("a resolution no clip has".into());
            }
            packet[0] = (packet[0] & 0xFFFF_0000) | resolution;
            said = true;
        }
    }
    if !said {
        return Err("it does not say its resolution".into());
    }
    Ok(clip_of(&packets))
}

/// Every packet of a clip at its tick but the clock's, which [`clip_of`]
/// writes from the ticks.
pub(crate) fn clip_packets(bytes: &[u8]) -> Result<Vec<(u32, Vec<u32>)>, String> {
    let body = bytes
        .strip_prefix(b"SMF2CLIP")
        .ok_or("not a MIDI 2.0 clip file: no SMF2CLIP header")?;
    if body.len() % 4 != 0 {
        return Err("a clip's stream is whole 32-bit words".into());
    }
    let words: Vec<u32> = (body.as_chunks::<4>().0.iter())
        .map(|w| u32::from_be_bytes(*w))
        .collect();
    let mut out = Vec::new();
    let mut tick = 0u32;
    let mut at = 0;
    while at < words.len() {
        let size = ump_words(words[at] >> 28);
        let packet = words
            .get(at..at + size)
            .ok_or("the clip's stream ends inside a packet")?;
        at += size;
        if packet[0] >> 28 == 0x0 && (packet[0] >> 20) & 0xF == 0x4 {
            tick = tick.saturating_add(packet[0] & 0x000F_FFFF);
        } else {
            out.push((tick, packet.to_vec()));
        }
    }
    Ok(out)
}

fn clip_of(packets: &[(u32, Vec<u32>)]) -> Vec<u8> {
    let mut out = b"SMF2CLIP".to_vec();
    let mut last = 0u32;
    for (tick, packet) in packets {
        crate::clockstamps(tick - last, |word| {
            out.extend_from_slice(&word.to_be_bytes())
        });
        last = *tick;
        for word in packet {
            out.extend_from_slice(&word.to_be_bytes());
        }
    }
    out
}
