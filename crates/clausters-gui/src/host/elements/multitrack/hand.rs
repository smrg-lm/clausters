//! **The hand**: what a press took, what a drag is doing, and what a key means.
//!
//! The whole interaction of the multitrack, in one place because a gesture is
//! read a phase at a time: what the press claimed (`Grab`, `Sizing`, `Fading`,
//! the held block), what the motion writes, and what the release reports. The
//! verbs a key spells are `verbs`; this is what decides that a key meant one.
//!
//! **Provisional, and it says so**: which letters these are and which modifier
//! does what is not settled -- see `crates/clausters-gui/PLAN.md`, "The whole
//! interaction vocabulary is provisional".

use super::*;
use crate::host::actions;
use clausters_apps::multitrack::editor::{ARM_CURVE, SHOW_EFFECTS};
use clausters_editing::verbs::PasteTarget;

/// **What the hand took at the press, kept until it lets go.**
///
/// The snapshotted form of drag ([`crate::host::widget::element::Take`] says
/// why there are three): a press-time origin plus the axis and the grid, so a
/// clamped edge never drifts and a drag that comes back to where it began is
/// exactly where it began.
///
/// The boxes it is of, as the press found them, are the multitrack's `hold`.
#[derive(Debug, Clone, Copy)]
pub(super) struct Grab {
    /// Which part of the box grabbed -- the body, or one of the two edges.
    pub(super) part: Part,
    /// The pointer's time at the press, so a body drag moves by the travel
    /// rather than by where inside the box the hand grabbed it.
    pub(super) grabbed_at: f64,
    /// **An edge pulled with Ctrl stretches**: the box's rate at the press,
    /// which the drag scales so its picture stretches under the hand.
    pub(super) stretch: Option<f64>,
    /// **The axis the press found**, for a widget on no navigation group.
    ///
    /// Such a widget's axis is its own extent, and a drag *changes* the extent
    /// -- so re-deriving it per frame stretches the pixel-to-time map under the
    /// hand, the next step reads further, and the box runs away from the
    /// pointer. On a group the axis is read live instead, because there it is
    /// the group's and pans under the drag on purpose ([`Take::edge_scroll`]).
    pub(super) axis: View,
    /// **The press was on a box shown on a group's or a folder's row**
    /// ([`super::summary`]): it moves in time only, since it stays on the
    /// track that holds it.
    pub(super) folder: bool,
}

/// **What of the headers a drag of an edge sizes.**
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Sizes {
    /// A track's row, by the track's name.
    Track(String),
    /// An automation row, by its curve's name.
    Curve(String),
    /// The width of every header.
    Headers,
}

/// What a hand is resizing, the size it had when the press landed, in logical
/// pixels, and where the press did, along the axis it sizes.
#[derive(Debug, Clone)]
pub(super) struct Sizing {
    pub(super) what: Sizes,
    pub(super) from: f32,
    pub(super) at: f64,
}

/// **A track a hand carries by its header**: which, by name, where in the stack
/// the press found it and where the hand has it once the drag has moved it,
/// whether the hand is in the empty space under the stack, and whether it is
/// on it yet -- let go, the track stands there until it is answered.
#[derive(Debug, Clone)]
pub(super) struct Carrying {
    pub(super) track: String,
    pub(super) from: usize,
    pub(super) to: Option<usize>,
    pub(super) under: bool,
    pub(super) held: bool,
}

/// A **dial** the hand is on (a volume, a pan, a width), kept for the same
/// reason a clip's grab is: the value is read from the pointer against what
/// the press found.
#[derive(Debug, Clone)]
pub(super) struct Fading {
    /// The track, by name: the list may be replaced under the hand.
    pub(super) track: String,
    /// The parameter of the track's graph this is the control of.
    pub(super) port: &'static str,
    /// The knob's own cell -- how far a full turn is, in pixels.
    pub(super) cell: Rect,
    /// Where the dial stood at the press, as a fraction of its range: a turn
    /// is measured from it.
    pub(super) from: f32,
    /// The y the press landed at, which the drag is measured against.
    pub(super) at: f64,
}

/// **A span swept over a take lane**, to be promoted into its track's comp
/// when the hand lets go: the lane, by name, and the span's two ends on
/// the axis, where the press landed and where the hand is.
#[derive(Debug, Clone)]
pub(super) struct Comping {
    pub(super) lane: String,
    pub(super) from: f64,
    pub(super) to: f64,
    /// Whether the hand left the press' spot: a press that never did is a
    /// click, which promotes the box it landed on whole.
    pub(super) moved: bool,
}

/// What a gesture whose box, row or lane is gone says.
fn gone(verb: &str, what: &str) -> Events {
    Events::refused(verb, &format!("the {what} in the hand is no longer there"))
}

impl Multitrack {
    /// The clip under `(x, y)`, and which part of it -- **the topmost first**,
    /// since a later clip is drawn over an earlier one and the eye takes the
    /// one it can see.
    pub(super) fn clip_at(&self, input: &Input, at: (f64, f64)) -> Option<(usize, Part)> {
        let i = self.track_at(input.rect, input.metrics, at.1)?;
        let rect = self.track_rects(input.rect, input.metrics)[i];
        // A band carries its gap, and nothing of a track is drawn there: a press
        // in it is a press on bare stack, which the container sweeps.
        if (at.1 as f32) >= rect.y + rect.h {
            return None;
        }
        let body = track::track_body(rect, false, input.indent, input.metrics);
        let nav = self.view(input.time);
        self.clips
            .iter()
            .enumerate()
            .rev()
            .filter(|(_, c)| c.track == self.tracks[i].name)
            .find_map(|(n, c)| {
                let (x0, x1) = stack::clip_x(c, body, &nav, MIN_CLIP_W)?;
                let cr = track::clip_rect(body, x0, x1);
                // **An edge is the strip at each end** the graphics name
                // ([`track::clip_grips`]), taken by the press.
                let local = track::clip_local_view(body, &nav, c.place.offset, c.place.dur, cr);
                let ends = track::clip_ends_on_screen(&local, c.place.dur);
                if let Some((_, side)) = track::clip_grip_at(cr, ends, input.metrics, at.0 as f32) {
                    return Some((
                        n,
                        match side {
                            track::ClipSide::Start => Part::Start,
                            track::ClipSide::End => Part::End,
                        },
                    ));
                }
                let inside = at.0 as f32 >= x0 && at.0 as f32 <= x1;
                inside.then_some((n, Part::Body))
            })
    }

    /// The clips the hand is holding: the selection when the grabbed clip is in
    /// it, else the grabbed one alone.
    ///
    /// **Grabbing an unselected clip lets go of the block**, which is the rule a
    /// track already had: a hand that reaches past its selection meant the box it
    /// reached for.
    pub(super) fn held(&self, clip: usize) -> Vec<usize> {
        if self.selected.contains(&clip) {
            self.selected.clone()
        } else {
            vec![clip]
        }
    }

    /// **A hand puts the control of `port` on row `track` at `value`**: it
    /// shows it, and reports it under the parameter it is a view of.
    pub(super) fn write_port(
        &mut self,
        track: usize,
        port: &str,
        value: f32,
        continuous: bool,
    ) -> Events {
        let row = &mut self.tracks[track];
        let Some(shown) = row.port_mut(port) else {
            return Events::none();
        };
        shown.show(value);
        Events::part((row.name.clone(), port.to_string()), value, continuous)
    }

