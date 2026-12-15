//! **A section of a window's status bar** (`status_items`): what an owner
//! puts there, read from the wire. The bar that places and draws it is
//! `crate::host::status`, a layer above; this is the prop it reads.

/// Which group of the row a section stands in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Side {
    /// From the left edge, in the order given: tools and places.
    Left,
    /// Against the right edge, in the order given: readings and the buttons
    /// beside them.
    #[default]
    Right,
}

/// **One section an owner puts on its window's bar** (the `status_items`
/// prop): a dot in a role of the theme, an icon, a short text, or an icon
/// and a text; with a verb, a press performs it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Section {
    /// What names it: the list of sections hides and shows it by this key,
    /// for every window that has one under it.
    pub key: String,
    pub text: String,
    /// A name of the icons the host carries.
    pub icon: Option<String>,
    /// A role of the theme a dot before the text is drawn in (`success`,
    /// `warning`, `destructive`): a state read at a glance.
    pub dot: Option<String>,
    /// The window's verb a press performs, as its menu entry would.
    pub verb: Option<String>,
    /// What it is, said where its text is too short to: the list of
    /// sections names it by this before its text.
    pub tip: Option<String>,
    pub side: Side,
    /// **A reading written many times a second** (the server's figures),
    /// which no owner sets: it is drawn on the bar's live layer, so a new
    /// one draws that layer alone, and it is as wide as its text with each
    /// digit the face's widest, so its place stands while its figures move.
    pub live: bool,
}

impl Section {
    /// What the list of sections calls it: its tip, its text or its key.
    pub fn name(&self) -> &str {
        [self.tip.as_deref(), Some(self.text.as_str())]
            .into_iter()
            .flatten()
            .find(|s| !s.is_empty())
            .unwrap_or(&self.key)
    }
}

/// **The sections a `status_items` value names**: an array of objects, or
/// that array as the JSON string a `/gui_set` carries a structural value in.
/// An entry with no key is left out, since nothing could hide it.
pub fn sections_of(v: &serde_json::Value) -> Vec<Section> {
    let parsed;
    let list = match v {
        serde_json::Value::String(s) => match serde_json::from_str(s) {
            Ok(value) => {
                parsed = value;
                &parsed
            }
            Err(_) => return Vec::new(),
        },
        other => other,
    };
    let Some(items) = list.as_array() else {
        return Vec::new();
    };
    let word = |item: &serde_json::Value, key: &str| {
        item.get(key)
            .and_then(serde_json::Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    };
    items
        .iter()
        .filter_map(|item| {
            Some(Section {
                key: word(item, "key")?,
                text: word(item, "text").unwrap_or_default(),
                icon: word(item, "icon"),
                dot: word(item, "dot"),
                verb: word(item, "verb"),
                tip: word(item, "tip"),
                side: match word(item, "side").as_deref() {
                    Some("left") => Side::Left,
                    _ => Side::Right,
                },
                live: false,
            })
        })
        .collect()
}
