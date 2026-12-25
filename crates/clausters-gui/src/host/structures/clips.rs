//! **What a multitrack is made of**: a track, a box on it, and a curve over
//! either -- and the payloads each list is reported as.
//!
//! A box here is a [`boxes::Placement`](super::boxes::Placement) plus the two
//! things a placement cannot say: **where its contents come from** (a server
//! buffer, and the window onto it the box shows) and **which track it is on**.
//! A track is a name, a label, a height and the mixing a hand set on it; a curve
//! is a break-point list's identity and the range it is read in, hanging either
//! on a track (a track automation, a row of its own) or on a box (an envelope,
//! a layer inside it). The break-points themselves are
//! [`points`](super::points), because a break-point is a break-point wherever
//! the curve hangs.
//!
//! **The name is the identity**, in every one of them: the client's own word
//! and never a widget id, which is what lets a report name what the script
//! already calls them and what a correction finds a box again by. A `label` is
//! a second name and never that one.
//!
//! Nothing here draws: where a box lands on a track and how tall a row is are
//! `graphics::multitrack`'s, and the two meet at the numbers.

use serde_json::Value;

use crate::host::structures::boxes::Placement;

/// What a clip's `source` says when it is a window onto nothing.
pub const NO_SOURCE: i32 = -1;

/// One row of the multitrack: a track, named and sized.
///
/// The name is the **identity** and it is the client's own word, not a widget
/// id. That is what lets an edit-back name a track the script already knows,
/// rather than an address the script has to keep a table for.
#[derive(Debug, Clone, PartialEq)]
pub struct TrackRow {
    /// Its identity, and the client's own name for it.
    pub name: String,
    /// What is drawn in the header. Empty draws the name.
    pub label: String,
    /// How thick the track is, in logical pixels.
    pub height: f32,
    /// **Whether this track's automation rows are shown.**
    ///
    /// Carried, never interpreted: which rows there are is the `curves` prop's
    /// and what a hidden one means is the `hidden` set's. This is the one
    /// statement a *track* makes about them -- the header's toggle -- and it is a
    /// field of the track because that is the row the toggle is drawn on.
    pub curves: bool,
    /// **The controls its header has**, one a port, each a view of a declared
    /// parameter; none for a port the `params` prop names no parameter for.
    pub ports: [Option<Port>; PORTS.len()],
}

/// **The ports a header may be the control of**: the strip's, in the order of
/// its table, and its solo.
pub const PORTS: [&str; 5] = [
    clausters_core::graphs::mixer::GAIN,
    clausters_core::graphs::mixer::PAN,
    clausters_core::graphs::mixer::WIDTH,
    clausters_core::graphs::mixer::MUTE,
    SOLO,
];

/// The port a header's solo is the control of: the mixer's rule and no strip's.
pub const SOLO: &str = "solo";

/// **One control of a header, as a view of a parameter.**
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Port {
    /// The parameter it shows.
    pub param: i32,
    /// The value it was last told while nothing drove it.
    pub value: f32,
    /// What it shows over the bus that drives it.
    pub live: Option<f32>,
    /// That bus.
    pub bus: Option<i32>,
}

impl Port {
    /// A view of `param` that was told nothing yet.
    pub fn new(param: i32, value: f32) -> Self {
        Self {
            param,
            value,
            live: None,
            bus: None,
        }
    }

    /// What it shows.
    pub fn shown(&self) -> f32 {
        self.live.unwrap_or(self.value)
    }

    /// Shows `value`, over the bus that drives it or as its own.
    pub fn show(&mut self, value: f32) {
        match self.bus {
            Some(_) => self.live = Some(value),
            None => self.value = value,
        }
    }

    /// `bus` drives it from now on, or nothing does: from one bus to another
    /// the last reading stays until the new one is read.
    pub fn drive(&mut self, bus: Option<i32>) {
        if self.bus != bus {
            self.bus = bus;
            self.live = self.live.filter(|_| bus.is_some());
        }
    }
}

