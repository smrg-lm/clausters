//! **What a multitrack is as nodes and groups** -- its node system,
//! written once.
//!
//! An automation whose target says `gain` has to drive the *same* `gain` the
//! track's knob shows, and until something says what a track and a clip **are**
//! on the server those are two words that happen to be spelled alike. This
//! module is that something: the defs a multitrack is made of, and the names their
//! surfaces answer to.
//!
//! It is here, and not in a client, for the reason [`crate::graphs::patch`] is here --
//! every client that plays a multitrack needs the identical wiring, and a wiring
//! written twice is two answers waiting to differ. A caller states the facts
//! (how many channels a track has, which buffer a box reads) and gets the
//! specs; the caller sends them, stamps the ids and instantiates, because ids
//! are the caller's and nothing here knows a node's number.
//!
//! # The shape, and why it is the field's
//!
//! Every fixed-channel DAW has the same channel strip, and the order is not
//! arbitrary -- it is what makes gain staging, sends and metering mean what
//! people expect:
//!
//! ```text
//! in -> [pre-fader inserts] -> fader (+ mute) -> pan/width -> [post inserts]
//!    -> sends -> out
//! ```
//!
//! A **clip** is that strip over readers; a **track** is that strip over clips;
//! the **master** is that strip over tracks. Three instances of one idea, which
//! is why they are three GraphDefs over one [`strip_def`] rather than three
//! hand-wired graphs. A clip's gain and a track's gain are *both* real and they
//! are different stages: the first corrects the take, the second mixes it.
//!
//! **A box of notes is a clip too** ([`voices_graph`]): the same strip, over
//! the bus its voices sound into instead of over readers. What a track
//! produces is what its strip shapes, whether a box reads samples or plays
//! notes -- so the track's gain, its curves, its mute and its meter reach
//! both, and so do the box's own.
//!
//! # What is deliberately not here yet
//!
//! **Effects**: `mt.track` and `mt.clip` declare the slot and leave it empty,
//! because a send to nowhere and an insert of nothing cannot be heard and so
//! cannot be checked. The slot is a nested-graph slot, so an effect may itself
//! be a GraphDef and a compound effect needs no new mechanism.
//!
//! **A downmix past stereo**: a track may be up to [`MAX_TRACK_CHANNELS`]
//! wide, and the channels it has past the master's are routed onto the
//! master's first ones ([`route_def`]); a master is 1 or 2 channels, and a
//! table that mixes a wide track into it by law (BS.775 and its relatives) is
//! a decision not taken.
//!
//! # A track has its own width
//!
//! A track is as wide as the document says it is, whatever the master's
//! width: its mix bus, its fader and its meter are that wide, and the change
//! of width is the last thing it does, on its way into the master
//! ([`track_graph`]). Past two channels a strip has no image -- a pan and a
//! balance are laws over one and two -- and its channels reach the master
//! through a fixed matrix ([`route_def`]). So the tracks' group declares **a slot per width**
//! ([`track_slot`]), as a track declares a clip slot per source width, and
//! which one a track fills is the one fact about it that decides the wiring.

use serde_json::{Value, json};

use crate::math::envshape;

pub mod ports;

/// The prefix every def here is named with. Deliberately not `track` or `clip`
/// on their own: a def name is global, and those two words are the most
/// ambiguous ones available.
///
/// **It begins with `tmp_`**, the server's mark of a def it never persists:
/// these are generated from a multitrack's widths whenever one plays, so a
/// copy in a data directory would hold nothing the generator cannot make
/// again, and would go stale the day the mixer changes.
pub const PREFIX: &str = "tmp_mt";

// ---- the port vocabulary ----
//
// A port is a path. These are the names an `Automation`'s target resolves
// against, the names a header knob writes, and the names a `/node_set` uses --
// one set, which is the whole point of the module.

/// Linear gain. The fader of whatever strip it is on.
pub const GAIN: &str = "gain";
/// Position, `-1..1`. A **pan** over a mono source (an equal-power law that
/// centres at -3 dB) and a **balance** over a stereo one (which attenuates one
/// side): the same word for two laws, because they are the same gesture and
/// confusing them is the classic mixer bug -- so which one applies follows from
/// the source's width and never from a second name.
pub const PAN: &str = "pan";
/// Stereo width, `0..2`. `1` leaves the image alone; `0` collapses it to mono.
pub const WIDTH: &str = "width";
/// Silenced: `0` or `1`, and it is a **control of the fader**, not a state of
/// the group. A mute is automated like every other curve, a hard cut between
/// two samples is a click, and stopping the group would take the tail of an
/// effect and the pre-fader sends with it. Turning a silent group off is a
/// separate question -- one about cost, not about sound.
pub const MUTE: &str = "mute";
/// **What a solo elsewhere silences a strip by**: a port of its own,
/// multiplied with [`MUTE`], so a hand's mute is never overwritten by a solo
/// and a solo released finds the mute as the hand left it.
pub const SOLO_MUTE: &str = "solo_mute";
/// **What the VCAs over a strip scale it by**: a second gain beside
/// [`GAIN`], so a VCA moves no fader and a fader moved keeps the VCA's.
pub const VCA: &str = "vca";
/// Where a box starts on the transport, in frames.
pub const AT: &str = "at";
/// How long a box lasts, in frames.
pub const SPAN: &str = "span";
/// The **second of the source** a box's own zero reads.
///
/// Seconds and not frames, because the frame it lands on is the *buffer's*
/// question and the buffer is what knows its own sample rate: the reader
/// crosses it with `BufSampleRate`, the way it crosses the playing speed with
/// `BufRateScale`. A caller that converted here would need a table of every
/// source's rate to hand a number the server can already work out.
pub const START: &str = "start";
/// **How fast a box reads its source**, as a factor over playing it at its own
/// pitch: `1` is the recording as it was made, `2` an octave up and half as
/// long. The region's `playrate`, and nothing else.
///
/// It is a factor and not the reading speed itself because the reading speed is
/// two things multiplied and only one of them is anybody's decision. The other
/// is the source's own rate against the engine's (`BufRateScale`), which the
/// reader reads off the buffer -- so a 44.1 kHz take in a 48 kHz session plays
/// at its true pitch with nothing said, which is what `PlayBuf` has always
/// meant by `BufRateScale(buf) * rate`.
pub const RATE: &str = "rate";
/// The buffer a box reads.
///
/// **Not initial-rate**, deliberately: `BufRd` looks the buffer up once a
/// block, so this is an ordinary control and changing which buffer a box reads
/// is a `/node_set` rather than a new node. That matters because a box whose
/// take is a new buffer would otherwise be rebuilt, and stop and restart every
/// time a hand moved a seam.
pub const BUF: &str = "buf";
/// Which channel of the source a reader takes.
pub const CHAN: &str = "chan";
/// How many channels past its own an audio editor's reader writes: where a
/// take's channels are heard in another order.
pub const SHIFT: &str = "shift";

/// **The gains a reader writes the clip's two channels at**, `g0` and `g1`:
/// a row of the region's matrix for the source channel it reads.
pub const READER_GAINS: [&str; 2] = ["g0", "g1"];
/// Whether the window wraps past the end of its source.
pub const LOOP: &str = "loop";
/// **How long a box's fade in lasts**, in frames from where it starts. A fade
/// is the region's own -- a property of its edge, never its gain envelope --
/// and the reader plays it: an envelope segment from silence on the box's
/// first frame to full level `fade_in` frames in, read at the box's position
/// (`EnvShape`), in the shape [`FADE_IN_SHAPE`] names. `0` is a butt edge.
pub const FADE_IN: &str = "fade_in";
/// **How long a box's fade out lasts**, in frames before where it ends: the
/// ramp falls to silence on the box's last frame. `0` is a butt edge.
pub const FADE_OUT: &str = "fade_out";
/// The **shape of a box's fade in**: the `envshape` number of the segment from
/// silence to full level (`wel`, equal power, unless a region says otherwise).
pub const FADE_IN_SHAPE: &str = "fade_in_shape";
/// The curvature of the fade in, for the `curve` shape.
pub const FADE_IN_CURVE: &str = "fade_in_curve";
/// The shape of a box's fade out: the segment from full level to silence.
pub const FADE_OUT_SHAPE: &str = "fade_out_shape";
/// The curvature of the fade out, for the `curve` shape.
pub const FADE_OUT_CURVE: &str = "fade_out_curve";

/// The slot a clip's readers fill: one per channel of the source.
pub const SOURCE_SLOT: &str = "source";

/// **The slot a track's own take is read in** ([`feed_def`]): one reader per
/// channel of the track, each a fed stream the application reads its regions
/// into.
pub const FEED_SLOT: &str = "feed";
/// The slot a track's clips of a **mono** source fill. There is one clip slot
/// per source width, because a slot names one def and a mono take and a stereo
/// take are not the same wiring: the first is panned into the track and the
/// second is balanced. Which slot a box goes in is the source's width, which is
/// the one fact about the box that decides it.
pub fn clip_slot(inputs: usize) -> String {
    format!("clips.{inputs}")
}
/// **The slot a track's regions with effects fill, in the application**:
/// such a region is read apart from its track's take, into a fed stream of
/// its own, and played through a clip of its own ([`fed_clip_graph`]) so its
/// effects process it alone.
pub const FED_CLIP_SLOT: &str = "fedclips";

/// The slot of a region read apart on `inputs` channels, in a track of
/// `channels`: [`FED_CLIP_SLOT`], or the one whose clip pans one channel over
/// two, where a pan is what makes the track stereo.
pub fn fed_clip_slot(inputs: usize, channels: usize) -> String {
    if inputs == 1 && channels == 2 {
        format!("{FED_CLIP_SLOT}.{inputs}")
    } else {
        FED_CLIP_SLOT.to_string()
    }
}

/// **The slot a track's boxes of notes fill** ([`voices_graph`]): one per box,
/// each over a bus of its own that the box's voices sound into.
pub const VOICE_SLOT: &str = "voices";
/// **How wide the bus a box's voices sound into is.** A voice's width is its
/// def's, which nothing here can ask, so the bus is as wide as a strip is
/// written for: a def that pans writes both channels, and one that writes a
/// single channel sounds on the left of a balance, as it does on the hardware.
pub const VOICE_CHANNELS: usize = MAX_CHANNELS;
/// The port channel `channel` of a box's voice bus is named on: `in0`, `in1`.
pub fn voice_port(channel: usize) -> String {
    format!("in{channel}")
}
/// The slot a multitrack's tracks of `channels` fill -- a slot of the tracks'
/// group ([`tracks_graph`]), not of the multitrack itself. One per track
/// width, for the reason there is a clip slot per source width: a slot names
/// one def, and a mono track and a stereo one are not the same wiring.
pub fn track_slot(channels: usize) -> String {
    format!("tracks.{channels}")
}
/// **The slot the tracks' group fills**, once per multitrack: the subtree the
/// transport governs. The master around it is not, so it goes on running
/// while the transport is stopped.
pub const TRANSPORT_SLOT: &str = "transport";
/// **The slot an effect of a chain fills**: an open slot (its def named
/// when it is added) on the bus the strip reads, its effect reading and
/// replacing that bus ([`fx_members`]). One effect is one of these; the chain
/// is their order on the bus, which is the order they were added in.
pub const FX_SLOT: &str = "fx";

/// The port an effect is switched on by: `1` heard, `0` bypassed
/// ([`blend_def`]).
pub const FX_ON: &str = "fx/on";
/// The port that tells an effect's blend the slot it is in, which it pauses
/// once a bypass has faded out.
pub const FX_SLOT_ID: &str = "fx/slot";
/// The port channel `channel` of what an effect was given is kept on, for
/// its blend: a bus its holder allocates.
pub fn fx_dry_port(channel: usize) -> String {
    format!("fx/dry{channel}")
}

/// The bus a nested graph is handed by whoever instantiates it.
pub const OUT_BUS: &str = "out";
/// **What a track is given, before its effects**: its regions', its notes',
/// its feed's or its bus's signal, copied onto [`MIX_BUS`] where its effects
/// process it. The bus a send before the effects reads.
pub const SRC_BUS: &str = "src";
/// **The slot a track fed by a bus reads it through**: open, filled with a
/// copy ([`dry_def`]) from the session's bus onto [`SRC_BUS`].
pub const INPUT_SLOT: &str = "input";
/// **The slot a track's output to a bus goes through**: open, filled with a
/// strip ([`strip_def`]) from its post-fader bus onto the bus, at the
/// destination's width. A track with nothing here goes to the master.
pub const OUTPUT_SLOT: &str = "output";

/// **The port that names where channel `channel` of a track's way into
/// the master is written**: a bus of the track's own, which the master sums
/// in a return of its own ([`RETURN_SLOT`]). A track writes no bus another
/// track writes, so the tracks' group runs them side by side
/// ([`tracks_graph`]).
pub fn way_out_port(channel: usize) -> String {
    format!("way/out{channel}")
}

/// **How many [`way_out_port`]s a track `channels` wide has** into a master
/// `master` wide: one for each `out` control of its way out.
pub fn way_out_ports(channels: usize, master: usize) -> usize {
    if way_out(channels, master) == route_name(channels, master) {
        master
    } else {
        master.max(MAX_CHANNELS)
    }
}

/// **The slot of the master a track's own bus is summed into its mix
/// through**: open, filled with a copy ([`dry_def`]) at the master's width
/// from the bus the track's [`way_out_port`]s name. The returns are the
/// master's, outside the tracks' group, so the sum into one bus is made in
/// one order however the tracks ran.
pub const RETURN_SLOT: &str = "returns";

/// **Where a send reads its track**: before its effects, before its fader,
/// after it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tap {
    PreEffects,
    PreFader,
    PostFader,
}

impl Tap {
    /// Every tap, in the order a strip passes them.
    pub const ALL: [Tap; 3] = [Tap::PreEffects, Tap::PreFader, Tap::PostFader];

    /// The track's bus it reads.
    pub fn bus(self) -> &'static str {
        match self {
            Tap::PreEffects => SRC_BUS,
            Tap::PreFader => MIX_BUS,
            Tap::PostFader => POST_BUS,
        }
    }
}

