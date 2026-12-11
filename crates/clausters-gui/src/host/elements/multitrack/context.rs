//! **The context menu**: what the secondary button opens over the stack, and
//! the commands its entries name.
//!
//! What a menu offers here is what has no gesture of its own: which of a
//! clip's or a track's curves are shown, one at a time -- the `A` of a header
//! shows or hides them all at once -- the folder a track is in and whether a
//! folder sums, and how tall the rows are as a whole.
//! A box is moved, trimmed and faded by the hand, and those are not here.
//!
//! An entry's verb carries its subject (`show:<curve>:<0|1>`, `add_track:<at>`),
//! so a pick needs nothing remembered of where the menu was opened.

use super::*;
use crate::host::menu::Entry;

/// Shows or hides one curve: `show:<name>:<1|0>`.
const SHOW: &str = "show";
/// Asks for a curve over a port of an owner's strip, or over a control of
/// one of its effects with the value its curve starts at:
/// `curve:<owner>:<port>[:<value>]`.
const CURVE: &str = "curve";
/// Adds a track: `add_track:<at>`, or bare for one after the held track.
const ADD_TRACK: &str = "add_track";
/// Every row back at the height its multitrack states.
const RESET_HEIGHTS: &str = "reset_heights";
/// Every row at its floor.
const COMPACT: &str = "compact_tracks";
/// Puts a track in a folder, or takes it out with no folder:
/// `set_folder:<track>:<folder>`, reported to the owner as it is.
const SET_FOLDER: &str = "set_folder";
/// Turns a folder's sum on or off: `folder_sum:<folder>`.
const FOLDER_SUM: &str = "folder_sum";
/// File > Import's two verbs, which land on the held track: the element
/// names it to the owner, who asks for the files.
const IMPORTS: [&str; 2] = ["import_audio", "import_midi"];

impl Multitrack {
    /// **The menu at `at`**: over a box, that box's curves; over a track or one
    /// of its automation rows, the track's curves and a track added under it;
    /// and everywhere, the heights of the rows as a whole.
    pub(super) fn context_at(&self, at: (f64, f64), input: &Input) -> Vec<Entry> {
        let mut out = Vec::new();
        if let Some((clip, _)) = self.clip_at(input, at) {
            let owner = &self.clips[clip].name;
            out.extend(self.curve_checks(&self.layers, owner, "No clip automation"));
            out.extend(self.curve_offers(&self.layers, owner));
            out.push(Entry::separator());
        }
        let track = match self.row_kind(input, at.1) {
            Some(stack::Row::TrackRow(i)) => Some(i),
            Some(stack::Row::Curve(n)) => self
                .curves
                .get(n)
                .and_then(|c| self.tracks.iter().position(|t| t.name == c.owner)),
            Some(stack::Row::Lane(n)) => self
                .lanes
                .get(n)
                .and_then(|l| self.tracks.iter().position(|t| t.name == l.track)),
            None => None,
        };
        if let Some(i) = track.filter(|_| out.is_empty()) {
            let owner = &self.tracks[i].name;
            if self.has_strip(owner) {
                out.extend(self.curve_checks(&self.curves, owner, "No track automation"));
                out.extend(self.curve_offers(&self.curves, owner));
                out.push(Entry::separator());
            }
            out.extend(self.folder_entries(i));
        }
        let at = track.map_or(self.tracks.len(), |i| i + 1);
        out.push(Entry::action("Add Track", &format!("{ADD_TRACK}:{at}")));
        out.push(Entry::separator());
        out.push(Entry::action("Reset Track Heights", RESET_HEIGHTS));
        out.push(Entry::action("Compact Tracks", COMPACT));
        out
    }

    /// **What a track's menu offers of folders**: a submenu of the folders
    /// it can be put in (none it holds, nor its own), its folder's name to
    /// take it out of, and a folder's sum; nothing in a multitrack with no
    /// folder.
    fn folder_entries(&self, i: usize) -> Vec<Entry> {
        if !self.tracks.iter().any(|t| self.is_folder(&t.name)) {
            return Vec::new();
        }
        let track = &self.tracks[i].name;
        let mine = self.held_by(track);
        let label = |name: &str| {
            self.tracks.iter().find(|t| t.name == name).map_or_else(
                || name.to_string(),
                |t| {
                    if t.label.is_empty() {
                        t.name.clone()
                    } else {
                        t.label.clone()
                    }
                },
            )
        };
        let holder = self.folders.get(track);
        let into: Vec<Entry> = self
            .tracks
            .iter()
            .filter(|t| self.is_folder(&t.name))
            .filter(|t| t.name != *track && !mine.contains(&t.name) && Some(&t.name) != holder)
            .map(|t| Entry::action(&label(&t.name), &format!("{SET_FOLDER}:{track}:{}", t.name)))
            .collect();
        let mut out = Vec::new();
        if into.is_empty() {
            out.push(Entry::action("Put in Folder", "").disabled());
        } else {
            out.push(Entry::opens("Put in Folder", into));
        }
        if let Some(holder) = holder {
            out.push(Entry::action(
                &format!("Take Out of {}", label(holder)),
                &format!("{SET_FOLDER}:{track}:"),
            ));
        }
        if self.is_folder(track) {
            out.push(Entry::check(
                "Sum the Folder",
                &format!("{FOLDER_SUM}:{track}"),
                self.has_strip(track),
            ));
        }
        out.push(Entry::separator());
        out
    }