impl TrackRow {
    /// Its control of `port`, where its header has one.
    pub fn port(&self, port: &str) -> Option<&Port> {
        self.ports[PORTS.iter().position(|p| *p == port)?].as_ref()
    }

    /// [`Self::port`], to be told something.
    pub fn port_mut(&mut self, port: &str) -> Option<&mut Port> {
        self.ports[PORTS.iter().position(|p| *p == port)?].as_mut()
    }

    /// Whether the switch `port` is on, as its own value says.
    pub fn is_on(&self, port: &str) -> bool {
        self.port(port).is_some_and(|p| p.value >= 0.5)
    }

    /// A track of this name, at the default thickness the caller gives.
    pub fn new(name: impl Into<String>, height: f32) -> Self {
        Self {
            name: name.into(),
            label: String::new(),
            height,
            // **Shown unless something says otherwise.** A row a multitrack drew is
            // a row a multitrack meant to be seen, and whether a *curve* is drawn is
            // the `hidden` set's answer, not this one's.
            curves: true,
            ports: [None; PORTS.len()],
        }
    }

    /// What the header shows: the label when it has one, else the name.
    pub fn shown(&self) -> &str {
        if self.label.is_empty() {
            &self.name
        } else {
            &self.label
        }
    }
}

/// **A take lane a track holds and does not play**, drawn as a row of its
/// own under the track when the track's lanes are shown.
///
/// The lane the track plays is the track's own row; these are its
/// alternates, what a hand comps from.
#[derive(Debug, Clone, PartialEq)]
pub struct LaneRow {
    /// Its identity, the client's own name: what a box on it names as its
    /// track, and what a promote names it by.
    pub name: String,
    /// The track it is a lane of, by that track's name.
    pub track: String,
    /// What is drawn in its header; the name is drawn when this is empty.
    pub label: String,
    /// How tall its row is, in logical pixels.
    pub height: f32,
}

impl LaneRow {
    /// What its header shows: its label, or its name when it carries none.
    pub fn shown(&self) -> &str {
        if self.label.is_empty() {
            &self.name
        } else {
            &self.label
        }
    }
}

/// One placed box: which track it is on, and where it sits there.
///
/// The placement is [`Placement`] -- the same `offset`/`dur`/`start` triple every
/// box in this crate is measured by, so a clip and a note are placed by one
/// type and a drag over either is the same arithmetic.
#[derive(Debug, Clone, PartialEq)]
pub struct Clip {
    /// Its identity, and the client's own name for it.
    pub name: String,
    /// The track it is on, by that track's name.
    pub track: String,
    /// Where it sits and how long it lasts, in timeline sample units.
    pub place: Placement,
    /// What is drawn on it. Empty draws the name.
    pub label: String,
    /// **The server buffer this box is a window onto**, or a **negative** number
    /// for a box with no contents -- a placeholder, a region of something the
    /// host cannot draw.
    ///
    /// Negative and not zero, because **buffer 0 is a buffer**: it is the first
    /// one an allocator hands out, so a zero sentinel makes the first take a
    /// script loads the one take it cannot draw. The wire spells "none" with a
    /// negative number everywhere it has to (`playhead_at`, the transport's
    /// group), and this is the same word.
    ///
    /// A number and not a payload: the samples are the *server's*, and the host
    /// either maps them out of the shared segment or fetches them over the leg.
    /// So two clips over one take cost one download and one pyramid, which is
    /// what makes a multitrack of six views of one recording cheap.
    pub source: i32,
}

/// A box is the one its name says. One the host made (the tail of a split, a
/// paste) has a word of the host's until its owner states it by its own,
/// where it stands.
impl crate::host::held::Thing for Clip {
    type Name<'a> = &'a str;

    fn name(&self) -> Option<&str> {
        Some(&self.name)
    }

    /// **A frame, not an epsilon.** An offset goes out in frames, crosses to
    /// seconds and comes back, so it drifts; two boxes on one track cannot be a
    /// frame apart and both be the hand's.
    fn stands_with(&self, other: &Self) -> bool {
        self.track == other.track && (self.place.offset - other.place.offset).abs() < 1.0
    }

