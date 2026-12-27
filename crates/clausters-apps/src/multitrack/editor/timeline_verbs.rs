//! **The verbs over the multitrack's time and its tracks' takes**: a
//! track's timebase, its record inputs and its automation mode, templates,
//! mix snapshots, sections and the chain, curves turned on, off or
//! removed, trim curves, curve regions and comping.
//!
//! Each is a call of the document's module that carries the rule
//! (`clausters_document::multitrack`'s `beats`, `templates`, `snapshots`,
//! `sections`, `trims`, `curve_regions`, `comping`), and each lands as one
//! entry of the history. A script names what each acts on in one object;
//! from the window's menu a verb acts on what the hand holds: the tracks of
//! the boxes held, the selection's span, the position cursor, and the curves
//! shown on those tracks.

use super::*;
use clausters_document::NodeId;
use clausters_document::multitrack::{
    AutomationMode, Span, Timebase, comping, curve_regions, sections, snapshots, target, templates,
    trims,
};
use clausters_document::timebase::Second;

/// The verbs, by name.
pub const TIMELINE_VERBS: &[&str] = &[
    "track_timebase_time",
    "track_timebase_beats",
    "track_timebase_stretched",
    "record_inputs",
    "automation_off",
    "automation_read",
    "automation_touch",
    "automation_latch",
    "automation_write",
    "automation_trim",
    "save_template",
    "add_from_template",
    "take_snapshot",
    "recall_snapshot",
    "remove_snapshot",
    "add_section",
    "copy_section",
    "delete_section",
    "set_chain",
    "flatten_chain",
    "curve_enable",
    ARM_CURVE,
    "curve_remove",
    "add_trim",
    "coalesce_trims",
    "make_curve_region",
    "copy_curve_regions",
    "link_curve_regions",
    "unlink_curve_regions",
    "dissolve_curve_regions",
    "promote",
    "play_lane",
    "next_alternate",
    "move_seam",
    "explode_lanes",
    "collapse_tracks",
    "crop_to_comp",
    SHOW_LANES_VERB,
];

/// **The verb that shows a track's take lanes as rows**, or hides them:
/// the window's state and no edit, as a fold is. A script names the track
/// (`track`) and may say which (`shown`); with none named, the tracks of
/// the boxes held, else every track that holds a lane it does not play,
/// shown where any is hidden and hidden where all are shown. A track in a
/// group that shares its lanes shown ([`EditLink::Lanes`]) brings the
/// group's.
///
/// [`EditLink::Lanes`]: clausters_document::multitrack::links::EditLink::Lanes
pub const SHOW_LANES_VERB: &str = "show_lanes";

