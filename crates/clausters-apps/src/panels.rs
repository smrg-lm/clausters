//! **An application's panels**: what stands beside the work of a window or
//! over it from an edge, each a panel of the window's dock, one mechanism
//! for every application that has any.
//!
//! A panel is layout, never content: the widgets it shows are the
//! application's, named by it and numbered by the caller, as the tools and
//! the dialogs are. Where it stands, its bar (its title, its grip, its menu,
//! its close mark), its fold and its tabs are the host's dock's
//! (`docs/gui-protocol.md`, "A dock inside a window"): an application says
//! which panels its window has, of which kind, on which edge at first and
//! whether each is shown ([`Panel`]), and [`dock`] stands them around the
//! work. A **`beside`** panel takes its place, and the work gives up the
//! room; a **`band`** takes none, shown over the work from its edge.
//!
//! **Whether a panel is shown is the application's**, the window's state
//! and no edit: the three verbs over a panel by its name ([`turn`]) change
//! it, and a close mark reports it ([`reported`]). A hidden panel stays in
//! the dock, empty, so shown again it comes back where it stood.
//!
//! **A panel of several parts** ([`parted`]): the spectrogram's settings
//! (Analysis, Display), the roll's inspector (Selection, Events) and its
//! display settings each head their parts and part them by a line, as a
//! menu's groups are.

use clausters_editing::conversation::Correction;
use serde_json::{Map, Value, json};

/// **The verb that shows a panel**, by its name: `show_panel:<name>` as a
/// window's verb (a script's `show_panel(name)`, which reaches the window
/// as its key or its menu entry would).
pub const SHOW: &str = "show_panel";

/// The verb that hides a panel, by its name: `hide_panel:<name>`.
pub const HIDE: &str = "hide_panel";

/// **The verb that shows a panel or hides it**, by its name:
/// `toggle_panel:<name>`, what a View menu's entry for the panel and its key
/// name ([`entry`]).
pub const TOGGLE: &str = "toggle_panel";

/// **An application's panels, by name**: what the three verbs over every
/// panel ask of an application, and all they ask. The verbs themselves are
/// [`turn`], written once; an application says which panels its window
/// has and shows or hides one.
pub trait Panels {
    /// What a window's turn carries back besides the answer.
    type Out;

    /// **The window's panels**, each name with whether it is shown, in the
    /// order its View menu lists them.
    fn panels(&self) -> Vec<(&'static str, bool)>;

    /// **Panel `name` shown, or hidden**: one of [`Panels::panels`], and
    /// only asked when that changes it. The window's own state: no edit.
    fn show_panel(
        &mut self,
        name: &str,
        shown: bool,
        out: &mut Self::Out,
    ) -> (Option<String>, Vec<Correction>);
}

/// **A panel verb performed**: `show_panel:<name>`, `hide_panel:<name>` or
/// `toggle_panel:<name>`, from a key, a menu entry or a script. `None` when
/// `verb` is no panel verb; refused with the reason when the window has no
/// panel by that name, and nothing changed when it already stands so.
pub fn turn<P: Panels + ?Sized>(
    app: &mut P,
    verb: &str,
    out: &mut P::Out,
) -> Option<(Option<String>, Vec<Correction>)> {
    let asked = asked(verb)?;
    let Some(shown) = shown(app, asked.name) else {
        return Some((Some(no_panel(asked.name)), Vec::new()));
    };
    let (now, changed) = asked.of(shown);
    if !changed {
        return Some((None, Vec::new()));
    }
    Some(app.show_panel(asked.name, now, out))
}

/// Whether panel `name` is shown; `None` when the window has none by that
/// name.
pub fn shown<P: Panels + ?Sized>(app: &P, name: &str) -> Option<bool> {
    app.panels()
        .into_iter()
        .find(|(n, _)| *n == name)
        .map(|(_, shown)| shown)
}

/// **What a panel's entry reads as checked**: the panel shown, for the verb
/// of its View menu entry ([`entry`]); `None` for any other verb.
pub fn checked<P: Panels + ?Sized>(app: &P, verb: &str) -> Option<bool> {
    shown(app, entry_of(verb)?)
}

/// **The window's panels as a client reads them**: each name with whether
/// it is shown.
pub fn read<P: Panels + ?Sized>(app: &P) -> Value {
    Value::Object(
        app.panels()
            .into_iter()
            .map(|(name, shown)| (name.to_string(), Value::Bool(shown)))
            .collect(),
    )
}

/// The read a client asks a window's panels by (`HostedEditor.panels`).
pub const READ: &str = "panels";

/// **What a panel verb asks**: the panel it names, and whether it is to be
/// shown, hidden or switched (`None`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Asked<'a> {
    pub name: &'a str,
    pub shown: Option<bool>,
}