    fn put_as(&mut self, hand: &Self) {
        self.place = hand.place;
        self.track.clone_from(&hand.track);
    }
}

impl Clip {
    /// A clip on `track`, placed.
    pub fn new(name: impl Into<String>, track: impl Into<String>, place: Placement) -> Self {
        Self {
            name: name.into(),
            track: track.into(),
            place,
            label: String::new(),
            source: NO_SOURCE,
        }
    }

    /// What the box shows: the label when it has one, else the name.
    pub fn shown(&self) -> &str {
        if self.label.is_empty() {
            &self.name
        } else {
            &self.label
        }
    }

    /// Where it ends on the timeline.
    pub fn end(&self) -> f64 {
        self.place.offset + self.place.dur
    }
}

/// Where the multitrack ends: the furthest clip end, `0` when there are none.
///
/// The **end**, not the last onset -- a clip dragged past everything else
/// lengthens the multitrack by its whole length, which is the number a ruler and a
/// scroll have to size themselves against.
pub fn extent(clips: &[Clip]) -> f64 {
    clips.iter().map(Clip::end).fold(0.0, f64::max)
}

/// The clips on `track`, in the order they are held -- which is the order they
/// draw in, so two that overlap stack predictably.
pub fn clips_on<'a>(clips: &'a [Clip], track: &'a str) -> impl Iterator<Item = &'a Clip> + 'a {
    clips.iter().filter(move |c| c.track == track)
}

/// A break-point automation, and **the same element in two places**.
///
/// A curve that names a **track** is a track automation: a row of its own under
/// that track, as tall as it asks and as long as the timeline -- a track's gain
/// does not begin and end with a box. A curve that names a **box** is a clip
/// envelope: a layer drawn inside that box's rectangle, over whatever the box
/// draws, and lasting exactly as long as the box does.
///
/// The distinction is where it hangs and nothing else. Both are drawn by the
/// `curve` element in its body form, both take the same break-points, and both
/// report through the same `"points"` payload -- which is why they are one type
/// with two lists rather than two types.
#[derive(Debug, Clone, PartialEq)]
pub struct Curve {
    /// Its identity, the client's own name -- what a point names to say which
    /// curve it is on, and what a report names it back with.
    pub name: String,
    /// The track this is a row under, or the box this is a layer on.
    pub owner: String,
    /// What is written on it; the name is drawn when this is empty.
    pub label: String,
    /// The value domain the points are read and drawn over.
    pub min: f32,
    pub max: f32,
    /// How tall its row is -- a **row's** only; a layer is as tall as the box
    /// it is drawn on.
    pub height: f32,
}

impl Curve {
    /// What is drawn on it: its label, or its name when it carries none.
    pub fn shown(&self) -> &str {
        if self.label.is_empty() {
            &self.name
        } else {
            &self.label
        }
    }
}

/// The `curves` wire form: the flat `name track label min max height` sextuple
/// array. The inverse of the prop's parse, as every non-scalar here is.
pub fn curves_json(curves: &[Curve]) -> Value {
    let mut out = Vec::with_capacity(curves.len() * 6);
    for c in curves {
        out.push(Value::from(c.name.clone()));
        out.push(Value::from(c.owner.clone()));
        out.push(Value::from(c.label.clone()));
        out.push(Value::from(c.min));
        out.push(Value::from(c.max));
        out.push(Value::from(c.height));
    }
    Value::Array(out)
}

/// The `layers` wire form: the flat `name box label min max` quintuple array --
/// a layer has no height of its own, since it is as tall as the box it is on.
pub fn layers_json(layers: &[Curve]) -> Value {
    let mut out = Vec::with_capacity(layers.len() * 5);
    for c in layers {
        out.push(Value::from(c.name.clone()));
        out.push(Value::from(c.owner.clone()));
        out.push(Value::from(c.label.clone()));
        out.push(Value::from(c.min));
        out.push(Value::from(c.max));
    }
    Value::Array(out)
}

