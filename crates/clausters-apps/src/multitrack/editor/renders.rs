//! **The renders of the multitrack, in its window**: the form over a
//! render's axes (File > Export's mixdown and stems, the Process menu's
//! render, Edit's render in place), the glue of the boxes held, a track
//! frozen from its header or the Process menu, and a box's processes
//! cleared.
//!
//! None of them edits here: each is a render the holder carries out
//! (`Outcome::render`, [`crate::multitrack::rendering`]), which lands as
//! one entry of the history once its files are written.

use super::*;
use crate::multitrack::rendering::Asked;
use clausters_core::dsp::stretch::Tier;
use clausters_document::NodeId;
use clausters_document::multitrack::render::{Destination, Originals, Render, Scope, Tap};

/// **The renders' verbs**, by name.
pub const RENDER_VERBS: &[&str] = &[
    "render",
    "mixdown",
    "stems",
    "render_in_place",
    "glue",
    "freeze",
    "unfreeze",
    "clear_processes",
];

/// The kinds of scope, in the order of [`dialogs::SCOPES`].
const SCOPE_KINDS: [&str; 4] = ["session", "range", "tracks", "regions"];
/// The taps, in the order of [`dialogs::TAPS`].
const TAPS: [Tap; 6] = [
    Tap::Source,
    Tap::Clip,
    Tap::PreFader,
    Tap::PostStrip,
    Tap::ThroughMaster,
    Tap::Master,
];
/// The destinations, in the order of [`dialogs::DESTINATIONS`].
const DESTINATIONS: [Destination; 6] = [
    Destination::File,
    Destination::FilePerTrack,
    Destination::FilePerRegion,
    Destination::InPlace,
    Destination::NewTrack,
    Destination::NewLane,
];
/// The tiers, in the order of [`dialogs::TIERS`].
const TIERS: [Tier; 2] = [Tier::RealTime, Tier::Offline];
/// What becomes of what it rendered, in the order of
/// [`dialogs::ORIGINALS_KEPT`].
const ORIGINALS: [Originals; 3] = [Originals::Kept, Originals::Muted, Originals::Removed];

/// **A render the form asked, waiting for where it writes**: its axes and
/// its sample format.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Pending {
    pub render: Render,
    pub format: String,
}

impl MultitrackEditor {
    /// **What a track's menu's Freeze or Unfreeze asks** of track `named`:
    /// a freeze of it (or of what a group holds), or an unfreeze.
    pub(super) fn freeze_asked(&self, named: &str, freeze: bool) -> Result<Asked, String> {
        let track = named
            .parse::<u64>()
            .map(NodeId)
            .map_err(|_| format!("no track is called {named:?}"))?;
        let multitrack = self.multitrack();
        let held = multitrack.track(track).ok_or("there is no such track")?;
        if !freeze {
            return Ok(Asked::Unfreeze { track });
        }
        if held.frozen.is_some() {
            return Err("the track is frozen".into());
        }
        Ok(Asked::Freeze { track, tail: 0.0 })
    }

    /// **A render's verb**, from the window's menu or a script's `verb`:
    /// a form opened over the axes, or a render asked of what the hand
    /// holds.
    pub(super) fn render_verb(
        &mut self,
        tag: &str,
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        if !self.has_document() {
            return (Some("no file is open".into()), Vec::new());
        }
        let held: Vec<NodeId> = self.held.clone();
        let asked = match tag {
            "render" => {
                let scope = if held.is_empty() {
                    Scope::Session
                } else {
                    Scope::Regions { regions: held }
                };
                return self.ask_render(Render {
                    scope,
                    ..Render::mixdown()
                });
            }
            "mixdown" => return self.ask_render(Render::mixdown()),
            "stems" => {
                let mut tracks = self.held_tracks();
                if tracks.is_empty() {
                    tracks = self.multitrack().tracks.iter().map(|t| t.id).collect();
                }
                return self.ask_render(Render::stems(tracks));
            }
            "render_in_place" if held.is_empty() => {
                return (Some("no box is held".into()), Vec::new());
            }
            "render_in_place" => return self.ask_render(Render::in_place(held, Tap::Clip)),
            "glue" if held.is_empty() => return (Some("no box is held".into()), Vec::new()),
            "glue" => Asked::Render {
                render: Render::glue(held),
                path: None,
                format: None,
            },
            "freeze" | "unfreeze" => {
                let Some(track) = self.held_tracks().first().copied() else {
                    return (Some("no box is held on a track".into()), Vec::new());
                };
                let frozen = self
                    .multitrack()
                    .track(track)
                    .is_some_and(|t| t.frozen.is_some());
                match (tag, frozen) {
                    ("freeze", false) => Asked::Freeze { track, tail: 0.0 },
                    ("unfreeze", true) => Asked::Unfreeze { track },
                    ("freeze", true) => return (Some("the track is frozen".into()), Vec::new()),
                    _ => return (Some("the track is not frozen".into()), Vec::new()),
                }
            }
            "clear_processes" => {
                let Some(region) = held.first().copied() else {
                    return (Some("no box is held".into()), Vec::new());
                };
                Asked::ClearProcesses { region }
            }
            _ => return (None, Vec::new()),
        };
        out.render = Some(Box::new(asked));
        (None, Vec::new())
    }