impl Asked<'_> {
    /// **The panel's state after it**, from `shown` before. Answers the
    /// state, and whether it changed.
    #[must_use]
    pub fn of(&self, shown: bool) -> (bool, bool) {
        let now = self.shown.unwrap_or(!shown);
        (now, now != shown)
    }
}

/// **The panel verb `verb` names**, as a window's verb carries it: `None`
/// for any other verb.
#[must_use]
pub fn asked(verb: &str) -> Option<Asked<'_>> {
    let (head, name) = verb.split_once(':')?;
    let shown = match head {
        SHOW => Some(true),
        HIDE => Some(false),
        TOGGLE => None,
        _ => return None,
    };
    (!name.is_empty()).then_some(Asked { name, shown })
}

/// **The verb of panel `name`'s entry**: what its View menu entry and its
/// key perform, and what the window's actions say it checked by.
#[must_use]
pub fn entry(name: &str) -> String {
    format!("{TOGGLE}:{name}")
}

/// **Whether `verb` is a panel's entry**, and which panel's: what reads a
/// window's actions asks of it.
#[must_use]
pub fn entry_of(verb: &str) -> Option<&str> {
    verb.strip_prefix(TOGGLE)?.strip_prefix(':')
}

/// Why a panel verb is refused when the window has no panel of that name.
#[must_use]
pub fn no_panel(name: &str) -> String {
    format!("this window has no panel named {name}")
}

/// **Whether a button's report is its command.** A button says two things
/// for each press: its value, a control signal that rises and falls with
/// the hand, and what the hand did -- `"press"`, `"release"`, and `"click"`
/// when the release landed on it (`docs/gui-protocol.md`). Only the click
/// asks for anything: a panel that acted on every report would act five
/// times for one press.
#[must_use]
pub fn clicked(tag: &str) -> bool {
    tag == "click"
}

/// **`node` as wide as it is**, in a column that stretches what it holds
/// across: a grid of equal cells stretched to a panel's width spreads its
/// columns apart and leaves its headings far from their rows.
pub fn unstretched(node: Value) -> Value {
    json!({"type": "layout", "flow": "row", "pack": true, "margin": 0, "hug": true,
        "children": [node]})
}

/// The room around a panel's contents, which is also where its scroll bar
/// runs: wide enough that the bar covers nothing it shows.
pub const MARGIN: &str = "panel_inset";

/// **The two kinds of panel**, the dock's own (`panel`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// It takes its place beside the work, which gives up the room.
    Beside,
    /// It takes no room: shown over the work from its edge.
    Band,
}

/// **The edge of the work a panel stands on at first**: a hand moves it
/// from there, among the places of its kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    Left,
    Right,
    Bottom,
}

impl Edge {
    fn word(self) -> &'static str {
        match self {
            Edge::Left => "left",
            Edge::Right => "right",
            Edge::Bottom => "bottom",
        }
    }
}

/// How wide a panel beside the work opens.
pub const WIDTH: &str = "panel_w";

/// How wide one that holds a wide list opens.
pub const WIDE: &str = "panel_wide_w";

/// **A panel of a window's dock**, as its application declares it.
#[derive(Clone, Debug, PartialEq)]
pub struct Panel {
    /// What stays of it: the verbs, the layout kept and the dock know it by
    /// this, and the caller numbers it as `panel:<name>` ([`names`]).
    pub name: &'static str,
    /// What its bar says.
    pub title: String,
    pub kind: Kind,
    pub edge: Edge,
    /// How long it is across its edge the first time, a size role: a `beside`
    /// panel's width; a band is as tall as what it shows, unless it says
    /// ([`Self::tall`]).
    pub length: Option<&'static str>,
    /// Whether it may fold to its bar.
    pub folds: bool,
    /// Whether it starts folded, the first time its window is laid out.
    pub folded: bool,
    /// Whether what it shows scrolls in it, rather than filling it.
    pub scrolls: bool,
    pub shown: bool,
    /// What it shows, while it is shown: a hidden panel is empty.
    pub contents: Vec<Value>,
}