/// The `tracks` wire form: the flat `name label height mute solo gain curves
/// pan width` nonuple array.
///
/// The inverse of the prop's parse, so what a `/gui_query` reports is what a
/// `/gui_set` would take -- the contract every non-scalar on this wire keeps.
pub fn tracks_json(tracks: &[TrackRow]) -> Value {
    let mut out = Vec::with_capacity(tracks.len() * 4);
    for l in tracks {
        out.push(Value::from(l.name.clone()));
        out.push(Value::from(l.label.clone()));
        out.push(Value::from(l.height));
        out.push(Value::from(i64::from(l.curves)));
    }
    Value::Array(out)
}

/// The `clips` wire form: the flat `name track offset dur start label source`
/// septuple array.
pub fn clips_json(clips: &[Clip]) -> Value {
    let mut out = Vec::with_capacity(clips.len() * 7);
    for c in clips {
        out.push(Value::from(c.name.clone()));
        out.push(Value::from(c.track.clone()));
        out.push(Value::from(c.place.offset));
        out.push(Value::from(c.place.dur));
        out.push(Value::from(c.place.start));
        out.push(Value::from(c.label.clone()));
        out.push(Value::from(i64::from(c.source)));
    }
    Value::Array(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tracks() -> Vec<TrackRow> {
        vec![TrackRow::new("noise", 100.0), TrackRow::new("tone", 60.0)]
    }

    fn clips() -> Vec<Clip> {
        let at = |offset, dur| Placement {
            offset,
            dur,
            start: 0.0,
        };
        vec![
            Clip::new("a", "noise", at(0.0, 48_000.0)),
            Clip::new("b", "tone", at(96_000.0, 48_000.0)),
        ]
    }

    /// **A clip names its track, it is not nested inside one.** That is what
    /// makes a track change one field of one clip rather than a removal and an
    /// insertion -- the edit that had no way to report itself before.
    #[test]
    fn a_clip_changes_lane_by_naming_another_one() {
        let mut clips = clips();
        clips[1].track = "noise".into();
        assert_eq!(clips_on(&clips, "noise").count(), 2);
        assert_eq!(clips_on(&clips, "tone").count(), 0);
        // And nothing else moved: the placement is the clip's own.
        assert_eq!(clips[1].place.offset, 96_000.0);
    }

    /// **The extent is where the last clip ends**, not where it starts: a ruler
    /// and a scroll size themselves against the multitrack, and a clip dragged past
    /// everything lengthens it by its whole length.
    #[test]
    fn the_extent_is_the_furthest_end_and_not_the_last_onset() {
        assert_eq!(extent(&clips()), 144_000.0);
        assert_eq!(extent(&[]), 0.0);
    }

    /// The two lists report independently: a track resized resends the tracks
    /// and not every clip, which is the whole reason they are two.
    #[test]
    fn each_list_reports_as_a_set_take_would_read_it() {
        let mut tracks = tracks();
        tracks[0].curves = false;

        let Value::Array(written) = tracks_json(&tracks) else {
            panic!("an array");
        };
        assert_eq!(written.len(), 8, "four per track");
        assert_eq!(written[0], Value::from("noise"));
        assert_eq!(written[3], Value::from(0), "its curves hidden");

        let Value::Array(written) = clips_json(&clips()) else {
            panic!("an array");
        };
        assert_eq!(written.len(), 14, "seven per clip");
        assert_eq!(written[0], Value::from("a"));
        assert_eq!(written[1], Value::from("noise"), "the track it is on");
        assert_eq!(written[3], Value::from(48_000.0));
    }

    /// A track's header shows its label, and falls back to the name it is
    /// addressed by rather than drawing nothing.
    #[test]
    fn a_label_is_a_second_name_and_never_the_identity() {
        let mut track = TrackRow::new("noise", 100.0);
        assert_eq!(track.shown(), "noise");
        track.label = "Drums".into();
        assert_eq!(track.shown(), "Drums");
        assert_eq!(track.name, "noise", "what an edit-back still names it by");
    }
}
