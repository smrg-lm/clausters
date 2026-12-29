//! **The context menu**: what the secondary button opens over the stack, and
//! the commands its entries name.
//!
//! What a menu offers here is what has no gesture of its own, and **only what
//! belongs to what it was opened over** (`docs/app-behavior.md`, "A context
//! menu is its item's"): over a box, its curves, in a submenu, before what
//! the owner offers to do to it; over a track, its name typed over, a new track, group or folder above or below it, its
//! curves -- the `A` of a header shows or hides them all at once -- the
//! group it is in and whether a group sums; over the
//! stack's empty space under the last track, the panel that holds the
//! tracks, a new track, group or folder and how tall the rows are as a
//! whole; and over the line of a curve, that curve: the shape of the segment
//! there, a fade's among them. A box is moved, trimmed and faded by the hand,
//! and those are not here.
//!
//! An entry's verb carries its subject (`show:<curve>:<0|1>`, `add_track:<at>`),
//! so a pick needs nothing remembered of where the menu was opened.

use super::*;
use crate::host::elements::curve::PointEdit;
use crate::host::menu::{Entry, ON_RANGE, ON_TRACK};
use clausters_apps::multitrack::editor::{BYPASS_EFFECTS, SHOW_EFFECTS};

/// Shows or hides one curve: `show:<name>:<1|0>`.
const SHOW: &str = "show";
/// Asks for a curve over a port of an owner's strip, or over a control of
/// one of its effects with the value its curve starts at:
/// `curve:<owner>:<port>[:<value>]`.
const CURVE: &str = "curve";
/// Adds a track: `add_track:<at>`, or bare for one after the held track.
const ADD_TRACK: &str = "add_track";
/// The owner's verb that makes a track of notes: after the held track when it
/// is bare, as [`ADD_TRACK`].
const ADD_NOTES_TRACK: &str = "add_notes_track";
/// Every row back at the height its multitrack states.
const RESET_HEIGHTS: &str = "reset_heights";
/// Every row at its floor.
const COMPACT: &str = "compact_tracks";
/// Puts a track in a folder, or takes it out with no folder:
/// `set_folder:<track>:<folder>`, reported to the owner as it is.
const SET_FOLDER: &str = "set_folder";
/// Turns a folder's sum on or off: `folder_sum:<folder>`.
const FOLDER_SUM: &str = "folder_sum";
/// The same, for what its row shows: its sum or its minimap.
const FOLDER_VIEW: &str = "folder_view";
/// The same, for its sum measured.
const MEASURE_SUM: &str = "measure_sum";
/// The owner's verbs that make a group (it sums) and a folder (it does
/// not) over the tracks held, or empty: named as the Track menu names them.
const MAKE_GROUP: &str = "make_group";
const MAKE_FOLDER: &str = "make_folder";
/// A track, a group or a folder made beside a track, at its level, by the
/// owner: `beside:<verb>:<track>:<0|1>`, below with 1, reported as
/// `<verb> <track> <0|1>`.
const BESIDE: &str = "beside";
/// Tracks, or what a group of them holds, frozen or unfrozen by the owner's
/// render: `freeze:<track>[,<track>...]` and `unfreeze:` the same, reported
/// as the verb and the tracks.
const FREEZE: &str = "freeze";
const UNFREEZE: &str = "unfreeze";
/// Turns a curve on or off: `curve_enable:<curve>:<1|0>`, reported to the
/// owner as `curve_enable <curve> <1|0>`.
pub(super) const ENABLE: &str = "curve_enable";
/// Removes a curve: `curve_remove:<curve>`, reported as `curve_remove
/// <curve>`.
pub(super) const REMOVE: &str = "curve_remove";
/// The verbs that bring something onto the held track, File > Import's two
/// and an empty box of notes: the element names it to the owner.
const IMPORTS: [&str; 3] = ["import_audio", "import_midi", "add_notes"];
/// A control of a track's header back at its default, as a double click
/// puts it: `port_reset:<track>:<port>`.
const PORT_RESET: &str = "port_reset";
/// Types a track's name over its header, as a double click on it does:
/// `rename:<track>`.
const RENAME: &str = "rename";