    /// A click on a header's switch: the other state of what it shows.
    fn switch_port(&mut self, track: usize, port: &str) -> Claim {
        let on = self.tracks[track]
            .port(port)
            .is_some_and(|p| p.shown() >= 0.5);
        Claim::Take(Take {
            events: self.write_port(track, port, f32::from(u8::from(!on)), false),
            ..Take::default()
        })
    }

    /// **A press that asks something of a track**, and moves nothing here: the
    /// owner's to carry out, named by the track.
    fn asks_of(&self, track: usize, asked: &str) -> Claim {
        Self::asks(asked, &self.tracks[track].name, &[])
    }

    /// `asked`, of the track, the box or the curve called `name`.
    fn asks(asked: &str, name: &str, with: &[OscType]) -> Claim {
        let mut args = vec![OscType::String(asked.into()), OscType::String(name.into())];
        args.extend_from_slice(with);
        Claim::Take(Take {
            events: Events::message(args),
            ..Take::default()
        })
    }

    /// A press on a track's header: the two toggles land on the press, the fader
    /// takes the drag.
    ///
    /// **The mixer state is the document's**, so all three report -- and they
    /// report the `"tracks"` list, not the one track, because what a report says
    /// here is the multitrack as it now stands.
    pub(super) fn press_header(
        &mut self,
        track: usize,
        part: track::HeaderPart,
        at: (f64, f64),
        input: &Input,
    ) -> Claim {
        let rect = self.track_rects(input.rect, input.metrics)[track];
        let band = crate::host::timeline::gutter_band(rect, input.indent);
        let parts = track::header_parts(
            band,
            &self.header(&self.tracks[track], input.indent),
            input.metrics,
        );
        match part {
            track::HeaderPart::Mute => self.switch_port(track, rows::MUTE),
            // **Fold or unfold this folder**: the window's state, the
            // owner's to keep, so the press says which folder and the owner
            // answers with `folded`
            track::HeaderPart::Fold => self.asks_of(track, "fold"),
            // **Show or hide this track's take lanes**: the window's state,
            // the owner's to keep, so the press says which track and the
            // owner answers with `lanes_shown`
            track::HeaderPart::Lanes => {
                self.asks_of(track, clausters_apps::multitrack::editor::SHOW_LANES_VERB)
            }
            // **Arm this track, and the next way to monitor it**: the owner's
            // to keep too, answered with `armed` and `monitors`
            track::HeaderPart::Arm => self.asks_of(track, headers::ARM),
            track::HeaderPart::Monitor => self.asks_of(track, headers::MONITOR),
            track::HeaderPart::Solo => self.switch_port(track, model::SOLO),
            // **This track's chain shown in the effects' panel**, the owner's
            track::HeaderPart::Effects => self.asks_of(track, SHOW_EFFECTS),
            // a curve's, in the header of its own row
            track::HeaderPart::Active | track::HeaderPart::Writes => Claim::Decline,
            // **Show or hide this track's automation rows.** A statement about
            // the track, so it rides the `tracks` report, and the owner answers
            // it by saying which curves are visible -- which is where that fact
            // lives.
            track::HeaderPart::Curves => {
                let showing = !self.tracks[track].curves;
                self.tracks[track].curves = showing;
                // **And the rows go with it, here** *(found 2026-09-12 by the
                // user: "la A sigue sin ocultar ni mostrar")*. What `stack`
                // draws from is `hidden`, which is the owner's answer, and the
                // owner answers with the picture only when a **name** changes.
                // Hiding changes none -- the curve is still there, it is not
                // shown -- so a press that only flipped this flag changed
                // nothing anybody draws from, and the row stayed exactly where
                // it was. The first press on a bare track looked like it worked
                // because it *mints* a curve, and a new name is answered.
                //
                // So the flag and `hidden` are one fact, and the press states
                // it in both: the picture moves under the hand the way a
                // dragged clip does, and the owner's `hidden` confirms it on
                // the next correction.
                let named: Vec<String> = self
                    .curves
                    .iter()
                    .filter(|c| c.owner == self.tracks[track].name)
                    .map(|c| c.name.clone())
                    .collect();
                if showing {
                    self.hidden.retain(|h| !named.contains(h));
                } else {
                    for name in named {
                        if !self.hidden.contains(&name) {
                            self.hidden.push(name);
                        }
                    }
                }
                Claim::Take(Take {
                    events: self.tracks_event(),
                    ..Take::default()
                })
            }
            // **the lamps go out**, here and on the strip of the mixer
            track::HeaderPart::Meters => {
                let name = &self.tracks[track].name;
                self.lamps.remove(name);
                Claim::Take(Take {
                    lamps_out: self.meters.get(name).map(TrackMeter::metered),
                    ..Take::default()
                })
            }
            track::HeaderPart::Dial(dial) => {
                let Some(cell) = parts.dials.get(dial).copied().flatten() else {
                    return Claim::Decline;
                };
                let header = self.header(&self.tracks[track], input.indent);
                let Some(port) = header.dials.get(dial).map(|dial| dial.port) else {
                    return Claim::Decline;
                };
                // **A double click puts it back at its default**, as a knob's
                // does (`control::reset`): unity, or the centre. A port a
                // curve drives is the curve's, so the press is the drag's.
                if input.clicks >= 2 && self.automation_of(&self.tracks[track], port).is_none() {
                    return Claim::Take(Take {
                        events: self.write_port(track, port, rows::port_default(port), true),
                        ..Take::default()
                    });
                }
                // **Relative**: a knob turns by the distance a drag travels,
                // and that is not a detail of the drawing -- a dial has no left
                // and right end to put the pointer between, so an absolute
                // reading would jump the value to wherever the press landed.
                // The press itself changes nothing; what it takes is the level
                // it found and the pixel it found it at.
                let row = &self.tracks[track];
                let from = row.port(port).map_or(0.0, model::Port::shown);
                self.fading = Some(Fading {
                    track: row.name.clone(),
                    port,
                    cell,
                    from: rows::dial_fraction(port, from),
                    at: at.1,
                });
                Claim::take()
            }
            // **The space beside the controls is the track itself.** A click
            // selects it -- the second coordinate a paste needs. A double
            // click is a click like any other here: tracks are made on the
            // empty band of the header column under the last one, the panel
            // that holds the tracks, and never from a track's own header
            // *(asked by the user 2026-12-12: a double click on a header made
            // a track under it)*.
            //
            // **And it holds the track** *(asked by the user 2026-12-10: the
            // tracks of a group were chosen by holding a box on each)*: a
            // plain press holds it alone and lets go of the boxes, one kind of
            // hold at a time; Ctrl adds it to the tracks held or lets go of
            // it. A folder held is held alone, and what it holds is drawn
            // under it ([`Self::under_held`]). What the
            // owner's verbs over tracks act on, told to it.
            track::HeaderPart::Body => {
                let name = self.tracks[track].name.clone();
                self.held_curves.clear();
                if !input.mods.ctrl {
                    self.held_tracks = vec![name.clone()];
                    self.selected.clear();
                } else if self.held_tracks.contains(&name) {
                    self.held_tracks.retain(|n| *n != name);
                } else {
                    self.held_tracks.push(name.clone());
                }
                // the one a verb acts on is one of those held
                self.track = if self.held_tracks.contains(&name) {
                    Some(track)
                } else {
                    let held = self.held_tracks.last().cloned();
                    held.and_then(|name| self.track_named(&name))
                };
                if input.clicks == 2 {
                    // **a double click names it**: a field over its name
                    self.start_naming(track);
                } else {
                    // **and carries it**: a drag from here moves the track
                    // to another place in the stack *(asked by the user
                    // 2026-12-10: a bus made later stayed under the tracks
                    // it gathers)*
                    self.carrying = Some(Carrying {
                        track: self.tracks[track].name.clone(),
                        from: track,
                        to: None,
                        under: false,
                        held: true,
                    });
                }
                self.holds_told()
            }
        }
    }