/// **The slot a send at `tap` goes in**: open, filled with a strip from the
/// tap's bus onto the bus it writes, at its width.
pub fn send_slot(tap: Tap) -> String {
    format!("send.{}", tap.bus())
}
/// The bus a strip mixes its sources on, private to each instance.
pub const MIX_BUS: &str = "mix";
/// The bus a strip **writes**, private to each instance: what this strip alone
/// sounds like, after its own fader.
///
/// A strip could write straight into whatever it feeds, and until something
/// wanted to *listen to one strip* that was enough. A meter is that something:
/// every track writes into the master's mix bus, so a meter there would read
/// the whole multitrack and call it the track. So the output has a place of its own
/// and what leaves it is a [`send_def`] -- one node per strip, which is also
/// exactly the shape an extra send wants.
pub const POST_BUS: &str = "post";
/// The port a meter's first channel is told to write to. A port and not a
/// private bus: a host reads the level, so the host says where it lands.
pub const METER_OUT0: &str = "meter/out0";
/// The port a meter's second channel is told to write to.
pub const METER_OUT1: &str = "meter/out1";
/// The port a meter's fall is set on, in decibels per second.
pub const METER_DECAY_PORT: &str = "meter/decay";
/// The port a meter's peak hold is set on, in seconds.
pub const METER_HOLD_PORT: &str = "meter/hold";
/// The port that empties a meter: a trigger, for one the transport does not
/// freeze, whose fall would go on into the next pass.
pub const METER_RESET_PORT: &str = "meter/reset";
/// The fall of a meter being emptied, in decibels per second: past any level
/// in one block.
const METER_EMPTIES: f32 = 1.0e6;
/// The port a strip's output gain is set on: unity is the ordinary wire to
/// whatever the strip feeds.
pub const SEND_GAIN: &str = "send/gain";

/// The slot a strip's meters fill.
///
/// A slot and not a member, so a multitrack nobody is looking at costs no meters at
/// all -- and so both halves of what a meter shows (the level, and the mark
/// that waits) are two instances of one def rather than a second def.
pub const METER_SLOT: &str = "meters";

/// **The slot a track's meters fill to read it at `tap`**: [`METER_SLOT`]
/// after its fader, which is what a meter reads unless its strip says
/// otherwise, and `meters.<bus>` before it -- after its effects
/// (`meters.mix`) or before them (`meters.src`). The master's meters read
/// after its fader alone.
pub fn meter_slot(tap: Tap) -> String {
    match tap {
        Tap::PostFader => METER_SLOT.to_string(),
        tap => format!("{METER_SLOT}.{}", tap.bus()),
    }
}

/// **The port `control` of the meters in `slot`** ([`meter_slot`]):
/// `meter/<control>` for [`METER_SLOT`] ([`METER_OUT0`], [`METER_HOLD_PORT`]
/// ...), `meter.<bus>/<control>` for a meter before the fader, since a
/// port drives the members of one slot.
pub fn meter_port(slot: &str, control: &str) -> String {
    match slot
        .strip_prefix(METER_SLOT)
        .and_then(|s| s.strip_prefix('.'))
    {
        Some(bus) => format!("meter.{bus}/{control}"),
        None => format!("meter/{control}"),
    }
}

/// The slot the master's loudness meter fills: a slot for the reason the
/// level's meter is one ([`METER_SLOT`]), so a multitrack nobody meters
/// measures nothing.
pub const LOUDNESS_SLOT: &str = "loudness";
/// **The ports the master's loudness is told to write to**, one per reading
/// and in the `Lufs` UGen's order: momentary (the last 400 ms), short-term
/// (the last 3 s), integrated and range (since the pass began).
pub const LOUDNESS_PORTS: [&str; 4] = [
    "loudness/out0",
    "loudness/out1",
    "loudness/out2",
    "loudness/out3",
];
/// The port of the loudness meter that starts it again, a trigger: what a play
/// sets before it rolls.
pub const LOUDNESS_RESET: &str = "loudness/reset";

/// The widths a strip is written for. Past stereo is a downmix table and a
/// decision about which one, and it is refused rather than guessed.
pub const MAX_CHANNELS: usize = 2;

/// **The widest a track may be**: a take of up to this many channels plays at
/// its own width, through a strip of gains with no image, and into the master
/// through [`route_def`].
pub const MAX_TRACK_CHANNELS: usize = 8;

/// The name of the feed def: what one channel of a track's take sounds as.
pub fn feed_name() -> String {
    format!("{PREFIX}.feed")
}

/// The name of the reader def: what one channel of one box sounds as.
pub fn reader_name() -> String {
    format!("{PREFIX}.reader")
}

/// The name of the meter def for a strip of `channels`.
pub fn meter_name(channels: usize) -> String {
    format!("{PREFIX}.meter.{channels}")
}

/// The name of a **track's** meter def for a strip of `channels`: the meter,
/// closed by the transport's declick so it reads zero once a stop has frozen
/// it ([`track_meter_def`]).
pub fn track_meter_name(channels: usize) -> String {
    format!("{PREFIX}.trackmeter.{channels}")
}

/// The name of the loudness meter of a master `channels` wide
/// ([`loudness_def`]).
pub fn loudness_name(channels: usize) -> String {
    format!("{PREFIX}.loudness.{channels}")
}

/// The name of the route def from a track of `inputs` channels into a master
/// of `outputs` ([`route_def`]).
pub fn route_name(inputs: usize, outputs: usize) -> String {
    format!("{PREFIX}.route.{inputs}.{outputs}")
}

/// The name of the blend def an effect of `channels` is heard through.
pub fn blend_name(channels: usize) -> String {
    format!("{PREFIX}.blend.{channels}")
}

/// The name of the send def for `channels`.
pub fn send_name(channels: usize) -> String {
    format!("{PREFIX}.send.{channels}")
}

/// The name of the curve def: what makes an automation a control.
pub fn curve_name() -> String {
    format!("{PREFIX}.curve")
}

/// The name of the strip def for `inputs` channels in and `outputs` out.
pub fn strip_name(inputs: usize, outputs: usize) -> String {
    format!("{PREFIX}.strip.{inputs}x{outputs}")
}

/// The name of the clip graph for a source of `inputs` channels on a track of
/// `outputs`.
pub fn clip_name(inputs: usize, outputs: usize) -> String {
    format!("{PREFIX}.clip.{inputs}x{outputs}")
}

/// The name of the clip a region read apart on `inputs` channels is on a track
/// of `channels`.
pub fn fed_clip_name(inputs: usize, channels: usize) -> String {
    format!("{PREFIX}.fedclip.{inputs}x{channels}")
}

/// The name of the def that takes a box's voice bus into its clip.
pub fn input_name() -> String {
    format!("{PREFIX}.input.{VOICE_CHANNELS}")
}

/// The name of the graph a box of notes is on a track of `outputs`.
pub fn voices_name(outputs: usize) -> String {
    format!("{PREFIX}.voices.{outputs}")
}

/// The name of the track graph for a track of `channels` in a multitrack whose
/// master is `master` wide.
pub fn track_name(channels: usize, master: usize) -> String {
    format!("{PREFIX}.track.{channels}x{master}")
}

/// The name of the tracks' group for a multitrack of `channels`.
pub fn tracks_name(channels: usize) -> String {
    format!("{PREFIX}.tracks.{channels}")
}

/// The name of the master's way out for `channels`: a send with the
/// transport's declick.
pub fn out_name(channels: usize) -> String {
    format!("{PREFIX}.out.{channels}")
}

/// The name of the multitrack graph for one of `channels`.
pub fn multitrack_name(channels: usize) -> String {
    format!("{PREFIX}.multitrack.{channels}")
}

/// **The port of the multitrack's graph that says where its channel
/// `channel` goes**: the hardware output of that number unless the port is
/// set, and a bus of a fold-down when the master is wider than the outputs
/// it plays through ([`route_def`]).
pub fn dest_port(channel: usize) -> String {
    format!("dest{channel}")
}

/// Refuses a width this module has no wiring for, saying which it has: what
/// has an image -- a master, a clip, a send -- is 1 or 2 channels.
fn check(channels: usize, what: &str) -> Result<(), String> {
    if channels == 0 || channels > MAX_CHANNELS {
        return Err(format!(
            "{what}: {channels} channels; the strip is written for 1 and {MAX_CHANNELS} \
             (a wider one is a downmix table, and which table is a decision)"
        ));
    }
    Ok(())
}

/// Refuses a track width past [`MAX_TRACK_CHANNELS`], or none.
fn check_track(channels: usize, what: &str) -> Result<(), String> {
    if channels == 0 || channels > MAX_TRACK_CHANNELS {
        return Err(format!(
            "{what}: {channels} channels; a track is 1 to {MAX_TRACK_CHANNELS} wide"
        ));
    }
    Ok(())
}

// ---- the defs ----

/// One control of a def spec, with its default. The audio editor's defs use
/// it too.
pub(crate) fn control(name: &str, default: f32) -> Value {
    json!({ "name": name, "default": default })
}

pub(crate) fn lagged(name: &str, default: f32) -> Value {
    // Ten milliseconds: long enough that a jump between two samples is a ramp
    // rather than a click, short enough that a hand does not hear it.
    json!({ "name": name, "default": default, "lag": 0.01 })
}

/// **One channel of one box**: a reader that plays a span of a buffer at the
/// place on the transport the box sits, and silence everywhere else.
///
/// It is *resident*: it is created when the box is, and it stays. Where the
/// transport is playing from is `TransportPos`'s to say, so moving the box is a
/// `/node_set` of `at` and a locate is no message at all -- the reader is
/// wherever the transport says it is. That is the whole reason a multitrack plays
/// itself rather than being driven.
///
/// The window is a gate rather than a schedule for the same reason: `at` and
/// `span` are read every block, so an edit while it sounds lands on the next
/// block and nothing has to be re-armed.
///
/// # The transport is in engine samples and the buffer is in its own frames
///
/// The two are the same number only while the source was recorded at the rate
/// the engine runs at, and a reader that added them together said they always
/// were: a 44.1 kHz take in a 48 kHz session played 8.8% sharp, and its window
/// began at the wrong frame by the same ratio. So the phase is crossed rather
/// than added -- `BufRateScale(buf)` frames of source per engine sample, times
/// [`RATE`], and [`START`] crossed by `BufSampleRate(buf)`. Both come off the
/// buffer itself, which is the one thing that knows what rate its samples were
/// written at; it is `PlayBuf(buf, BufRateScale(buf) * rate)` spelled inside
/// the def that plays a box, and it needs nothing said by a client.
///
/// # Each reader lands on the clip's channels at its own gains
///
/// A slot wires every one of its instances alike, so the reader is handed
/// both channels of the clip's bus (`out0`, `out1`) and writes each at the
/// gain [`READER_GAINS`] says: all of it on its own channel when the region
/// states no matrix, the matrix's column for the source channel it reads
/// ([`CHAN`]) when it does -- a swap, a mono or a polarity is a choice of
/// gains. One `out`, written by every reader, put both sides of a stereo
/// take on the left and left the right silent (found 2026-10-06, by a
/// render).
///
/// Two buses named by controls, and not one worked out as `out + chan`: when
/// this was written a bus index a UGen computed was one the group's sort
/// could not read, and a node it cannot read is a barrier nothing is sorted
/// across -- the clip, its track and the meters after them with it. The sort
/// reads that arithmetic now, and the two controls stay: a reader's wiring
/// is whole in the clip's graph, with nothing worked out by the reader.
pub fn reader_def() -> Value {
    json!({
        "name": reader_name(),
        "controls": [
            control("out0", 0.0),
            control(BUF, 0.0),
            control(CHAN, 0.0),
            control(AT, 0.0),
            control(SPAN, 0.0),
            control(START, 0.0),
            control(LOOP, 0.0),
            control(RATE, 1.0),
            lagged(GAIN, 1.0),
            control("out1", 0.0),
            control(FADE_IN, 0.0),
            control(FADE_OUT, 0.0),
            control(FADE_IN_SHAPE, envshape::SHAPE_WELCH as f32),
            control(FADE_IN_CURVE, 0.0),
            control(FADE_OUT_SHAPE, envshape::SHAPE_WELCH as f32),
            control(FADE_OUT_CURVE, 0.0),
            control(READER_GAINS[0], 1.0),
            control(READER_GAINS[1], 0.0),
        ],
        "ugens": [
            // 0: engine samples since this box began; negative before it starts.
            {"kind": "TransportPos", "inputs": [{"control": 3}]},
            // 1..3: inside the window? The gate is the transport's, so it is
            // asked in the transport's own samples and no rate reaches it.
            {"kind": "BinaryOpUGen", "op": "ge", "inputs": [{"ugen": 0}, {"const": 0.0}]},
            {"kind": "BinaryOpUGen", "op": "lt", "inputs": [{"ugen": 0}, {"control": 4}]},
            {"kind": "Mul", "inputs": [{"ugen": 1}, {"ugen": 2}]},
            // 4..5: frames of the source per engine sample -- the buffer's own
            // rate against the engine's, times the box's playrate.
            {"kind": "BufRateScale", "inputs": [{"control": 1}]},
            {"kind": "Mul", "inputs": [{"ugen": 4}, {"control": 7}]},
            // 6..7: the window's own start, a second of the source crossed by
            // the buffer's rate.
            {"kind": "BufSampleRate", "inputs": [{"control": 1}]},
            {"kind": "Mul", "inputs": [{"ugen": 6}, {"control": 5}]},
            // 8: the frame the transport is at, read interpolated. The phase
            // is worked out inside the reader, in `f64`, from the transport's
            // position: handed on as a signal it would be `f32`, which past
            // about six minutes at 48 kHz repeats and drops frames.
            {"kind": "TransportBufRd", "inputs": [
                {"control": 1}, {"control": 2}, {"control": 3}, {"ugen": 5},
                {"ugen": 7}, {"control": 6}
            ]},
            // 9..10: gated and levelled.
            {"kind": "Mul", "inputs": [{"ugen": 8}, {"ugen": 3}]},
            {"kind": "Mul", "inputs": [{"ugen": 9}, {"control": 8}]},
            // 11..14: the fade in -- how far through it the box is, frames in
            // counting the first as one over its length, read through its
            // segment from silence to full level. A length under a frame is
            // one frame, which is no fade, and keeps the division finite
            // outside the window, where the gate zeroes it.
            {"kind": "BinaryOpUGen", "op": "max", "inputs": [{"control": 10}, {"const": 1.0}]},
            {"kind": "Add", "inputs": [{"ugen": 0}, {"const": 1.0}]},
            {"kind": "BinaryOpUGen", "op": "div", "inputs": [{"ugen": 12}, {"ugen": 11}]},
            {"kind": "EnvShape", "inputs": [
                {"ugen": 13}, {"const": 0.0}, {"const": 1.0}, {"control": 12}, {"control": 13}
            ]},
            // 15..19: the fade out -- frames left before the box ends over its
            // length is how much of it is still to come, so one minus that is
            // how far through it the box is, read through its segment from
            // full level to silence. Before it starts the phase is below zero
            // and the segment holds full level.
            {"kind": "BinaryOpUGen", "op": "max", "inputs": [{"control": 11}, {"const": 1.0}]},
            {"kind": "BinaryOpUGen", "op": "sub", "inputs": [{"control": 4}, {"ugen": 0}]},
            {"kind": "BinaryOpUGen", "op": "div", "inputs": [{"ugen": 16}, {"ugen": 15}]},
            {"kind": "BinaryOpUGen", "op": "sub", "inputs": [{"const": 1.0}, {"ugen": 17}]},
            {"kind": "EnvShape", "inputs": [
                {"ugen": 18}, {"const": 1.0}, {"const": 0.0}, {"control": 14}, {"control": 15}
            ]},
            // 20..21: both edges on what was read.
            {"kind": "Mul", "inputs": [{"ugen": 14}, {"ugen": 19}]},
            {"kind": "Mul", "inputs": [{"ugen": 10}, {"ugen": 20}]},
            // 22..25: out, onto the clip's two channels at the gains
            // `g0` and `g1` say -- its own channel at unity, or a row of the
            // region's matrix.
            {"kind": "Mul", "inputs": [{"ugen": 21}, {"control": 16}]},
            {"kind": "Out", "inputs": [{"control": 0}, {"ugen": 22}]},
            {"kind": "Mul", "inputs": [{"ugen": 21}, {"control": 17}]},
            {"kind": "Out", "inputs": [{"control": 9}, {"ugen": 24}]}
        ]
    })
}