/// `entries` with the copy, the cut and the delete said to be over `what`.
fn addressed(mut entries: Vec<Entry>, what: &str) -> Vec<Entry> {
    for entry in &mut entries {
        if let Some(verb) = entry
            .verb
            .as_mut()
            .filter(|v| matches!(v.as_str(), "copy" | "cut" | "delete"))
        {
            verb.push_str(what);
        }
    }
    entries
}

/// **The props of the menus of the items' kinds**, each the owner's list
/// the context menu over that kind ends with: a box's, its fade in's and its
/// fade out's, a track's, a take lane's, an automation row's and the time
/// range's.
pub(super) const ITEM_MENUS: [&str; 7] = [
    "box_menu",
    "fade_in_menu",
    "fade_out_menu",
    "track_menu",
    "lane_menu",
    "curve_menu",
    "area_menu",
];

/// **What the secondary button is over**, which says what its menu offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Item {
    /// A box, by its index among the clips.
    Box(usize),
    /// A track, a group or a folder, by its index, from its header, its
    /// row or a take lane of it, and whether it is a take lane's row.
    Track(usize, bool),
    /// A curve, by its index among the tracks' curves, from its row.
    Curve(usize),
    /// A curve drawn over a box, from its line: by its index among the layers,
    /// and the box's among the clips.
    Layer(usize, usize),
    /// A fade of a box, from its line: the box, and its start or its end.
    Fade(usize, Part),
    /// The time range, over the tracks' bodies inside it.
    Area,
    /// The stack's empty space, under the last track.
    Stack,
}

impl Multitrack {
    /// **The item under `at`**: a box first, then the track whose column,
    /// row, take lane or automation row it is, or the empty stack.
    fn item_at(&self, at: (f64, f64), input: &Input) -> Item {
        // **inside the time range, the range is what is under the hand**,
        // over the boxes in it as over the slack and the curves' rows: what a
        // menu there offers acts on the range. A curve's break-point is a
        // thing of its own there too
        let in_range = input
            .time
            .and_then(|t| t.sel)
            .filter(|(_, len)| *len > 0.0)
            .is_some_and(|(start, len)| (start..=start + len).contains(&self.time_at(input, at.0)));
        let on_body = self.header_at(input, at).is_none()
            && at.0 >= f64::from(input.rect.x + input.indent)
            && matches!(
                self.row_kind(input, at.1),
                Some(stack::Row::TrackRow(_) | stack::Row::Curve(_))
            );
        if in_range && on_body && self.point_at(at, input).is_none() {
            return Item::Area;
        }
        // the line of a curve over a box is that curve's, under another box
        // too, as it is to a press
        if let Some(line) = self.line_at(at, input) {
            return line;
        }
        if let Some((clip, _)) = self.box_at(input, at) {
            return Item::Box(clip);
        }
        // a nesting column is its track's, down every row it holds
        let column = self
            .column_at(input.rect, input.metrics, at)
            .map(|(i, _)| i);
        let row = column.map_or_else(|| self.row_kind(input, at.1), |_| None);
        // **a curve's own row is that curve's**, its header with it
        if let Some(stack::Row::Curve(n)) = row
            && n < self.curves.len()
        {
            return Item::Curve(n);
        }
        let track = match column.map(stack::Row::TrackRow).or(row) {
            Some(stack::Row::TrackRow(i)) => Some(i),
            Some(stack::Row::Lane(n)) => self
                .lanes
                .get(n)
                .and_then(|l| self.tracks.iter().position(|t| t.name == l.track)),
            Some(stack::Row::Curve(_)) | None => None,
        };
        let lane = matches!(row, Some(stack::Row::Lane(_)));
        track.map_or(Item::Stack, |i| Item::Track(i, lane))
    }