    /// A press that changed what is held by its header, told at once.
    fn holds_told(&mut self) -> Claim {
        let events = self
            .take_header_marks()
            .into_iter()
            .fold(Events::none(), |events, marks| events.and(marks));
        Claim::Take(Take {
            events,
            ..Take::default()
        })
    }

    /// **A press on the header of `curve`'s row holds that curve**, alone or
    /// with the ones held (Ctrl), as a track's header holds its track: one
    /// kind of thing at a time, so the tracks and the boxes are let go.
    fn press_curve_header(&mut self, curve: usize, at: (f64, f64), input: &Input) -> Claim {
        let name = self.curves[curve].name.clone();
        // **its two switches first**: whether it drives, and whether a hand
        // on its control writes into it, both the owner's to answer
        match self.curve_part(curve, at, input.rect, input.indent, input.metrics) {
            Some(track::HeaderPart::Active) => {
                let on = i32::from(self.is_off(&name));
                return Self::asks(context::ENABLE, &name, &[OscType::Int(on)]);
            }
            Some(track::HeaderPart::Writes) => return Self::asks(ARM_CURVE, &name, &[]),
            _ => {}
        }
        let held = std::mem::take(&mut self.held_curves);
        self.let_go_tracks();
        self.selected.clear();
        self.held_curves = match held.contains(&name) {
            _ if !input.mods.ctrl => vec![name],
            true => held.into_iter().filter(|c| *c != name).collect(),
            false => held.into_iter().chain([name]).collect(),
        };
        self.holds_told()
    }

    /// The gesture a curve reads its own geometry from: the rectangle it was
    /// drawn in, and the axis it was drawn against. A body has no gutter of its
    /// own -- the header band is the multitrack's -- so the indent is zero.
    pub(super) fn on_curve<'a>(input: &Input<'a>, rect: Rect, space: TimeSpace) -> Input<'a> {
        Input {
            rect,
            indent: 0.0,
            time: Some(space),
            ..*input
        }
    }

    /// Where a curve by name was drawn, and the space it was drawn against --
    /// the geometry a gesture on it is read with, taken from the one answer the
    /// drawing used.
    pub(super) fn curve_place(&self, name: &str, input: &Input) -> Option<(Rect, TimeSpace)> {
        self.curves_on_screen(input.rect, input.indent, input.metrics, input.time)
            .into_iter()
            .find(|(n, ..)| *n == name)
            .map(|(_, rect, space)| (rect, space))
    }

    /// **A press on a curve's own contents** -- a break-point, or the line
    /// between two of them -- never on the rectangle it shares with what is
    /// under it.
    ///
    /// That is what leaves the background to the container: a press on a box's
    /// empty pixels moves the box and takes the hand off the envelope drawn
    /// across it. **The active layer is asked first**, so what is already in
    /// hand keeps the pixels it draws on.
    /// None on the button of a box's effects, which is drawn over them.
    pub(super) fn curve_at(&self, at: (f64, f64), input: &Input) -> Option<String> {
        if self.effects_switch_at(at, input).is_some() {
            return None;
        }
        let drawn = self.curves_on_screen(input.rect, input.indent, input.metrics, input.time);
        let ask = |name: &str, rect: Rect, space: TimeSpace| {
            let body = self.bodies.get(name)?;
            body.layer_hit(at, &Self::on_curve(input, rect, space))
                .then(|| name.to_string())
        };
        drawn
            .iter()
            .find(|(name, ..)| self.layer.as_deref() == Some(*name))
            .and_then(|&(name, rect, space)| ask(name, rect, space))
            .or_else(|| {
                drawn
                    .iter()
                    .rev()
                    .find_map(|&(name, rect, space)| ask(name, rect, space))
            })
    }

    /// The box curve `name` is drawn over, for one that is no row of its own.
    pub(super) fn box_of(&self, name: &str) -> Option<usize> {
        let layer = self.layers.iter().find(|layer| layer.name == name)?;
        self.clips.iter().position(|clip| clip.name == layer.owner)
    }

    /// A press the curves answered, or `None` for one none of them wanted.
    ///
    /// The layer moves to whatever was pressed and is reported once; the edit
    /// itself leaves on release, as every gesture here does. What the curve
    /// reports for itself is dropped: its payload is its own points, and the
    /// payload here is **every** curve's, so forwarding one would hand an owner
    /// a list that is not the multitrack.
    ///
    /// Shift over a curve drawn on a box takes the range of boxes to it, as
    /// anywhere on the box: it is nothing to a curve.
    pub(super) fn press_curve(&mut self, at: (f64, f64), input: &Input) -> Option<Claim> {
        let name = self.curve_at(at, input)?;
        if input.mods.shift && self.box_of(&name).is_some() {
            return None;
        }
        let (rect, mut space) = self.curve_place(&name, input)?;
        let moved = self.layer.as_deref() != Some(name.as_str());
        // The press is read as the active layer's, since that is what it just
        // became -- the curve offers a segment's bend only when it is in hand.
        space.active = true;
        self.layer = Some(name.clone());
        let before = self.points_of(&name);
        let sub = Self::on_curve(input, rect, space);
        let claim = self.bodies.get_mut(&name)?.press(at, &sub);
        let Claim::Take(take) = claim else {
            // The curve wanted none of it after all: the press goes on to the
            // box, and the layer it moved to stays where it moved.
            return None;
        };
        self.holding = Some(name.clone());
        let mut events = Events::none();
        if moved {
            events = events.and(self.layer_args());
        }
        if self.points_of(&name) != before {
            if let Some(body) = self.bodies.get_mut(&name) {
                body.told();
            }
            events = events.and(self.points_args());
        }
        // what the curve refused is said, as anything refused is
        for args in take.events.refusals() {
            events = events.and(args);
        }
        Some(Claim::Take(Take {
            events,
            edge_scroll: true,
            ..take
        }))
    }
}