/// **One channel of a track's take**, read by the application.
///
/// A track's regions -- their windows, playrates, loops, edges and gain
/// curves -- are the application's to read
/// (`clausters_core::takes::regions`): it sums them into a fed stream per channel
/// of the track, and this plays that stream from the transport's position
/// with a `TransportDiskIn`, as the audio editor plays its take. So a track
/// is one reader per channel whatever it holds, and an edit of its regions is
/// a new take handed to the stream, never a node made or freed.
///
/// The gate is `0 <= position < span`, `span` being how long the take
/// lasts; `Out` writes `out + chan`, so each reader lands on its own channel
/// of the track's mix bus.
pub fn feed_def() -> Value {
    take_reader(feed_name(), false)
}

/// **The def that reads one channel of a take on the transport**, named
/// `name`: what a track's feed ([`feed_def`]) and the audio editor's reader
/// (`audio_editor::reader_def`) both are. Its controls are `out`, [`BUF`],
/// [`CHAN`] and [`SPAN`]; it plays the fed stream of `buf` with a
/// `TransportDiskIn` from the transport's position, and with `pool` adds a
/// `TransportBufRd` of the same buffer, for a take that is a buffer of the
/// pool rather than a stream (each is silent over the other's buffer, so
/// the two are summed), and a control [`SHIFT`]. The gate is
/// `0 <= position < span`, and `Out` writes `out + chan`, moved by `shift`
/// channels where the def has it.
pub(crate) fn take_reader(name: String, pool: bool) -> Value {
    let mut ugens = vec![
        json!({"kind": "TransportPos", "inputs": [{"const": 0.0}]}),
        json!({"kind": "BinaryOpUGen", "op": "ge", "inputs": [{"ugen": 0}, {"const": 0.0}]}),
        json!({"kind": "BinaryOpUGen", "op": "lt", "inputs": [{"ugen": 0}, {"control": 3}]}),
        json!({"kind": "Mul", "inputs": [{"ugen": 1}, {"ugen": 2}]}),
        json!({"kind": "TransportDiskIn", "inputs": [
            {"control": 1}, {"control": 2}, {"const": 0.0}, {"const": 0.0},
            {"const": 0.0}]}),
    ];
    let mut read = 4;
    if pool {
        ugens.push(json!({"kind": "TransportBufRd", "inputs": [
            {"control": 1}, {"control": 2}, {"const": 0.0}, {"const": 1.0},
            {"const": 0.0}, {"const": 0.0}]}));
        ugens.push(json!({"kind": "Add", "inputs": [{"ugen": 4}, {"ugen": 5}]}));
        read = 6;
    }
    let gated = ugens.len();
    ugens.push(json!({"kind": "Mul", "inputs": [{"ugen": read}, {"ugen": 3}]}));
    let mut at = ugens.len();
    ugens.push(json!({"kind": "Add", "inputs": [{"control": 0}, {"control": 2}]}));
    let mut controls = vec![
        control(OUT_BUS, 0.0),
        control(BUF, 0.0),
        control(CHAN, 0.0),
        control(SPAN, 0.0),
    ];
    if pool {
        ugens.push(json!({"kind": "Add", "inputs": [{"ugen": at}, {"control": 4}]}));
        controls.push(control(SHIFT, 0.0));
        at += 1;
    }
    ugens.push(json!({"kind": "Out", "inputs": [{"ugen": at}, {"ugen": gated}]}));
    json!({
        "name": name,
        "controls": controls,
        "ugens": ugens,
    })
}

/// The fall of a meter, in decibels per second. The field's value for a peak
/// meter, and a number rather than a taste: the slope on screen is what makes
/// the picture readable as a *rate*.
pub const METER_DECAY: f32 = 20.0;

/// How long a peak mark stays put before it begins to fall, in seconds. Long
/// enough that an eye arriving late still finds it.
pub const METER_HOLD: f32 = 1.5;

/// How many frames one sample of a curve's table covers.
///
/// One block at the usual rate. A curve is read once a block anyway --
/// [`curve_def`] writes a control bus, and a control bus is a value per block --
/// so a finer table would be samples nothing can hear the difference of, and a
/// coarser one would step where a fader should glide.
pub const CURVE_STEP: f64 = 64.0;

/// **What makes an automation a control**: a table read at the transport's own
/// position, written to a control bus.
///
/// The alternative was a message per block from the client, and it fails for a
/// reason worth stating: a locate would leave the curve wherever the last
/// message put it, so every seek would need the whole thing re-sent, and the
/// resolution of the automation would be the resolution of a socket. Read from
/// the transport instead, the curve is simply *at* wherever the transport is --
/// a locate costs nothing at all, and it works the same offline.
///
/// `BufRd` clamps a phase past either end when it is not looping, which is
/// exactly what a curve should do: before its first point it holds the first
/// value and after its last it holds the last.
///
/// **A hand holds it here** ([`CURVE_HELD`], [`CURVE_VALUE`]): while `held`
/// is 1 the bus carries `value`, the hand's, instead of the table's. The
/// hold is in the curve rather than in the port it drives so that the bus
/// stays the parameter's one value: every view that reads it (a header's
/// dial, a strip's fader) follows the hand on any of them.
pub fn curve_def() -> Value {
    json!({
        "name": curve_name(),
        "controls": [
            control(OUT_BUS, 0.0),
            control(BUF, 0.0),
            control(AT, 0.0),
            control("step", CURVE_STEP as f32),
            control(CURVE_HELD, 0.0),
            control(CURVE_VALUE, 0.0),
        ],
        "ugens": [
            // 0..1: how far into the curve the transport is, in table samples.
            {"kind": "TransportPos", "inputs": [{"control": 2}]},
            {"kind": "Div", "inputs": [{"ugen": 0}, {"control": 3}]},
            // 2: the value there.
            {"kind": "BufRd", "inputs": [
                {"control": 1}, {"const": 0.0}, {"ugen": 1}, {"const": 0.0}
            ]},
            // 3..6: the table's, or the hand's while it holds: t + held * (v - t)
            {"kind": "Mul", "inputs": [{"ugen": 2}, {"const": -1.0}]},
            {"kind": "Add", "inputs": [{"control": 5}, {"ugen": 3}]},
            {"kind": "Mul", "inputs": [{"ugen": 4}, {"control": 4}]},
            {"kind": "Add", "inputs": [{"ugen": 2}, {"ugen": 5}]},
            // 7: onto the control bus the port is mapped to.
            {"kind": "OutCtl", "inputs": [{"control": 0}, {"ugen": 6}]}
        ]
    })
}

/// The curve's control a hand sets to 1 while it holds the parameter, and
/// back to 0 as it lets go ([`curve_def`]).
pub const CURVE_HELD: &str = "held";

/// The value a hand holds the parameter at ([`curve_def`]).
pub const CURVE_VALUE: &str = "value";

/// **What a strip's output reads as**: `channels` channels in, one control bus
/// out per channel, with the ballistics that make a level legible.
///
/// A meter is **one number a block**, which is exactly what a control bus
/// carries -- so a metered strip costs one node and one bus per channel, and a
/// host reads a *range* of buses rather than one per message. A finer answer
/// would be samples nothing can read.
///
/// It is written by width rather than per channel because it is a **slot**
/// member, and a slot names one def: every instance of it is wired the same
/// way, so one instance has to cover the strip's whole width. Two of them give
/// both halves of what a meter shows: one with no hold is the level, one with
/// [`METER_HOLD`] is the mark that waits to be read. The ballistics are applied
/// here rather than by whoever draws, so two clients cannot draw two different
/// falls off one signal.
pub fn meter_def(channels: usize) -> Result<Value, String> {
    check_track(channels, "meter")?;
    Ok(meter_spec(&meter_name(channels), channels, MAX_CHANNELS))
}

/// **A track's meter**: [`meter_def`], closed while the transport's declick is
/// under half.
///
/// A track is governed, so a stop freezes its meter with whatever it last
/// wrote, and a meter that gets no time to fall would go on claiming that
/// level. With the transport's ramp the track keeps running for the length of
/// the ramp after the stop -- which is also when a client's zeroing of the
/// bus lands -- so the meter closes itself on the way down, and the last value
/// it writes before the freeze is zero. The master's meter is outside the
/// governed group and falls on its own; it is [`meter_def`].
pub fn track_meter_def(channels: usize) -> Result<Value, String> {
    check_track(channels, "meter")?;
    Ok(meter_spec_gated(
        &track_meter_name(channels),
        channels,
        MAX_CHANNELS,
        true,
    ))
}

/// **The meter, written once**: `channels` levels read off `in0..`, each onto
/// the control bus its `out` names, with the field's ballistics. `slots` is how
/// many `in`/`out` pairs the def declares, at least `channels` -- the
/// multitrack's strips declare two whatever their width, so one wiring fits
/// both -- and the rest of the controls come after them: `decay`, `hold`, then
/// `reset`, a trigger that empties it ([`METER_RESET_PORT`]).
///
/// Public because it is the audio editor's meter too
/// ([`crate::graphs::audio_editor::meter_def`]): the same algorithm under another
/// application's name.
pub fn meter_spec(name: &str, channels: usize, slots: usize) -> Value {
    meter_spec_gated(name, channels, slots, false)
}

/// [`meter_spec`], and with `gated` each level times whether the transport's
/// declick is above half (`TransportFade > 0.5`): see [`track_meter_def`].
fn meter_spec_gated(name: &str, channels: usize, slots: usize, gated: bool) -> Value {
    let slots = slots.max(channels);
    let mut controls = Vec::new();
    for channel in 0..slots {
        controls.push(control(&format!("in{channel}"), 0.0));
    }
    for channel in 0..slots {
        controls.push(control(&format!("out{channel}"), 0.0));
    }
    controls.push(control("decay", METER_DECAY));
    controls.push(control("hold", 0.0));
    controls.push(json!({"name": "reset", "default": 0.0, "rate": "tr"}));
    let first = 2 * slots as u32;
    let (decay, hold, reset) = (first, first + 1, first + 2);
    let mut ugens = Vec::new();
    // The gate, first when there is one: at control rate, so it is the
    // declick's level at the start of each slice.
    let gate = gated.then(|| {
        ugens.push(json!({"kind": "TransportFade", "rate": "kr", "inputs": []}));
        ugens.push(json!({"kind": "BinaryOpUGen", "op": "gt", "rate": "kr",
                          "inputs": [{"ugen": 0}, {"const": 0.5}]}));
        1u32
    });
    // Emptied, it falls past anything and holds nothing.
    let at = ugens.len() as u32;
    let kr = |op: &str, a: Value, b: Value| json!({"kind": "BinaryOpUGen", "op": op, "rate": "kr", "inputs": [a, b]});
    ugens.push(kr(
        "mul",
        json!({"control": reset}),
        json!({"const": METER_EMPTIES}),
    ));
    ugens.push(kr("add", json!({"control": decay}), json!({"ugen": at})));
    ugens.push(kr("sub", json!({"control": hold}), json!({"ugen": at})));
    let (fall, held) = (at + 1, at + 2);
    for channel in 0..channels {
        // Three UGens per channel (four gated), found by where each one lands
        // rather than by a stride: a second channel reading the first
        // channel's node does not fail -- every index is a valid UGen -- it
        // silently meters the wrong one.
        let read = ugens.len() as u32;
        ugens.push(json!({"kind": "In", "inputs": [{"control": channel}]}));
        ugens.push(json!({"kind": "Meter", "inputs": [
            {"ugen": read}, {"ugen": fall}, {"ugen": held}
        ]}));
        let mut level = read + 1;
        if let Some(gate) = gate {
            ugens.push(json!({"kind": "Mul", "inputs": [{"ugen": level}, {"ugen": gate}]}));
            level = ugens.len() as u32 - 1;
        }
        ugens.push(json!({"kind": "OutCtl", "inputs": [
            {"control": slots + channel}, {"ugen": level}
        ]}));
    }
    json!({ "name": name, "controls": controls, "ugens": ugens })
}