impl Panel {
    /// A `beside` panel `name`, under `title`, on `edge`, `length` wide.
    #[must_use]
    pub fn beside(name: &'static str, title: &str, edge: Edge, length: &'static str) -> Self {
        Panel {
            name,
            title: title.to_string(),
            kind: Kind::Beside,
            edge,
            length: Some(length),
            folds: true,
            folded: false,
            scrolls: true,
            shown: false,
            contents: Vec::new(),
        }
    }

    /// A `band` panel `name`, under `title`, along the work's foot.
    #[must_use]
    pub fn band(name: &'static str, title: &str) -> Self {
        Panel {
            name,
            title: title.to_string(),
            kind: Kind::Band,
            edge: Edge::Bottom,
            length: None,
            folds: true,
            folded: false,
            scrolls: true,
            shown: false,
            contents: Vec::new(),
        }
    }

    /// **A band that opens `height` tall**, a size role, where what it shows
    /// fills whatever it is given.
    #[must_use]
    pub fn tall(mut self, height: &'static str) -> Self {
        self.length = Some(height);
        self
    }

    /// **The panel filling itself with what it shows**, which scrolls on
    /// its own where it has to: a list and the inspector under it.
    #[must_use]
    pub fn fixed(mut self) -> Self {
        self.scrolls = false;
        self
    }

    /// **The panel showing `contents`**, or hidden when there is none.
    #[must_use]
    pub fn showing(mut self, contents: Option<Vec<Value>>) -> Self {
        self.contents = contents.unwrap_or_default();
        self.contents.iter_mut().for_each(beside_the_work);
        if self.kind == Kind::Beside {
            self.contents.iter_mut().for_each(captions_beside);
        }
        self.shown = !self.contents.is_empty();
        self
    }

    /// **The panel's node**, a child of [`dock`]: a plane that flows what
    /// it shows (down a `beside` panel, across a band) and scrolls along
    /// that way, as wide and as scrolled as a hand left it.
    fn node(&self, ids: &Ids) -> Value {
        let (flow, axis) = match self.kind {
            Kind::Beside => ("col", "y"),
            Kind::Band => ("row", "x"),
        };
        let mut node = Map::new();
        if self.scrolls {
            node.insert("type".into(), json!("plane"));
            node.insert("flow".into(), json!(flow));
            node.insert("axis".into(), json!(axis));
            node.insert("zoom".into(), json!(false));
            node.insert("bars".into(), json!(true));
            node.insert("margin".into(), json!(MARGIN));
            node.insert("gap".into(), json!(MARGIN));
            node.insert("pack".into(), json!(true));
        } else {
            node.insert("type".into(), json!("layout"));
            node.insert("flow".into(), json!(flow));
            node.insert("margin".into(), json!(0));
        }
        node.insert("title".into(), json!(self.title));
        node.insert(
            "panel".into(),
            json!(match self.kind {
                Kind::Beside => "beside",
                Kind::Band => "band",
            }),
        );
        node.insert("side".into(), json!(self.edge.word()));
        if let Some(length) = self.length {
            let across = if self.edge == Edge::Bottom { "h" } else { "w" };
            node.insert(across.into(), json!(length));
        }
        node.insert("dock_fold".into(), json!(self.folds));
        if self.folded {
            node.insert("dock_folded".into(), json!(true));
        }
        node.insert("shown".into(), json!(self.shown));
        if let Some(id) = id(ids, self.name) {
            node.insert("id".into(), json!(id));
        }
        node.insert("children".into(), Value::Array(self.contents.clone()));
        crate::chrome::remember(&mut node, self.name, crate::chrome::Kept::Application);
        Value::Object(node)
    }
}

/// **What `node`, shown beside the work, leaves the window**: its lists take
/// no names typed over them, so a letter, `Home` and `End` are the window's
/// after a press on one, which says nowhere that it has the keys.
fn beside_the_work(node: &mut Value) {
    if node["type"] == "table"
        && let Some(props) = node.as_object_mut()
    {
        props.entry("type_ahead").or_insert(json!(false));
    }
    if let Some(children) = node.get_mut("children").and_then(Value::as_array_mut) {
        children.iter_mut().for_each(beside_the_work);
    }
}