impl Multitrack {
    /// **What a press at `at` would take, as the pointer's shape**: the
    /// order [`Self::press_at`] asks in, and nothing pressed. A box is taken
    /// by its body and pulled by its edges; a track's bottom edge sizes the
    /// row; a curve over a box answers for its own points. The slack between
    /// boxes is the container's, which sweeps it.
    pub(super) fn pointer_at(&self, at: (f64, f64), input: &Input) -> Option<Pointer> {
        match self.edge_at(input, at) {
            Some(Sizes::Headers) => return Some(Pointer::ColResize),
            Some(_) => return Some(Pointer::RowResize),
            None => {}
        }
        if at.0 < f64::from(input.rect.x + input.indent) {
            return Some(Pointer::Default);
        }
        if let Some(name) = self.curve_at(at, input)
            && let Some((rect, mut space)) = self.curve_place(&name, input)
        {
            space.active = true;
            let sub = Self::on_curve(input, rect, space);
            if let Some(p) = self.bodies.get(&name).and_then(|b| b.pointer(at, &sub)) {
                return Some(p);
            }
        }
        if self.fixed {
            return Some(Pointer::Default);
        }
        if self.effects_switch_at(at, input).is_some() {
            return Some(Pointer::Default);
        }
        // a take lane is swept, as a span is
        if matches!(self.row_kind(input, at.1), Some(stack::Row::Lane(_))) {
            return Some(Pointer::Text);
        }
        let (_, part) = self.box_at(input, at)?;
        Some(match part {
            // Ctrl adds the box to the selection or takes it out, Shift
            // takes the range to it: a click
            Part::Body if input.mods.ctrl || input.mods.shift => Pointer::Default,
            Part::Body => Pointer::Grab,
            // Ctrl on an edge stretches what the box shows
            _ if input.mods.ctrl => Pointer::Stretch,
            _ => Pointer::EwResize,
        })
    }

    /// **A press takes a clip or a header control, and declines everywhere
    /// else.** The slack between clips and beside them is the container's --
    /// that is where a click places the transport's cursor and a sweep starts a
    /// marquee -- so a press that found neither goes back to the chain rather
    /// than being swallowed.
    pub(super) fn press_at(&mut self, at: (f64, f64), input: &Input) -> Claim {
        self.grab = None;
        self.fading = None;
        self.sizing = None;
        self.comping = None;
        self.holding = None;
        // a track carried and let go stands where it was left until the answer
        self.carrying = self.carrying.take().filter(|c| !c.held);
        // **The headers' edges before what is in them**: a control that
        // reached into one would take the press that sizes the row. The
        // bottom edge is the row's own height, the vertical zoom of one
        // track, which is what a hand reaches for when one take needs to be
        // read closely and the rest do not; the right one is every header's
        // width. Screen state, like the scroll: nothing is reported.
        if let Some(what) = self.edge_at(input, at) {
            let (from, at) = match &what {
                Sizes::Headers => (input.indent / input.metrics.ui_scale, at.0),
                Sizes::Curve(name) => (
                    self.curves
                        .iter()
                        .find(|c| c.name == *name)
                        .map_or(MIN_CURVE_H, |c| c.height),
                    at.1,
                ),
                Sizes::Track(name) => (
                    self.track_named(name)
                        .map_or(MIN_LANE_H, |i| self.tracks[i].height),
                    at.1,
                ),
            };
            self.sizing = Some(Sizing { what, from, at });
            return Claim::take();
        }
        // The header band first: it is drawn over the gutter, and nothing of
        // the axis is there.
        if self.fixed && at.0 < f64::from(input.rect.x + input.indent) {
            return Claim::take();
        }
        if let Some((track, part)) = self.header_at(input, at) {
            return self.press_header(track, part, at, input);
        }
        if at.0 < f64::from(input.rect.x + input.indent) {
            // **An automation row's header is that curve's**, and a take
            // lane's addresses no track: the press is consumed rather than
            // declined, because the header band is this widget's whatever is
            // drawn in it.
            match self.row_kind(input, at.1) {
                Some(stack::Row::Curve(n)) if n < self.curves.len() => {
                    return self.press_curve_header(n, at, input);
                }
                Some(stack::Row::Curve(_) | stack::Row::Lane(_)) => return Claim::take(),
                _ => {}
            }
            // **The band under the last header** is the panel that holds the
            // tracks, where there is no track to point at -- so nothing else
            // could be meant by a double click there than *make one*, and it
            // goes at the end. It is the only place a double click makes one. A single click
            // lets go of the track the hand had, the way a click on bare stack
            // lets go of the boxes.
            if input.clicks >= 2 {
                return self.add_track(self.tracks.len());
            }
            self.let_go_tracks();
            return Claim::take();
        }
        // **A press selects the layer it lands on**, and what lands on a curve
        // is its own points and the line between them -- never the rectangle it
        // shares with the box under it. So an envelope drawn across a box
        // leaves that box draggable by every pixel the line is not on.
        let layer = self.layer.clone();
        if let Some(claim) = self.press_curve(at, input) {
            return claim;
        }
        // the boxes of a fixed view are another's to hold, and Shift pans it
        let claim = if self.fixed && input.mods.shift {
            Claim::Decline
        } else if self.fixed {
            Claim::take()
        } else {
            self.press_under(at, input)
        };
        if self.layer == layer {
            return claim;
        }
        // the layer moved to a curve that left the press to what is under it
        let mut take = match claim {
            Claim::Take(take) => take,
            Claim::Pass(events) => Take {
                events,
                ..Take::default()
            },
            Claim::Decline => Take::default(),
        };
        take.events = take.events.and(self.layer_args());
        Claim::Take(take)
    }

