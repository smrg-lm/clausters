//! **The overview over a window's work**: a strip with everything on the
//! time axis of the window's view in small, and a rectangle over the part
//! the view shows, which a hand drags to scroll and stretches to zoom.
//!
//! What it draws and how it is held are the host's (`docs/gui-protocol.md`,
//! "An overview shows everything on a view's time axis"): the strip names
//! its view and holds nothing, so an application states it once and corrects
//! nothing of it. Whether it is shown is the window's own, recorded nowhere,
//! turned by one verb ([`VERB`]) and started as the reader's preferences say
//! ([`crate::preferences::overview`]). A window with no chrome or with no
//! file has none.

use std::collections::BTreeMap;

use serde_json::{Value, json};

/// **The verb that shows the strip or hides it**, the View menu's Overview,
/// and the preference it starts by.
pub const VERB: &str = "overview";

/// What the strip is numbered by, with the window's dialogs and panels.
pub const NAME: &str = "overview";

/// **The window's overview**: the strip's widget id, and the view it is of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Overview {
    pub id: i32,
    /// The widget id of the view it shows whole: a multitrack, a roll, a
    /// take, or the pane that holds the take.
    pub view: i32,
}

impl Overview {
    /// The overview of `view`, where the caller numbered one in `ids`.
    #[must_use]
    pub fn of(ids: &BTreeMap<String, i32>, view: i32) -> Option<Self> {
        ids.get(NAME).map(|&id| Overview { id, view })
    }

    /// **The strip**, which stands over the view and its ruler.
    #[must_use]
    pub fn widget(self) -> Value {
        json!({"type": "field", "id": self.id, "h": HEIGHT,
            "axes": {"x": {"overviews": self.view}}})
    }
}

/// How tall the strip is, in logical pixels: stated, so what stands beside
/// the views keeps its rows in line with a slot as tall.
pub const HEIGHT: &str = "overview_h";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_strip_names_its_view_and_stands_where_it_was_numbered() {
        let ids = BTreeMap::from([(NAME.to_string(), 9)]);
        let strip = Overview::of(&ids, 4).expect("numbered").widget();
        assert_eq!(strip["id"], 9);
        assert_eq!(strip["axes"]["x"]["overviews"], 4);
        assert_eq!(Overview::of(&BTreeMap::new(), 4), None);
    }
}
