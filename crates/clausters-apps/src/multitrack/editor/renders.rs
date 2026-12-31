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
use crate::kinds::FileFormat;
use crate::multitrack::rendering::Asked;
use clausters_core::dsp::stretch::Tier;
use clausters_document::NodeId;
use clausters_document::multitrack::render::{self, Destination, Originals, Render, Scope, Tap};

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
/// what its files are written in, and the folder chosen while what it would replace there
/// is asked about.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Pending {
    pub render: Render,
    pub container: &'static str,
    pub file: FileFormat,
    pub into: Option<String>,
}

impl MultitrackEditor {
    /// **What a track's menu's Freeze or Unfreeze asks** of the tracks
    /// `named`: a freeze of them (or of what a group of them holds), or an
    /// unfreeze.
    pub(super) fn freeze_asked(&self, named: &[String], freeze: bool) -> Result<Asked, String> {
        let tracks = named
            .iter()
            .map(|name| {
                let id = name.parse::<u64>().map(NodeId);
                id.map_err(|_| format!("no track is called {name:?}"))
            })
            .collect::<Result<_, _>>()?;
        self.freeze_of(tracks, freeze)
    }

    /// A freeze of `tracks`, or an unfreeze, refused where it would do
    /// nothing.
    pub(super) fn freeze_of(&self, tracks: Vec<NodeId>, freeze: bool) -> Result<Asked, String> {
        let multitrack = self.multitrack();
        if freeze {
            render::to_freeze(&multitrack, &tracks)?;
            Ok(Asked::Freeze { tracks, tail: 0.0 })
        } else {
            render::unfreeze(&multitrack, &tracks)?;
            Ok(Asked::Unfreeze { tracks })
        }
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
                // with no track held they are everything, as the form then
                // says, and it is read again when it is answered
                let tracks = self.held_tracks();
                let scope = tracks.is_empty().then_some(Scope::Session);
                let stems = Render::stems(tracks);
                return self.ask_render(Render {
                    scope: scope.unwrap_or(stems.scope),
                    ..stems
                });
            }
            "render_in_place" if held.is_empty() => {
                return (Some("no box is held".into()), Vec::new());
            }
            "render_in_place" => return self.ask_render(Render::in_place(held, Tap::Clip)),
            "glue" if held.is_empty() => return (Some("no box is held".into()), Vec::new()),
            "glue" => Asked::Render {
                render: Render::glue(held),
                path: None,
                container: None,
                file: FileFormat::default(),
            },
            "freeze" | "unfreeze" => {
                let tracks = self.held_tracks();
                if tracks.is_empty() {
                    return (Some("no track is held".into()), Vec::new());
                }
                match self.freeze_of(tracks, tag == "freeze") {
                    Ok(asked) => asked,
                    Err(why) => return (Some(why), Vec::new()),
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
        // the rate it plays at, blank where the window was told none
        let rate = Some(self.rate.round()).filter(|rate| *rate >= 1.0);
        let rate = rate.map_or(String::new(), |rate| rate.to_string());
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
            (dialogs::CONTAINER, crate::kinds::WAV.name.to_string()),
            (dialogs::RATE, rate),
            (
                dialogs::FORMAT,
                crate::audio::dialogs::format_name(crate::kinds::FLOAT).to_string(),
            ),
            (dialogs::DITHER, crate::kinds::DITHER_WORDS[0].to_string()),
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
        // **a render that cannot be leaves its form up**, to be corrected
        if open.form == dialogs::Form::Render
            && let Err(why) = self.render_of(open).and_then(|render| {
                file_of(open)?;
                clausters_document::multitrack::render::plan(&self.multitrack(), &render)
            })
        {
            return (Some(why), crate::forms::corrections(self.dialogs.refused()));
        }
        let hidden = crate::forms::corrections(self.dialogs.hide());
        if matches!(
            open.form,
            dialogs::Form::RenderFile | dialogs::Form::RenderFolder | dialogs::Form::RenderOver
        ) {
            let Some(pending) = self.rendering.take() else {
                return (None, hidden);
            };
            let over = open.form == dialogs::Form::RenderOver;
            let Some(path) = pending
                .into
                .clone()
                .filter(|_| over)
                .or_else(|| open.path())
            else {
                return (
                    Some("a render to files is written somewhere".into()),
                    hidden,
                );
            };
            // a save's dialog asks about the file it names; a folder's knows
            // none of the names, so what is there is asked about here
            if open.form == dialogs::Form::RenderFolder {
                let files = match self.files_of(&pending.render, &path, Some(pending.container)) {
                    Ok(files) => files,
                    Err(why) => return (Some(why), hidden),
                };
                if let Some(says) = replaced(&files) {
                    self.rendering = Some(Pending {
                        into: Some(path),
                        ..pending
                    });
                    let values = [(crate::forms::SAYS.to_string(), says)];
                    let mut corrections = hidden;
                    corrections.extend(crate::forms::corrections(
                        self.dialogs
                            .open(dialogs::Form::RenderOver, values.into_iter().collect()),
                    ));
                    return (None, corrections);
                }
            }
            out.render = Some(Box::new(Asked::Render {
                path: Some(path),
                container: into_folder(&pending.render).then(|| pending.container.into()),
                render: pending.render,
                file: pending.file,
            }));
            return (None, hidden);
        }
        let render = match self.render_of(open) {
            Ok(render) => render,
            Err(why) => return (Some(why), hidden),
        };
        let to_files = matches!(
            render.destination,
            Destination::File | Destination::FilePerTrack | Destination::FilePerRegion
        );
        if !to_files {
            out.render = Some(Box::new(Asked::Render {
                render,
                path: None,
                container: None,
                file: FileFormat::default(),
            }));
            return (None, hidden);
        }
        let file = match file_of(open) {
            Ok(file) => file,
            Err(why) => return (Some(why), hidden),
        };
        let form = match into_folder(&render) {
            false => dialogs::Form::RenderFile,
            true => dialogs::Form::RenderFolder,
        };
        // a save's dialog starts at the kind chosen here, and names the file
        let kind = open.value(dialogs::CONTAINER).to_string();
        self.rendering = Some(Pending {
            render,
            container: crate::kinds::container_of(&kind),
            file,
            into: None,
        });
        let mut corrections = hidden;
        corrections.extend(crate::forms::corrections(
            self.dialogs
                .open(form, [(crate::forms::KIND.to_string(), kind)].into()),
        ));
        (None, corrections)
    }

    /// **The files `render` would write to `path`**, or why it cannot: a
    /// render never writes over a file the multitrack reads, which would be
    /// lost with every box that plays it.
    pub(crate) fn files_of(
        &self,
        render: &Render,
        path: &str,
        container: Option<&str>,
    ) -> Result<Vec<String>, String> {
        let multitrack = self.multitrack();
        let files = crate::multitrack::rendering::files_of(&multitrack, render, path, container)?;
        match files.iter().find(|file| self.plays_file(file)) {
            Some(file) => Err(format!(
                "{} is a sound this multitrack plays: render to another place",
                crate::files::name(file)
            )),
            None => Ok(files),
        }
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
                    return Err("no track is held".into());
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

/// Whether `render` writes its files into a folder, each named after its job.
fn into_folder(render: &Render) -> bool {
    matches!(
        render.destination,
        Destination::FilePerTrack | Destination::FilePerRegion
    )
}

/// **What the form says its files are written in**; nothing where it writes
/// none.
fn file_of(open: &crate::forms::Open<dialogs::Form>) -> Result<FileFormat, String> {
    if !open.asks(dialogs::FORMAT) {
        return Ok(FileFormat::default());
    }
    let rate = open.value(dialogs::RATE);
    Ok(FileFormat {
        format: Some(crate::kinds::format_of(open.value(dialogs::FORMAT))?.into()),
        sample_rate: match rate.trim() {
            "" => None,
            typed => Some(crate::kinds::rate_of(typed)?),
        },
        dither: match open.asks(dialogs::DITHER) {
            true => crate::kinds::dither_of(open.value(dialogs::DITHER)),
            false => Default::default(),
        },
    })
}

/// **What is said before `files` are written**: the ones that are there, by
/// name, or `None` where none is.
fn replaced(files: &[String]) -> Option<String> {
    let there: Vec<_> = files
        .iter()
        .filter(|file| clausters_core::platform::files::exists(file))
        .collect();
    let first = crate::files::name(there.first()?);
    Some(match there.len() {
        1 => format!("\"{first}\" is in that folder, and what it holds now is lost."),
        n => format!(
            "\"{first}\" and {} more of this render's files are in that folder, \
             and what they hold now is lost.",
            n - 1
        ),
    })
}