    /// **A press on the tracks that no curve took**: a take lane's, a box's,
    /// or nobody's.
    fn press_under(&mut self, at: (f64, f64), input: &Input) -> Claim {
        // **A press on a take lane sweeps a span of it** to promote into
        // the comp, which is what a hand does on a lane: its boxes are a
        // take to choose from, never held or moved
        if let Some(stack::Row::Lane(lane)) = self.row_kind(input, at.1) {
            let t = self.time_at(input, at.0);
            let Some(lane) = self.lanes.get(lane).map(|lane| lane.name.clone()) else {
                return Claim::Decline;
            };
            self.comping = Some(Comping {
                lane,
                from: t,
                to: t,
                moved: false,
            });
            return Claim::Take(Take {
                edge_scroll: true,
                ..Take::default()
            });
        }
        // **the button of a box's effects**, in its name line
        if let Some(n) = self.effects_switch_at(at, input) {
            return Self::asks(SHOW_EFFECTS, &self.clips[n].name, &[]);
        }
        let Some((clip, part)) = self.box_at(input, at) else {
            return Claim::Decline;
        };
        // **a box shown on a group's or a folder's row** moves in time only,
        // since it stays on the track that holds it
        let summary = self.clip_at(input, at).is_none();
        // **A double click on a box of notes asks for its roll**, reported as
        // `open <box>` for the owner to open over the box's sequence. The one
        // box a double click opens: a box of samples is a press like any
        // other, since the multitrack edits no take, while the roll and the
        // box over one sequence edit the same notes.
        if input.clicks >= 2 && self.rolls.contains_key(&self.clips[clip].name) {
            return Claim::Take(Take {
                events: Events::message(vec![
                    OscType::String("open".into()),
                    OscType::String(self.clips[clip].name.clone()),
                ]),
                ..Take::default()
            });
        }
        // **Ctrl adds or removes that one, and Shift takes the range to
        // it**: every box in the rectangle the selection and this one span,
        // across tracks, as a two-dimensional list takes a range -- the
        // keys a roll's notes are selected with too. A plain click selects
        // it alone, and of one selected with others that is decided on
        // release (see [`Element::release`]): a press is not yet a gesture. Ctrl on an
        // edge is a stretch, below.
        if input.mods.shift || (input.mods.ctrl && part == Part::Body) {
            self.select_with(clip, input.mods.shift);
            return Claim::take();
        }
        if self.track_of(&self.clips[clip]).is_none() {
            return Claim::Decline;
        }
        // **An edge is always one clip's**: two clips of different lengths have
        // no one edge to pull, so a trim lets go of the block. The box grabbed
        // leads, since it is what the hand aims with.
        let held: Vec<usize> = match part {
            Part::Body => std::iter::once(clip)
                .chain(self.held(clip).into_iter().filter(|&i| i != clip))
                .collect(),
            _ => vec![clip],
        };
        self.hold.take(&self.clips, &held);
        // the box a hand grabs is the one it holds, so what it does next is
        // to that one; one of a block that is selected keeps the block
        if !self.selected.contains(&clip) {
            self.selected = vec![clip];
            self.let_go_tracks();
        }
        self.grab = Some(Grab {
            part,
            grabbed_at: self.time_at(input, at.0),
            axis: self.view(input.time),
            stretch: (part != Part::Body && input.mods.ctrl)
                .then(|| self.rate_of(&self.clips[clip].name)),
            folder: summary,
        });
        Claim::Take(Take {
            // Held past the edge of the axis, the machine keeps ticking and
            // pans the group under the hand -- a clip dragged off the right of
            // the window has to keep moving, and a held cursor sends nothing.
            edge_scroll: true,
            // ...and a box carried from track to track, past the ones in
            // sight; one shown on a folder's row stays on its own
            edge_rows: part == Part::Body && !summary,
            ..Take::default()
        })
    }
}

impl Multitrack {
    /// **The box under `at` and the part of it**: a box on its track, or
    /// one shown on a group's or a folder's row ([`super::summary`]), which
    /// is that box's body.
    pub(super) fn box_at(&self, input: &Input, at: (f64, f64)) -> Option<(usize, Part)> {
        self.clip_at(input, at)
            .or_else(|| self.summary_at(input, at).map(|clip| (clip, Part::Body)))
    }

    /// **A modified click on box `clip`**: with `range` every box in the
    /// rectangle the selection and it span ([`boxes::range_to`]), else it
    /// added to the selection or taken out. The tracks held let go, one
    /// kind of hold at a time.
    pub(super) fn select_with(&mut self, clip: usize, range: bool) {
        if range {
            let held = self.selected.clone();
            self.selected = boxes::range_to(self, &held, clip);
        } else {
            boxes::toggle_selected(&mut self.selected, clip);
        }
        self.let_go_tracks();
    }

    /// **No track in hand**: neither the one a verb acts on nor those held by
    /// their headers with it.
    pub(super) fn let_go_tracks(&mut self) {
        self.track = None;
        self.held_tracks.clear();
        self.held_curves.clear();
    }

    /// **What a rectangle swept over the stack caught.** The marquee's one
    /// question, answered with the clips the rectangle covered -- of every track
    /// it crossed, since a selection the stack's sweep made is not one track's.
    pub(super) fn swept(&mut self, from: (f64, f64), to: (f64, f64), input: &Input) -> Swept {
        let before = self.selected.len();
        let (t0, t1) = (self.time_at(input, from.0), self.time_at(input, to.0));
        // **Only the tracks the rectangle crosses**: a corner in a gap or
        // past an end still sweeps the tracks between, but a rectangle that
        // lies only off the tracks -- a click below the stack -- covers none.
        self.selected = match self.tracks_crossed(input.rect, input.metrics, from.1, to.1) {
            Some((r0, r1)) => {
                let (r0, r1) = (r0 as f32, r1 as f32);
                let taken = boxes::in_rect(self, t0, t1, r0, r1);
                // **a folder's row crossed takes the boxes whose strips are**
                let through = self.summaries_swept(input, (t0, t1), (from.1, to.1), &taken);
                taken.into_iter().chain(through).collect()
            }
            None => Vec::new(),
        };
        self.let_go_tracks();
        Swept {
            changed: before != self.selected.len() || !self.selected.is_empty(),
            // a time range is over every lane, so a sweep names no rows
            band: None,
        }
    }
}