/// **The master's loudness meter**: the `Lufs` UGen once per reading over
/// the master's output, each onto the control its [`LOUDNESS_PORTS`] names:
/// momentary, short-term and integrated in LUFS and the range in LU, as
/// ITU-R BS.1770 measures a signal of that many channels, a surround and an
/// LFE by their weights.
///
/// The integrated reading and the range take only what sounds while the
/// transport rolls, its declick above zero, so a stop leaves them where they
/// were: the seconds after it are part audio and part silence, over the
/// absolute gate, and no reading of the programme. The master runs outside what
/// the transport governs, so nothing resets it as a pass starts, and
/// [`LOUDNESS_RESET`] does; a pass resumed goes on with what it read.
pub fn loudness_def(channels: usize) -> Result<Value, String> {
    check_track(channels, "loudness")?;
    let inputs = channels.max(MAX_CHANNELS);
    let mut controls: Vec<Value> = (0..inputs)
        .map(|channel| control(&format!("in{channel}"), 0.0))
        .collect();
    controls.extend((0..LOUDNESS_PORTS.len()).map(|n| control(&format!("out{n}"), 0.0)));
    let reset = controls.len();
    controls.push(json!({"name": "reset", "default": 0.0, "rate": "tr"}));
    let mut ugens: Vec<Value> = (0..channels)
        .map(|channel| json!({"kind": "In", "inputs": [{"control": channel}]}))
        .collect();
    ugens.push(json!({"kind": "TransportFade", "rate": "kr", "inputs": []}));
    for reading in 0..LOUDNESS_PORTS.len() {
        // what falls goes on being read, and what is summed does not
        let gate = match reading {
            0 | 1 => json!({"const": 1.0}),
            _ => json!({"ugen": channels}),
        };
        let mut wired = vec![
            json!({"const": reading as f32}),
            json!({"control": reset}),
            gate,
        ];
        wired.extend((0..channels).map(|channel| json!({"ugen": channel})));
        let at = ugens.len();
        ugens.push(json!({"kind": "Lufs", "rate": "kr", "inputs": wired}));
        ugens.push(json!({"kind": "OutCtl", "inputs": [
            {"control": inputs + reading}, {"ugen": at}
        ]}));
    }
    Ok(json!({ "name": loudness_name(channels), "controls": controls, "ugens": ugens }))
}

/// **What leaves a strip**: the strip's own output bus, at a gain, onto the bus
/// it feeds.
///
/// The wire from a track to the master is one of these at unity, and that is
/// not a detour: a strip writes to its own [`POST_BUS`] so that a meter has
/// something to read that is *this strip* (see there), and something has to
/// carry it the rest of the way. Having a gain on it means an extra send --
/// post-fader, since `post` is after the fader -- is another instance of this
/// def pointed at another bus, and needs no new mechanism when sends are taken.
pub fn send_def(channels: usize) -> Result<Value, String> {
    check(channels, "send")?;
    let controls = vec![
        control("in0", 0.0),
        control("in1", 0.0),
        control("out0", 0.0),
        control("out1", 0.0),
        lagged(GAIN, 1.0),
    ];
    let mut ugens = Vec::new();
    for channel in 0..channels {
        // Three UGens per channel, so the stride is three -- see `meter_def`,
        // which had the same slip: at two, the right channel wrote the bus it
        // read and never passed through the gain.
        let read = 3 * channel as u32;
        ugens.push(json!({"kind": "In", "inputs": [{"control": channel}]}));
        ugens.push(json!({"kind": "Mul", "inputs": [{"ugen": read}, {"control": 4}]}));
        ugens.push(json!({"kind": "Out", "inputs": [
            {"control": 2 + channel}, {"ugen": read + 1}
        ]}));
    }
    Ok(json!({ "name": send_name(channels), "controls": controls, "ugens": ugens }))
}

/// **What leaves the master for the hardware**: the send, times the
/// transport's declick level (`TransportFade`).
///
/// The master is outside the governed group, so it runs through a stop; with
/// the transport's ramp (`/transport_fade`) the tracks go on playing while the
/// level falls, and this is where it is applied -- once, after the mix, so a
/// stop and a play fade the whole multitrack and nothing clicks. A track's
/// own send is [`send_def`], unfaded, since it runs inside the governed group.
pub fn out_def(channels: usize) -> Result<Value, String> {
    check_track(channels, "out")?;
    let wide = channels.max(MAX_CHANNELS);
    let mut controls = Vec::new();
    for kind in ["in", "out"] {
        for channel in 0..wide {
            controls.push(control(&format!("{kind}{channel}"), 0.0));
        }
    }
    controls.push(lagged(GAIN, 1.0));
    let gain = 2 * wide as u32;
    let mut ugens = vec![json!({"kind": "TransportFade", "inputs": []})];
    let level = 1u32;
    ugens.push(json!({"kind": "Mul", "inputs": [{"ugen": 0}, {"control": gain}]}));
    for channel in 0..channels as u32 {
        let read = ugens.len() as u32;
        ugens.push(json!({"kind": "In", "inputs": [{"control": channel}]}));
        ugens.push(json!({"kind": "Mul", "inputs": [{"ugen": read}, {"ugen": level}]}));
        ugens.push(json!({"kind": "Out", "inputs": [
            {"control": wide as u32 + channel}, {"ugen": read + 1}
        ]}));
    }
    Ok(json!({ "name": out_name(channels), "controls": controls, "ugens": ugens }))
}

/// **The meter of a master `channels` wide**: a strip's past stereo, the
/// master's own at stereo and mono.
pub fn master_meter_name(channels: usize) -> String {
    if channels <= MAX_CHANNELS {
        meter_name(channels)
    } else {
        track_meter_name(channels)
    }
}

/// The name of the def that keeps what an effect of `channels` is given.
pub fn dry_name(channels: usize) -> String {
    format!("{PREFIX}.dry.{channels}")
}

/// **What an effect is given, kept**: the bus it is an insert on
/// (`in0..`) copied onto the bus its blend reads it back from (`out0..`),
/// before the effect replaces it.
pub fn dry_def(channels: usize) -> Result<Value, String> {
    copy_def(channels, dry_name(channels), "In")
}

/// A copy of `channels` buses, `in0..` onto `out0..`, each read by the UGen
/// `reads`.
fn copy_def(channels: usize, name: String, reads: &str) -> Result<Value, String> {
    check_track(channels, "copy")?;
    let mut controls = Vec::new();
    for kind in ["in", "out"] {
        for channel in 0..channels {
            controls.push(control(&format!("{kind}{channel}"), 0.0));
        }
    }
    let mut ugens = Vec::new();
    for channel in 0..channels as u32 {
        let read = ugens.len() as u32;
        ugens.push(json!({"kind": reads, "inputs": [{"control": channel}]}));
        ugens.push(json!({"kind": "Out", "inputs": [
            {"control": channels as u32 + channel}, {"ugen": read}]}));
    }
    Ok(json!({ "name": name, "controls": controls, "ugens": ugens }))
}

/// **How an effect is heard, and bypassed without a click**: what the
/// effect was given (`dry0..`, kept by [`dry_def`]) and what it made of it
/// (`io0..`, the bus it replaced), crossfaded by `on` and written back over
/// the bus (`ReplaceOut`).
///
/// `on` is lagged, so a bypass is a fade of ten milliseconds from what the
/// effect makes to what it was given and an unbypass the fade back. Once a
/// bypass has faded out the blend **pauses the slot it is in** (`slot`, the
/// slot's own id, through `Pause`), the effect with it: a bypassed effect is
/// a paused one, and costs nothing. A paused slot writes nothing, so the bus
/// goes on as it was given, which is what the fade had arrived at. Whoever
/// unbypasses runs the slot again and sets `on`.
pub fn blend_def(channels: usize) -> Result<Value, String> {
    check_track(channels, "blend")?;
    let mut controls = Vec::new();
    for kind in ["dry", "io"] {
        for channel in 0..channels {
            controls.push(control(&format!("{kind}{channel}"), 0.0));
        }
    }
    let on = controls.len() as u32;
    controls.push(lagged("on", 1.0));
    controls.push(control("slot", -1.0));
    let slot = on + 1;
    let mut ugens = vec![
        // 0..2: heard while `on` or its fade is above silence; the slot paused
        // once neither is.
        json!({"kind": "BinaryOpUGen", "op": "max", "inputs": [{"control": on}, {"const": 0.0}]}),
        json!({"kind": "BinaryOpUGen", "op": "gt", "inputs": [{"ugen": 0}, {"const": 0.0001}]}),
        json!({"kind": "Pause", "inputs": [{"ugen": 1}, {"control": slot}]}),
    ];
    let n = channels as u32;
    for channel in 0..n {
        let dry = ugens.len() as u32;
        ugens.push(json!({"kind": "In", "inputs": [{"control": channel}]}));
        ugens.push(json!({"kind": "In", "inputs": [{"control": n + channel}]}));
        ugens.push(json!({"kind": "BinaryOpUGen", "op": "sub", "inputs": [{"ugen": dry + 1}, {"ugen": dry}]}));
        ugens.push(json!({"kind": "Mul", "inputs": [{"ugen": dry + 2}, {"control": on}]}));
        ugens.push(json!({"kind": "Add", "inputs": [{"ugen": dry}, {"ugen": dry + 3}]}));
        ugens.push(
            json!({"kind": "ReplaceOut", "inputs": [{"control": n + channel}, {"ugen": dry + 4}]}),
        );
    }
    Ok(json!({ "name": blend_name(channels), "controls": controls, "ugens": ugens }))
}

/// The name of the graph that plays a mono def `def` on each of `channels`.
pub fn mono_name(def: &str, channels: usize) -> String {
    format!("{PREFIX}.mono.{channels}.{def}")
}

/// The control `name` of member `member`, the copy of a mono def on channel
/// `channel`: the same value for every copy, but the bus each says its gain
/// reduction on, which is one of its own.
fn copy_target(member: usize, channel: usize, name: &str) -> Value {
    if name == crate::graphs::plugin_catalog::REDUCTION {
        json!({"member": member, "control": name, "add": channel})
    } else {
        json!({"member": member, "control": name})
    }
}

/// The name of the graph an effect of `def` on a bus `channels` wide plays
/// through while its sidechain, `to` wide, is fed by `from` channels.
pub fn keyed_name(def: &str, channels: usize, from: usize, to: usize) -> String {
    format!("{PREFIX}.key.{from}.{to}.{channels}.{def}")
}

/// The name of the graph that plays a def `width` channels wide on a mono bus.
pub fn wide_name(def: &str, width: usize) -> String {
    format!("{PREFIX}.wide.{width}.{def}")
}

/// What a fold ([`route_def`]) from `from` channels to `to` is scaled by, so
/// that what is the same on every channel comes out at its own level and not
/// at the sum's.
fn fold_gain(from: usize, to: usize) -> f32 {
    let matrix = crate::dsp::channel_matrix::ChannelMatrix::downmix(from, to);
    let summed = (0..to)
        .map(|output| (0..from).map(|input| matrix.gain(output, input)).sum())
        .fold(1.0f32, f32::max);
    1.0 / summed
}

/// **An effect fitted to the bus it is on**: `def`, `width` channels wide, on
/// a bus of `channels`, as a graph the chain's slot holds as it holds any
/// effect, over the external buses `in` and `out` (an insert's are one). Every
/// one of `controls` is a port of it.
///
/// - **As wide as its bus**, it is one instance on the whole of it.
/// - **Mono on a wider bus**, one instance for each channel, an insert on its
///   own, each port setting it on all of them: the field's multi-mono.
/// - **Wider than a mono bus**, one instance on a bus of the graph's own,
///   given the channel on each of its own ([`route_def`]) and folded back over
///   it (`fold_gain`), the bus replaced as any insert replaces it.
///
/// With `key` (its control, and the channels of what feeds it and of what it
/// reads) **its sidechain is fed at another width**: folded onto a bus of the
/// graph's own, where every instance listens to the same. The port of that
/// name is the first bus of what feeds it.
pub fn fitted_graph(
    def: &str,
    controls: &[String],
    (channels, width): (usize, usize),
    key: Option<(&str, (usize, usize))>,
) -> Result<Value, String> {
    check_track(channels, "effect")?;
    check_track(width, "effect's def")?;
    if width != channels && width != 1 && channels != 1 {
        return Err(format!(
            "an effect of {width} channels on a bus of {channels}"
        ));
    }
    let external =
        |name: &str| json!({"name": name, "rate": "audio", "channels": channels, "external": true});
    let mut buses = vec![external("in"), external("out")];
    let mut members = Vec::new();
    let mut surface = serde_json::Map::new();
    let route = |from: usize, to: usize, on: &[(&str, &str, usize)]| {
        let mut set = serde_json::Map::new();
        for (control, bus, count) in on {
            set.extend((0..*count).map(|c| (format!("{control}{c}"), json!(format!("{bus}:{c}")))));
        }
        set.insert(GAIN.into(), json!(fold_gain(from, to)));
        json!({"def": route_name(from, to), "controls": set})
    };
    if let Some((key, (from, to))) = key {
        check_track(from, "sidechain source")?;
        check_track(to, "sidechain")?;
        buses.push(json!({"name": "key", "rate": "audio", "channels": to}));
        members.push(route(from, to, &[("out", "key", to)]));
        let read = (0..from).map(|c| json!({"member": 0, "control": format!("in{c}"), "add": c}));
        surface.insert(key.to_string(), read.collect());
    }
    let widened = width > channels;
    if widened {
        buses.push(json!({"name": "wide", "rate": "audio", "channels": width}));
        buses.push(json!({"name": "back", "rate": "audio", "channels": channels}));
        members.push(route(
            channels,
            width,
            &[("in", "in", channels), ("out", "wide", width)],
        ));
    }
    let first = members.len();
    let copies = if width < channels { channels } else { 1 };
    for copy in 0..copies {
        let on = |bus: &str| match copies {
            _ if widened => "wide".to_string(),
            1 => bus.to_string(),
            _ => format!("{bus}:{copy}"),
        };
        let mut set = json!({"in": on("in"), "out": on("out")});
        if let Some((key, _)) = key {
            set[key] = json!("key");
        }
        members.push(json!({"def": def, "controls": set}));
    }
    if widened {
        members.push(route(
            width,
            channels,
            &[("in", "wide", width), ("out", "back", channels)],
        ));
        // the blend all at what it is given writes that over the bus
        members.push(json!({"def": blend_name(channels),
            "controls": {"dry0": "back:0", "io0": "out:0", "on": 0.0}}));
    }
    for name in controls {
        if name == "in" || name == "out" || key.is_some_and(|(key, _)| key == name) {
            continue;
        }
        let targets = (0..copies).map(|copy| copy_target(first + copy, copy, name));
        surface.insert(name.clone(), targets.collect());
    }
    let name = match key {
        Some((_, (from, to))) => keyed_name(def, channels, from, to),
        None if widened => wide_name(def, width),
        None => mono_name(def, channels),
    };
    Ok(json!({"name": name, "buses": buses, "members": members, "surface": surface}))
}