/// **What a verb is handed by a script**, beside its name.
#[derive(Debug, Clone, Default, serde::Deserialize)]
pub(super) struct Args {
    /// A track, by id.
    #[serde(default)]
    pub track: Option<u64>,
    /// Tracks, by id; those of the boxes held when none are named.
    #[serde(default)]
    pub tracks: Option<Vec<u64>>,
    /// Device inputs, counted from zero.
    #[serde(default)]
    pub inputs: Option<Vec<usize>>,
    /// A file's path.
    #[serde(default)]
    pub path: Option<String>,
    /// Whether a template keeps the track's curves.
    #[serde(default)]
    pub curves: Option<bool>,
    /// A name.
    #[serde(default)]
    pub name: Option<String>,
    /// A snapshot, by id.
    #[serde(default)]
    pub snapshot: Option<u64>,
    /// What a recall writes back; every attribute when none are named.
    #[serde(default)]
    pub attributes: Option<Vec<snapshots::Attribute>>,
    /// A section, by id.
    #[serde(default)]
    pub section: Option<u64>,
    /// A section, by its place among the multitrack's: the span of the
    /// ruler a context menu was opened over, as the ruler counts them.
    #[serde(default)]
    pub span: Option<usize>,
    /// The chain, section ids in order.
    #[serde(default)]
    pub chain: Option<Vec<u64>>,
    /// Where a span starts, in seconds.
    #[serde(default)]
    pub start: Option<f64>,
    /// Where it ends.
    #[serde(default)]
    pub end: Option<f64>,
    /// An instant a copy lands at, or a seam moves to.
    #[serde(default)]
    pub to: Option<f64>,
    /// An instant: the seam a move takes.
    #[serde(default)]
    pub at: Option<f64>,
    /// A curve, by id.
    #[serde(default)]
    pub curve: Option<u64>,
    /// Curves, by id.
    #[serde(default)]
    pub targets: Option<Vec<u64>>,
    /// Whether a curve is armed; the other state when none is given.
    #[serde(default)]
    pub on: Option<bool>,
    /// A curve a copy lands on.
    #[serde(default)]
    pub into: Option<u64>,
    /// Curve regions, by id.
    #[serde(default)]
    pub regions: Option<Vec<u64>>,
    /// A take lane, by id.
    #[serde(default)]
    pub lane: Option<u64>,
    /// Whether a track's take lanes are shown; the other state when none
    /// is given.
    #[serde(default)]
    pub shown: Option<bool>,
    /// Whether a curve drives what it targets; the other state when none
    /// is given.
    #[serde(default)]
    pub enabled: Option<bool>,
}

fn ids(list: &[u64]) -> Vec<NodeId> {
    list.iter().copied().map(NodeId).collect()
}

fn payloads(intents: Vec<MultitrackIntent>) -> Vec<Value> {
    intents
        .into_iter()
        .filter_map(|i| serde_json::to_value(i).ok())
        .collect()
}

impl MultitrackEditor {
    /// The tracks a verb names, or those of the boxes held.
    fn verb_tracks(&self, args: &Args) -> Vec<NodeId> {
        match (&args.tracks, args.track) {
            (Some(list), _) => ids(list),
            (None, Some(track)) => vec![NodeId(track)],
            (None, None) => self.held_tracks(),
        }
    }

    /// The span a verb names, or the selection's.
    fn verb_span(&self, args: &Args) -> Option<Span> {
        match (args.start, args.end) {
            (Some(s), Some(e)) => Some(Span::new(Second(s), Second(e))),
            _ => self.range.map(|(s, e)| Span::new(Second(s), Second(e))),
        }
    }

    /// The curves a verb names, else those held by the headers of their rows,
    /// else those shown on the tracks it names or held.
    fn verb_curves(&self, args: &Args) -> Vec<NodeId> {
        if let Some(curve) = args.curve {
            return vec![NodeId(curve)];
        }
        if let Some(curves) = &args.targets {
            return ids(curves);
        }
        if args.track.is_none() && args.tracks.is_none() {
            let multitrack = self.multitrack();
            let there = |id: &NodeId| multitrack.automation(*id).is_some();
            let held: Vec<NodeId> = self.curves_held.iter().copied().filter(there).collect();
            if !held.is_empty() {
                return held;
            }
        }
        let tracks = self.verb_tracks(args);
        self.multitrack()
            .tracks
            .iter()
            .filter(|t| tracks.contains(&t.id))
            .flat_map(|t| t.automation.iter())
            .filter(|c| c.visible)
            .map(|c| c.id)
            .collect()
    }

    /// The curve regions a verb names, or those over the selection on the
    /// curves shown of the tracks held.
    fn verb_curve_regions(&self, args: &Args) -> Vec<NodeId> {
        if let Some(list) = &args.regions {
            return ids(list);
        }
        let Some(span) = self.verb_span(args) else {
            return Vec::new();
        };
        let curves = self.verb_curves(args);
        self.multitrack()
            .tracks
            .iter()
            .flat_map(|t| t.automation.iter())
            .filter(|c| curves.contains(&c.id))
            .flat_map(|c| c.regions.iter())
            .filter(|r| r.start < span.end && span.start < r.end)
            .map(|r| r.id)
            .collect()
    }