    /// **The menu at `at`, with what it is over held**, as a click holds it:
    /// a box, a track or a curve not held is held alone, and what is held
    /// already stays held, so a menu
    /// over one of several boxes acts on all of them. Its own entries
    /// ([`context_of`](Self::context_of)), then the menu of its kind, which
    /// the owner gave (`box_menu`, `track_menu`): the bar's own list, whose
    /// verbs act on what is held. The owner is told what is held before a
    /// pick reaches it ([`Element::take_marks`]).
    pub(super) fn context_held(&mut self, at: (f64, f64), input: &Input) -> Vec<Entry> {
        let item = self.item_at(at, input);
        let menu = |of: &Self, key: &str| of.item_menus.get(key).cloned().unwrap_or_default();
        if let Item::Box(clip) | Item::Layer(_, clip) | Item::Fade(clip, _) = item
            && !self.selected.contains(&clip)
        {
            self.selected = vec![clip];
            self.let_go_tracks();
        }
        let kinds: Vec<Vec<Entry>> = match item {
            Item::Box(clip) => {
                // **over a fade, what is the fade's first**, then its box's
                let fade = match self.fade_under(clip, at, input) {
                    Some(Part::Start) => menu(self, "fade_in_menu"),
                    Some(_) => menu(self, "fade_out_menu"),
                    None => Vec::new(),
                };
                vec![fade, menu(self, "box_menu")]
            }
            Item::Track(i, lane) => {
                let name = self.tracks[i].name.clone();
                if !self.held_tracks.contains(&name) {
                    self.let_go_tracks();
                    self.held_tracks = vec![name];
                    self.selected.clear();
                }
                self.track = Some(i);
                // **a take lane's row first offers what is its own** of the
                // Track menu, then the whole of it
                let row = if lane {
                    menu(self, "lane_menu")
                } else {
                    Vec::new()
                };
                vec![row, addressed(menu(self, "track_menu"), ON_TRACK)]
            }
            // **a curve's menu is the curve's alone**: its track's is on the
            // track's header
            Item::Curve(n) => {
                let name = self.curves[n].name.clone();
                if !self.held_curves.contains(&name) {
                    self.let_go_tracks();
                    self.selected.clear();
                    self.held_curves = vec![name];
                }
                vec![menu(self, "curve_menu")]
            }
            Item::Layer(..) => Vec::new(),
            // **a fade's line is the fade's alone**: its shapes, a press away,
            // for every box held
            Item::Fade(_, part) => {
                let key = if part == Part::Start {
                    "fade_in_menu"
                } else {
                    "fade_out_menu"
                };
                let shapes = menu(self, key).into_iter().flat_map(|e| match e.submenu() {
                    Some(entries) => entries.to_vec(),
                    None => vec![e],
                });
                vec![shapes.collect()]
            }
            // **the range stays as it is**, and so does what is held
            Item::Area => vec![addressed(menu(self, "area_menu"), ON_RANGE)],
            Item::Stack => Vec::new(),
        };
        let mut out = match item {
            Item::Area => Vec::new(),
            _ => self.under_hand(at, input),
        };
        let own = self.context_of(item);
        for list in std::iter::once(own).chain(kinds) {
            if list.is_empty() {
                continue;
            }
            if !out.is_empty() {
                out.push(Entry::separator());
            }
            out.extend(list);
        }
        out
    }

    /// **The fade of box `clip` under `at`**: the one whose span of the box
    /// the pointer is over, at any height, by its side. Where the two meet it
    /// is the nearest end's.
    fn fade_under(&self, clip: usize, at: (f64, f64), input: &Input) -> Option<Part> {
        let clip = &self.clips[clip];
        let (fade_in, fade_out, _) = self.fade_edges(&clip.name)?;
        let into = self.time_at(input, at.0) - clip.place.offset;
        let left = clip.place.dur - into;
        match (into < fade_in.length, left < fade_out.length) {
            (true, true) if into > left => Some(Part::End),
            (true, _) => Some(Part::Start),
            (_, true) => Some(Part::End),
            _ => None,
        }
    }

    /// **The curve drawn over a box whose line is under `at`**: a side of its
    /// fade, whose top is the box's own, or a curve of its automation.
    fn line_at(&self, at: (f64, f64), input: &Input) -> Option<Item> {
        let name = self.curve_at(at, input)?;
        let n = self.layers.iter().position(|layer| layer.name == name)?;
        let clip = self.box_of(&name)?;
        if name.strip_prefix("fade:") != Some(self.clips[clip].name.as_str()) {
            return Some(Item::Layer(n, clip));
        }
        let (rect, space) = self.curve_place(&name, input)?;
        let body = self.bodies.get(&name)?;
        match body.segment_under(at, &Self::on_curve(input, rect, space))? {
            0 => Some(Item::Fade(clip, Part::Start)),
            2 => Some(Item::Fade(clip, Part::End)),
            _ => None,
        }
    }