/// **The members of a graph's effect slot**, on `bus` (`channels` wide) of
/// it, the first of them at index `first`: what the effect is given, kept
/// ([`dry_def`]); the open member, the effect, reading and replacing the bus;
/// and its blend ([`blend_def`]), in that order, which is the order the slot
/// runs them in. Answers the members and the surface ports they add.
pub fn fx_members(
    bus: &str,
    channels: usize,
    first: usize,
) -> (Vec<Value>, serde_json::Map<String, Value>) {
    let (dry, blend) = (first, first + 2);
    let mut keep = serde_json::Map::new();
    let mut back = serde_json::Map::new();
    for channel in 0..channels {
        let on = json!(format!("{bus}:{channel}"));
        keep.insert(format!("in{channel}"), on.clone());
        back.insert(format!("io{channel}"), on);
    }
    let members = vec![
        json!({"def": dry_name(channels), "slot": FX_SLOT, "controls": keep}),
        json!({"def": "", "open": true, "slot": FX_SLOT,
               "controls": {"in": format!("{bus}:0"), "out": format!("{bus}:0")}}),
        json!({"def": blend_name(channels), "slot": FX_SLOT, "controls": back}),
    ];
    let mut ports = serde_json::Map::new();
    ports.insert(FX_ON.into(), json!([{"member": blend, "control": "on"}]));
    ports.insert(
        FX_SLOT_ID.into(),
        json!([{"member": blend, "control": "slot"}]),
    );
    for channel in 0..channels {
        ports.insert(
            fx_dry_port(channel),
            json!([{"member": dry, "control": format!("out{channel}")},
                   {"member": blend, "control": format!("dry{channel}")}]),
        );
    }
    (members, ports)
}

/// **The channel strip**: `inputs` channels in, gain and mute, then the image,
/// then `outputs` channels out.
///
/// One def for the clip, the track and the master, because they are one shape.
/// `mute` multiplies rather than stopping anything (see [`MUTE`]), and `pan`
/// is a pan law over a mono input and a balance over a stereo one (see
/// [`PAN`]) -- so a mono take on a stereo track is centred at -3 dB a side,
/// which is what every mixer does and what naming one channel would not.
///
/// Onto more than two channels a mono or a stereo input keeps that image on
/// the front pair, the first two of every layout, and leaves the others
/// silent: a mono signal on all of them would be on the LFE too, and
/// 7.6 LU louder.
///
/// Each channel is its own `Out`, because a UGen has one output; the bus
/// indices come in as separate controls (`out0`, `out1`), which is what
/// `"mix:1"` in a GraphDef exists to fill.
pub fn strip_def(inputs: usize, outputs: usize) -> Result<Value, String> {
    check_track(inputs, "strip inputs")?;
    check_track(outputs, "strip outputs")?;
    if inputs > MAX_CHANNELS {
        return Ok(wide_strip_def(inputs, outputs));
    }
    // Past stereo the image is on the front pair, and the others are silent.
    let outs = outputs.max(MAX_CHANNELS);
    let mut controls = vec![control("in0", 0.0), control("in1", 0.0)];
    for channel in 0..outs {
        controls.push(control(&format!("out{channel}"), 0.0));
    }
    controls.push(lagged(GAIN, 1.0));
    controls.push(lagged(MUTE, 0.0));
    controls.push(lagged(PAN, 0.0));
    controls.push(lagged(WIDTH, 1.0));
    controls.push(lagged(SOLO_MUTE, 0.0));
    controls.push(lagged(VCA, 1.0));
    // Control indices, by the order above.
    const IN0: u32 = 0;
    const IN1: u32 = 1;
    const OUT0: u32 = 2;
    const OUT1: u32 = 3;
    let first = 2 + outs as u32;
    let [gain_c, mute_c, pan_c, width_c, solo_c, vca_c] = [0, 1, 2, 3, 4, 5].map(|n| first + n);

    let mut ugens: Vec<Value> = Vec::new();
    let push = |u: Value, ugens: &mut Vec<Value>| -> u32 {
        ugens.push(u);
        (ugens.len() - 1) as u32
    };

    // The fader: gain, then mute as `1 - mute` so it is a control like any
    // other and rides the same lag, and a solo's mute beside it.
    let unmuted = push(
        json!({"kind": "BinaryOpUGen", "op": "sub",
               "inputs": [{"const": 1.0}, {"control": mute_c}]}),
        &mut ugens,
    );
    let unsoloed = push(
        json!({"kind": "BinaryOpUGen", "op": "sub",
               "inputs": [{"const": 1.0}, {"control": solo_c}]}),
        &mut ugens,
    );
    let open = push(
        json!({"kind": "Mul", "inputs": [{"ugen": unmuted}, {"ugen": unsoloed}]}),
        &mut ugens,
    );
    let faded = push(
        json!({"kind": "Mul", "inputs": [{"ugen": open}, {"control": gain_c}]}),
        &mut ugens,
    );
    // and the VCAs' gain beside the fader's
    let level = push(
        json!({"kind": "Mul", "inputs": [{"ugen": faded}, {"control": vca_c}]}),
        &mut ugens,
    );

    let read0 = push(
        json!({"kind": "In", "inputs": [{"control": IN0}]}),
        &mut ugens,
    );
    let left_in = push(
        json!({"kind": "Mul", "inputs": [{"ugen": read0}, {"ugen": level}]}),
        &mut ugens,
    );
    let right_in = if inputs == 2 {
        let read1 = push(
            json!({"kind": "In", "inputs": [{"control": IN1}]}),
            &mut ugens,
        );
        Some(push(
            json!({"kind": "Mul", "inputs": [{"ugen": read1}, {"ugen": level}]}),
            &mut ugens,
        ))
    } else {
        None
    };

    let (left, right) = match (inputs, outputs, right_in) {
        // Mono in, stereo out: a **pan**, with the law. Not the same signal
        // twice -- that is 3 dB too loud in the middle and is the mistake this
        // names on purpose.
        (1, 2.., _) => {
            let l = push(
                json!({"kind": "Pan2", "inputs": [
                    {"ugen": left_in}, {"control": pan_c}, {"const": 1.0}, {"const": 0.0}]}),
                &mut ugens,
            );
            let r = push(
                json!({"kind": "Pan2", "inputs": [
                    {"ugen": left_in}, {"control": pan_c}, {"const": 1.0}, {"const": 1.0}]}),
                &mut ugens,
            );
            (l, Some(r))
        }
        // Stereo in, stereo out: a **balance**, then the width.
        //
        // A balance *attenuates one side* and leaves the centre alone, which is
        // what `Balance2` is not: that applies the equal-power pan law to a
        // stereo pair, so a centred strip comes out 3 dB down and three strips
        // in series -- clip, track, master -- take 9 dB off a mix for
        // nothing. So the law is written here: `min(1, 1 -/+ pan)`, unity at the
        // centre and silence at the far end.
        (2, 2.., Some(right_in)) => {
            let lg = push(
                json!({"kind": "BinaryOpUGen", "op": "sub",
                       "inputs": [{"const": 1.0}, {"control": pan_c}]}),
                &mut ugens,
            );
            let lg = push(
                json!({"kind": "BinaryOpUGen", "op": "min",
                       "inputs": [{"ugen": lg}, {"const": 1.0}]}),
                &mut ugens,
            );
            let rg = push(
                json!({"kind": "Add", "inputs": [{"const": 1.0}, {"control": pan_c}]}),
                &mut ugens,
            );
            let rg = push(
                json!({"kind": "BinaryOpUGen", "op": "min",
                       "inputs": [{"ugen": rg}, {"const": 1.0}]}),
                &mut ugens,
            );
            let bl = push(
                json!({"kind": "Mul", "inputs": [{"ugen": left_in}, {"ugen": lg}]}),
                &mut ugens,
            );
            let br = push(
                json!({"kind": "Mul", "inputs": [{"ugen": right_in}, {"ugen": rg}]}),
                &mut ugens,
            );
            let wl = push(
                json!({"kind": "StereoWidth", "inputs": [
                    {"ugen": bl}, {"ugen": br}, {"control": width_c}, {"const": 0.0}]}),
                &mut ugens,
            );
            let wr = push(
                json!({"kind": "StereoWidth", "inputs": [
                    {"ugen": bl}, {"ugen": br}, {"control": width_c}, {"const": 1.0}]}),
                &mut ugens,
            );
            (wl, Some(wr))
        }
        // Stereo in, mono out: the sum, which is the honest downmix at this
        // width and the only one anybody agrees on.
        (2, 1, Some(right_in)) => {
            let sum = push(
                json!({"kind": "Add", "inputs": [{"ugen": left_in}, {"ugen": right_in}]}),
                &mut ugens,
            );
            (sum, None)
        }
        // Mono in, mono out: the signal.
        (1, 1, _) => (left_in, None),
        _ => unreachable!("check() refused every other width"),
    };

    ugens.push(json!({"kind": "Out", "inputs": [{"control": OUT0}, {"ugen": left}]}));
    if let Some(right) = right {
        ugens.push(json!({"kind": "Out", "inputs": [{"control": OUT1}, {"ugen": right}]}));
    }

    Ok(json!({ "name": strip_name(inputs, outputs), "controls": controls, "ugens": ugens }))
}

/// **A strip of an input past stereo**: `inputs` channels in through the
/// implicit matrix, each at the gain and the mute, onto `outputs` channels
/// out. It has no image: a pan and a
/// balance are laws over one and two channels, so `pan` and `width` are
/// declared, for a surface every strip shares, and move nothing.
fn wide_strip_def(inputs: usize, outputs: usize) -> Value {
    let (ins, outs) = (inputs.max(MAX_CHANNELS), outputs.max(MAX_CHANNELS));
    let mut controls = Vec::new();
    for channel in 0..ins {
        controls.push(control(&format!("in{channel}"), 0.0));
    }
    for channel in 0..outs {
        controls.push(control(&format!("out{channel}"), 0.0));
    }
    let (gain, mute) = ((ins + outs) as u32, (ins + outs + 1) as u32);
    let (solo, vca) = ((ins + outs + 4) as u32, (ins + outs + 5) as u32);
    controls.push(lagged(GAIN, 1.0));
    controls.push(lagged(MUTE, 0.0));
    controls.push(lagged(PAN, 0.0));
    controls.push(lagged(WIDTH, 1.0));
    controls.push(lagged(SOLO_MUTE, 0.0));
    controls.push(lagged(VCA, 1.0));
    let mut ugens = vec![
        json!({"kind": "BinaryOpUGen", "op": "sub",
               "inputs": [{"const": 1.0}, {"control": mute}]}),
        json!({"kind": "BinaryOpUGen", "op": "sub",
               "inputs": [{"const": 1.0}, {"control": solo}]}),
        json!({"kind": "Mul", "inputs": [{"ugen": 0}, {"ugen": 1}]}),
        json!({"kind": "Mul", "inputs": [{"ugen": 2}, {"control": gain}]}),
        json!({"kind": "Mul", "inputs": [{"ugen": 3}, {"control": vca}]}),
    ];
    let matrix = crate::dsp::channel_matrix::ChannelMatrix::downmix(inputs, outputs);
    matrix_out(&mut ugens, &matrix, Some(json!({"ugen": 4})), ins);
    json!({ "name": strip_name(inputs, outputs), "controls": controls, "ugens": ugens })
}

/// **A track's channels into a master of another width, through a fixed
/// matrix**: the standard downmix (`ChannelMatrix::downmix`) onto a narrower
/// master, the implicit conversion onto a wider one, at the send's gain.
/// What a track wider than stereo leaves by, since a pan and a balance stop
/// at two.
pub fn route_def(inputs: usize, outputs: usize) -> Result<Value, String> {
    check_track(inputs, "route inputs")?;
    check_track(outputs, "route outputs")?;
    let (ins, outs) = (inputs.max(MAX_CHANNELS), outputs.max(MAX_CHANNELS));
    let mut controls = Vec::new();
    for channel in 0..ins {
        controls.push(control(&format!("in{channel}"), 0.0));
    }
    for channel in 0..outs {
        controls.push(control(&format!("out{channel}"), 0.0));
    }
    controls.push(lagged(GAIN, 1.0));
    let gain = (ins + outs) as u32;
    let mut ugens = Vec::new();
    let matrix = crate::dsp::channel_matrix::ChannelMatrix::downmix(inputs, outputs);
    matrix_out(&mut ugens, &matrix, Some(json!({"control": gain})), ins);
    Ok(json!({ "name": route_name(inputs, outputs), "controls": controls, "ugens": ugens }))
}

