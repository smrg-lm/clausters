//! **The crossfade's panel**: the two boxes that cross, each over a row of
//! its own, with the fade of each drawn over its samples, in a band under the
//! tracks (View > Crossfade, and the Region menu).
//!
//! It is the multitrack's own view of those two boxes and no other: a second
//! `multitrack` widget, `fixed`, over a multitrack of two tracks that hold a
//! copy of each ([`MultitrackEditor::crossing_picture`]), so a fade is bent,
//! made longer and drawn there exactly as on the tracks. **What a hand does
//! there is an edit of the multitrack's**, one entry of its history, and the
//! tracks show it: there is no copy to accept. Beside it, the shape of each
//! fade as a list, and a button that plays the crossing.
//!
//! The crossing is the one of the boxes held
//! ([`clausters_document::multitrack::regions::crossing`]); with none held
//! that cross, the last one shown while it is still there. **The panel has two
//! pages**, the crossing and what it says with none, both in the window from
//! the start: a crossing that appears or goes is a correction like any other,
//! whichever edit, undo or hand made it.

use super::*;
use clausters_document::NodeId;
use clausters_document::multitrack::regions::{self, Crossing};
use clausters_document::multitrack::{TakeLane, Track};

/// The crossfade's panel, by the name the window shows and hides it with.
pub const CROSSFADE_PANEL: &str = "crossfade";

/// What its widgets' names start with.
const PREFIX: &str = "crossfade";
/// The view of the two boxes.
const BOXES: &str = "crossfade:boxes";
/// The shape of the fade out of the one that ends.
const OUT: &str = "crossfade:out";
/// The shape of the fade in of the one that begins.
const INTO: &str = "crossfade:into";
/// The two pages, by what is over them: [`NO_CROSSING`] and [`CROSSING`].
const PAGES: &str = "crossfade:pages";
/// The button that plays the crossing.
const PLAY_IT: &str = "crossfade:play";

/// The page that says there is no crossing.
const NO_CROSSING: usize = 0;
/// The page of the crossing.
const CROSSING: usize = 1;

/// How tall what the panel shows is, two rows a fade can be bent in; in a low
/// window it covers half the work and the rows share what there is.
const HEIGHT: f64 = 280.0;

/// The space around the panel's parts and between them.
const MARGIN: &str = "gap_lg";

/// **How much is heard on each side of the crossing**, in seconds.
const AROUND: f64 = 1.0;

/// How much of each side of the crossing is drawn, as a part of it.
const SHOWN: f64 = 0.5;

/// What the panel says with no crossing to show.
const NONE: &str = "Hold one of two boxes where the first ends over the start of the second.";

/// **Every widget of the panel, by name**, for the holder to number with its
/// dialogs.
#[must_use]
pub fn crossfade_names() -> Vec<String> {
    [PAGES, BOXES, OUT, INTO, PLAY_IT]
        .map(str::to_string)
        .to_vec()
}

/// **The crossing the panel's view was last put on**, `None` with the panel
/// hidden or none to show: the view is put on another one, and left where a
/// hand has it on the same.
pub(super) type Framed = std::cell::Cell<Option<(NodeId, NodeId, u64, u64)>>;

/// **What became of the view the last picture was made with**: a picture that
/// is dropped for a whole one asked for after it had the view and nobody saw
/// it, so the next states it again.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(super) enum Put {
    /// The picture left the view where it was.
    #[default]
    Told,
    /// The picture put the view on its crossing.
    Stated,
    /// It did, and was dropped.
    Untold,
}

/// A crossing as [`Framed`] tells it from another.
fn frame_of(c: &Crossing) -> (NodeId, NodeId, u64, u64) {
    (
        c.out,
        c.into,
        c.start.get().to_bits(),
        c.end.get().to_bits(),
    )
}

/// The page that shows `crossing`, or that there is none.
fn page_of(crossing: Option<&Crossing>) -> usize {
    if crossing.is_some() {
        CROSSING
    } else {
        NO_CROSSING
    }
}

/// What the row of the box that begins (`into`) or ends is called.
fn row_name(into: bool) -> &'static str {
    if into { "In" } else { "Out" }
}

impl MultitrackEditor {
    /// **The crossing the panel shows**: that of the boxes held, or the last
    /// one shown while its two boxes still cross.
    pub(super) fn crossing(&self) -> Option<Crossing> {
        let multitrack = self.multitrack();
        regions::crossing(&multitrack, &self.held).or_else(|| {
            let (out, into, ..) = self.crossing_framed.get()?;
            regions::crossing(&multitrack, &[out, into]).filter(|c| (c.out, c.into) == (out, into))
        })
    }