    /// **One of the timeline's verbs**, from the window or a script.
    pub(super) fn timeline_verb(
        &mut self,
        tag: &str,
        values: &[Value],
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        if !self.has_document() {
            return (Some("no file is open".into()), Vec::new());
        }
        let args: Option<Args> = verb_args(values);
        // a verb from the window that asks first
        if args.is_none()
            && let Some(form) = asks(tag)
        {
            return self.ask_timeline(form);
        }
        let args = args.unwrap_or_default();
        if tag == SHOW_LANES_VERB {
            return self.show_lanes(args.track.map(NodeId), args.shown);
        }
        if tag == ARM_CURVE {
            return self.arm_curves(&self.verb_curves(&args), args.on, out);
        }
        match self.timeline_edits(tag, &args) {
            // **a verb that changes nothing says so**, as a refusal does: a
            // menu entry that silently does nothing reads as broken
            Ok((intents, label)) if intents.is_empty() => {
                (Some(format!("{label}: nothing changes")), Vec::new())
            }
            Ok((intents, label)) => self.mixed(payloads(intents), label, out),
            Err(why) => (Some(why), Vec::new()),
        }
    }

    /// **The tracks whose take lanes this window shows**, by id: those of
    /// the multitrack that still hold a lane they do not play, in its order.
    /// Kept with the file, in its view.
    #[must_use]
    pub fn lanes_shown(&self) -> Vec<NodeId> {
        self.multitrack()
            .tracks
            .iter()
            .filter(|t| t.take_lanes.len() > 1 && self.file().lanes.contains(&t.id))
            .map(|t| t.id)
            .collect()
    }

    /// **Show `track`'s take lanes as rows, or hide them**
    /// ([`SHOW_LANES_VERB`]): `shown` says which, the other state when it
    /// is `None`. The window's state, so nothing is recorded; the
    /// multitrack is corrected.
    pub(super) fn show_lanes(
        &mut self,
        track: Option<NodeId>,
        shown: Option<bool>,
    ) -> (Option<String>, Vec<Correction>) {
        use clausters_document::multitrack::links::EditLink;
        let multitrack = self.multitrack().clone();
        let comped: Vec<NodeId> = multitrack
            .tracks
            .iter()
            .filter(|t| t.take_lanes.len() > 1)
            .map(|t| t.id)
            .collect();
        let named = match track {
            Some(id) if comped.contains(&id) => vec![id],
            Some(id) if multitrack.track(id).is_some() => {
                return (Some("the track holds one take lane".into()), Vec::new());
            }
            Some(_) => return (Some("no such track".into()), Vec::new()),
            None if comped.is_empty() => {
                return (
                    Some("no track holds more than one take lane".into()),
                    Vec::new(),
                );
            }
            None => {
                let held: Vec<NodeId> = self
                    .held_tracks()
                    .into_iter()
                    .filter(|t| comped.contains(t))
                    .collect();
                if held.is_empty() {
                    comped.clone()
                } else {
                    held
                }
            }
        };
        let on = shown.unwrap_or_else(|| !named.iter().all(|id| self.file().lanes.contains(id)));
        // a group that shares its lanes shown brings its members along
        let mut reached = named.clone();
        for set in multitrack
            .links
            .iter()
            .filter(|s| s.active && s.edit.contains(&EditLink::Lanes))
        {
            if set.members.iter().any(|m| named.contains(m)) {
                reached.extend(set.members.iter().filter(|m| comped.contains(m)));
            }
        }
        for id in reached {
            if on {
                self.file_mut().lanes.insert(id);
            } else {
                self.file_mut().lanes.remove(&id);
            }
        }
        let corrections = self
            .widget
            .map(|id| {
                vec![Correction {
                    widget: i64::from(id),
                    props: Value::Object(self.picture(id)),
                }]
            })
            .unwrap_or_default();
        (None, corrections)
    }