/// **A matrix as UGens**: input `i` read off the bus control `i` names, and
/// output `o` the sum of the inputs its row names at their gains, times
/// `level` when one is given, written to the bus control `first_out + o`
/// names. An output the matrix leaves silent is not written.
fn matrix_out(
    ugens: &mut Vec<Value>,
    matrix: &crate::dsp::channel_matrix::ChannelMatrix,
    level: Option<Value>,
    first_out: usize,
) {
    let mut push = |unit: Value| -> u32 {
        ugens.push(unit);
        (ugens.len() - 1) as u32
    };
    let read: Vec<u32> = (0..matrix.inputs())
        .map(|input| push(json!({"kind": "In", "inputs": [{"control": input}]})))
        .collect();
    for output in 0..matrix.outputs() {
        let mut sum: Option<u32> = None;
        for (input, &at) in read.iter().enumerate() {
            let gain = matrix.gain(output, input);
            if gain == 0.0 {
                continue;
            }
            let term = if gain == 1.0 {
                at
            } else {
                push(json!({"kind": "Mul", "inputs": [{"ugen": at}, {"const": gain}]}))
            };
            sum = Some(match sum {
                None => term,
                Some(s) => push(json!({"kind": "Add", "inputs": [{"ugen": s}, {"ugen": term}]})),
            });
        }
        let Some(mut signal) = sum else {
            continue;
        };
        if let Some(level) = &level {
            signal = push(json!({"kind": "Mul", "inputs": [{"ugen": signal}, level]}));
        }
        push(json!({"kind": "Out", "inputs": [
            {"control": first_out + output}, {"ugen": signal}]}));
    }
}

/// The buses a strip's `in`/`out` controls are wired to, given a bus name and a
/// width: a control for every channel, at least two of each. A channel the
/// bus does not have is left on channel 0 -- the def never reads it.
fn strip_wiring(input: &str, inputs: usize, output: &str, outputs: usize) -> Value {
    let mut wiring = serde_json::Map::new();
    for channel in 0..inputs.max(MAX_CHANNELS) {
        let on = if channel < inputs { channel } else { 0 };
        wiring.insert(format!("in{channel}"), json!(format!("{input}:{on}")));
    }
    for channel in 0..outputs.max(MAX_CHANNELS) {
        let on = if channel < outputs { channel } else { 0 };
        wiring.insert(format!("out{channel}"), json!(format!("{output}:{on}")));
    }
    Value::Object(wiring)
}

/// The buses a meter reads, given the strip's output bus and its width.
fn meter_wiring(input: &str, channels: usize) -> Value {
    let mut wiring = serde_json::Map::new();
    for channel in 0..channels.max(MAX_CHANNELS) {
        let on = if channel < channels { channel } else { 0 };
        wiring.insert(format!("in{channel}"), json!(format!("{input}:{on}")));
    }
    Value::Object(wiring)
}

/// The meter port of channel `channel`: where a host says that channel's level
/// is written ([`METER_OUT0`], [`METER_OUT1`], and on past stereo).
pub fn meter_out_port(channel: usize) -> String {
    meter_port(METER_SLOT, &format!("out{channel}"))
}

/// The surface a track and the master share: the four controls of their own
/// strip, the send's gain, and the meter slot's, one `meter/out` per channel
/// of a strip `channels` wide -- which is what lets a host say **where** it
/// wants the level written without learning a private bus.
fn surface_of(meter: usize, channels: usize) -> Value {
    let mut surface = json!({
        GAIN:  [{"member": 0, "control": GAIN}],
        PAN:   [{"member": 0, "control": PAN}],
        WIDTH: [{"member": 0, "control": WIDTH}],
        MUTE:  [{"member": 0, "control": MUTE}],
        SOLO_MUTE: [{"member": 0, "control": SOLO_MUTE}],
        VCA: [{"member": 0, "control": VCA}],
        SEND_GAIN: [{"member": 1, "control": GAIN}],
    });
    meter_surface(&mut surface, meter, METER_SLOT, channels);
    surface
}

/// **The ports of the meters in `slot`**, the member `meter` of the graph:
/// one `out` per channel of a strip `channels` wide, its fall, its hold and
/// its reset, each named by [`meter_port`].
fn meter_surface(surface: &mut Value, meter: usize, slot: &str, channels: usize) {
    let object = surface.as_object_mut().expect("an object");
    let controls = (0..channels.max(MAX_CHANNELS))
        .map(|channel| format!("out{channel}"))
        .chain(["decay", "hold", "reset"].map(str::to_string));
    for control in controls {
        object.insert(
            meter_port(slot, &control),
            json!([{"member": meter, "control": control}]),
        );
    }
}

/// **A clip**: readers onto a private bus, then a strip onto the bus the track
/// hands it.
///
/// The readers are a **slot** because a source has as many channels as it has
/// and a box may be re-cut while it sounds; the effect chain is a slot for the
/// same reason and is empty today. The clip does not decide where it goes: `out`
/// is external, so one clip def is every clip on every track.
pub fn clip_graph(inputs: usize, outputs: usize) -> Result<Value, String> {
    check(inputs, "clip inputs")?;
    check(outputs, "clip outputs")?;
    let mut clip = json!({
        "name": clip_name(inputs, outputs),
        "buses": [
            {"name": "src", "rate": "audio", "channels": inputs},
            {"name": OUT_BUS, "rate": "audio", "channels": outputs, "external": true},
        ],
        "members": [
            // 0: the strip. Shared: one per clip, however many readers there are.
            {"def": strip_name(inputs, outputs),
             "controls": strip_wiring("src", inputs, OUT_BUS, outputs)},
            // 1: one reader per channel of the source.
            {"def": reader_name(), "slot": SOURCE_SLOT,
             "controls": {
                 "out0": "src:0",
                 "out1": if inputs == 2 { "src:1" } else { "src:0" },
             }},
        ],
        "surface": {
            GAIN:  [{"member": 0, "control": GAIN}],
            PAN:   [{"member": 0, "control": PAN}],
            WIDTH: [{"member": 0, "control": WIDTH}],
            MUTE:  [{"member": 0, "control": MUTE}],
            // The reader's own, which is the slot's surface rather than the
            // clip's: a box with two channels has two of each.
            AT:    [{"member": 1, "control": AT}],
            SPAN:  [{"member": 1, "control": SPAN}],
            START: [{"member": 1, "control": START}],
            BUF:   [{"member": 1, "control": BUF}],
            CHAN:  [{"member": 1, "control": CHAN}],
            LOOP:  [{"member": 1, "control": LOOP}],
            FADE_IN:  [{"member": 1, "control": FADE_IN}],
            FADE_OUT: [{"member": 1, "control": FADE_OUT}],
            FADE_IN_SHAPE:  [{"member": 1, "control": FADE_IN_SHAPE}],
            FADE_IN_CURVE:  [{"member": 1, "control": FADE_IN_CURVE}],
            FADE_OUT_SHAPE: [{"member": 1, "control": FADE_OUT_SHAPE}],
            FADE_OUT_CURVE: [{"member": 1, "control": FADE_OUT_CURVE}],
            // where it lands on the clip's channels: the region's matrix
            (READER_GAINS[0]): [{"member": 1, "control": READER_GAINS[0]}],
            (READER_GAINS[1]): [{"member": 1, "control": READER_GAINS[1]}],
            "source/gain": [{"member": 1, "control": GAIN}],
        },
        "defaults": { GAIN: 1.0, WIDTH: 1.0 }
    });
    with_effects(&mut clip, "src", inputs);
    Ok(clip)
}

/// **A graph's effect slots**, on `bus` of it, `channels` wide: the region's
/// chain on its source, a track's on its mix, the master's on its own
/// ([`fx_members`]).
pub(super) fn with_effects(graph: &mut Value, bus: &str, channels: usize) {
    let first = graph["members"].as_array().map_or(0, Vec::len);
    let (members, ports) = fx_members(bus, channels, first);
    if let Some(list) = graph["members"].as_array_mut() {
        list.extend(members);
    }
    if let Some(surface) = graph["surface"].as_object_mut() {
        surface.extend(ports);
    }
}

/// The widths a region read apart may have on a track of `channels`: the
/// track's, and one on a track of two ([`fed_clip_slot`]).
fn fed_widths(channels: usize) -> impl Iterator<Item = usize> {
    std::iter::once(channels).chain((channels == 2).then_some(1))
}

/// **A region read apart, in the application**: one feed reader per channel
/// it is read on ([`feed_def`], in [`FEED_SLOT`]) onto a private bus, its
/// effects there, and a strip onto the bus the track hands it.
///
/// What the reader plays is the region already read the way its track's take
/// reads its regions -- its window, its edges, its level, its matrix --
/// so the strip is at unity unless a curve over the region's own ports drives
/// it. Read on one channel of a track of two, the strip is a pan.
pub fn fed_clip_graph(inputs: usize, channels: usize) -> Result<Value, String> {
    check_track(inputs, "fed clip inputs")?;
    check_track(channels, "fed clip")?;
    let mut clip = json!({
        "name": fed_clip_name(inputs, channels),
        "buses": [
            {"name": "src", "rate": "audio", "channels": inputs},
            {"name": OUT_BUS, "rate": "audio", "channels": channels, "external": true},
        ],
        "members": [
            {"def": strip_name(inputs, channels),
             "controls": strip_wiring("src", inputs, OUT_BUS, channels)},
            {"def": feed_name(), "slot": FEED_SLOT, "controls": {OUT_BUS: "src:0"}},
        ],
        "surface": {
            GAIN:  [{"member": 0, "control": GAIN}],
            PAN:   [{"member": 0, "control": PAN}],
            WIDTH: [{"member": 0, "control": WIDTH}],
            MUTE:  [{"member": 0, "control": MUTE}],
            BUF:   [{"member": 1, "control": BUF}],
            CHAN:  [{"member": 1, "control": CHAN}],
            SPAN:  [{"member": 1, "control": SPAN}],
        },
        "defaults": { GAIN: 1.0, WIDTH: 1.0 }
    });
    with_effects(&mut clip, "src", inputs);
    Ok(clip)
}

/// **A box's voice bus onto its clip**: [`VOICE_CHANNELS`] channels read off
/// the buses `in0..` name and written onto `out0..`, through the box's fades.
///
/// Each bus index is a control of its own, as a reader's are
/// ([`reader_def`]), rather than a base and an offset: the wiring is whole in
/// the graph that holds it, and the group's sort orders the `In` and the
/// `Out` by controls it reads with nothing worked out.
///
/// # A box of notes fades as a box of samples does
///
/// A region's fades are its edges whatever fills it, so the voices are heard
/// through the very envelope a reader plays ([`reader_def`]): [`AT`] and
/// [`SPAN`] say where the box is on the transport, [`FADE_IN`] and
/// [`FADE_OUT`] how long its edges are, in frames, and the shapes theirs.
/// Outside the box the envelope is silence, as a reader's gate is: a note's
/// tail past the box's end is cut there, as a recording past it is.
pub fn input_def() -> Value {
    let mut controls = Vec::new();
    for channel in 0..VOICE_CHANNELS {
        controls.push(control(&voice_port(channel), 0.0));
    }
    for channel in 0..VOICE_CHANNELS {
        controls.push(control(&format!("out{channel}"), 0.0));
    }
    let edges = 2 * VOICE_CHANNELS;
    controls.extend([
        control(AT, 0.0),
        control(SPAN, 0.0),
        control(FADE_IN, 0.0),
        control(FADE_OUT, 0.0),
        control(FADE_IN_SHAPE, envshape::SHAPE_WELCH as f32),
        control(FADE_IN_CURVE, 0.0),
        control(FADE_OUT_SHAPE, envshape::SHAPE_WELCH as f32),
        control(FADE_OUT_CURVE, 0.0),
    ]);
    let (at, span, fade_in, fade_out) = (edges, edges + 1, edges + 2, edges + 3);
    let (in_shape, in_curve, out_shape, out_curve) = (edges + 4, edges + 5, edges + 6, edges + 7);
    // The reader's envelope, ugen for ugen ([`reader_def`], 0..3 and 11..20):
    // the gate, the fade in and the fade out, multiplied.
    let mut ugens = vec![
        // 0..3: engine samples since the box began, and whether that is inside it.
        json!({"kind": "TransportPos", "inputs": [{"control": at}]}),
        json!({"kind": "BinaryOpUGen", "op": "ge", "inputs": [{"ugen": 0}, {"const": 0.0}]}),
        json!({"kind": "BinaryOpUGen", "op": "lt", "inputs": [{"ugen": 0}, {"control": span}]}),
        json!({"kind": "Mul", "inputs": [{"ugen": 1}, {"ugen": 2}]}),
        // 4..7: the fade in.
        json!({"kind": "BinaryOpUGen", "op": "max", "inputs": [{"control": fade_in}, {"const": 1.0}]}),
        json!({"kind": "Add", "inputs": [{"ugen": 0}, {"const": 1.0}]}),
        json!({"kind": "BinaryOpUGen", "op": "div", "inputs": [{"ugen": 5}, {"ugen": 4}]}),
        json!({"kind": "EnvShape", "inputs": [
            {"ugen": 6}, {"const": 0.0}, {"const": 1.0}, {"control": in_shape}, {"control": in_curve}
        ]}),
        // 8..12: the fade out.
        json!({"kind": "BinaryOpUGen", "op": "max", "inputs": [{"control": fade_out}, {"const": 1.0}]}),
        json!({"kind": "BinaryOpUGen", "op": "sub", "inputs": [{"control": span}, {"ugen": 0}]}),
        json!({"kind": "BinaryOpUGen", "op": "div", "inputs": [{"ugen": 9}, {"ugen": 8}]}),
        json!({"kind": "BinaryOpUGen", "op": "sub", "inputs": [{"const": 1.0}, {"ugen": 10}]}),
        json!({"kind": "EnvShape", "inputs": [
            {"ugen": 11}, {"const": 1.0}, {"const": 0.0}, {"control": out_shape}, {"control": out_curve}
        ]}),
        // 13..14: the envelope, gated.
        json!({"kind": "Mul", "inputs": [{"ugen": 7}, {"ugen": 12}]}),
        json!({"kind": "Mul", "inputs": [{"ugen": 13}, {"ugen": 3}]}),
    ];
    let envelope = 14;
    for channel in 0..VOICE_CHANNELS {
        let read = ugens.len();
        ugens.push(json!({"kind": "In", "inputs": [{"control": channel}]}));
        ugens.push(json!({"kind": "Mul", "inputs": [{"ugen": read}, {"ugen": envelope}]}));
        ugens.push(json!({"kind": "Out", "inputs": [
            {"control": VOICE_CHANNELS + channel}, {"ugen": read + 1}]}));
    }
    json!({ "name": input_name(), "controls": controls, "ugens": ugens })
}