    /// **The boxes held changed**: what the panel is corrected with, where
    /// they make it show another crossing.
    pub(super) fn crossing_held(&self) -> Vec<Correction> {
        let framed = self
            .crossing_framed
            .get()
            .map(|(out, into, ..)| (out, into));
        if self.crossing().map(|c| (c.out, c.into)) == framed {
            return Vec::new();
        }
        self.crossfade_corrections()
    }

    /// **The two boxes alone**, the one that ends over the one that begins,
    /// with their own fades and none of their curves. An edge that states no
    /// fade states none here, so an edit of the other leaves it so.
    fn crossing_alone(&self, crossing: &Crossing) -> Multitrack {
        let multitrack = self.multitrack();
        let mut alone = Multitrack {
            tempo: multitrack.tempo.clone(),
            meter: multitrack.meter.clone(),
            defaults: multitrack.defaults.clone(),
            ..Multitrack::default()
        };
        for id in [crossing.out, crossing.into] {
            let Some((owner, _, region)) = multitrack.locate(id) else {
                continue;
            };
            let mut region = region.clone();
            region.automation.clear();
            // a row is named by its track and a box by its region, so the
            // two may share a number
            let mut track = Track::new(id, id);
            track.name = Some(row_name(id == crossing.into).into());
            track.color = owner.color.clone();
            track.take_lanes = vec![TakeLane {
                regions: vec![region],
                ..TakeLane::new(id)
            }];
            alone.tracks.push(track);
        }
        alone
    }

    /// **The corrections last made of this window were dropped**, its picture
    /// being asked for whole.
    pub(crate) fn untold(&self) {
        if self.crossing_put.get() == Put::Stated {
            self.crossing_put.set(Put::Untold);
        }
    }

    /// **What the view of the two boxes draws**: the projection of the
    /// multitrack, over the two alone, on an axis of its own that starts
    /// around the crossing.
    fn crossing_picture(&self, crossing: Option<&Crossing>, id: i32) -> Map<String, Value> {
        let alone = crossing.map_or_else(Multitrack::default, |c| self.crossing_alone(c));
        let mut props =
            self.over_sources(|_, look, _| projection::props_with_lanes(&alone, look, &[]));
        props.insert("fixed".into(), json!(true));
        props.insert("link".into(), json!(id));
        props.insert("sample_rate".into(), json!(self.rate));
        props.insert("view".into(), json!(self.samples_view));
        if let Some(lists) = self.lists() {
            props.insert("lists".into(), lists);
        }
        props.insert("header_controls".into(), json!(""));
        props.insert("autofit".into(), json!(false));
        props.insert("playhead_at".into(), json!(0.0));
        let now = crossing.map(frame_of);
        let moved = self.crossing_framed.replace(now) != now;
        let put = moved || self.crossing_put.get() == Put::Untold;
        self.crossing_put
            .set(if put { Put::Stated } else { Put::Told });
        if put && let Some(crossing) = crossing {
            let (start, end) = (crossing.start.get(), crossing.end.get());
            let around = (end - start) * SHOWN;
            let from = (start - around).max(0.0);
            props.insert("view_start".into(), json!(from * self.rate));
            props.insert("view_len".into(), json!((end + around - from) * self.rate));
        }
        props
    }