    /// A check per curve of `owner` in `curves`, on where it is shown -- or one
    /// line saying there are none.
    fn curve_checks(&self, curves: &[model::Curve], owner: &str, none: &str) -> Vec<Entry> {
        let checks: Vec<Entry> = curves
            .iter()
            .filter(|c| c.owner == owner)
            .map(|c| {
                let shown = !self.is_hidden(&c.name);
                let label = if c.label.is_empty() {
                    &c.name
                } else {
                    &c.label
                };
                Entry::check(
                    label,
                    &format!("{SHOW}:{}:{}", c.name, u8::from(!shown)),
                    shown,
                )
            })
            .collect();
        if checks.is_empty() {
            vec![Entry::action(none, "").disabled()]
        } else {
            checks
        }
    }

    /// **An entry per port of the strip `owner` has no curve over**: every
    /// port of its strip is a curve target, and the menu offers the ones not
    /// taken, in the strip's table's order.
    pub(super) fn curve_offers(&self, curves: &[model::Curve], owner: &str) -> Vec<Entry> {
        let taken: Vec<&str> = curves
            .iter()
            .filter(|c| c.owner == owner)
            .filter_map(|c| self.targets.get(&c.name).map(String::as_str))
            .collect();
        let strip = clausters_core::graphs::mixer::ports::STRIP
            .iter()
            .filter(|port| !taken.contains(&port.name))
            .map(|port| {
                Entry::action(
                    &format!("Add {} Curve", port_label(port.name)),
                    &format!("{CURVE}:{owner}:{}", port.name),
                )
            });
        // and each control of its effects, starting at its value
        let effects = self
            .fx_ports
            .iter()
            .filter(|fx| fx.owner == owner && !taken.contains(&fx.port.as_str()))
            .map(|fx| {
                Entry::action(
                    &format!("Add {} Curve", fx.label),
                    &format!("{CURVE}:{owner}:{}:{}", fx.port, fx.value),
                )
            });
        strip.chain(effects).collect()
    }

    /// **A command an entry named**: `None` for a word that is not this
    /// element's.
    pub(super) fn commanded(&mut self, name: &str) -> Option<Events> {
        let (word, rest) = name.split_once(':').unwrap_or((name, ""));
        match word {
            SHOW => {
                let (curve, on) = rest.rsplit_once(':')?;
                Some(self.show_curve(curve, on == "1"))
            }
            // **A curve asked for**: the owner makes it, as it makes a track,
            // and answers with the picture that holds it.
            // An effect's control carries the value its curve starts at.
            CURVE => {
                let mut parts = rest.splitn(3, ':');
                let (owner, port) = (parts.next()?, parts.next()?);
                let mut message = vec![
                    OscType::String(CURVE.into()),
                    OscType::String(owner.to_string()),
                    OscType::String(port.to_string()),
                ];
                if let Some(value) = parts.next().and_then(|v| v.parse::<f64>().ok()) {
                    message.push(OscType::Double(value));
                }
                Some(Events::message(message))
            }
            ADD_TRACK => {
                let at = rest
                    .parse()
                    .unwrap_or_else(|_| self.track.map_or(self.tracks.len(), |t| t + 1));
                match self.add_track(at) {
                    Claim::Take(take) => Some(take.events),
                    _ => None,
                }
            }
            // **A track put in a folder or taken out, a folder's sum**: the
            // owner's edits, so the pick says which and the owner answers
            SET_FOLDER => {
                let (track, folder) = rest.split_once(':')?;
                Some(Events::message(vec![
                    OscType::String(SET_FOLDER.into()),
                    OscType::String(track.to_string()),
                    OscType::String(folder.to_string()),
                ]))
            }
            FOLDER_SUM => Some(Events::message(vec![
                OscType::String(FOLDER_SUM.into()),
                OscType::String(rest.to_string()),
            ])),
            RESET_HEIGHTS => {
                self.reset_heights();
                Some(Events::none())
            }
            COMPACT => {
                self.compact_heights();
                Some(Events::none())
            }
            // **An import lands on the track the hand holds**: the verb
            // goes on to the owner with the track's name, or none
            word if IMPORTS.contains(&word) => {
                let track = self
                    .track
                    .and_then(|t| self.tracks.get(t))
                    .map_or_else(String::new, |t| t.name.clone());
                Some(Events::message(vec![
                    OscType::String(word.to_string()),
                    OscType::String(track),
                ]))
            }
            _ => None,
        }
    }