/// **A box of notes**: the bus its voices sound into onto a private bus, then
/// a strip onto the bus the track hands it -- [`clip_graph`] with an input
/// where the readers are.
///
/// The voices are not members of it. A note is made and freed as the
/// transport plays, by the event lane, in a group of its own before the
/// multitrack; what makes it this box's is the bus it writes (`out`, the
/// control an event's `out` key sets), which is the caller's to allocate and
/// to say here, on [`voice_port`]. So the box has the clip's own surface --
/// its gain, its image, its mute, each a port a curve may drive -- and a note
/// keeps whatever its def and its own curves make of it before that.
pub fn voices_graph(outputs: usize) -> Result<Value, String> {
    check_track(outputs, "voices outputs")?;
    let inputs = VOICE_CHANNELS;
    let mut wiring = serde_json::Map::new();
    let mut surface = json!({
        GAIN:  [{"member": 0, "control": GAIN}],
        PAN:   [{"member": 0, "control": PAN}],
        WIDTH: [{"member": 0, "control": WIDTH}],
        MUTE:  [{"member": 0, "control": MUTE}],
        // The box's edges, which the input plays (`input_def`).
        AT:       [{"member": 1, "control": AT}],
        SPAN:     [{"member": 1, "control": SPAN}],
        FADE_IN:  [{"member": 1, "control": FADE_IN}],
        FADE_OUT: [{"member": 1, "control": FADE_OUT}],
        FADE_IN_SHAPE:  [{"member": 1, "control": FADE_IN_SHAPE}],
        FADE_IN_CURVE:  [{"member": 1, "control": FADE_IN_CURVE}],
        FADE_OUT_SHAPE: [{"member": 1, "control": FADE_OUT_SHAPE}],
        FADE_OUT_CURVE: [{"member": 1, "control": FADE_OUT_CURVE}],
    });
    for channel in 0..inputs {
        wiring.insert(format!("out{channel}"), json!(format!("src:{channel}")));
        surface[voice_port(channel)] = json!([{"member": 1, "control": voice_port(channel)}]);
    }
    let mut voices = json!({
        "name": voices_name(outputs),
        "buses": [
            {"name": "src", "rate": "audio", "channels": inputs},
            {"name": OUT_BUS, "rate": "audio", "channels": outputs, "external": true},
        ],
        "members": [
            {"def": strip_name(inputs, outputs),
             "controls": strip_wiring("src", inputs, OUT_BUS, outputs)},
            {"def": input_name(), "controls": wiring},
        ],
        "surface": surface,
        "defaults": { GAIN: 1.0, WIDTH: 1.0 }
    });
    with_effects(&mut voices, "src", inputs);
    Ok(voices)
}

/// **A track**: clips onto a private mix bus, then a strip onto the track's own
/// output bus, and from there onto the bus the master hands it.
///
/// The clips are a slot of **nested graphs**, which is what a clip being a
/// thing with its own gain, its own image and its own chain amounts to; the
/// track's own effects are the same slot shape and are empty today. A box of
/// notes is one more of them ([`VOICE_SLOT`]), onto the same mix bus.
///
/// The strip does not write into the master directly, and the node in between
/// is what makes a meter mean anything -- see [`POST_BUS`] and [`send_def`].
///
/// # `channels` wide all the way to its meter, `master` wide on its way out
///
/// The mix bus, the strip and the output bus are the **track's** width, so a
/// mono track is one channel through its fader and one channel in its meter,
/// which is what a hand reads on a mono strip. What leaves it has to be as
/// wide as the master, and that is the node in between:
///
/// - **the same width**: the send, a wire with a gain;
/// - **mono into stereo or wider**: a pan, with the law, on the front pair
///   -- the strip written for one channel in. The track's `pan` drives *this* one, because one
///   channel has no image to balance before it;
/// - **stereo into mono**: the sum, after the track's own balance and width.
///
/// So `pan` is one port on every track and it lands on whichever stage has an
/// image to move, which is the rule [`PAN`] already states for a strip.
pub fn track_graph(channels: usize, master: usize) -> Result<Value, String> {
    check_track(channels, "track")?;
    check_track(master, "multitrack")?;
    let way_out = way_out(channels, master);
    let mut members = vec![
        json!({"def": strip_name(channels, channels),
               "controls": strip_wiring(MIX_BUS, channels, POST_BUS, channels)}),
        json!({"def": way_out,
               "controls": strip_wiring(POST_BUS, channels, OUT_BUS, master)}),
        // what it is given, before its effects, onto the bus they process
        json!({"def": dry_name(channels), "controls": copy_wiring(SRC_BUS, MIX_BUS, channels)}),
    ];
    // a box of samples played by readers of its own, for the widths a clip is
    // written for; a wider track is read by its feed alone
    if channels <= MAX_CHANNELS {
        for inputs in 1..=MAX_CHANNELS {
            members.push(json!({"def": clip_name(inputs, channels), "kind": "graph",
                                "slot": clip_slot(inputs), "controls": {OUT_BUS: SRC_BUS}}));
        }
    }
    let meter = members.len();
    members.push(
        json!({"def": track_meter_name(channels), "slot": METER_SLOT,
                        "controls": meter_wiring(POST_BUS, channels)}),
    );
    // **the meters before the fader**, a slot each, which the strip fills
    // in place of the one after it when it reads there
    let before: Vec<(usize, String)> = [Tap::PreFader, Tap::PreEffects]
        .into_iter()
        .map(|tap| {
            members.push(
                json!({"def": track_meter_name(channels), "slot": meter_slot(tap),
                                "controls": meter_wiring(tap.bus(), channels)}),
            );
            (members.len() - 1, meter_slot(tap))
        })
        .collect();
    members.push(
        json!({"def": voices_name(channels), "kind": "graph", "slot": VOICE_SLOT,
                        "controls": {OUT_BUS: SRC_BUS}}),
    );
    for inputs in fed_widths(channels) {
        members.push(
            json!({"def": fed_clip_name(inputs, channels), "kind": "graph",
                   "slot": fed_clip_slot(inputs, channels), "controls": {OUT_BUS: SRC_BUS}}),
        );
    }
    let feed = members.len();
    members.push(json!({"def": feed_name(), "slot": FEED_SLOT,
                        "controls": {OUT_BUS: format!("{SRC_BUS}:0")}}));
    // **Its routing**: a bus it is fed by, its output to a bus, and a send
    // at each tap, each an open slot whose def says the width at the other
    // end (`routing_def`)
    let mut into = serde_json::Map::new();
    for channel in 0..channels {
        into.insert(
            format!("out{channel}"),
            json!(format!("{SRC_BUS}:{channel}")),
        );
    }
    members.push(json!({"def": "", "open": true, "slot": INPUT_SLOT, "controls": into}));
    members.push(json!({"def": "", "open": true, "slot": OUTPUT_SLOT,
                        "controls": in_wiring(POST_BUS, channels)}));
    for tap in Tap::ALL {
        members.push(json!({"def": "", "open": true, "slot": send_slot(tap),
                            "controls": in_wiring(tap.bus(), channels)}));
    }
    let mut surface = surface_of(meter, channels);
    for (member, slot) in &before {
        meter_surface(&mut surface, *member, slot, channels);
    }
    if channels == 1 && master > 1 {
        surface[PAN] = json!([{"member": 1, "control": PAN}]);
    }
    for channel in 0..way_out_ports(channels, master) {
        surface[way_out_port(channel)] = json!([{"member": 1, "control": format!("out{channel}")}]);
    }
    // the feed slot's own controls, which each of its readers answers
    for control in [BUF, CHAN, SPAN] {
        surface[control] = json!([{"member": feed, "control": control}]);
    }
    let mut track = json!({
        "name": track_name(channels, master),
        "buses": [
            {"name": SRC_BUS, "rate": "audio", "channels": channels},
            {"name": MIX_BUS, "rate": "audio", "channels": channels},
            {"name": POST_BUS, "rate": "audio", "channels": channels},
            {"name": OUT_BUS, "rate": "audio", "channels": master, "external": true},
        ],
        "members": members,
        "surface": surface,
        "defaults": { GAIN: 1.0, WIDTH: 1.0 }
    });
    with_effects(&mut track, MIX_BUS, channels);
    Ok(track)
}

/// **The def a track `channels` wide leaves by into a destination
/// `outputs` wide**: a send at one width, a strip (a pan, a balance, the
/// stereo sum) from one or into one channel, and the routing matrix past
/// them, which downmixes by the standard table ([`route_def`]).
pub fn way_out(channels: usize, outputs: usize) -> String {
    if channels == outputs && outputs <= MAX_CHANNELS {
        send_name(channels)
    } else if channels == 1 || channels.max(outputs) <= MAX_CHANNELS {
        strip_name(channels, outputs)
    } else {
        route_name(channels, outputs)
    }
}

/// **The def a track `channels` wide sends or routes through into a bus
/// `outputs` wide**, in an open slot: a strip, which has the level, the
/// pan, the mute and the solo's mute a send and an output answer to.
pub fn routing_def(channels: usize, outputs: usize) -> String {
    strip_name(channels, outputs)
}

/// **The def a track fed by a bus `channels` wide reads it through**: a
/// copy onto its own bus ([`bus_input_def`]).
pub fn input_def_name(channels: usize) -> String {
    format!("{PREFIX}.busin.{channels}")
}

/// **What a track reads its bus through**: a copy that takes what the bus
/// held a block ago where nothing has written it in this one, so tracks whose
/// buses make a loop are heard around it, one block late, and any other as it
/// is.
pub fn bus_input_def(channels: usize) -> Result<Value, String> {
    copy_def(channels, input_def_name(channels), "InFeedback")
}

/// The `out` half of a copy's wiring onto `to`, `channels` wide: what a
/// copy whose `in` its slot is given writes.
fn copy_out_wiring(to: &str, channels: usize) -> Value {
    let mut wiring = serde_json::Map::new();
    for channel in 0..channels {
        wiring.insert(format!("out{channel}"), json!(format!("{to}:{channel}")));
    }
    Value::Object(wiring)
}

/// A copy's wiring, `from` onto `to`, `channels` wide.
fn copy_wiring(from: &str, to: &str, channels: usize) -> Value {
    let mut wiring = serde_json::Map::new();
    for channel in 0..channels {
        wiring.insert(format!("in{channel}"), json!(format!("{from}:{channel}")));
        wiring.insert(format!("out{channel}"), json!(format!("{to}:{channel}")));
    }
    Value::Object(wiring)
}

/// The `in` controls of a strip that reads `bus`, `channels` wide: at least
/// two, a channel the bus does not have left on its first.
fn in_wiring(bus: &str, channels: usize) -> Value {
    let mut wiring = serde_json::Map::new();
    for channel in 0..channels.max(MAX_CHANNELS) {
        let on = if channel < channels { channel } else { 0 };
        wiring.insert(format!("in{channel}"), json!(format!("{bus}:{on}")));
    }
    Value::Object(wiring)
}

/// **The tracks' group**: every track onto the bus it is handed (`out`, the
/// master's mix bus), and nothing else.
///
/// It exists for the transport. A multitrack's tracks follow it and its master
/// does not -- the master's meter must fall on a pause and its declick must run
/// across a stop -- so the tracks are one subtree the transport governs, and
/// the master is around it. A slot and not a member, because the transport is
/// bound by node id and a slot's id is the caller's; one per multitrack.
///
/// **A slot per track width** ([`track_slot`]), each naming the track graph of
/// that width into this master's: a track is added to the one its own width
/// names, whatever the others are.
pub fn tracks_graph(channels: usize) -> Result<Value, String> {
    check_track(channels, "tracks")?;
    let members: Vec<Value> = (1..=MAX_TRACK_CHANNELS)
        .map(|track| {
            json!({"def": track_name(track, channels), "kind": "graph",
                   "slot": track_slot(track), "controls": {OUT_BUS: OUT_BUS}})
        })
        .collect();
    Ok(json!({
        "name": tracks_name(channels),
        "buses": [
            {"name": OUT_BUS, "rate": "audio", "channels": channels, "external": true},
        ],
        "members": members,
        // each track writes buses of its own and the master sums them
        // (`RETURN_SLOT`), so the tracks run side by side
        "parallel": true,
    }))
}