    /// The curve and the break-point of it under `at`.
    fn point_at(&self, at: (f64, f64), input: &Input) -> Option<(String, usize)> {
        let name = self.curve_at(at, input)?;
        let (rect, space) = self.curve_place(&name, input)?;
        let body = self.bodies.get(&name)?;
        let i = body.point_under(at, &Self::on_curve(input, rect, space))?;
        Some((name, i))
    }

    /// **What is under the hand itself**, before its item's entries: a
    /// curve's break-point, to remove, and the segment there, to shape; a
    /// control of a track's header, back at its default (a curve over it is
    /// among the track's own entries).
    fn under_hand(&self, at: (f64, f64), input: &Input) -> Vec<Entry> {
        let mut out = Vec::new();
        if let Some(name) = self.curve_at(at, input)
            && let Some((rect, space)) = self.curve_place(&name, input)
            && let Some(body) = self.bodies.get(&name)
        {
            out = body.entries_at(&name, at, &Self::on_curve(input, rect, space));
        }
        if let Some((track, crate::host::graphics::track::HeaderPart::Dial(dial))) =
            self.header_at(input, at)
            && let row = &self.tracks[track]
            && let Some(port) = self
                .header(row, input.indent)
                .dials
                .get(dial)
                .map(|dial| dial.port)
        {
            // a port a curve drives is the curve's
            if self.automation_of(row, port).is_none() {
                out.push(Entry::action(
                    &format!("Reset {}", port_label(port)),
                    &format!("{PORT_RESET}:{}:{port}", row.name),
                ));
            }
        }
        out
    }

    /// **The menu at `at`**, of what is under it alone: over a box, that
    /// box's curves; over a track or one of its take lanes, the track's
    /// curves and its group; over a curve's row, whether it drives what it
    /// targets, its row hidden and its removal; under the last track, the
    /// panel's: a new track, group or folder, and the rows' heights.
    #[cfg(test)]
    pub(super) fn context_at(&self, at: (f64, f64), input: &Input) -> Vec<Entry> {
        self.context_of(self.item_at(at, input))
    }

    /// The entries of `item`'s own, which its menu lists first.
    fn context_of(&self, item: Item) -> Vec<Entry> {
        let i = match item {
            Item::Box(clip) => {
                let owner = &self.clips[clip].name;
                let mut out = self.curve_checks(&self.layers, owner, "No clip automation");
                out.extend(self.curve_switches(&self.layers, owner));
                out.extend(self.curve_offers(&self.layers, owner));
                // **what is done to the box is a press away**, and its curves
                // are a list of their own
                let mut own = self.effects_entries(owner);
                own.push(Entry::opens("Curves", out));
                return own;
            }
            Item::Stack => {
                return vec![
                    Entry::action("New Track", &format!("{ADD_TRACK}:{}", self.tracks.len())),
                    Entry::action(
                        "New Track of Notes",
                        &format!("{BESIDE}:{ADD_NOTES_TRACK}::1"),
                    ),
                    Entry::action("New Group", MAKE_GROUP),
                    Entry::action("New Folder", MAKE_FOLDER),
                    Entry::separator(),
                    Entry::action("Reset Track Heights", RESET_HEIGHTS),
                    Entry::action("Compact Tracks", COMPACT),
                ];
            }
            Item::Area | Item::Fade(..) => return Vec::new(),
            Item::Curve(_) | Item::Layer(..) => {
                let curve = match item {
                    Item::Layer(n, _) => &self.layers[n],
                    Item::Curve(n) => &self.curves[n],
                    _ => return Vec::new(),
                };
                let mut own = self.curve_switch(curve, "Curve Active");
                own.push(Entry::action(
                    "Hide Curve",
                    &format!("{SHOW}:{}:0", curve.name),
                ));
                own.push(Entry::action(
                    "Remove Curve",
                    &format!("{REMOVE}:{}", curve.name),
                ));
                return own;
            }
            Item::Track(i, _) => i,
        };
        let owner = &self.tracks[i].name;
        // **a new row above or below it**, at its level
        let mut out: Vec<Entry> = [
            ("New Track", "add_track"),
            ("New Track of Notes", ADD_NOTES_TRACK),
            ("New Group", MAKE_GROUP),
            ("New Folder", MAKE_FOLDER),
        ]
        .into_iter()
        .map(|(label, verb)| {
            Entry::opens(
                label,
                vec![
                    Entry::action("Above", &format!("{BESIDE}:{verb}:{owner}:0")),
                    Entry::action("Below", &format!("{BESIDE}:{verb}:{owner}:1")),
                ],
            )
        })
        .collect();
        out.insert(0, Entry::action("Rename", &format!("{RENAME}:{owner}")));
        out.push(Entry::separator());
        if self.has_strip(owner) {
            let effects = self.effects_entries(owner);
            if !effects.is_empty() {
                out.extend(effects);
                out.push(Entry::separator());
            }
            out.extend(self.curve_checks(&self.curves, owner, "No track automation"));
            out.extend(self.curve_switches(&self.curves, owner));
            out.extend(self.curve_offers(&self.curves, owner));
        }
        let freezes = self.freeze_entries(i);
        if !freezes.is_empty() {
            if out.last().is_some_and(|e| !e.is_separator()) {
                out.push(Entry::separator());
            }
            out.extend(freezes);
        }
        let groups = self.folder_entries(i);
        if !groups.is_empty() && out.last().is_some_and(|e| !e.is_separator()) {
            out.push(Entry::separator());
        }
        out.extend(groups);
        if out.last().is_some_and(Entry::is_separator) {
            out.pop();
        }
        out
    }