    /// The two lists of shapes, by their widgets' names: which fade each is
    /// of and the place in the list it shows.
    fn crossing_shapes(&self, crossing: Option<&Crossing>) -> [(&'static str, bool, usize); 2] {
        [(OUT, false), (INTO, true)].map(|(name, rise)| {
            let Some(crossing) = crossing else {
                return (name, rise, 0);
            };
            let region = if rise { crossing.into } else { crossing.out };
            let multitrack = self.multitrack();
            let shape = multitrack.locate(region).map_or(0, |(_, lane, r)| {
                let (fade_in, fade_out) = lane.edges(r, &multitrack.defaults);
                if rise { fade_in.shape } else { fade_out.shape }
            });
            (name, rise, regions_panel::shape_index(shape))
        })
    }

    /// **What the panel shows**, or `None` while it is hidden or the holder
    /// numbered none of its widgets.
    pub(super) fn crossfade_contents(&self) -> Option<Vec<Value>> {
        if !self.crossfade_panel || !self.has_document() {
            // shown again, its view is put on the crossing again
            self.crossing_framed.set(None);
            return None;
        }
        let id = |name: &str| self.dialogs.ids.get(name).copied();
        let boxes = id(BOXES)?;
        let crossing = self.crossing();
        let mut row = vec![
            json!({"type": "button", "id": id(PLAY_IT)?, "label": "Play",
            "icon": "play", "tip": "Play the crossfade, from a second before it"}),
        ];
        for (name, rise, index) in self.crossing_shapes(crossing.as_ref()) {
            row.push(json!({"type": "choice", "id": id(name)?, "index": index,
                "label": if rise { "Fade in" } else { "Fade out" },
                "options": regions_panel::shape_names(index)}));
        }
        let mut view = self.crossing_picture(crossing.as_ref(), boxes);
        view.insert("type".into(), json!("multitrack"));
        view.insert("id".into(), json!(boxes));
        view.insert("weight".into(), json!(1));
        Some(vec![
            json!({"type": "layout", "flow": "stack", "id": id(PAGES)?, "weight": 1,
            "h": HEIGHT, "margin": MARGIN, "index": page_of(crossing.as_ref()), "children": [
                {"type": "label", "text": NONE, "muted": 1},
                {"type": "layout", "flow": "col", "margin": 0, "gap": MARGIN, "children": [
                    {"type": "layout", "flow": "row", "margin": 0, "gap": MARGIN,
                        "hug": true, "children": row},
                    view,
                ]},
            ]}),
        ])
    }

    /// **What the panel is corrected with** after an edit: the page it shows,
    /// the two boxes and the shapes of their fades.
    pub(super) fn crossfade_corrections(&self) -> Vec<Correction> {
        let id = |name: &str| self.dialogs.ids.get(name).copied().map(i64::from);
        if !self.crossfade_panel || !self.has_document() {
            return Vec::new();
        }
        let (Some(boxes), Some(pages)) = (id(BOXES), id(PAGES)) else {
            return Vec::new();
        };
        let crossing = self.crossing();
        let shapes = self.crossing_shapes(crossing.as_ref());
        let lists = shapes.into_iter().filter_map(|(name, _, index)| {
            Some(Correction {
                widget: id(name)?,
                props: json!({ "options": regions_panel::shape_names(index), "index": index }),
            })
        });
        let page = Correction {
            widget: pages,
            props: json!({ "index": page_of(crossing.as_ref()) }),
        };
        let view = Correction {
            widget: boxes,
            props: Value::Object(self.crossing_picture(crossing.as_ref(), boxes as i32)),
        };
        std::iter::once(page).chain(lists).chain([view]).collect()
    }

    /// **A widget of the panel spoke**: a fade changed on one of the two
    /// boxes, its shape chosen in a list, or the crossing to be played.
    /// `None` for a widget that is not the panel's.
    pub(super) fn crossfade_event(
        &mut self,
        widget: i64,
        tag: &str,
        values: &[Value],
        out: &mut Outcome,
    ) -> Option<(Option<String>, Vec<Correction>)> {
        let name = self.panel_widget(widget, PREFIX)?;
        let Some(crossing) = self.crossing() else {
            return Some((None, Vec::new()));
        };
        match name.as_str() {
            // the space bar's pass, over the crossing and what is around it:
            // from its start, and stopped by a second press
            PLAY_IT if tag == "click" => {
                let from = (crossing.start.get() - AROUND).max(0.0);
                out.transport = Some(TransportVerb::PlayStop {
                    mark: self.cursor,
                    range: Some((from, crossing.end.get() + AROUND)),
                    looping: self.looping,
                });
                Some((None, Vec::new()))
            }
            // **the fades as a hand left them**, read over the two boxes:
            // the edits name the regions, so they are the multitrack's
            BOXES if tag == "points" => {
                let alone = self.crossing_alone(&crossing);
                let taken =
                    self.over_sources(|_, look, _| projection::intake(&alone, tag, values, look));
                if taken.payloads.is_empty() {
                    return Some((None, Vec::new()));
                }
                Some(self.edited(taken.payloads, taken.label, out))
            }
            OUT | INTO => {
                let Some(index) =
                    crate::turn::spoken_number(tag, values).filter(|_| tag != "focus")
                else {
                    return Some((None, Vec::new()));
                };
                let rise = name == INTO;
                let region = if rise { crossing.into } else { crossing.out };
                let edit = {
                    let multitrack = self.multitrack();
                    let (_, lane, held) = multitrack.locate(region)?;
                    let (fade_in, fade_out) = lane.edges(held, &multitrack.defaults);
                    let edge = if rise { fade_in } else { fade_out };
                    let (shape, curve) = regions_panel::shape_at(index, &edge);
                    let (mut fade_in, mut fade_out) = (held.fade_in.clone(), held.fade_out.clone());
                    let own = if rise { &mut fade_in } else { &mut fade_out };
                    *own = Some(edge.shaped(own, shape, curve));
                    let same = (edge.shape, edge.curve) == (shape, curve);
                    (!same).then_some(MultitrackIntent::FadeRegion {
                        region,
                        fade_in,
                        fade_out,
                    })
                };
                Some(match edit {
                    Some(edit) => self.edited(to_payloads(&[edit]), "shape the fade".into(), out),
                    None => (None, Vec::new()),
                })
            }
            _ => Some((None, Vec::new())),
        }
    }
}