/// **The multitrack**: tracks onto the master bus, then the master strip onto its
/// own output, and a send from there onto the hardware.
///
/// The master is the same strip as everything else, which is the point -- the
/// last fader in the chain is not a different kind of thing, and it is metered
/// by the same slot for the same reason.
///
/// **The tracks are inside a slot of this** rather than instances beside it,
/// and that is not a nicety: a track's output is a bus, the master's mix bus is
/// private to the master's instance, and a graph instantiated on its own could
/// never name it. Containment is what lets the master hand each track the bus
/// it writes to -- so a whole multitrack is *one* `/graph_new`, and every track,
/// clip and reader after it is a slot added to what is already sounding.
///
/// **The slot is the tracks' group** ([`tracks_graph`], [`TRANSPORT_SLOT`]),
/// which is what the transport governs: a stop freezes the tracks and leaves
/// the master strip, its meter and its way out ([`out_def`]) running, so the
/// meter falls and the declick is heard across the stop.
pub fn multitrack_graph(channels: usize) -> Result<Value, String> {
    check_track(channels, "multitrack")?;
    let mut multitrack = json!({
        "name": multitrack_name(channels),
        "buses": [
            {"name": MIX_BUS, "rate": "audio", "channels": channels},
            {"name": POST_BUS, "rate": "audio", "channels": channels},
        ],
        "members": [
            {"def": strip_name(channels, channels),
             "controls": strip_wiring(MIX_BUS, channels, POST_BUS, channels)},
            {"def": out_name(channels),
             "controls": strip_wiring(POST_BUS, channels, "OUT", channels)},
            {"def": tracks_name(channels), "kind": "graph", "slot": TRANSPORT_SLOT,
             "controls": {OUT_BUS: MIX_BUS}},
            {"def": master_meter_name(channels), "slot": METER_SLOT,
             "controls": meter_wiring(POST_BUS, channels)},
            {"def": "", "open": true, "slot": RETURN_SLOT,
             "controls": copy_out_wiring(MIX_BUS, channels)},
        ],
        "surface": surface_of(3, channels),
        "defaults": { GAIN: 1.0, WIDTH: 1.0 }
    });
    // **where each channel of the master goes**: its way out's buses
    let surface = multitrack["surface"].as_object_mut().expect("a surface");
    for channel in 0..channels {
        surface.insert(
            dest_port(channel),
            json!([{"member": 1, "control": format!("out{channel}")}]),
        );
    }
    // **the loudness of what the master plays**
    let members = multitrack["members"].as_array_mut().expect("members");
    let member = members.len();
    members.push(
        json!({"def": loudness_name(channels), "slot": LOUDNESS_SLOT,
               "controls": meter_wiring(POST_BUS, channels)}),
    );
    let surface = multitrack["surface"].as_object_mut().expect("a surface");
    for (n, port) in LOUDNESS_PORTS.into_iter().enumerate() {
        surface.insert(
            port.to_string(),
            json!([{"member": member, "control": format!("out{n}")}]),
        );
    }
    surface.insert(
        LOUDNESS_RESET.to_string(),
        json!([{"member": member, "control": "reset"}]),
    );
    with_effects(&mut multitrack, MIX_BUS, channels);
    Ok(multitrack)
}

/// Every def a multitrack of these widths needs, **in the order they must be sent**:
/// the SynthDefs first, then the graphs that name them, then the graphs that
/// name those.
///
/// One call rather than a list a caller assembles, because the order is a rule
/// and a caller that got it wrong would find out at instantiation, in another
/// process, as a missing member.
///
/// `widths` is every `(source width, track width)` pair in use and `master`
/// the master's width. **Every width a strip is written for is sent, in use or
/// not**: the tracks' group declares a slot per track width and a track a clip
/// slot per source width, so each of those graphs has to exist before the one
/// that names it -- and a take or a track of the other width is one edit away.
/// What `widths` adds is the refusal: a pair nothing here is written for fails
/// the whole call, which is how a multitrack with a track too wide says so.
pub fn defs_for(widths: &[(usize, usize)], master: usize) -> Result<Defs, String> {
    check_track(master, "multitrack")?;
    for &(inputs, outputs) in widths {
        check_track(inputs, "strip inputs")?;
        check_track(outputs, "strip outputs")?;
    }

    let mut synth = vec![reader_def(), curve_def(), input_def(), feed_def()];
    // What every effect slot keeps and blends through, at every width a bus
    // with a chain has.
    for channels in 1..=MAX_TRACK_CHANNELS {
        synth.push(dry_def(channels)?);
        synth.push(bus_input_def(channels)?);
        synth.push(blend_def(channels)?);
    }
    // Every strip: a clip's (source into track), a track's own, a track's way
    // into a master of another width, and the master's.
    for inputs in 1..=MAX_CHANNELS {
        for outputs in 1..=MAX_CHANNELS {
            synth.push(strip_def(inputs, outputs)?);
        }
    }
    let mut graph = Vec::new();
    for channels in 1..=MAX_CHANNELS {
        // The meter and the send are per strip width, and every track width
        // and the master's need theirs before the graph that names them.
        synth.push(meter_def(channels)?);
        synth.push(track_meter_def(channels)?);
        synth.push(send_def(channels)?);
        for inputs in 1..=MAX_CHANNELS {
            graph.push(clip_graph(inputs, channels)?);
        }
        // And the graph a box of notes is, which a track declares a slot of
        // whether or not it holds one today.
        graph.push(voices_graph(channels)?);
    }
    // Every track past stereo: its strip, the strip its notes enter by, its
    // meter, its way into the master, and the graphs that name them.
    for channels in MAX_CHANNELS + 1..=MAX_TRACK_CHANNELS {
        synth.push(strip_def(channels, channels)?);
        synth.push(strip_def(VOICE_CHANNELS, channels)?);
        synth.push(track_meter_def(channels)?);
        graph.push(voices_graph(channels)?);
    }
    // A mono track's way into a master past stereo is a pan.
    if master > MAX_CHANNELS {
        synth.push(strip_def(1, master)?);
    }
    // Every track's way into the master that is a routing matrix: a track
    // past stereo, or a stereo one into a master past it.
    for channels in 1..=MAX_TRACK_CHANNELS {
        if way_out(channels, master) == route_name(channels, master) {
            synth.push(route_def(channels, master)?);
        }
    }
    synth.push(out_def(master)?);
    synth.push(loudness_def(master)?);
    for channels in 1..=MAX_TRACK_CHANNELS {
        for inputs in fed_widths(channels) {
            graph.push(fed_clip_graph(inputs, channels)?);
        }
        graph.push(track_graph(channels, master)?);
    }
    graph.push(tracks_graph(master)?);
    graph.push(multitrack_graph(master)?);
    Ok(Defs { synth, graph })
}

/// The defs a multitrack needs, split by the family they are sent as.
pub struct Defs {
    /// `/def_send synth`, in order.
    pub synth: Vec<Value>,
    /// `/def_send graph`, in order: a graph never names one that comes after it.
    pub graph: Vec<Value>,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// **A track is metered at any of its taps**: a meter slot each, reading
    /// the tap's bus, with ports of their own -- after the fader the ports a
    /// host has always named, before it the slot's own.
    #[test]
    fn a_track_has_a_meter_slot_at_each_tap() {
        assert_eq!(meter_slot(Tap::PostFader), METER_SLOT);
        assert_eq!(meter_slot(Tap::PreFader), "meters.mix");
        assert_eq!(meter_port(METER_SLOT, "out1"), METER_OUT1);
        assert_eq!(meter_port(METER_SLOT, "hold"), METER_HOLD_PORT);
        assert_eq!(meter_port("meters.mix", "out0"), "meter.mix/out0");
        let graph = track_graph(2, 2).unwrap();
        let members = graph["members"].as_array().expect("members");
        let surface = graph["surface"].as_object().expect("a surface");
        for tap in Tap::ALL {
            let slot = meter_slot(tap);
            let at = members
                .iter()
                .position(|m| m["slot"] == json!(slot))
                .unwrap_or_else(|| panic!("no slot {slot}"));
            assert_eq!(
                members[at]["controls"]["in0"],
                json!(format!("{}:0", tap.bus())),
                "{slot} reads its tap"
            );
            for control in ["out0", "out1", "hold", "decay", "reset"] {
                assert_eq!(
                    surface[&meter_port(&slot, control)],
                    json!([{"member": at, "control": control}])
                );
            }
        }
    }

    /// **The port vocabulary is the same set everywhere it is spoken.** A knob,
    /// a curve and a `/node_set` write the same name, and this is what says so
    /// before an automation resolves against nothing.
    #[test]
    fn every_strip_answers_the_same_four_ports() {
        for graph in [
            clip_graph(1, 2).unwrap(),
            track_graph(2, 2).unwrap(),
            track_graph(1, 2).unwrap(),
            track_graph(2, 1).unwrap(),
            multitrack_graph(2).unwrap(),
        ] {
            let surface = graph["surface"].as_object().expect("a surface");
            for port in [GAIN, PAN, WIDTH, MUTE] {
                assert!(surface.contains_key(port), "{} lacks {port}", graph["name"]);
            }
        }
    }

    /// **A track and a master past stereo play at their widths.** A strip,
    /// a track and a master take up to [`MAX_TRACK_CHANNELS`], a track into
    /// a master of another width through the routing matrix, and a width of
    /// none or past the limit is refused, saying what the limit is.
    #[test]
    fn a_track_and_a_master_past_stereo_play() {
        assert!(strip_def(6, 6).is_ok());
        assert!(track_graph(6, 2).is_ok());
        let err = strip_def(MAX_TRACK_CHANNELS + 1, 2).unwrap_err();
        assert!(err.contains("1 to 8"), "it says the limit: {err}");
        assert!(
            strip_def(0, 2).is_err(),
            "a strip of no channels is not one"
        );
        assert!(multitrack_graph(6).is_ok());
        assert_eq!(way_out(2, 6), route_name(2, 6));
        assert_eq!(way_out(1, 6), strip_name(1, 6), "a pan");
        let track = track_graph(1, 6).unwrap();
        assert_eq!(
            track["surface"][PAN],
            json!([{"member": 1, "control": PAN}])
        );
        assert!(defs_for(&[(2, 2)], 4).is_ok(), "a quad master");
        // **where each of the master's channels goes is a port of its graph**
        let graph = multitrack_graph(6).unwrap();
        for channel in 0..6 {
            assert_eq!(
                graph["surface"][dest_port(channel)],
                json!([{"member": 1, "control": format!("out{channel}")}])
            );
        }
        assert_eq!(
            graph["members"][1]["def"],
            json!(out_name(6)),
            "its way out"
        );
        assert!(multitrack_graph(MAX_TRACK_CHANNELS + 1).is_err());
    }

    /// **A wide strip is gains, and its way out folds**: a six-channel track
    /// into a stereo master reads its first two channels as they are and the
    /// four past them on the master's two again, at the send's gain -- and
    /// meters every channel.
    #[test]
    fn a_wide_track_meters_every_channel_and_folds_into_the_master() {
        let kinds = |def: &Value| -> Vec<String> {
            def["ugens"]
                .as_array()
                .unwrap()
                .iter()
                .map(|u| u["kind"].as_str().unwrap().to_string())
                .collect()
        };
        let strip = strip_def(6, 6).unwrap();
        let strip_kinds = kinds(&strip);
        assert_eq!(strip_kinds.iter().filter(|k| *k == "Out").count(), 6);
        assert!(
            !strip_kinds.contains(&"Pan2".to_string()),
            "no image past stereo"
        );
        let route = route_def(6, 2).unwrap();
        let outs: Vec<&Value> = route["ugens"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|u| u["kind"] == "Out")
            .collect();
        assert_eq!(outs.len(), 2, "onto the master's two channels");
        assert_eq!(
            kinds(&route).iter().filter(|k| *k == "Add").count(),
            4,
            "three channels summed on each side"
        );
        let track = track_graph(6, 2).unwrap();
        let surface = track["surface"].as_object().unwrap();
        for channel in 0..6 {
            assert!(
                surface.contains_key(&meter_out_port(channel)),
                "meter/out{channel}"
            );
        }
        let way_out = &track["members"][1]["def"];
        assert_eq!(way_out, &json!(route_name(6, 2)));
    }

    /// **A mono source on a stereo strip is panned, not copied.** The same
    /// signal on both sides is 3 dB too loud in the middle, and it is the
    /// mistake worth a test rather than a comment.
    #[test]
    fn a_mono_strip_pans_into_stereo() {
        let def = strip_def(1, 2).unwrap();
        let kinds: Vec<&str> = def["ugens"]
            .as_array()
            .unwrap()
            .iter()
            .map(|u| u["kind"].as_str().unwrap())
            .collect();
        assert_eq!(kinds.iter().filter(|k| **k == "Pan2").count(), 2);
        assert_eq!(
            kinds.iter().filter(|k| **k == "In").count(),
            1,
            "one source channel"
        );
        assert_eq!(
            kinds.iter().filter(|k| **k == "Out").count(),
            2,
            "two sides"
        );
    }

    /// **A stereo source is balanced and given a width**, which is a different
    /// law from a pan and is why one word covers both -- and the balance leaves
    /// the centre alone, which is the whole difference and what three strips in
    /// series would otherwise cost 9 dB for.
    #[test]
    fn a_stereo_strip_balances_and_widens() {
        let def = strip_def(2, 2).unwrap();
        let kinds: Vec<&str> = def["ugens"]
            .as_array()
            .unwrap()
            .iter()
            .map(|u| u["kind"].as_str().unwrap())
            .collect();
        assert!(kinds.contains(&"StereoWidth"));
        assert!(!kinds.contains(&"Pan2"), "a balance is not a pan");
        assert!(
            !kinds.contains(&"Balance2"),
            "`Balance2` is the pan law over a pair, which is 3 dB down at centre"
        );
    }

    /// **The send order is a rule, not a caller's guess**: a graph never names
    /// one that has not been sent.
    #[test]
    fn the_defs_come_back_in_an_order_that_resolves() {
        let defs = defs_for(&[(1, 2), (2, 2), (6, 6)], 2).unwrap();
        let synth: Vec<String> = defs
            .synth
            .iter()
            .map(|d| d["name"].as_str().unwrap().to_string())
            .collect();
        assert!(synth.contains(&reader_name()));
        assert!(synth.contains(&curve_name()));
        assert!(synth.contains(&strip_name(1, 2)));

        let mut sent: Vec<String> = synth;
        for graph in &defs.graph {
            for member in graph["members"].as_array().unwrap() {
                // An open member names its def when its slot is added.
                if member["open"] == true {
                    continue;
                }
                let named = member["def"].as_str().unwrap().to_string();
                assert!(sent.contains(&named), "{named} is named before it is sent");
            }
            sent.push(graph["name"].as_str().unwrap().to_string());
        }
        assert!(sent.contains(&multitrack_name(2)));
    }
}