impl Multitrack {
    /// The clips follow the hand; **the edit leaves on release.**
    ///
    /// One gesture is one edit -- a placement per frame would be an undo step
    /// per frame, and a round trip whose acknowledgement the next frame
    /// outruns. What moves here is the picture. The **fader** is the exception
    /// and is not one: it is a control, its value *is* what the hand is doing,
    /// and it reports as it goes exactly as every other control does.
    pub(super) fn dragged(&mut self, at: (f64, f64), input: &Input) -> Events {
        // A curve in hand follows it, and reports nothing on the way: what it
        // says for itself is one curve's points, and one gesture is one edit.
        if let Some(name) = self.holding.clone()
            && let Some((rect, space)) = self.curve_place(&name, input)
        {
            let sub = Self::on_curve(input, rect, space);
            return match self.bodies.get_mut(&name) {
                // what it says on the way is that its point is gone
                Some(body) => body.drag(at, &sub),
                None => Events::none(),
            };
        }
        if let Some(c) = self.carrying.as_mut().filter(|c| c.held) {
            // **The row moves under the hand**, and the stack is told once,
            // as the hand lets go: one edit for one carry
            let name = c.track.clone();
            let Some(now) = self.track_named(&name) else {
                self.carrying = None;
                return gone("tracks", "track");
            };
            let to = self
                .track_toward(input.rect, input.metrics, at.1)
                .min(self.tracks.len().saturating_sub(1));
            let under = self.stack(input.metrics).is_under(
                input.rect,
                self.scrolled(input.rect, input.metrics),
                at.1,
            );
            if let Some(c) = &mut self.carrying {
                c.under = under;
            }
            if to != now {
                if let Some(c) = &mut self.carrying {
                    c.to = Some(to);
                }
                self.place_carried();
            }
            return Events::none();
        }
        if let Some(s) = self.sizing.clone() {
            // The pointer moves in device pixels and the height is logical.
            let along = if s.what == Sizes::Headers { at.0 } else { at.1 };
            let to = s.from + (along - s.at) as f32 / input.metrics.ui_scale;
            match &s.what {
                Sizes::Track(name) => {
                    let Some(track) = self.track_named(name) else {
                        self.sizing = None;
                        return gone("height", "track");
                    };
                    self.size_track(track, to.clamp(MIN_LANE_H, MAX_LANE_H));
                }
                Sizes::Curve(name) => {
                    let Some(curve) = self.curves.iter().position(|c| c.name == *name) else {
                        self.sizing = None;
                        return gone("height", "curve");
                    };
                    self.size_curve(curve, to);
                }
                Sizes::Headers => {
                    self.header_px = Some(to.clamp(MIN_HEADER_W, MAX_HEADER_W));
                }
            }
            return Events::none();
        }
        if let Some(f) = self.fading.clone() {
            // a track that went takes its dial with it
            let Some(track) = self.track_named(&f.track) else {
                return Events::none();
            };
            let turned = track::level_after(f.from, at.1 - f.at, f.cell);
            let level = rows::dial_value(f.port, turned);
            return self.write_port(track, f.port, level, true);
        }
        if let Some(mut comping) = self.comping.clone() {
            let t = self.time_at(input, at.0);
            comping.to = t + self.pull_to_lane(input, &comping.lane, t);
            // a click takes the box under the press, so its start is pulled
            // once the press is known to be a sweep
            if !comping.moved {
                comping.from += self.pull_to_lane(input, &comping.lane, comping.from);
            }
            comping.moved = true;
            self.comping = Some(comping);
            return Events::none();
        }
        let Some(grab) = self.grab else {
            return Events::none();
        };
        let now = self.time_at(input, at.0);
        // **what it holds, found where it is now**: the owner may have stated
        // the boxes or the tracks again since the last step
        let Some(held) = self.held_now() else {
            self.grab = None;
            return self.box_lost();
        };
        let (clip, orig, track) = held[0];
        match grab.part {
            // **A block travels in time and across the stack, rigidly.** The
            // deltas are clamped as one, so a block stopped at an edge does not
            // fold against it, and no clip is resized.
            Part::Body => {
                // The grabbed box lands on the grid and the block moves by
                // what that took -- a line is a place on the axis, not a
                // length a box travels by, which is what a beat grid needs.
                // On the relative grid it moves by whole steps from where it
                // was, keeping how far off a line it sat.
                let dt = match self.grid() {
                    grid if self.editor.grid_relative && grid.is_set() => {
                        let to = orig.offset + now - grab.grabbed_at;
                        grid.snap_from(orig.offset, to) - orig.offset
                    }
                    // the box's snap point is what lands on a line
                    grid @ boxes::Grid::Beats { .. } => {
                        let anchor = orig.offset + self.contents_of(clip).snap;
                        grid.snap(anchor + now - grab.grabbed_at) - anchor
                    }
                    _ => boxes::snap(now - grab.grabbed_at, self.snap),
                };
                // a box shown on a group's row moves in time alone
                let dr = if grab.folder {
                    0.0
                } else {
                    self.track_toward(input.rect, input.metrics, at.1) as f32 - track
                };
                let block: Vec<(usize, f64, f32)> = held
                    .iter()
                    .map(|(i, from, row)| (*i, from.offset, *row))
                    .collect();
                // **and stops short of a row that takes no box**
                let dr = self.landable(&block, dr);
                // **The grabbed box's own two edges look for a neighbour.** The
                // box under the hand is what the hand is aiming with, so it is
                // the one that snaps; the rest of a block travels with it, as
                // it does for everything else a block drag does.
                let dt = dt
                    + self.pull_to_edge(
                        input,
                        self.row(clip) + dr,
                        &block.iter().map(|&(i, ..)| i).collect::<Vec<_>>(),
                        &[orig.offset + dt, orig.offset + orig.dur + dt],
                    );
                let rows = (0.0, self.tracks.len().saturating_sub(1) as f32);
                boxes::move_block(self, &block, dt, dr, rows, 1.0, None);
            }
            // **An edge is one clip's**, and it trims: the placement and the
            // window over the contents move together.
            part => {
                // An edge looks for a neighbour too: that is how a gap is
                // closed by trimming rather than by moving.
                let now = now + self.pull_to_edge(input, self.row(clip), &[clip], &[now]);
                if let Some(rate) = grab.stretch {
                    // **a stretch**: the edge goes where the hand does and the
                    // box's picture fills its new length
                    let place = boxes::stretch(part, now, orig, self.bounds());
                    self.clips[clip].place = place;
                    let name = self.clips[clip].name.clone();
                    let rate = rate * orig.dur / place.dur.max(f64::EPSILON);
                    self.rates.insert(name.clone(), rate);
                    self.stretched.insert(name, (true, rate));
                } else {
                    let contents = self.contents_of(clip);
                    self.clips[clip].place = boxes::drag(part, now, orig, contents, self.bounds());
                }
            }
        }
        let places: Vec<usize> = held.iter().map(|(i, ..)| *i).collect();
        self.hold.follow(&self.clips, &places);
        Events::none()
    }

    /// **The boxes held, where they are now**: each one's place in the list, and
    /// where the press found it, its row as the tracks stand. `None` where one
    /// of them, or a track one was on, is gone.
    fn held_now(&self) -> Option<Vec<(usize, Placement, f32)>> {
        self.hold
            .at(&self.clips)?
            .into_iter()
            .map(|(i, from)| Some((i, from.place, self.track_named(&from.track)? as f32)))
            .collect()
    }

    /// What a drag of boxes that cannot go on says: that one is gone.
    fn box_lost(&mut self) -> Events {
        self.hold.let_go(false);
        gone("clips", "box")
    }

    /// The track called `name`, by its place in the stack.
    pub(super) fn track_named(&self, name: &str) -> Option<usize> {
        self.tracks.iter().position(|t| t.name == name)
    }

    /// **The track a hand carries, or left, put where it has it**, the track
    /// selected with it.
    pub(super) fn place_carried(&mut self) {
        let Some((name, to)) = self
            .carrying
            .as_ref()
            .and_then(|c| Some((c.track.clone(), c.to?)))
        else {
            return;
        };
        let Some(now) = self.track_named(&name) else {
            return;
        };
        let row = self.tracks.remove(now);
        let to = to.min(self.tracks.len());
        self.tracks.insert(to, row);
        self.track = Some(to);
    }
}

impl Multitrack {
    /// **A press that moved nothing is a click, and a click selects the box it
    /// landed on** -- alone, whatever was held before, which is what makes a
    /// hand able to point at one clip and then act on it (place the cursor,
    /// split it, delete it). Ctrl and Shift are the additive ones, and they
    /// answered at the press.
    ///
    /// A box that was not selected is already so since the press; what is left
    /// for the release is one of a block, because a press is not yet a gesture: the
    /// same movement is a click or a drag depending on what happens next, and
    /// collapsing the selection at the press would let go of a block the hand
    /// was about to move.
    ///
    /// Nothing leaves: a selection is the hand's, not the document's. A time
    /// range goes, as any click lets go of it; the axis is the machine's, so
    /// it is asked to.
    fn clicked(&mut self, clip: usize) -> Events {
        self.selected = vec![clip];
        self.let_go_tracks();
        Events::none().and_let_go_range()
    }

