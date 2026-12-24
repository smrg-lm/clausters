//! **The built-in elements**: the leaves that have moved behind
//! [`Element`](super::widget::Element).
//!
//! A leaf used to be an arm in each of eight passes. Here it is one type
//! implementing one trait, in its own file, with its constructor named in the
//! table below -- which is the whole of what the schema needs to know about it.
//! The enum keeps the **containers** (`window`, `layout`, `plane`, `field` and
//! the clip), because the layout pass has to know every coordinate system it
//! places into.
//!
//! **Why a table here and not the shared registry.** The order is the
//! invariant: a built-in name resolves *before* anything a program registered
//! ([`element::register`](super::widget::element::register)), so a registration
//! can never shadow a built-in or change what a shipped def means. Keeping the
//! two lookups separate is what states that, rather than relying on whoever
//! inserted first.
//!
//! It is also the seam the crate's features hang on: a family compiled out
//! drops its rows from this table, the lookup falls through to the registry and
//! then to `Unknown` -- laid out, not painted -- which is exactly how a host
//! older than the def already behaves. No new failure mode, and nothing for a
//! script to learn. `notation` (the `score` row) and `patcher` are the two that
//! use it today; both are on by default, since a feature is here so a build can
//! *drop* a family and never so it has to ask for one.

use super::widget::element::Constructor;

/// A switch's value on the wire: an `Int` while it is a whole number, a
/// `Float` once it is not.
///
/// `button` and `toggle` sent `1`/`0` before either could carry another pair,
/// because OSC has no bool and an int is what every reader of a
/// `/gui_event` already parses. A def that names its own two values --
/// a bypass at `0.0`/`0.7`, a mode at `1`/`2` -- must not turn those readers'
/// ints into floats behind them, so the type follows the number rather than
/// the fact that a pair was named.
pub(crate) fn switch_value(v: f32) -> clausters_core::wire::osc::OscType {
    use clausters_core::wire::osc::OscType;
    if v.fract() == 0.0 && v.abs() <= i32::MAX as f32 {
        OscType::Int(v as i32)
    } else {
        OscType::Float(v)
    }
}

pub(crate) mod build;
mod button;
mod canvas;
mod choice;
mod code;
mod control;
pub(crate) mod curve;
pub(crate) mod docs;
mod files;
pub(crate) mod in_place;
pub(crate) mod keys;
mod knob;
mod label;
mod marker_list;
mod meter;
mod multitrack;
#[cfg(test)]
pub(crate) use multitrack::box_walks;
mod nodes;
pub(crate) mod notes;
mod number;
pub(crate) mod overview;
#[cfg(feature = "patcher")]
pub(crate) mod patch;
pub(crate) mod path_bar;
mod post;
pub(crate) mod progress;
#[cfg(feature = "notation")]
mod score;
mod separator;
pub mod signal;
mod slider;
mod table;
mod text;
mod toggle;
mod tree;
pub(crate) mod value_ruler;

/// The constructor for a built-in element name, or `None` when no built-in
/// answers to it -- in which case the caller consults the registry, and then
/// gives up on `Unknown`.
pub(crate) fn builtin(name: &str) -> Option<Constructor> {
    Some(match name {
        "button" => button::build,
        "canvas" => canvas::build,
        // One of several. It was `menu`, which now names the tree of entries a
        // window, a button or a context carries as a prop (`host::menu`).
        "choice" => choice::build,
        "code" => code::build,
        "curve" => curve::build,
        "docs" => docs::build,
        "keys" => keys::build,
        "knob" => knob::build,
        "label" => label::build,
        "meter" => meter::build,
        "multitrack" => multitrack::build,
        "nodes" => nodes::build,
        "notes" => notes::build,
        #[cfg(feature = "notation")]
        "score" => score::build,
        // Every view of a signal is one element: the props say which point of
        // the product it is (`elements::signal`), so one name answers for six.
        "signal" => signal::build,
        "files" => files::build,
        "number" => number::build,
        "path_bar" => path_bar::build,
        "post" => post::build,
        "progress" => progress::build,
        "separator" => separator::build,
        "slider" => slider::build,
        "table" => table::build,
        "text" => text::build,
        "toggle" => toggle::build,
        // Note what is **not** here: the patcher, whose wire type is `plane`
        // -- the same name the scroll workspace answers to, told apart by the
        // props (`boxes`/`cords`). A name that means two constructions is the
        // schema's business, so `build_kind` resolves it and calls
        // [`patch::build`] directly, exactly as it does for a `field`.
        _ => return None,
    })
}