    /// The edits a verb makes, and what the history calls them.
    fn timeline_edits(
        &mut self,
        tag: &str,
        args: &Args,
    ) -> Result<(Vec<MultitrackIntent>, &'static str), String> {
        let multitrack = self.multitrack().clone();
        let fresh = || NodeId(clausters_document::multitrack::ids::fresh(&multitrack));
        let tracks_with =
            |ids: &[NodeId], edit: &dyn Fn(&mut clausters_document::multitrack::Track)| {
                let mut tracks = multitrack.tracks.clone();
                for track in tracks.iter_mut().filter(|t| ids.contains(&t.id)) {
                    edit(track);
                }
                vec![MultitrackIntent::SetTracks { tracks }]
            };
        let named = |ids: &[NodeId], what: &str| -> Result<(), String> {
            if ids.is_empty() {
                return Err(format!("{what}: hold boxes on a track"));
            }
            Ok(())
        };
        Ok(match tag {
            "track_timebase_time" | "track_timebase_beats" | "track_timebase_stretched" => {
                let ids = self.verb_tracks(args);
                named(&ids, "a timebase is a track's")?;
                let base = match tag {
                    "track_timebase_time" => None,
                    "track_timebase_beats" => Some(Timebase::Beats),
                    _ => Some(Timebase::BeatsStretched),
                };
                (
                    tracks_with(&ids, &|t| t.timebase = base),
                    "set the tracks' timebase",
                )
            }
            "record_inputs" => {
                let ids = self.verb_tracks(args);
                named(&ids, "record inputs are a track's")?;
                let inputs = args.inputs.clone().unwrap_or_default();
                (
                    tracks_with(&ids, &|t| t.record_inputs.clone_from(&inputs)),
                    "set the record inputs",
                )
            }
            mode if mode.starts_with("automation_") => {
                let ids = self.verb_tracks(args);
                named(&ids, "an automation mode is a track's")?;
                let mode = match mode {
                    "automation_off" => Some(AutomationMode::Off),
                    "automation_read" => None,
                    "automation_touch" => Some(AutomationMode::Touch),
                    "automation_latch" => Some(AutomationMode::Latch),
                    "automation_write" => Some(AutomationMode::Write),
                    _ => Some(AutomationMode::Trim),
                };
                (
                    tracks_with(&ids, &|t| t.automation_mode = mode),
                    "set the automation mode",
                )
            }
            "save_template" => {
                let track = *self
                    .verb_tracks(args)
                    .first()
                    .ok_or("a template is of a track: hold a box on it")?;
                let path = args
                    .path
                    .clone()
                    .ok_or("a template is saved under a path")?;
                let template =
                    templates::template_of(&multitrack, track, args.curves.unwrap_or(true))
                        .ok_or("no such track")?;
                clausters_core::platform::files::write(&path, template.to_json())
                    .map_err(|e| format!("{path}: {e}"))?;
                (Vec::new(), "save a template")
            }
            "add_from_template" => {
                let path = args.path.clone().ok_or("a template is read from a path")?;
                let bytes = clausters_core::platform::files::read(&path)
                    .map_err(|e| format!("{path}: {e}"))?;
                let template =
                    templates::TrackTemplate::from_json(&String::from_utf8_lossy(&bytes))?;
                let after = self.verb_tracks(args).last().copied();
                let (intents, _) =
                    templates::instantiate(&multitrack, &template, after, args.name.clone());
                (intents, "add a track from a template")
            }
            "take_snapshot" => {
                let id = fresh();
                let name = args
                    .name
                    .clone()
                    .unwrap_or_else(|| format!("Snapshot {}", multitrack.snapshots.len() + 1));
                let mut list = multitrack.snapshots.clone();
                list.push(snapshots::take(&multitrack, id, Some(name)));
                (
                    vec![MultitrackIntent::SetSnapshots { snapshots: list }],
                    "take a snapshot",
                )
            }
            "recall_snapshot" | "remove_snapshot" => {
                let id = args
                    .snapshot
                    .map(NodeId)
                    .or_else(|| multitrack.snapshots.last().map(|s| s.id))
                    .ok_or("there is no snapshot")?;
                let shot = multitrack
                    .snapshots
                    .iter()
                    .find(|s| s.id == id)
                    .ok_or_else(|| format!("no snapshot {}", id.0))?;
                if tag == "remove_snapshot" {
                    let list = multitrack
                        .snapshots
                        .iter()
                        .filter(|s| s.id != id)
                        .cloned()
                        .collect();
                    (
                        vec![MultitrackIntent::SetSnapshots { snapshots: list }],
                        "remove a snapshot",
                    )
                } else {
                    let attributes = args
                        .attributes
                        .clone()
                        .unwrap_or_else(|| self.recall_attributes.clone());
                    (
                        snapshots::recall(&multitrack, shot, &attributes),
                        "recall a snapshot",
                    )
                }
            }
            "add_section" => {
                let span = self
                    .verb_span(args)
                    .filter(|s| !s.is_empty())
                    .ok_or("a section covers a span: select one")?;
                let mut list = multitrack.sections.clone();
                let name = args
                    .name
                    .clone()
                    .unwrap_or_else(|| format!("Section {}", list.len() + 1));
                list.push(sections::Section::new(fresh(), span, Some(name)));
                (
                    vec![MultitrackIntent::SetSections {
                        sections: list,
                        chain: multitrack.chain.clone(),
                    }],
                    "add a section",
                )
            }
            "copy_section" => {
                let id = self.verb_section(args, &multitrack)?;
                let to = args.to.unwrap_or(self.cursor());
                (
                    sections::copy(&multitrack, id, Second(to))?,
                    "copy a section",
                )
            }
            "delete_section" => {
                let id = self.verb_section(args, &multitrack)?;
                (sections::delete(&multitrack, id)?, "delete a section")
            }
            "set_chain" => {
                let chain = ids(args.chain.as_deref().unwrap_or_default());
                (
                    vec![MultitrackIntent::SetSections {
                        sections: multitrack.sections.clone(),
                        chain,
                    }],
                    "set the chain",
                )
            }
            "flatten_chain" => (sections::flatten(&multitrack)?, "flatten the chain"),
            // **a curve turned off drives nothing and stays**, drawn and
            // edited; a curve removed goes with its points
            "curve_enable" => {
                let curves = self.verb_curves(args);
                if curves.is_empty() {
                    return Err("a curve is turned on or off: show one on a track held".into());
                }
                (
                    target::curves_enabled(&multitrack, &curves, args.enabled)?,
                    "turn curves on or off",
                )
            }
            "curve_remove" => {
                let curves = self.verb_curves(args);
                if curves.is_empty() {
                    return Err("a curve is removed: show one on a track held".into());
                }
                (
                    target::curves_removed(&multitrack, &curves)?,
                    "remove curves",
                )
            }
            "add_trim" => {
                let curves = self.verb_curves(args);
                if curves.is_empty() {
                    return Err("a trim is of a curve: show one on a track held".into());
                }
                let mut tracks = multitrack.tracks.clone();
                let mut next = fresh().0;
                for track in &mut tracks {
                    let made: Vec<_> = track
                        .automation
                        .iter()
                        .filter(|c| curves.contains(&c.id) && !c.trim)
                        .filter(|c| {
                            !track
                                .automation
                                .iter()
                                .any(|t| t.trim && t.target == c.target)
                        })
                        .filter(|c| trims::admits(clausters_document::multitrack::target::takes(c)))
                        .map(|c| {
                            let trim = trims::made(NodeId(next), c.target.clone());
                            next += 1;
                            trim
                        })
                        .collect();
                    track.automation.extend(made);
                }
                (vec![MultitrackIntent::SetTracks { tracks }], "add a trim")
            }
            "coalesce_trims" => {
                let curves = self.verb_curves(args);
                let mut working = multitrack.clone();
                let mut all = Vec::new();
                for id in curves {
                    if working.automation(id).is_some_and(|c| c.trim) {
                        let intents = trims::coalesce(&working, id)?;
                        for intent in &intents {
                            let _ = clausters_document::multitrack::edit::apply(
                                &mut working,
                                intent,
                                &clausters_document::intent::Against::unstated(),
                                &clausters_document::intent::Rules::none(),
                            );
                        }
                        all = vec![MultitrackIntent::SetTracks {
                            tracks: working.tracks.clone(),
                        }];
                    }
                }
                if all.is_empty() {
                    return Err("no trim curve is shown on the tracks held".into());
                }
                (all, "coalesce the trims")
            }
            "make_curve_region" => {
                let span = self
                    .verb_span(args)
                    .filter(|s| !s.is_empty())
                    .ok_or("a curve region covers a span: select one")?;
                let curves = self.verb_curves(args);
                if curves.is_empty() {
                    return Err("a curve region is of a curve: show one".into());
                }
                let mut working = multitrack.clone();
                for (next, curve) in (fresh().0..).zip(curves) {
                    let intents = curve_regions::make(&working, curve, span, NodeId(next))?;
                    for intent in &intents {
                        let _ = clausters_document::multitrack::edit::apply(
                            &mut working,
                            intent,
                            &clausters_document::intent::Against::unstated(),
                            &clausters_document::intent::Rules::none(),
                        );
                    }
                }
                (
                    vec![MultitrackIntent::SetTracks {
                        tracks: working.tracks,
                    }],
                    "make a curve region",
                )
            }
            "copy_curve_regions" => {
                let regions = self.verb_curve_regions(args);
                if regions.is_empty() {
                    return Err("no curve region is over the selection".into());
                }
                let to = args.to.unwrap_or(self.cursor());
                // the earliest lands at the cursor, the others as far after it
                let first = multitrack
                    .tracks
                    .iter()
                    .flat_map(|t| t.automation.iter())
                    .flat_map(|c| c.regions.iter())
                    .filter(|r| regions.contains(&r.id))
                    .map(|r| r.start.0)
                    .fold(f64::INFINITY, f64::min);
                let mut working = multitrack.clone();
                for (next, id) in (fresh().0..).zip(regions) {
                    let start = working
                        .tracks
                        .iter()
                        .flat_map(|t| t.automation.iter())
                        .flat_map(|c| c.regions.iter())
                        .find(|r| r.id == id)
                        .map_or(first, |r| r.start.0);
                    let intents = curve_regions::copy(
                        &working,
                        id,
                        Second(to + start - first),
                        args.into.map(NodeId),
                        NodeId(next),
                    )?;
                    for intent in &intents {
                        let _ = clausters_document::multitrack::edit::apply(
                            &mut working,
                            intent,
                            &clausters_document::intent::Against::unstated(),
                            &clausters_document::intent::Rules::none(),
                        );
                    }
                }
                (
                    vec![MultitrackIntent::SetTracks {
                        tracks: working.tracks,
                    }],
                    "copy curve regions",
                )
            }
            "link_curve_regions" => (
                curve_regions::link(&multitrack, &self.verb_curve_regions(args))?,
                "link curve regions",
            ),
            "unlink_curve_regions" => (
                curve_regions::unlink(&multitrack, &self.verb_curve_regions(args))?,
                "unlink curve regions",
            ),
            "dissolve_curve_regions" => (
                curve_regions::dissolve(&multitrack, &self.verb_curve_regions(args))?,
                "dissolve curve regions",
            ),
            "promote" => {
                let lane = args
                    .lane
                    .map(NodeId)
                    .ok_or("a promote names its take lane")?;
                let span = self
                    .verb_span(args)
                    .ok_or("a promote covers a span: select one")?;
                (comping::promote(&multitrack, lane, span)?, "promote a take")
            }
            "play_lane" => {
                // from the menu, the next lane of the track held
                let next = || {
                    let track = multitrack.track(*self.verb_tracks(args).first()?)?;
                    let at = (track.active + 1) % track.take_lanes.len().max(1);
                    track.take_lanes.get(at).map(|l| l.id)
                };
                let lane = args
                    .lane
                    .map(NodeId)
                    .or_else(next)
                    .ok_or("a lane to play is a track's: hold a box on it")?;
                let mut tracks = multitrack.tracks.clone();
                let (track, at) = tracks
                    .iter_mut()
                    .find_map(|t| {
                        let at = t.take_lanes.iter().position(|l| l.id == lane)?;
                        Some((t, at))
                    })
                    .ok_or_else(|| format!("no take lane {}", lane.0))?;
                if track.active == at {
                    return Ok((Vec::new(), "play a take lane"));
                }
                track.active = at;
                (
                    vec![MultitrackIntent::SetTracks { tracks }],
                    "play a take lane",
                )
            }
            "next_alternate" => {
                let region = args
                    .regions
                    .as_ref()
                    .and_then(|r| r.first().copied())
                    .map(NodeId)
                    .or_else(|| self.held.first().copied())
                    .ok_or("an alternate replaces a box: hold one of the comp")?;
                (
                    comping::next_alternate(&multitrack, region)?,
                    "the next alternate",
                )
            }
            "move_seam" => {
                let track = *self
                    .verb_tracks(args)
                    .first()
                    .ok_or("a seam is a track's")?;
                let at = args.at.ok_or("a seam is named by where it is")?;
                let to = args.to.unwrap_or(self.cursor());
                (
                    comping::move_seam(&multitrack, track, Second(at), Second(to))?,
                    "move a seam",
                )
            }
            "explode_lanes" => {
                let track = *self
                    .verb_tracks(args)
                    .first()
                    .ok_or("lanes are a track's: hold a box on it")?;
                (comping::explode(&multitrack, track)?, "explode take lanes")
            }
            "collapse_tracks" => (
                comping::collapse(&multitrack, &self.verb_tracks(args))?,
                "collapse tracks into lanes",
            ),
            "crop_to_comp" => {
                let mut all = Vec::new();
                let mut working = multitrack.clone();
                for track in self.verb_tracks(args) {
                    let intents = comping::crop(&working, track)?;
                    for intent in &intents {
                        let _ = clausters_document::multitrack::edit::apply(
                            &mut working,
                            intent,
                            &clausters_document::intent::Against::unstated(),
                            &clausters_document::intent::Rules::none(),
                        );
                    }
                    all = vec![MultitrackIntent::SetTracks {
                        tracks: working.tracks.clone(),
                    }];
                }
                (all, "crop to the comp")
            }
            _ => return Err(format!("no verb {tag:?}")),
        })
    }

