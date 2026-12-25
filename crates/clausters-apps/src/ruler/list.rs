//! **The panel of the ruler's markers**: the list of every marker of the
//! window's time ruler, beside the work, in every application with one.
//!
//! The list is the host's: a `table` that names the ruler and says it shows
//! its markers, which it reads off the strip and changes there, so a marker
//! added, moved, named or removed in the row is told by the ruler as one
//! edited on it and lands by the marker verbs there are
//! ([`clausters_editing::markers`]). An application composes the panel and
//! answers nothing of it. Whether it is shown is the window's.

use std::collections::BTreeMap;

use serde_json::json;

use crate::panels::{Edge, Panel};

/// The panel, by the name the window shows and hides it with.
pub const PANEL: &str = "markers";

/// What the list is numbered by, with the window's dialogs and panels.
pub const NAME: &str = "markers_list";

/// How wide the panel opens: a name of some words beside a time.
pub const WIDTH: f64 = 260.0;

/// **The panel of the markers of `ruler`**, hidden while it is not `shown`,
/// or where the caller numbered no ruler or no list.
#[must_use]
pub fn panel(ids: &BTreeMap<String, i32>, ruler: Option<i32>, shown: bool) -> Panel {
    let list = ids.get(NAME).zip(ruler).filter(|_| shown);
    Panel::beside(PANEL, "Markers", Edge::Right, WIDTH)
        .fixed()
        .showing(list.map(|(id, ruler)| {
            vec![json!({"type": "table", "id": id, "ruler": ruler,
                "shows": "markers", "weight": 1})]
        }))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// **The list names the ruler and holds nothing**, and is composed only
    /// while the panel is shown and there is a ruler to list.
    #[test]
    fn the_list_names_its_ruler() {
        let ids = BTreeMap::from([(NAME.to_string(), 9)]);
        let shown = panel(&ids, Some(4), true);
        let list = serde_json::to_value(&shown.contents).unwrap();
        assert_eq!(
            list,
            json!([{"type": "table", "id": 9, "ruler": 4, "shows": "markers", "weight": 1, "type_ahead": false}])
        );
        for hidden in [
            panel(&ids, Some(4), false),
            panel(&ids, None, true),
            panel(&BTreeMap::new(), Some(4), true),
        ] {
            assert!(hidden.contents.is_empty());
        }
    }
}