    /// **A gesture that changed nothing is not an edit.** A press and a release
    /// with nothing in between is a click, and a drag that came back to where
    /// it began is the same thing by another road: reporting it would hand the
    /// owner an intent to apply and a document an entry to undo, so looking at
    /// four clips would cost four undos.
    pub(super) fn released(&mut self, at: (f64, f64), inside: bool, input: &Input) -> Events {
        if let Some(name) = self.holding.take() {
            let Some((rect, space)) = self.curve_place(&name, input) else {
                return Events::none();
            };
            let sub = Self::on_curve(input, rect, space);
            let Some(body) = self.bodies.get_mut(&name) else {
                return Events::none();
            };
            // what it reports is its own points, and every curve's leave here
            let said = body.release(at, inside, &sub);
            if said.is_refusal() {
                return said;
            }
            if !said.is_empty() {
                return self.points_event();
            }
            // a line pressed and not moved is a click on the box it is over;
            // with Ctrl it was the curve's, answered at the press
            return match self.box_of(&name).filter(|_| !input.mods.ctrl) {
                Some(clip) => self.clicked(clip),
                None => said,
            };
        }
        if let Some(comping) = self.comping.take() {
            return self.promoted(comping);
        }
        if let Some(c) = self.carrying.take_if(|c| c.held) {
            // back where it was is no move, but the empty space under the
            // stack is a place of its own, for the last row too
            if !c.under && c.to.is_none_or(|to| to == c.from) {
                return Events::none();
            }
            let Some(now) = self.track_named(&c.track) else {
                return gone("tracks", "track");
            };
            let said = self.track_moved_event(now, c.under);
            self.carrying = Some(Carrying { held: false, ..c });
            return said;
        }
        if self.sizing.take().is_some() {
            // Nothing leaves: how tall a row is drawn is this window's, and the
            // multitrack is not asked about it.
            return Events::none();
        }
        if self.fading.take().is_some() {
            // Already reported on the way, like any other control.
            return Events::none();
        }
        let Some(grab) = self.grab.take() else {
            return Events::none();
        };
        let Some(held) = self.held_now() else {
            return self.box_lost();
        };
        let clip = held[0].0;
        let moved = held
            .iter()
            .any(|&(i, from, row)| self.clips[i].place != from || self.row(i) != row);
        self.hold.let_go(moved);
        for (on, _) in self.stretched.values_mut() {
            *on = false;
        }
        if !moved {
            return self.clicked(clip);
        }
        // **a stretch is stated, not differenced**: a box whose edge moved
        // over the same window reads as a trim, so the owner is told which
        // box now fills which span
        if grab.stretch.is_some() {
            let clip = &self.clips[clip];
            return Events::message(vec![
                OscType::String("stretch".into()),
                OscType::String(clip.name.clone()),
                OscType::Double(clip.place.offset),
                OscType::Double(clip.place.dur),
            ]);
        }
        self.clips_event()
    }
}

impl Multitrack {
    /// **The stack's own vertical gestures, over its headers**: the plain
    /// wheel scrolls the stack and `Ctrl` with it zooms every row at once, in
    /// proportion; one row alone is sized by the edge under its header.
    /// `Shift` turns nothing here, since the stack does not scroll sideways,
    /// so with it the wheel is the plain one. The scroll is clamped to what
    /// there is to see -- a stack that fits does not move, and one that does
    /// not cannot be pushed past its last row.
    ///
    /// Over the tracks the wheel is declined: it is the **time axis'**, as
    /// over every timeline view, plain zooming the time and `Shift`
    /// scrolling it.
    ///
    /// **A facility, and it says so.** These are here because the example needs
    /// to reach a stack taller than its window, and which modifiers they are is
    /// not settled -- see `crates/clausters-gui/PLAN.md`, "The whole interaction
    /// vocabulary is provisional".
    pub(super) fn wheeled(
        &mut self,
        at: (f64, f64),
        delta: (f64, f64),
        input: &Input,
    ) -> Option<Events> {
        let steps = if delta.1 != 0.0 { delta.1 } else { delta.0 };
        if steps == 0.0 {
            return None;
        }
        // Up zooms in, which is the direction every other zoom here takes.
        let factor = crate::host::scroll::ROW_ZOOM.powf(steps as f32);
        // **The rows' wheel is the headers'** *(asked by the user
        // 2026-12-10 and 2026-12-12)*: the headers are a vertical strip, the
        // one place a hand looks for the tracks' scroll and their heights.
        // There the plain wheel scrolls the tracks and Ctrl zooms every row.
        // Over the tracks the wheel is the time axis's, which the machine
        // behind this answers: plain it zooms the time, Shift scrolls it.
        let headers = at.0 < f64::from(input.rect.x + input.indent);
        if !headers {
            return None;
        }
        if input.mods.ctrl {
            let m = input.metrics;
            self.scroll = self.clamped_scroll(input.rect, m, self.scroll);
            let down = (at.1 as f32 - input.rect.y) / m.ui_scale;
            self.scale_rows_about(factor, self.scroll + down, input.rect, m);
            return Some(Events::none());
        }
        if !input.mods.alt {
            // **Taken whether it moves or not** *(found 2026-09-12 by the
            // user)*: the headers said *the stack*, so a stack already at its
            // end answers by doing nothing, rather than the gesture turning
            // into another one at the moment the hand leans on it.
            self.scroll = self.clamped_scroll(
                input.rect,
                input.metrics,
                self.clamped_scroll(input.rect, input.metrics, self.scroll)
                    - steps as f32 * WHEEL_ROWS,
            );
            return Some(Events::none());
        }
        None
    }
}

impl Multitrack {
    /// **A copy, a cut or a delete of the time range**, asked of the owner,
    /// which holds the range and says what goes with it; `None` for any other
    /// verb. The boxes held are not named, and stay held.
    pub(super) fn over_range(verb: Verb) -> Option<Events> {
        let tag = match verb {
            Verb::Copy => "copy",
            Verb::Cut => "cut",
            Verb::Delete => "delete",
            _ => return None,
        };
        Some(Events::message(vec![OscType::String(tag.into())]))
    }