    /// The section a verb names, or the one the position cursor is in.
    fn verb_section(
        &self,
        args: &Args,
        multitrack: &clausters_document::multitrack::Multitrack,
    ) -> Result<NodeId, String> {
        if let Some(id) = args.section {
            return Ok(NodeId(id));
        }
        if let Some(i) = args.span {
            return multitrack
                .sections
                .get(i)
                .map(|s| s.id)
                .ok_or_else(|| format!("no section {i}"));
        }
        let at = self.cursor();
        multitrack
            .sections
            .iter()
            .find(|s| s.span.start.0 <= at && at < s.span.end.0)
            .map(|s| s.id)
            .ok_or_else(|| "no section is under the position cursor".into())
    }

    /// **A verb's form, up**: the record inputs typed, a template's file
    /// chosen.
    fn ask_timeline(&mut self, form: dialogs::Form) -> (Option<String>, Vec<Correction>) {
        if !self.dialogs.numbered(dialogs::forms()) {
            return (Some("this window has no dialogs".into()), Vec::new());
        }
        let tracks = self.held_tracks();
        if matches!(
            form,
            dialogs::Form::RecordInputs | dialogs::Form::SaveTemplate
        ) && tracks.is_empty()
        {
            return (Some("hold a box on the track".into()), Vec::new());
        }
        let mut values = std::collections::BTreeMap::new();
        if form == dialogs::Form::RecordInputs {
            let multitrack = self.multitrack();
            let now = multitrack
                .track(tracks[0])
                .map(|t| {
                    t.record_inputs
                        .iter()
                        .map(|i| (i + 1).to_string())
                        .collect::<Vec<_>>()
                        .join(", ")
                })
                .unwrap_or_default();
            values.insert(dialogs::INPUTS.to_string(), now);
        }
        let shown = self.dialogs.open(form, values);
        (None, crate::forms::corrections(shown))
    }