/// **The fields of `node`, in a panel beside the work, with their captions
/// beside them**, in one column: a line a field, where a caption over each
/// took two.
fn captions_beside(node: &mut Value) {
    if matches!(node["type"].as_str(), Some("number" | "choice" | "text"))
        && node["multiline"].as_i64().unwrap_or(0) == 0
        && let Some(props) = node.as_object_mut()
        && props.contains_key("label")
    {
        props.entry("label_w").or_insert(json!("caption_w"));
    }
    if let Some(children) = node.get_mut("children").and_then(Value::as_array_mut) {
        children.iter_mut().for_each(captions_beside);
    }
}

/// The ids a window's widgets are numbered with, by name.
pub type Ids = crate::forms::Ids;

/// The name the caller numbers panel `name`'s node with.
fn numbered(name: &str) -> String {
    format!("panel:{name}")
}

/// **The names of panels `panels`' nodes**, for a caller to number: a
/// numbered panel reports its close mark ([`reported`]).
#[must_use]
pub fn names(panels: &[&str]) -> Vec<String> {
    panels.iter().map(|name| numbered(name)).collect()
}

/// The widget panel `name` is, where the caller numbered it.
#[must_use]
pub fn id(ids: &Ids, name: &str) -> Option<i32> {
    ids.get(&numbered(name)).copied()
}

/// **The panel a widget is**, by the ids the window numbered.
#[must_use]
pub fn named(ids: &Ids, widget: i64) -> Option<&str> {
    ids.iter()
        .find(|(_, id)| i64::from(**id) == widget)
        .and_then(|(name, _)| name.strip_prefix("panel:"))
}

/// **A report of panel `name`** (the one a widget is, [`named`]): its close
/// mark hid it (`"shown" 0`), which the application records as a [`HIDE`]
/// would. Any other report of it asks nothing.
pub fn reported<P: Panels + ?Sized>(
    app: &mut P,
    name: &str,
    tag: &str,
    values: &[Value],
    out: &mut P::Out,
) -> (Option<String>, Vec<Correction>) {
    if tag != "shown" {
        return (None, Vec::new());
    }
    let on = values
        .first()
        .and_then(Value::as_f64)
        .is_some_and(|v| v != 0.0);
    match shown(app, name) {
        Some(was) if was != on => app.show_panel(name, on, out),
        _ => (None, Vec::new()),
    }
}

/// **`work` with `panels` around it**: the window's dock, its work first.
/// `fold_last` lets the last open panel of a column fold too, the room under
/// the bars left empty.
#[must_use]
pub fn dock(work: Value, panels: &[Panel], ids: &Ids, fold_last: bool) -> Value {
    let mut children = vec![work];
    children.extend(panels.iter().map(|p| p.node(ids)));
    let mut dock = json!({"type": "dock", "weight": 1, "children": children});
    if fold_last {
        dock["dock_fold_last"] = json!(1);
    }
    dock
}

/// **The window `tree` with `panels` around its work**, the dock taking
/// the work's place: the children numbered `work`, standing one after
/// another wherever they are in the tree and gathered into one column when
/// they are several; with none numbered, the child the window gives its
/// weight to. Nothing changes where the window has no such child.
pub fn dock_work(tree: &mut Value, work: &[i32], panels: &[Panel], ids: &Ids, fold_last: bool) {
    let dock = |work: Value| dock(work, panels, ids, fold_last);
    if work.is_empty() {
        let Some(children) = tree.get_mut("children").and_then(Value::as_array_mut) else {
            return;
        };
        let at = children
            .iter()
            .position(|c| c["weight"].as_f64().is_some_and(|w| w > 0.0));
        if let Some(slot) = at.and_then(|at| children.get_mut(at)) {
            let taken = slot.take();
            *slot = dock(taken);
        }
        return;
    }
    gather(tree, work, &dock);
}