    /// **The effects of `owner`**, a track or a box: its chain shown in the
    /// panel, and the whole of it bypassed where it has any. None where the
    /// owner of the multitrack gives no `effects`.
    fn effects_entries(&self, owner: &str) -> Vec<Entry> {
        if self.effects.is_none() {
            return Vec::new();
        }
        let mut out = vec![Entry::action("Effects", &format!("{SHOW_EFFECTS}:{owner}"))];
        let chain = self.chain_of(owner);
        if chain != track::Chain::Empty {
            out.push(Entry::check(
                "Bypass Effects",
                &format!("{BYPASS_EFFECTS}:{owner}"),
                chain == track::Chain::Bypassed,
            ));
        }
        out
    }

    /// **Freeze and Unfreeze**, where the owner says which tracks are
    /// frozen: of every track held where this is one of them, as Delete is,
    /// else of this one. Freeze where one of them, or a track a group of them
    /// holds, plays something and is not frozen, Unfreeze where one is frozen.
    fn freeze_entries(&self, i: usize) -> Vec<Entry> {
        let Some(frozen) = &self.frozen else {
            return Vec::new();
        };
        let track = &self.tracks[i].name;
        let mut named = self.held_track_names();
        if !named.contains(track) {
            named = vec![track.clone()];
        }
        let targets: Vec<String> = named
            .iter()
            .flat_map(|t| {
                if self.is_folder(t) {
                    self.held_by(t)
                } else {
                    vec![t.clone()]
                }
            })
            .filter(|t| !self.is_folder(t))
            .collect();
        let track = named.join(",");
        let plays = |t: &String| self.clips.iter().any(|c| c.track == *t);
        let mut out = Vec::new();
        if targets.iter().any(|t| !frozen.contains(t) && plays(t)) {
            out.push(Entry::action("Freeze", &format!("{FREEZE}:{track}")));
        }
        if targets.iter().any(|t| frozen.contains(t)) {
            out.push(Entry::action("Unfreeze", &format!("{UNFREEZE}:{track}")));
        }
        out
    }