    /// **A timeline form answered**: its verb, with what it asked.
    pub(super) fn timeline_answered(
        &mut self,
        open: &crate::forms::Open<dialogs::Form>,
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        let hidden = crate::forms::corrections(self.dialogs.hide());
        let (tag, args) = match open.form {
            dialogs::Form::RecordInputs => {
                let Some(inputs) = typed_inputs(open.value(dialogs::INPUTS)) else {
                    return (Some("inputs are numbers, from 1".into()), hidden);
                };
                (
                    "record_inputs",
                    Args {
                        inputs: Some(inputs),
                        ..Args::default()
                    },
                )
            }
            form => {
                let Some(path) = open.path() else {
                    return (Some("choose a file".into()), hidden);
                };
                let tag = if form == dialogs::Form::SaveTemplate {
                    "save_template"
                } else {
                    "add_from_template"
                };
                (
                    tag,
                    Args {
                        path: Some(path),
                        ..Args::default()
                    },
                )
            }
        };
        let Ok(value) = serde_json::to_value(ArgsOut::from(&args)) else {
            return (None, hidden);
        };
        let (reason, mut corrections) = self.timeline_verb(tag, &[value], out);
        corrections.splice(0..0, hidden);
        (reason, corrections)
    }
}

/// The inputs `typed`, which a hand counts from one; none where one of them is
/// no input.
fn typed_inputs(typed: &str) -> Option<Vec<usize>> {
    typed
        .split([',', ' '])
        .filter(|s| !s.is_empty())
        .map(|s| s.parse::<usize>().ok()?.checked_sub(1))
        .collect()
}

#[cfg(test)]
mod tests {
    /// **Inputs are counted from one as they are typed**, and nought is none.
    #[test]
    fn typed_inputs_are_counted_from_one() {
        assert_eq!(super::typed_inputs("1, 3"), Some(vec![0, 2]));
        assert_eq!(super::typed_inputs(""), Some(Vec::new()));
        assert_eq!(super::typed_inputs("0"), None);
        assert_eq!(super::typed_inputs("1 two"), None);
    }
}

/// What a form hands its verb, as a script would.
#[derive(serde::Serialize)]
struct ArgsOut {
    #[serde(skip_serializing_if = "Option::is_none")]
    inputs: Option<Vec<usize>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    path: Option<String>,
}

impl From<&Args> for ArgsOut {
    fn from(args: &Args) -> Self {
        Self {
            inputs: args.inputs.clone(),
            path: args.path.clone(),
        }
    }
}

/// **The form a verb from the window asks first**, if it asks.
pub fn asks(tag: &str) -> Option<dialogs::Form> {
    match tag {
        "record_inputs" => Some(dialogs::Form::RecordInputs),
        "save_template" => Some(dialogs::Form::SaveTemplate),
        "add_from_template" => Some(dialogs::Form::OpenTemplate),
        _ => None,
    }
}
