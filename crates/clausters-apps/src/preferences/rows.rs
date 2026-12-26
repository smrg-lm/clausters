//! **The preferences several applications have**, each written once: the
//! application that declares one says only what it starts as.

use serde_json::Value;

use super::{Row, same};
use crate::follow::Follow;

/// What the space bar does, by the word kept: [`space_bar`]'s key.
pub const SPACE_BAR: &str = "space_bar";

/// The space bar stops a pass and goes back to the position cursor: the
/// `play` verb.
pub const PLAY_STOP: &str = "play_stop";
/// It pauses where the pass stands, and a press after goes on from there:
/// the `pause` verb.
pub const PLAY_PAUSE: &str = "play_pause";

/// **What the space bar does.**
#[must_use]
pub fn space_bar() -> Row {
    Row::choice(
        SPACE_BAR,
        "Space bar",
        &[(PLAY_STOP, "Play or stop"), (PLAY_PAUSE, "Play or pause")],
        PLAY_STOP,
    )
    .helped(
        "Stop goes back to the position cursor; pause stays where it is, \
         and the next press goes on from there.",
    )
}

/// **How the views follow the playing cursor** ([`crate::follow`]).
#[must_use]
pub fn follow() -> Row {
    Row::choice(
        "follow",
        "Follow the playing cursor",
        &crate::follow::VERBS
            .iter()
            .map(|(verb, follow)| (follow.prop(), word(verb)))
            .collect::<Vec<_>>(),
        Follow::Off.prop(),
    )
}

/// Whether the view goes to the position cursor, by the word kept:
/// [`cursor_in_view`]'s key.
pub const CURSOR_IN_VIEW: &str = "cursor_in_view";

/// **Whether the view goes to the position cursor where anything but the
/// pointer on the view puts it**: a button, a key, a time typed, a marker
/// chosen by its name, a script. The host reads it as it puts the cursor, so
/// it holds in every window at once and no window states it.
#[must_use]
pub fn cursor_in_view() -> Row {
    Row::switch(CURSOR_IN_VIEW, "Scroll to the position cursor", true).helped(
        "Where a button, a key, a time typed or a script puts the cursor out \
         of sight, the view goes to it at the zoom it has. A click never \
         moves the view.",
    )
}

/// **Whether a pass stops where the contents end**, `on` until chosen.
#[must_use]
pub fn stop_at_end(on: bool) -> Row {
    Row::switch("stop_at_end", "Stop at the end of the contents", on)
}

/// **What the time ruler counts in** ([`crate::ruler`]), `factory` until
/// chosen; without `beats`, for a window whose axis has none.
#[must_use]
pub fn ruler(factory: crate::ruler::Unit, beats: bool) -> Row {
    let units: Vec<(String, &str)> = crate::ruler::VERBS
        .iter()
        .filter(|(_, unit)| beats || *unit != crate::ruler::Unit::Beats)
        .map(|(verb, unit)| (unit.prop(), word(verb)))
        .collect();
    Row::choice("ruler", "Time ruler", &units, factory.prop())
}

/// **Whether a window shows its overview** ([`crate::overview`]), `on` until
/// chosen.
#[must_use]
pub fn overview(on: bool) -> Row {
    Row::switch(crate::overview::VERB, "Overview", on)
        .helped("The strip over the views with everything on the time axis.")
}

/// **Whether the grid's lines are drawn** down the views that have one.
#[must_use]
pub fn grid_lines() -> Row {
    Row::switch(crate::grid::LINES, "Grid lines", true)
        .helped("A line at each bar and at each step of the grid.")
}

/// The words the verb table gives a window's verb.
fn word(verb: &str) -> &'static str {
    clausters_editing::verbs::find(clausters_editing::verbs::WINDOW, verb).map_or("", |v| v.label)
}

/// **The grid a hand's edits land on.**
#[must_use]
pub fn grid() -> Row {
    Row::choice("grid", "Grid", &crate::grid::steps(), crate::DEFAULT_GRID)
}

/// **Whether they land on it.**
#[must_use]
pub fn snap() -> Row {
    Row::switch("snap", "Snap to the grid", true)
}

/// Whether `request` names a value under any of `keys`, which a preference
/// then leaves alone: what a script asks goes over what a reader chose.
pub(crate) fn asked(request: &Value, key: &str) -> bool {
    request.get(key).is_some_and(|v| !v.is_null())
}

impl Row {
    /// Whether it is `value` until chosen.
    #[must_use]
    pub fn starts_as(&self, value: &Value) -> bool {
        same(&self.factory, value)
    }
}

/// **The follow chosen, as its verb**: the View menu's Follow.
pub(crate) fn follow_applied(value: &Value) -> Option<super::Applied> {
    let mode = Follow::named(value.as_str()?)?;
    let (verb, _) = crate::follow::VERBS.iter().find(|(_, m)| *m == mode)?;
    Some(super::Applied::Choose((*verb).to_string()))
}

/// **The ruler's unit chosen, as its verb**: the View menu's Ruler.
pub(crate) fn ruler_applied(value: &Value) -> Option<super::Applied> {
    let unit = crate::ruler::Unit::named(value.as_str()?)?;
    let (verb, _) = crate::ruler::VERBS.iter().find(|(_, u)| *u == unit)?;
    Some(super::Applied::Choose((*verb).to_string()))
}

/// **A switch chosen, as its verb**, toward `value`.
pub(crate) fn turned(verb: &str, value: &Value) -> Option<super::Applied> {
    Some(super::Applied::Turn(verb.to_string(), value.as_bool()?))
}

/// **What every application with a transport and a ruler applies alike**:
/// the follow, the ruler, the overview and the end switch. The space bar and
/// the view that goes to the position cursor are the host's.
pub(crate) fn transport_applied(key: &str, value: &Value) -> Option<super::Applied> {
    match key {
        "follow" => follow_applied(value),
        "ruler" => ruler_applied(value),
        "stop_at_end" => turned("stop_at_end", value),
        "snap" => turned("snap", value),
        crate::grid::LINES => turned(crate::grid::LINES, value),
        crate::overview::VERB => turned(crate::overview::VERB, value),
        _ => None,
    }
}