    /// **What a track's menu offers of groups**: a submenu of the groups
    /// and folders it can be put in (none it holds, nor its own), its
    /// group's name to take it out of, and a group turned into a folder or
    /// a folder into a group; nothing in a multitrack with neither.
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
            out.push(Entry::action("Put in Group", "").disabled());
        } else {
            out.push(Entry::opens("Put in Group", into));
        }
        if let Some(holder) = holder {
            out.push(Entry::action(
                &format!("Take Out of {}", label(holder)),
                &format!("{SET_FOLDER}:{track}:"),
            ));
        }
        if self.is_folder(track) {
            // a group is a folder that sums, and has a strip
            let to = if self.has_strip(track) {
                "Convert to Folder"
            } else {
                "Convert to Group"
            };
            out.push(Entry::action(to, &format!("{FOLDER_SUM}:{track}")));
            // which of its two views the row shows, and the sum measured
            if self.summed.is_some() {
                let view = if self.shows_sum(track) {
                    "Show the Minimap"
                } else {
                    "Show the Sum"
                };
                out.push(Entry::action(view, &format!("{FOLDER_VIEW}:{track}")));
                out.push(Entry::action(
                    "Measure the Sum",
                    &format!("{MEASURE_SUM}:{track}"),
                ));
            }
        }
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
                Entry::check(
                    self.row_name(c),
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

    /// **Whether `curve` drives what it targets**, as a check labelled
    /// `label`.
    fn curve_switch(&self, curve: &model::Curve, label: &str) -> Vec<Entry> {
        let on = !self.is_off(&curve.name);
        vec![Entry::check(
            label,
            &format!("{ENABLE}:{}:{}", curve.name, u8::from(!on)),
            on,
        )]
    }

    /// **`owner`'s curves turned on or off, and removed**: two submenus,
    /// one entry per curve, or none where it has no curve.
    fn curve_switches(&self, curves: &[model::Curve], owner: &str) -> Vec<Entry> {
        let own: Vec<&model::Curve> = curves.iter().filter(|c| c.owner == owner).collect();
        if own.is_empty() {
            return Vec::new();
        }
        let active = own
            .iter()
            .flat_map(|c| self.curve_switch(c, self.row_name(c)))
            .collect();
        let removes = own
            .iter()
            .map(|c| Entry::action(self.row_name(c), &format!("{REMOVE}:{}", c.name)))
            .collect();
        vec![
            Entry::opens("Active Curves", active),
            Entry::opens("Remove Curve", removes),
        ]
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
        // and each control of its effects
        let effects = self
            .fx_ports
            .iter()
            .filter(|fx| fx.owner == owner && !taken.contains(&fx.port.as_str()))
            .map(|fx| {
                Entry::action(
                    &format!("Add {} Curve", fx.label),
                    &format!("{CURVE}:{owner}:{}", fx.port),
                )
            });
        strip.chain(effects).collect()
    }

    /// **A command an entry named**: `None` for a word that is not this
    /// element's.
    pub(super) fn commanded(&mut self, name: &str) -> Option<Events> {
        if let Some(asked) = name
            .strip_suffix(ON_RANGE)
            .and_then(Verb::named)
            .and_then(Self::over_range)
        {
            return Some(asked);
        }
        if name.strip_suffix(ON_TRACK) == Some("delete") {
            return self.remove_track();
        }
        // **a word that names nothing it acts on is the window's verb**, over
        // what is held, but for the few that are the view's own to do whole
        let whole = [ADD_TRACK, ADD_NOTES_TRACK, RESET_HEIGHTS, COMPACT];
        if !name.contains(':') && !whole.contains(&name) && !IMPORTS.contains(&name) {
            return None;
        }
        // **a break-point removed or a segment shaped**, on the curve named
        if let Some((curve, edit)) = PointEdit::named(name) {
            let edited = self.bodies.get_mut(curve)?.point_edited(edit);
            return Some(if edited {
                self.points_event()
            } else {
                Events::none()
            });
        }
        let (word, rest) = name.split_once(':').unwrap_or((name, ""));
        match word {
            SHOW => {
                let (curve, on) = rest.rsplit_once(':')?;
                Some(self.show_curve(curve, on == "1"))
            }
            // **A curve asked for**: the owner makes it, as it makes a track,
            // and answers with the picture that holds it.
            CURVE => {
                let (owner, port) = rest.split_once(':')?;
                Some(Events::message(vec![
                    OscType::String(CURVE.into()),
                    OscType::String(owner.to_string()),
                    OscType::String(port.to_string()),
                ]))
            }
            RENAME => {
                let track = self.tracks.iter().position(|t| t.name == rest)?;
                self.start_naming(track);
                Some(Events::none())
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
            BESIDE => {
                let (verb, rest) = rest.split_once(':')?;
                let (track, below) = rest.rsplit_once(':')?;
                Some(Events::message(vec![
                    OscType::String(verb.into()),
                    OscType::String(track.into()),
                    OscType::Int(i32::from(below == "1")),
                ]))
            }
            // **a curve turned on or off, or removed**: the owner's edits,
            // so the pick says which and the owner answers with the picture
            ENABLE => {
                let (curve, on) = rest.rsplit_once(':')?;
                Some(Events::message(vec![
                    OscType::String(ENABLE.into()),
                    OscType::String(curve.to_string()),
                    OscType::Int(i32::from(on == "1")),
                ]))
            }
            REMOVE => Some(Events::message(vec![
                OscType::String(REMOVE.into()),
                OscType::String(rest.to_string()),
            ])),
            FREEZE | UNFREEZE => {
                let named = rest.split(',').map(|t| OscType::String(t.into()));
                let mut said = vec![OscType::String(word.into())];
                said.extend(named);
                Some(Events::message(said))
            }
            FOLDER_SUM | FOLDER_VIEW | MEASURE_SUM | SHOW_EFFECTS | BYPASS_EFFECTS => {
                Some(Events::message(vec![
                    OscType::String(word.into()),
                    OscType::String(rest.to_string()),
                ]))
            }
            RESET_HEIGHTS => {
                self.reset_heights();
                Some(Events::performed())
            }
            // **a control back at its default**, as a double click on it
            PORT_RESET => {
                let (track, port) = rest.rsplit_once(':')?;
                let at = self.tracks.iter().position(|t| t.name == track)?;
                let port = rows::DIAL_PORTS.iter().find(|p| **p == port)?;
                Some(self.write_port(at, port, rows::port_default(port), true))
            }
            ADD_NOTES_TRACK => {
                let held = self.track.and_then(|t| self.tracks.get(t));
                Some(Events::message(vec![
                    OscType::String(ADD_NOTES_TRACK.into()),
                    OscType::String(held.map_or_else(String::new, |t| t.name.clone())),
                    OscType::Int(1),
                ]))
            }
            COMPACT => {
                self.compact_heights();
                Some(Events::performed())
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
        for track in &mut self.tracks {
            track.height = self.stated.get(&track.name).copied().unwrap_or(LANE_H);
        }
        self.state_curves();
        self.scroll = 0.0;
    }

    /// Every automation row at the height its multitrack states.
    fn state_curves(&mut self) {
        self.curve_zoom.clear();
        for curve in &mut self.curves {
            curve.height = self
                .curve_stated
                .get(&curve.name)
                .copied()
                .unwrap_or(CURVE_H);
        }
    }

    /// **The tracks as tall as the height they were last drawn in shares
    /// out**, between their floor and their ceiling, the automation rows back
    /// at the height the multitrack states (a zoom had scaled them with the
    /// tracks) and the take lanes as they are: the vertical half of Zoom to
    /// Fit, kept as a reader's zoom. `false` before the stack was drawn, or with no track.
    pub(super) fn fit_heights(&mut self) -> bool {
        let (seen, scale) = self.seen.get();
        let shown: Vec<usize> = (0..self.tracks.len())
            .filter(|&i| !self.takes_no_row(&self.tracks[i].name))
            .collect();
        if seen <= 0.0 || shown.is_empty() {
            return false;
        }
        self.state_curves();
        let m = Metrics {
            ui_scale: scale,
            ..Metrics::default()
        };
        let Some(height) = self.shared_height(seen, &m) else {
            return false;
        };
        for i in shown {
            self.tracks[i].height = height;
            self.zoom.insert(self.tracks[i].name.clone(), height);
        }
        self.scroll = 0.0;
        true
    }

    /// **Every row at its floor**, as low as its header can be used, so the most
    /// tracks are in view at once: where they are more than that, the rest
    /// are scrolled to -- kept as a reader's zoom, which the next payload does not take away.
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
        model::SOLO => "Solo",
        other => other,
    }
}