/// **The run of children numbered `work`**, found under `node`, replaced by
/// `dock` over them: the one child itself, or several in a column, parted
/// as the window's own parts are. Answers whether it was found.
fn gather(node: &mut Value, work: &[i32], dock: &dyn Fn(Value) -> Value) -> bool {
    let Some(children) = node.get_mut("children").and_then(Value::as_array_mut) else {
        return false;
    };
    let run = |at: usize| {
        children.len() >= at + work.len()
            && children[at..at + work.len()]
                .iter()
                .zip(work)
                .all(|(c, id)| c["id"] == json!(id))
    };
    if let Some(at) = (0..children.len()).find(|&at| run(at)) {
        let mut taken: Vec<Value> = children.drain(at..at + work.len()).collect();
        let gathered = if taken.len() == 1 {
            taken.remove(0)
        } else {
            json!({"type": "layout", "flow": "col", "margin": 0,
                "gap": crate::chrome::SPACING, "weight": 1, "children": taken})
        };
        children.insert(at, dock(gathered));
        return true;
    }
    children.iter_mut().any(|child| gather(child, work, dock))
}

/// **What heads a part of a panel**, and a column of a table of switches:
/// quiet, flush with the fields under it.
#[must_use]
pub fn part_heading(text: &str) -> Value {
    json!({"type": "label", "text": text, "muted": 1, "variant": "caption"})
}

/// **The contents of a panel of several `parts`**: each part headed by its
/// title and parted from the one above by a line, as a menu's groups are. A
/// part titled `""` has no heading, which makes a first one the panel's
/// head: what stands above every part. A part with no widget is left out,
/// and a panel of one part has no heading; `None` when no part has any, so
/// a window composed without them has an empty panel.
#[must_use]
pub fn parted(parts: Vec<(&str, Vec<Value>)>) -> Option<Vec<Value>> {
    let parts: Vec<(&str, Vec<Value>)> = parts
        .into_iter()
        .filter(|(_, widgets)| !widgets.is_empty())
        .collect();
    let headed = parts.len() > 1;
    let mut children = Vec::new();
    for (i, (heading, widgets)) in parts.into_iter().enumerate() {
        if i > 0 {
            children.push(json!({"type": "separator"}));
        }
        if headed && !heading.is_empty() {
            children.push(part_heading(heading));
        }
        children.extend(widgets);
    }
    (!children.is_empty()).then_some(children)
}

/// **The parts of a [`parted`] panel's contents**, each heading with its
/// widgets: what a test reads it back as.
#[cfg(test)]
pub(crate) fn parts_of(contents: &[Value]) -> Vec<(String, Vec<Value>)> {
    let mut parts: Vec<(String, Vec<Value>)> = Vec::new();
    for child in contents.iter().cloned() {
        match child["type"].as_str() {
            Some("separator") => {}
            Some("label") if child["muted"] == 1 => {
                parts.push((child["text"].as_str().unwrap_or("").into(), Vec::new()));
            }
            _ => match parts.last_mut() {
                Some((_, widgets)) => widgets.push(child),
                None => parts.push((String::new(), vec![child])),
            },
        }
    }
    parts
}

/// **The work of the dock in a window `tree`**, wherever it stands: what a
/// test reads the work back from.
#[cfg(test)]
pub(crate) fn work_in(tree: &Value) -> Option<&Value> {
    if tree["type"] == "dock" {
        return tree["children"].get(0);
    }
    tree["children"].as_array()?.iter().find_map(work_in)
}

