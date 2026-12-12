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

/// **What the hand took at the press, kept until it lets go.**
///
/// The snapshotted form of drag ([`crate::host::widget::element::Take`] says
/// why there are three): a press-time origin plus the axis and the grid, so a
/// clamped edge never drifts and a drag that comes back to where it began is
/// exactly where it began.
#[derive(Debug, Clone, Copy)]
pub(super) struct Grab {
    /// The clip the hand has, by index.
    pub(super) clip: usize,
    /// Which part of it -- the body, or one of the two edges.
    pub(super) part: Part,
    /// Where it sat when the press landed.
    pub(super) orig: Placement,
    /// The track it was on when the press landed, by index.
    pub(super) track: usize,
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

/// The row a hand is resizing, and what it was when the press landed.
#[derive(Debug, Clone, Copy)]
pub(super) struct Sizing {
    pub(super) track: usize,
    pub(super) from: f32,
    pub(super) at: f64,
}

/// **A track a hand carries by its header**: where it was when the press
/// landed, and whether the drag has moved it yet.
#[derive(Debug, Clone, Copy)]
pub(super) struct Carrying {
    pub(super) from: usize,
    pub(super) moved: bool,
}

/// The tag a hand on the control of a parameter a curve drives reports with: the
/// track, the port and the value it holds, and the two alone as it lets go.
const PORT_HOLD: &str = "port_hold";

/// The tag a click on a switch a curve drives (a mute) reports with: the
/// track, the port and the value it switches to. A click has no let-go.
const PORT_SWITCH: &str = "port_switch";

/// A **dial** the hand is on (a volume, a pan, a width), kept for the same
/// reason a clip's grab is: the value is read from the pointer against what
/// the press found.
#[derive(Debug, Clone, Copy)]
pub(super) struct Fading {
    pub(super) track: usize,
    /// The parameter of the track's graph this is the control of.
    pub(super) port: &'static str,
    /// The knob's own cell -- how far a full turn is, in pixels.
    pub(super) cell: Rect,
    /// Where the dial stood at the press, as a fraction of its range: a turn
    /// is measured from it.
    pub(super) from: f32,
    /// The y the press landed at, which the drag is measured against.
    pub(super) at: f64,
    /// **What a hand holds over a curve**, once it turned: not a level of the
    /// track, which the curve owns, but what is heard until it lets go. `None`
    /// on a parameter no curve drives, and before the first turn.
    pub(super) held: Option<f32>,
}

/// **A span swept over a take lane**, to be promoted into its track's comp
/// when the hand lets go: the lane, by index, and the span's two ends on
/// the axis, where the press landed and where the hand is.
#[derive(Debug, Clone, Copy)]
pub(super) struct Comping {
    pub(super) lane: usize,
    pub(super) from: f64,
    pub(super) to: f64,
    /// Whether the hand left the press' spot: a press that never did is a
    /// click, which promotes the box it landed on whole.
    pub(super) moved: bool,
}

/// The block a hand took, as `(index, offset, row)` per clip -- the snapshot
/// `boxes::move_block` clamps against, so a block stopped at an edge does
/// not fold against it.
pub(super) type Block = Vec<(usize, f64, f32)>;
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
            // **a mute a curve drives is switched, not set**: the owner
            // latches it over the curve, and the header reads the bus
            track::HeaderPart::Mute
                if self
                    .automation_of(&self.tracks[track], rows::MUTE)
                    .is_some() =>
            {
                let row = &self.tracks[track];
                let key = (row.name.clone(), rows::MUTE.to_string());
                let shown = self
                    .read_controls
                    .borrow()
                    .get(&key)
                    .copied()
                    .unwrap_or(f32::from(u8::from(row.mute)));
                Claim::Take(Take {
                    events: Events::message(vec![
                        OscType::String(PORT_SWITCH.into()),
                        OscType::String(row.name.clone()),
                        OscType::String(rows::MUTE.into()),
                        OscType::Float(if shown >= 0.5 { 0.0 } else { 1.0 }),
                    ]),
                    ..Take::default()
                })
            }
            track::HeaderPart::Mute => {
                self.tracks[track].mute = !self.tracks[track].mute;
                Claim::Take(Take {
                    events: self.tracks_event(),
                    ..Take::default()
                })
            }
            // **Freeze or unfreeze this track**: the owner's render, so the
            // press says which track and the owner answers with `frozen`
            track::HeaderPart::Freeze => Claim::Take(Take {
                events: Events::message(vec![
                    OscType::String("freeze".into()),
                    OscType::String(self.tracks[track].name.clone()),
                ]),
                ..Take::default()
            }),
            // **Fold or unfold this folder**: the window's state, the
            // owner's to keep, so the press says which folder and the owner
            // answers with `folded`
            track::HeaderPart::Fold => Claim::Take(Take {
                events: Events::message(vec![
                    OscType::String("fold".into()),
                    OscType::String(self.tracks[track].name.clone()),
                ]),
                ..Take::default()
            }),
            // **Show or hide this track's take lanes**: the window's state,
            // the owner's to keep, so the press says which track and the
            // owner answers with `lanes_shown`
            track::HeaderPart::Lanes => Claim::Take(Take {
                events: Events::message(vec![
                    OscType::String("lanes".into()),
                    OscType::String(self.tracks[track].name.clone()),
                ]),
                ..Take::default()
            }),
            track::HeaderPart::Solo => {
                self.tracks[track].solo = !self.tracks[track].solo;
                Claim::Take(Take {
                    events: self.tracks_event(),
                    ..Take::default()
                })
            }
            // **Show or hide this track's automation rows.** A statement about
            // the track, so it rides the `tracks` report the mute and the solo
            // beside it ride, and the owner answers it by saying which curves
            // are visible -- which is where that fact lives.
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
            track::HeaderPart::Dial(dial) => {
                let Some(cell) = parts.dials.get(dial).copied().flatten() else {
                    return Claim::Decline;
                };
                let Some(&port) = rows::DIAL_PORTS.get(dial) else {
                    return Claim::Decline;
                };
                // **A double click puts it back at its default**, as a knob's
                // does (`control::reset`): unity, or the centre. A port a
                // curve drives is the curve's, so the press is the drag's.
                if input.clicks >= 2 && self.automation_of(&self.tracks[track], port).is_none() {
                    rows::set_port(&mut self.tracks[track], port, rows::port_default(port));
                    return Claim::Take(Take {
                        events: self.tracks_event(),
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
                let from = self
                    .read_controls
                    .borrow()
                    .get(&(row.name.clone(), port.to_string()))
                    .copied()
                    .filter(|_| self.automation_of(row, port).is_some())
                    .unwrap_or_else(|| rows::port_value(row, port));
                self.fading = Some(Fading {
                    track,
                    port,
                    cell,
                    from: rows::dial_fraction(port, from),
                    at: at.1,
                    held: None,
                });
                Claim::take()
            }
            // **The bottom edge is the row's own height** -- the vertical zoom
            // of one track, which is what a hand reaches for when one take
            // needs to be read closely and the rest do not. Screen state, like
            // the scroll: nothing on the wire sets or reports it.
            track::HeaderPart::Edge => {
                self.sizing = Some(Sizing {
                    track,
                    from: self.tracks[track].height,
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
            // it. A folder is held with every track it holds. What the
            // owner's verbs over tracks act on, told to it.
            track::HeaderPart::Body => {
                let name = self.tracks[track].name.clone();
                // **a folder holds the tracks it holds with it**
                let mut group = vec![name.clone()];
                if self.is_folder(&name) {
                    group.extend(self.held_by(&name));
                }
                if input.mods.ctrl {
                    if self.held_tracks.contains(&name) {
                        self.held_tracks.retain(|n| !group.contains(n));
                    } else {
                        for held in group {
                            if !self.held_tracks.contains(&held) {
                                self.held_tracks.push(held);
                            }
                        }
                    }
                } else {
                    self.held_tracks = group;
                    self.selected.clear();
                }
                self.track = Some(track);
                // **and carries it**: a drag from here moves the track to
                // another place in the stack *(asked by the user 2026-12-10:
                // a bus made later stayed under the tracks it gathers)*
                self.carrying = Some(Carrying {
                    from: track,
                    moved: false,
                });
                Claim::Take(Take {
                    events: self
                        .take_track_marks()
                        .map_or_else(Events::none, Events::message),
                    ..Take::default()
                })
            }
        }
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
    pub(super) fn curve_at(&self, at: (f64, f64), input: &Input) -> Option<String> {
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

    /// A press the curves answered, or `None` for one none of them wanted.
    ///
    /// The layer moves to whatever was pressed and is reported once; the edit
    /// itself leaves on release, as every gesture here does. What the curve
    /// reports for itself is dropped: its payload is its own points, and the
    /// payload here is **every** curve's, so forwarding one would hand an owner
    /// a list that is not the multitrack.
    pub(super) fn press_curve(&mut self, at: (f64, f64), input: &Input) -> Option<Claim> {
        let name = self.curve_at(at, input)?;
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
            return moved.then(|| Claim::events(Events::message(self.layer_args())));
        };
        self.holding = Some((name.clone(), before.clone()));
        let mut events = Events::none();
        if moved {
            events = events.and(self.layer_args());
        }
        if self.points_of(&name) != before {
            events = events.and(self.points_args());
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
        if let Some((_, part)) = self.header_at(input, at) {
            return Some(match part {
                track::HeaderPart::Edge => Pointer::RowResize,
                _ => Pointer::Default,
            });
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
        self.carrying = None;
        self.comping = None;
        self.holding = None;
        self.block.clear();
        // The header band first: it is drawn over the gutter, and nothing of
        // the axis is there.
        if let Some((track, part)) = self.header_at(input, at) {
            return self.press_header(track, part, at, input);
        }
        if at.0 < f64::from(input.rect.x + input.indent) {
            // **An automation row's header is the track's picture, not the
            // track.** A curve is drawn in a row of its own under the track it
            // belongs to, and the band beside it is that row's label -- so a
            // press there addresses no track: it selects none, lets go of none
            // and asks for none. The press is consumed rather than declined,
            // because the header band is this widget's whatever is drawn in it.
            if matches!(
                self.row_kind(input, at.1),
                Some(stack::Row::Curve(_) | stack::Row::Lane(_))
            ) {
                return Claim::take();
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
            self.track = None;
            self.held_tracks.clear();
            return Claim::take();
        }
        // **A press selects the layer it lands on**, and what lands on a curve
        // is its own points and the line between them -- never the rectangle it
        // shares with the box under it. So an envelope drawn across a box
        // leaves that box draggable by every pixel the line is not on.
        if let Some(claim) = self.press_curve(at, input) {
            return claim;
        }
        // **A press on a take lane sweeps a span of it** to promote into
        // the comp, which is what a hand does on a lane: its boxes are a
        // take to choose from, never held or moved
        if let Some(stack::Row::Lane(lane)) = self.row_kind(input, at.1) {
            let t = self.time_at(input, at.0);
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
        // it alone, and that is decided on release (see
        // [`Element::release`]): a press is not yet a gesture. Ctrl on an
        // edge is a stretch, below.
        if input.mods.shift || (input.mods.ctrl && part == Part::Body) {
            self.select_with(clip, input.mods.shift);
            return Claim::take();
        }
        let Some(track) = self.track_of(&self.clips[clip]) else {
            return Claim::Decline;
        };
        // **An edge is always one clip's**: two clips of different lengths have
        // no one edge to pull, so a trim lets go of the block.
        self.block = match part {
            Part::Body => self
                .held(clip)
                .into_iter()
                .map(|i| (i, self.clips[i].place.offset, self.row(i)))
                .collect(),
            _ => vec![(clip, self.clips[clip].place.offset, track as f32)],
        };
        if part != Part::Body && !self.selected.contains(&clip) {
            self.selected.clear();
        }
        self.grab = Some(Grab {
            clip,
            part,
            orig: self.clips[clip].place,
            track,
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
        self.held_tracks.clear();
    }

    /// **What a rectangle swept over the stack caught.** The marquee's one
    /// question, answered with the clips the rectangle covered -- of every track
    /// it crossed, since a selection the stack's sweep made is not one track's.
    pub(super) fn swept(&mut self, from: (f64, f64), to: (f64, f64), input: &Input) -> Swept {
        let before = self.selected.len();
        let (t0, t1) = (self.time_at(input, from.0), self.time_at(input, to.0));
        // The same continuous answer a drag takes: a corner in a gap or past
        // an end still means the sweep passed through those tracks.
        let r0 = self.track_toward(input.rect, input.metrics, from.1) as f32;
        let r1 = self.track_toward(input.rect, input.metrics, to.1) as f32;
        let taken = boxes::in_rect(self, t0, t1, r0, r1);
        // **a group's or a folder's row crossed takes the boxes it shows**
        let through = self.summaries_swept(t0.min(t1), t0.max(t1), r0, r1, &taken);
        self.selected = taken;
        self.selected.extend(through);
        self.held_tracks.clear();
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
        if let Some((name, _)) = self.holding.clone()
            && let Some((rect, space)) = self.curve_place(&name, input)
        {
            let sub = Self::on_curve(input, rect, space);
            if let Some(body) = self.bodies.get_mut(&name) {
                body.drag(at, &sub);
            }
            return Events::none();
        }
        if let Some(mut c) = self.carrying {
            // **The row moves under the hand**, and the stack is told once,
            // as the hand lets go: one edit for one carry
            let to = self
                .track_toward(input.rect, input.metrics, at.1)
                .min(self.tracks.len().saturating_sub(1));
            let now = self.track.unwrap_or(c.from);
            if to != now && now < self.tracks.len() {
                let row = self.tracks.remove(now);
                self.tracks.insert(to, row);
                self.track = Some(to);
                c.moved = true;
                self.carrying = Some(c);
            }
            return Events::none();
        }
        if let Some(s) = self.sizing {
            // The pointer moves in device pixels and the height is logical.
            let moved = (at.1 - s.at) as f32 / input.metrics.ui_scale;
            let height = (s.from + moved).clamp(MIN_LANE_H, MAX_LANE_H);
            self.size_track(s.track, height);
            return Events::none();
        }
        if let Some(mut f) = self.fading {
            let turned = track::level_after(f.from, at.1 - f.at, f.cell);
            let level = rows::dial_value(f.port, turned);
            let row = &self.tracks[f.track];
            if self.automation_of(row, f.port).is_some() {
                let name = row.name.clone();
                f.held = Some(level);
                self.fading = Some(f);
                return Events::message(vec![
                    OscType::String(PORT_HOLD.into()),
                    OscType::String(name),
                    OscType::String(f.port.into()),
                    OscType::Float(level),
                ]);
            }
            rows::set_port(&mut self.tracks[f.track], f.port, level);
            return self.tracks_event();
        }
        if let Some(mut comping) = self.comping {
            let t = self.time_at(input, at.0);
            comping.to = t + self.pull_to_lane(input, comping.lane, t);
            comping.moved = true;
            self.comping = Some(comping);
            return Events::none();
        }
        let Some(grab) = self.grab else {
            return Events::none();
        };
        let now = self.time_at(input, at.0);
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
                        let to = grab.orig.offset + now - grab.grabbed_at;
                        grid.snap_from(grab.orig.offset, to) - grab.orig.offset
                    }
                    // the box's snap point is what lands on a line
                    grid @ boxes::Grid::Beats { .. } => {
                        let anchor = grab.orig.offset + self.contents_of(grab.clip).snap;
                        grid.snap(anchor + now - grab.grabbed_at) - anchor
                    }
                    _ => boxes::snap(now - grab.grabbed_at, self.snap),
                };
                // a box shown on a group's row moves in time alone
                let dr = if grab.folder {
                    0.0
                } else {
                    self.track_toward(input.rect, input.metrics, at.1) as f32 - grab.track as f32
                };
                // **and stops short of a row that takes no box**
                let dr = self.landable(dr);
                // **The grabbed box's own two edges look for a neighbour.** The
                // box under the hand is what the hand is aiming with, so it is
                // the one that snaps; the rest of a block travels with it, as
                // it does for everything else a block drag does.
                let orig = grab.orig;
                let dt = dt
                    + self.pull_to_edge(
                        input,
                        self.row(grab.clip) + dr,
                        &self.block.iter().map(|&(i, ..)| i).collect::<Vec<_>>(),
                        &[orig.offset + dt, orig.offset + orig.dur + dt],
                    );
                let rows = (0.0, self.tracks.len().saturating_sub(1) as f32);
                let block = std::mem::take(&mut self.block);
                boxes::move_block(self, &block, dt, dr, rows, 1.0, None);
                self.block = block;
            }
            // **An edge is one clip's**, and it trims: the placement and the
            // window over the contents move together.
            part => {
                // An edge looks for a neighbour too: that is how a gap is
                // closed by trimming rather than by moving.
                let now = now + self.pull_to_edge(input, self.row(grab.clip), &[grab.clip], &[now]);
                if let Some(rate) = grab.stretch {
                    // **a stretch**: the edge goes where the hand does and the
                    // box's picture fills its new length
                    let place = boxes::stretch(part, now, grab.orig, self.bounds());
                    self.clips[grab.clip].place = place;
                    let name = self.clips[grab.clip].name.clone();
                    self.rates
                        .insert(name, rate * grab.orig.dur / place.dur.max(f64::EPSILON));
                } else {
                    let contents = self.contents_of(grab.clip);
                    self.clips[grab.clip].place =
                        boxes::drag(part, now, grab.orig, contents, self.bounds());
                }
            }
        }
        Events::none()
    }
}

impl Multitrack {
    /// **A gesture that changed nothing is not an edit.** A press and a release
    /// with nothing in between is a click, and a drag that came back to where
    /// it began is the same thing by another road: reporting it would hand the
    /// owner an intent to apply and a document an entry to undo, so looking at
    /// four clips would cost four undos.
    pub(super) fn released(&mut self, at: (f64, f64), inside: bool, input: &Input) -> Events {
        if let Some((name, before)) = self.holding.take() {
            if let Some((rect, space)) = self.curve_place(&name, input) {
                let sub = Self::on_curve(input, rect, space);
                if let Some(body) = self.bodies.get_mut(&name) {
                    body.release(at, inside, &sub);
                }
            }
            return if self.points_of(&name) == before {
                Events::none()
            } else {
                self.points_event()
            };
        }
        if let Some(comping) = self.comping.take() {
            return self.promoted(comping);
        }
        if let Some(c) = self.carrying.take() {
            return if c.moved {
                self.tracks_event()
            } else {
                Events::none()
            };
        }
        if self.sizing.take().is_some() {
            // Nothing leaves: how tall a row is drawn is this window's, and the
            // multitrack is not asked about it.
            return Events::none();
        }
        if let Some(f) = self.fading.take() {
            // Already reported on the way, like any other control. A hand that
            // held the parameter over a curve gives it back.
            if f.held.is_some() {
                return Events::message(vec![
                    OscType::String(PORT_HOLD.into()),
                    OscType::String(self.tracks[f.track].name.clone()),
                    OscType::String(f.port.into()),
                ]);
            }
            return Events::none();
        }
        let Some(grab) = self.grab.take() else {
            return Events::none();
        };
        let block = std::mem::take(&mut self.block);
        let moved = block
            .iter()
            .any(|&(i, offset, row)| self.clips[i].place.offset != offset || self.row(i) != row)
            || self.clips[grab.clip].place != grab.orig;
        if !moved {
            // **A press that moved nothing is a click, and a click selects the
            // box it landed on** -- alone, whatever was held before, which is
            // what makes a hand able to point at one clip and then act on it
            // (place the cursor, split it, delete it). Ctrl and Shift are the
            // additive ones, and they answered at the press.
            //
            // It is decided here rather than at the press because a press is
            // not yet a gesture: the same movement is a click or a drag
            // depending on what happens next, and collapsing the selection at
            // the press would let go of a block the hand was about to move.
            //
            // Nothing leaves: a selection is the hand's, not the document's. A
            // time range goes, as any click lets go of it; the axis is the
            // machine's, so it is asked to.
            self.selected = vec![grab.clip];
            self.held_tracks.clear();
            return Events::none().and_let_go_range();
        }
        // **a stretch is stated, not differenced**: a box whose edge moved
        // over the same window reads as a trim, so the owner is told which
        // box now fills which span
        if grab.stretch.is_some() {
            let clip = &self.clips[grab.clip];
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
    /// **The stack's own vertical gestures**: scroll it, and zoom one row.
    ///
    /// The plain wheel stays the **time axis'**, which is what it is over every
    /// timeline view here and what a hand reaching for a wheel over a
    /// multitrack means most of the time. The two this adds are the ones the
    /// stack has and the axis does not:
    ///
    /// - `Shift` **scrolls the stack**, so a track that fell off the bottom is
    ///   reachable. The scroll is clamped to what there is to see -- a stack
    ///   that fits does not move at all, and one that does not cannot be pushed
    ///   past its last row, which is the difference between a scroll and a
    ///   surface that can be lost.
    /// - `Ctrl` **zooms the row under the cursor**, a track or an automation row
    ///   alike and each on its own. The bottom-edge drag already zooms a track
    ///   and is the better gesture for one; this is the one that reaches a
    ///   curve row, which has no edge to pull, and it is how one row is read
    ///   closely while the rest stay where they are.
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
        let factor = 1.1f32.powf(steps as f32);
        if input.mods.ctrl {
            let row = self.row_kind(input, at.1)?;
            match row {
                stack::Row::TrackRow(i) => {
                    let height =
                        (self.tracks.get(i)?.height * factor).clamp(MIN_LANE_H, MAX_LANE_H);
                    self.size_track(i, height);
                }
                stack::Row::Curve(n) => {
                    let curve = self.curves.get_mut(n)?;
                    curve.height = (curve.height * factor).clamp(MIN_CURVE_H, MAX_LANE_H);
                    self.curve_zoom.insert(curve.name.clone(), curve.height);
                }
                // a take lane's row is as tall as the owner states
                stack::Row::Lane(_) => {}
            }
            return Some(Events::none());
        }
        // **The plain wheel over the headers scrolls the tracks** *(asked by
        // the user 2026-12-10)*: the headers are a vertical strip, the one
        // place a hand looks for the tracks' scroll, and a track pushed under
        // a panel below is reached there. Over the boxes the plain wheel
        // keeps zooming the time, which is the timeline's.
        let headers = at.0 < f64::from(input.rect.x + input.indent);
        // **Shift over the headers zooms every row at once** *(asked by the
        // user 2026-12-12)*, each by the same factor, as Ctrl zooms the one
        // under the pointer: the plain wheel already scrolls there.
        if headers && input.mods.shift {
            self.scale_rows(factor);
            self.scroll = self.clamped_scroll(input.rect, input.metrics, self.scroll);
            return Some(Events::none());
        }
        if input.mods.shift || (headers && !input.mods.alt) {
            // **Taken whether it moves or not** *(found 2026-09-12 by the user:
            // "cuando llega al limite pasa a hacer zoom temporal")*. Passing an
            // unusable wheel on is the right rule for a *surface* under the
            // pointer, which is why the scroll plane behind this one keeps it --
            // and it is the wrong one for a **modifier**, which is an address
            // rather than a place. Shift said *the stack*, so a stack already
            // at its end answers by doing nothing: reaching the last track and
            // having the multitrack zoom under the hand is the gesture turning into
            // a different gesture at the moment the hand leans on it.
            self.scroll = self.clamped_scroll(
                input.rect,
                input.metrics,
                self.scroll - steps as f32 * WHEEL_ROWS,
            );
            return Some(Events::none());
        }
        None
    }
}

impl Multitrack {
    /// The verbs a hand has over what it is holding.
    ///
    /// Quantize onto the track's own `snap` grid -- the grid a drag already
    /// lands on -- split at the window's cursor and join a touching run, delete
    /// (the **selected track**, with everything on it, when no box is held),
    /// and copy, cut and paste a block through the host-wide clipboard. All of them act on **the held set**, across the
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
        // **Delete acts on what is in hand, and a track can be in hand.** The
        // header is what puts one there, so with a track selected Delete is the
        // track's -- it and everything on it -- and with none it is the held
        // boxes', which is what it has always been. The ordinary rule, and the
        // reason the selected track is not merely decoration.
        if verb == Verb::Delete && self.selected.is_empty() && self.track.is_some() {
            return self.remove_track();
        }
        // **Every box, held**: the hand's state, so nothing is reported.
        if verb == Verb::SelectAll {
            self.selected = (0..self.clips.len()).collect();
            return Some(Events::none());
        }
        // with no box held, only a paste, or a verb over the area a sweep
        // left (its rows are the value range), is this widget's
        let area = self.editor.value_range().is_some()
            && matches!(verb, Verb::Delete | Verb::Copy | Verb::Cut);
        if self.selected.is_empty() && !matches!(verb, Verb::Paste | Verb::Mix) && !area {
            return None;
        }
        match verb {
            Verb::Quantize => {
                let held = self.selected.clone();
                let grid = self.quantize_grid();
                Some(if !grid.is_set() {
                    Events::refused("quantize", "this multitrack has no grid to quantize to")
                } else if boxes::quantize(self, &held, &grid) {
                    self.clips_event()
                } else {
                    Events::refused("quantize", "these boxes are already on the grid")
                })
            }
            // **At the window's cursor**: a key gesture has no pointer to read a
            // position from, and the window has one cursor for exactly that.
            Verb::Split => {
                let at = self.grid().snap(input.cursor.unwrap_or(0.0)).max(0.0);
                Some(if self.split_held(at) {
                    self.clips_event()
                } else {
                    Events::refused("split", "the cursor is not inside a held box")
                })
            }
            Verb::Join => Some(self.join_event()),
            // **With no box held, a time range is the area**: the owner
            // deletes what is in it, as its policies say
            Verb::Delete if self.selected.is_empty() && self.editor.value_range().is_some() => {
                Some(Events::message(vec![OscType::String("delete".into())]))
            }
            Verb::Delete => {
                let held = std::mem::take(&mut self.selected);
                boxes::discard(self, &held).then(|| self.clips_event())
            }
            // **A copy is the regions whole, asked of the owner**, which holds
            // them: the boxes held are named, and the owner puts the regions
            // on the clipboard with every property they have (and, for a cut,
            // takes them out). What a box is drawn with is not all it is.
            Verb::Copy | Verb::Cut => {
                let names: Vec<OscType> = self
                    .selected
                    .iter()
                    .filter_map(|&i| self.clips.get(i))
                    .map(|clip| OscType::String(clip.name.clone()))
                    .collect();
                // no box held: the owner copies the area a sweep left
                if names.is_empty() && self.editor.value_range().is_none() {
                    return None;
                }
                if verb == Verb::Cut {
                    self.selected.clear();
                }
                let tag = if verb == Verb::Cut { "cut" } else { "copy" };
                let mut args = vec![OscType::String(tag.into())];
                args.extend(names);
                Some(Events::message(args))
            }
            Verb::Paste | Verb::Mix => {
                use clausters_document::clipboard::Content;
                let Some(doc) = input.clipboard.doc() else {
                    return Some(Events::refused("paste", "the clipboard is empty"));
                };
                let Content::Regions {
                    rows, from, curves, ..
                } = &doc.content
                else {
                    return Some(Events::refused(
                        "paste",
                        &format!(
                            "the clipboard holds {}, not boxes of a multitrack",
                            doc.kind()
                        ),
                    ));
                };
                // **At the cursor**, keeping the block's own shape: its
                // earliest box lands there and the rest keep their distances,
                // which is what makes a pasted block the same block.
                let at = self.grid().snap(input.cursor.unwrap_or(0.0)).max(0.0);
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
    fn landable(&self, dr: f32) -> f32 {
        if self.boxless.is_empty() {
            return dr;
        }
        let takes = |shift: i64| {
            self.block.iter().all(|&(_, _, row)| {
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
        let Some(lane) = self.lanes.get(comping.lane) else {
            return Events::none();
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
    pub(super) fn pull_to_lane(&self, input: &Input, lane: usize, at: f64) -> f64 {
        let reach = self.snap_reach(input);
        let Some(lane) = self.lanes.get(lane) else {
            return 0.0;
        };
        self.lane_clips
            .iter()
            .filter(|c| c.track == lane.name)
            .flat_map(|c| [c.place.offset, c.end()])
            .map(|edge| edge - at)
            .filter(|d| d.abs() <= reach)
            .min_by(|a, b| a.abs().total_cmp(&b.abs()))
            .unwrap_or(0.0)
    }
}