    /// **Shows or hides one curve**: the picture moves under the hand, as the
    /// header's toggle moves it, and the owner is told in a `shown` report --
    /// `name flag` -- which it answers by saying which curves are hidden.
    fn show_curve(&mut self, curve: &str, on: bool) -> Events {
        self.hidden.retain(|h| h != curve);
        if !on {
            self.hidden.push(curve.to_string());
        }
        Events::message(vec![
            OscType::String("shown".into()),
            OscType::String(curve.to_string()),
            OscType::Int(i32::from(on)),
        ])
    }

    /// **Every row at the height its multitrack states**: a reader's zoom
    /// taken back, track and automation row alike.
    pub(super) fn reset_heights(&mut self) {
        self.zoom.clear();
        self.curve_zoom.clear();
        for track in &mut self.tracks {
            track.height = self.stated.get(&track.name).copied().unwrap_or(LANE_H);
        }
        for curve in &mut self.curves {
            curve.height = self
                .curve_stated
                .get(&curve.name)
                .copied()
                .unwrap_or(CURVE_H);
        }
        self.scroll = 0.0;
    }

    /// **The tracks as tall as the height they were last drawn in shares
    /// out**, between their floor and their ceiling, the curves and the take
    /// lanes kept as they are: the vertical half of Zoom to Fit, kept as a
    /// reader's zoom. `false` before the stack was drawn, or with no track.
    pub(super) fn fit_heights(&mut self) -> bool {
        let (seen, scale) = self.seen.get();
        let shown: Vec<usize> = (0..self.tracks.len())
            .filter(|&i| !self.folded_away(&self.tracks[i].name))
            .collect();
        if seen <= 0.0 || shown.is_empty() {
            return false;
        }
        let m = Metrics {
            ui_scale: scale,
            ..Metrics::default()
        };
        let tracks: f32 = shown.iter().map(|&i| self.tracks[i].height * scale).sum();
        let other = self.stack(&m).content_height() - tracks;
        let height = ((seen - other) / (shown.len() as f32 * scale)).clamp(MIN_LANE_H, MAX_LANE_H);
        for i in shown {
            self.tracks[i].height = height;
            self.zoom.insert(self.tracks[i].name.clone(), height);
        }
        self.scroll = 0.0;
        true
    }

    /// **Every row at its floor**, so the whole stack is in view at once --
    /// kept as a reader's zoom, which the next payload does not take away.
    pub(super) fn compact_heights(&mut self) {
        for track in &mut self.tracks {
            track.height = MIN_LANE_H;
            self.zoom.insert(track.name.clone(), MIN_LANE_H);
        }
        for curve in &mut self.curves {
            curve.height = MIN_CURVE_H;
            self.curve_zoom.insert(curve.name.clone(), MIN_CURVE_H);
        }
        self.scroll = 0.0;
    }

    /// **The heights a payload states**, read as it lands and before a
    /// reader's zoom is laid over them: what a reset goes back to.
    pub(super) fn state_heights(&mut self) {
        self.stated = self
            .tracks
            .iter()
            .map(|t| (t.name.clone(), t.height))
            .collect();
    }

    /// The same for the automation rows.
    pub(super) fn state_curve_heights(&mut self) {
        self.curve_stated = self
            .curves
            .iter()
            .map(|c| (c.name.clone(), c.height))
            .collect();
    }
}

/// **What a header and a menu call a port of the strip**: the field's names
/// for the fader and the image.
pub(super) fn port_label(port: &str) -> &str {
    match port {
        clausters_core::graphs::mixer::GAIN => "Volume",
        clausters_core::graphs::mixer::PAN => "Pan",
        clausters_core::graphs::mixer::WIDTH => "Width",
        clausters_core::graphs::mixer::MUTE => "Mute",
        other => other,
    }
}