/// **The node of panel `name`** in a window `tree`, wherever its dock
/// stands: what a test reads a panel back from.
#[cfg(test)]
pub(crate) fn panel_in<'a>(tree: &'a Value, name: &str) -> Option<&'a Value> {
    if tree["remember"] == json!(name) && tree.get("panel").is_some() {
        return Some(tree);
    }
    tree["children"]
        .as_array()?
        .iter()
        .find_map(|child| panel_in(child, name))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// **A list a panel shows leaves the window its keys**, however deep in it
    /// the list is.
    #[test]
    fn a_panel_s_lists_take_no_typed_names() {
        let panel = Panel::beside("p", "P", Edge::Right, WIDTH).showing(Some(vec![
            json!({"type": "layout", "children": [{"type": "table"}, {"type": "text"}]}),
        ]));
        let inside = &panel.contents[0]["children"];
        assert_eq!(inside[0]["type_ahead"], json!(false));
        assert!(inside[1].get("type_ahead").is_none());
    }

    /// **A panel of several parts**: each part headed and parted from the
    /// one above by a line, an empty part left out, a part titled `""` the
    /// head with no heading, and one part alone with none.
    #[test]
    fn a_panel_of_parts_heads_and_parts_them() {
        let widget = || json!({"type": "toggle"});
        let contents = parted(vec![
            ("Analysis", vec![widget(), widget()]),
            ("Empty", Vec::new()),
            ("Display", vec![widget()]),
        ])
        .unwrap();
        let kinds: Vec<(&str, &str)> = contents
            .iter()
            .map(|c| {
                (
                    c["type"].as_str().unwrap(),
                    c["text"].as_str().unwrap_or(""),
                )
            })
            .collect();
        assert_eq!(
            kinds,
            [
                ("label", "Analysis"),
                ("toggle", ""),
                ("toggle", ""),
                ("separator", ""),
                ("label", "Display"),
                ("toggle", ""),
            ]
        );
        let headed = parted(vec![("", vec![widget()]), ("File", vec![widget()])]).unwrap();
        let types: Vec<&str> = headed.iter().map(|c| c["type"].as_str().unwrap()).collect();
        assert_eq!(types, ["toggle", "separator", "label", "toggle"]);
        assert_eq!(
            parted(vec![("Selection", vec![widget()])]).unwrap(),
            [widget()]
        );
        assert!(parted(vec![("Selection", Vec::new())]).is_none());
    }

    /// **A work of several children is gathered where they stand**: the
    /// run numbered `work`, nested in the tree, becomes one column, the
    /// dock's work, in their place; a run broken by another child is no
    /// work, and nothing changes.
    #[test]
    fn a_work_of_several_children_is_gathered_where_they_stand() {
        let window = || {
            json!({"type": "window", "children": [{"type": "layout", "children": [
                {"type": "label", "id": 1},
                {"type": "ruler", "id": 2},
                {"type": "multitrack", "id": 3, "weight": 1},
                {"type": "label", "id": 4}]}]})
        };
        let panels = [Panel::band("mixer", "Mixer").showing(None)];
        let mut tree = window();
        dock_work(&mut tree, &[2, 3], &panels, &Ids::new(), false);
        let body = &tree["children"][0]["children"];
        assert_eq!(body.as_array().unwrap().len(), 3);
        let work = &body[1]["children"][0];
        assert_eq!(body[1]["type"], "dock");
        assert_eq!(
            (&work["type"], &work["flow"]),
            (&json!("layout"), &json!("col"))
        );
        assert_eq!(
            (&work["children"][0]["id"], &work["children"][1]["id"]),
            (&json!(2), &json!(3))
        );
        assert_eq!(body[2]["id"], 4);
        let mut tree = window();
        dock_work(&mut tree, &[1, 3], &panels, &Ids::new(), false);
        assert_eq!(tree, window(), "no such run");
    }

    /// **A window's dock stands in place of its work**, each panel a node
    /// that says its kind, its edge, its length, whether it is shown, the
    /// name it keeps under and the id it reports with; a hidden panel is
    /// empty.
    #[test]
    fn the_dock_takes_the_place_of_the_work() {
        let mut tree = json!({"type": "window", "children": [
            {"type": "layout", "id": 1}, {"type": "plot", "id": 2, "weight": 1}]});
        let ids: Ids = [("panel:mixer".to_string(), 30)].into();
        let panels = [
            Panel::beside("files", "Files", Edge::Left, WIDTH)
                .showing(Some(vec![json!({"type": "toggle"})])),
            Panel::band("mixer", "Mixer").showing(None),
        ];
        dock_work(&mut tree, &[], &panels, &ids, true);
        let dock = &tree["children"][1];
        assert_eq!(dock["type"], "dock");
        assert_eq!(dock["dock_fold_last"], 1);
        assert_eq!(dock["children"][0]["id"], 2, "the work first");
        let files = &dock["children"][1];
        assert_eq!(
            (
                &files["panel"],
                &files["side"],
                &files["w"],
                &files["shown"]
            ),
            (
                &json!("beside"),
                &json!("left"),
                &json!("panel_w"),
                &json!(true)
            )
        );
        assert_eq!(files["remember"], "files");
        assert!(files.get("id").is_none(), "not numbered");
        let mixer = &dock["children"][2];
        assert_eq!(
            (
                &mixer["panel"],
                &mixer["side"],
                &mixer["shown"],
                &mixer["id"]
            ),
            (&json!("band"), &json!("bottom"), &json!(false), &json!(30))
        );
        assert_eq!(mixer["children"], json!([]));
    }
}