    /// The verbs a hand has over what it is holding.
    ///
    /// Quantize onto the track's own `snap` grid -- the grid a drag already
    /// lands on -- split at the window's cursor and join a touching run, delete
    /// (the **time range**, then the **selected track** with everything on it,
    /// when no box is held), and copy, cut and paste a block through the
    /// host-wide clipboard. All of them act on **the held set**, across the
    /// stack, and all of them report the clips as they now stand: there is one
    /// payload here and a verb does not get to invent a second.
    ///
    /// **A verb that finds nothing to act on says so**, out loud, in the same
    /// `"refused" <verb> <why>` an unwritable body already answers a press
    /// with. A hand holding one box, two halves put back in the other order, a
    /// selection already on the grid: all of them were correct and silent, and
    /// a correct refusal nobody is told about is indistinguishable from a key
    /// that does not work.
    ///
    /// **Which keys ask for them is the host's key table**, not this element's:
    /// by default the letters a clip already answered to on a track (`q`, `e`,
    /// `j`, Delete, Ctrl+C/X/V).
    pub(super) fn verbed(&mut self, verb: Verb, input: &mut KeyInput) -> Option<Events> {
        // **With no box held, a copy, a cut and a delete are the time
        // range's**, whatever track is held: the range was swept for it
        if self.selected.is_empty()
            && input.range.is_some()
            && let Some(asked) = Self::over_range(verb)
        {
            return Some(asked);
        }
        // **Delete acts on what is in hand, and a track can be in hand.** The
        // header is what puts one there, so with a track held and no range
        // Delete is the track's -- it and everything on it -- and with none it
        // is the held boxes', which is what it has always been. The ordinary
        // rule, and the reason the selected track is not merely decoration.
        if verb == Verb::Delete && self.selected.is_empty() && !self.held_track_names().is_empty() {
            return self.remove_track();
        }
        // **and so can a curve**, by the header of its row
        let curves = self.held_curve_names();
        if verb == Verb::Delete && self.selected.is_empty() && !curves.is_empty() {
            let mut args = vec![OscType::String(context::REMOVE.into())];
            args.extend(curves.into_iter().map(OscType::String));
            return Some(Events::message(args));
        }
        // **Every box, held**: the hand's state, so nothing is reported.
        if verb == Verb::SelectAll {
            self.selected = (0..self.clips.len()).collect();
            return Some(Events::none());
        }
        // with no box held and no range, only a paste is this widget's
        if self.selected.is_empty() && !matches!(verb, Verb::Paste | Verb::Mix) {
            return None;
        }
        match verb {
            // **The owner quantizes**: what a box is moved by is the
            // regions' rule (a group whole, a lock kept, the snap point on
            // the grid), and the boxes held are already the owner's
            Verb::Quantize => Some(Events::message(vec![OscType::String("quantize".into())])),
            // **At the window's cursor**: a key gesture has no pointer to read a
            // position from, and the window has one cursor for exactly that.
            // Where it is seen, whatever the grid is: the snap is a drag's.
            Verb::Split => {
                let at = input.cursor.unwrap_or(0.0).max(0.0);
                Some(if self.split_held(at) {
                    self.clips_event()
                } else {
                    Events::refused("split", "the cursor is not inside a held box")
                })
            }
            Verb::Join => Some(self.join_event()),
            // **A copy is the regions whole, asked of the owner**, which holds
            // them: the boxes held are named, and the owner puts the regions
            // on the clipboard with every property they have. What a box is
            // drawn with is not all it is. **A cut and a delete are asked
            // the same way**: the owner takes the regions out, and closes the
            // time they leave where its ripple says so.
            Verb::Copy | Verb::Cut | Verb::Delete => {
                let names: Vec<OscType> = self
                    .selected
                    .iter()
                    .filter_map(|&i| self.clips.get(i))
                    .map(|clip| OscType::String(clip.name.clone()))
                    .collect();
                if verb != Verb::Copy {
                    self.selected.clear();
                }
                let tag = match verb {
                    Verb::Cut => "cut",
                    Verb::Delete => "delete",
                    _ => "copy",
                };
                let mut args = vec![OscType::String(tag.into())];
                args.extend(names);
                Some(Events::message(args))
            }
            Verb::Paste | Verb::Mix => {
                use clausters_document::clipboard::Content;
                if let Some(why) = actions::unfit(PasteTarget::Regions, false, input.clipboard) {
                    return Some(Events::refused("paste", &why));
                }
                let doc = input.clipboard.doc()?;
                let Content::Regions {
                    rows, from, curves, ..
                } = &doc.content
                else {
                    return None;
                };
                // **At the cursor**, keeping the block's own shape: its
                // earliest box lands there and the rest keep their distances,
                // which is what makes a pasted block the same block.
                let at = input.cursor.unwrap_or(0.0).max(0.0);
                // **A paste needs two coordinates**, and the second is the
                // selected track: the cursor says *when* and the header says
                // *where*. In rows the anchor is the block's **topmost** row,
                // since a track selected for a paste is where the block
                // begins; with none selected the rows are the ones it came
                // from, which is what a paste back into the same multitrack
                // means.
                let depth = rows
                    .iter()
                    .map(|row| row.track)
                    .chain(curves.iter().map(|row| row.track))
                    .max()
                    .unwrap_or(0);
                let onto = self.track.unwrap_or(*from);
                // **A block that does not fit is refused, not flattened**: a
                // block of four tracks piled on the last one is the one thing a
                // paste promises not to do, and making tracks is a verb of its
                // own (a double click under the last header), not a paste's.
                if onto + depth >= self.tracks.len() {
                    let need = onto + depth + 1;
                    return Some(Events::refused(
                        "paste",
                        &format!(
                            "this block is {} track(s) tall and needs {need} here; the multitrack has {}",
                            depth + 1,
                            self.tracks.len()
                        ),
                    ));
                }
                self.selected.clear();
                let track = self.track.map_or(-1, |t| t as i32);
                Some(Events::message(vec![
                    OscType::String("paste".into()),
                    OscType::Double(at),
                    OscType::Int(track),
                    OscType::String(doc.to_json()),
                ]))
            }
            _ => None,
        }
    }
}

impl Multitrack {
    /// **How far across the stack the held block may move, toward `dr`**:
    /// `dr` itself when every box lands on a track that plays regions, else
    /// the nearest shift back toward where the block was that does, which
    /// is no shift at all at worst. A bus track, a folder and a VCA
    /// (`boxless`) take no box, so a block dragged over one stays on the
    /// last rows that do, as the document would refuse it there.
    fn landable(&self, block: &[(usize, f64, f32)], dr: f32) -> f32 {
        if self.boxless.is_empty() {
            return dr;
        }
        let takes = |shift: i64| {
            block.iter().all(|&(_, _, row)| {
                let to = row.round() as i64 + shift;
                usize::try_from(to)
                    .ok()
                    .and_then(|to| self.tracks.get(to))
                    .is_none_or(|t| !self.boxless.contains(&t.name))
            })
        };
        let wanted = dr.round() as i64;
        let back = -wanted.signum();
        let mut shift = wanted;
        while shift != 0 && !takes(shift) {
            shift += back;
        }
        shift as f32
    }

    /// **The span a sweep over a take lane promotes**, reported as `"promote"
    /// <lane> <start> <end>` in the axis' samples for the owner to make the
    /// comp's: the span swept, or the box a click landed on whole. Nothing
    /// for a click on bare lane or a span of no length.
    fn promoted(&self, comping: Comping) -> Events {
        let Some(lane) = self.lanes.iter().find(|l| l.name == comping.lane) else {
            return gone("promote", "take lane");
        };
        let (start, end) = if comping.moved {
            (comping.from.min(comping.to), comping.from.max(comping.to))
        } else {
            match self
                .lane_clips
                .iter()
                .filter(|c| c.track == lane.name)
                .find(|c| comping.from >= c.place.offset && comping.from < c.end())
            {
                Some(clip) => (clip.place.offset, clip.end()),
                None => return Events::none(),
            }
        };
        let start = start.max(0.0);
        if end <= start {
            return Events::none();
        }
        Events::message(vec![
            OscType::String("promote".into()),
            OscType::String(lane.name.clone()),
            OscType::Double(start),
            OscType::Double(end),
        ])
    }

    /// **The correction that lands a swept end on an edge of a box of take
    /// lane `lane`**, or zero when none is near enough: a take is promoted
    /// from where it begins and ends, which a hand reaches without zooming
    /// to the sample.
    pub(super) fn pull_to_lane(&self, input: &Input, lane: &str, at: f64) -> f64 {
        let reach = self.snap_reach(input);
        self.lane_clips
            .iter()
            .filter(|c| c.track == lane)
            .flat_map(|c| [c.place.offset, c.end()])
            .map(|edge| edge - at)
            .filter(|d| d.abs() <= reach)
            .min_by(|a, b| a.abs().total_cmp(&b.abs()))
            .unwrap_or(0.0)
    }
}