    /// **The render's form, up**, holding `render`'s axes.
    fn ask_render(&mut self, render: Render) -> (Option<String>, Vec<Correction>) {
        if !self.dialogs.numbered(dialogs::forms()) {
            return (Some("this window has no dialogs".into()), Vec::new());
        }
        let kind = match render.scope {
            Scope::Session => 0,
            Scope::Range { .. } => 1,
            Scope::Tracks { .. } => 2,
            Scope::Regions { .. } => 3,
        };
        let at = |all: &[&str], i: usize| all[i].to_string();
        let index = |found: Option<usize>| found.unwrap_or(0);
        let values: std::collections::BTreeMap<String, String> = [
            (dialogs::SCOPE, at(dialogs::SCOPES, kind)),
            (
                dialogs::TAP,
                at(
                    dialogs::TAPS,
                    index(TAPS.iter().position(|t| *t == render.tap)),
                ),
            ),
            (
                dialogs::DESTINATION,
                at(
                    dialogs::DESTINATIONS,
                    index(DESTINATIONS.iter().position(|d| *d == render.destination)),
                ),
            ),
            (
                dialogs::ORIGINALS,
                at(
                    dialogs::ORIGINALS_KEPT,
                    index(ORIGINALS.iter().position(|o| *o == render.originals)),
                ),
            ),
            (dialogs::TAIL, render.tail.to_string()),
            (dialogs::TAIL_FROM, self.multitrack().end().0.to_string()),
            (dialogs::FORMAT, dialogs::FORMATS[0].0.to_string()),
            (
                dialogs::TIER,
                at(
                    dialogs::TIERS,
                    index(TIERS.iter().position(|t| *t == render.tier)),
                ),
            ),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v))
        .collect();
        let shown = self.dialogs.open(dialogs::Form::Render, values);
        (None, crate::forms::corrections(shown))
    }

    /// **The render's form answered**: the render it states over what the
    /// window holds now, asked at once, or once a file or a folder is
    /// chosen for one that writes files.
    pub(super) fn render_answered(
        &mut self,
        open: &crate::forms::Open<dialogs::Form>,
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        let hidden = crate::forms::corrections(self.dialogs.hide());
        if matches!(
            open.form,
            dialogs::Form::RenderFile | dialogs::Form::RenderFolder
        ) {
            let Some(pending) = self.rendering.take() else {
                return (None, hidden);
            };
            let Some(path) = open.path() else {
                return (
                    Some("a render to files is written somewhere".into()),
                    hidden,
                );
            };
            out.render = Some(Box::new(Asked::Render {
                render: pending.render,
                path: Some(path),
                format: Some(pending.format),
            }));
            return (None, hidden);
        }
        let render = match self.render_of(open) {
            Ok(render) => render,
            Err(why) => return (Some(why), hidden),
        };
        let word = open.value(dialogs::FORMAT);
        let format = dialogs::FORMATS
            .iter()
            .find(|(w, _)| *w == word)
            .map_or("float", |(_, f)| f)
            .to_string();
        let to_files = matches!(
            render.destination,
            Destination::File | Destination::FilePerTrack | Destination::FilePerRegion
        );
        if !to_files {
            out.render = Some(Box::new(Asked::Render {
                render,
                path: None,
                format: None,
            }));
            return (None, hidden);
        }
        let form = if render.destination == Destination::File {
            dialogs::Form::RenderFile
        } else {
            dialogs::Form::RenderFolder
        };
        self.rendering = Some(Pending { render, format });
        let mut corrections = hidden;
        corrections.extend(crate::forms::corrections(
            self.dialogs.open(form, Default::default()),
        ));
        (None, corrections)
    }

    /// **The render the form states**, over what the window holds now.
    fn render_of(&self, open: &crate::forms::Open<dialogs::Form>) -> Result<Render, String> {
        let pick = |field: &str, all: &[&str]| {
            let word = open.value(field);
            all.iter().position(|w| *w == word).unwrap_or(0)
        };
        let scope = match SCOPE_KINDS[pick(dialogs::SCOPE, dialogs::SCOPES)] {
            "range" => {
                let (from, to) = self.range.ok_or("no time range is selected")?;
                Scope::Range { from, to }
            }
            "tracks" => {
                let tracks = self.held_tracks();
                if tracks.is_empty() {
                    return Err("no box is held on a track".into());
                }
                Scope::Tracks { tracks }
            }
            "regions" => {
                if self.held.is_empty() {
                    return Err("no box is held".into());
                }
                Scope::Regions {
                    regions: self.held.clone(),
                }
            }
            _ => Scope::Session,
        };
        let tail = open.value(dialogs::TAIL).parse::<f64>().unwrap_or(0.0);
        Ok(Render {
            scope,
            tap: TAPS[pick(dialogs::TAP, dialogs::TAPS)],
            destination: DESTINATIONS[pick(dialogs::DESTINATION, dialogs::DESTINATIONS)],
            originals: ORIGINALS[pick(dialogs::ORIGINALS, dialogs::ORIGINALS_KEPT)],
            tail: tail.max(0.0),
            tier: TIERS[pick(dialogs::TIER, dialogs::TIERS)],
        })
    }
}
