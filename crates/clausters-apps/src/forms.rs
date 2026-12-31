//! **An application's dialogs**: forms a menu entry opens over the window
//! while it is up, one mechanism for every application that has any.
//!
//! A dialog is a node of the tree and an editor answers with props, never with
//! nodes, so every dialog is **in the window from the start, closed**: a
//! dialog whose `open` is false takes no room and is not placed, and opening
//! one is its `open` set, with its fields corrected to what the editor holds.
//! The dialogs are the window's own children, beside its contents and
//! outside their flow, since a dialog stands over the window rather than in
//! it. Nothing is defined and nothing is freed, so the standalone host and
//! every client open the same dialog by the same correction.
//!
//! An application says what its forms are ([`Spec`]) and the widgets are named
//! here ([`names`]) and numbered by the caller, as the tools are; a window
//! composed without them has no dialogs, and the menu entries that would open
//! one are disabled.
//!
//! A field reports its text as it is typed, which the editor keeps ([`Open`]);
//! nothing reaches the edited structure until `OK`.
//!
//! **A form may be a file request** ([`Spec::file`]): it is then the host's
//! own file dialog, the `file_dialog` element, and nothing of it is drawn or
//! kept here. It is every application's Open, Save As and Export, the code
//! editor's too: the form says what it chooses (a file to open, or several,
//! the file to write, a folder) and the kinds of file, the host's dialog
//! shows the storage, its path, its kinds and its tools, and the form hears
//! one report -- the kind chosen and the paths ([`Open::paths`]) -- which
//! reads as `OK`, or a cancel. What the paths are for is the application's.
//!
//! **A field may be one of several** ([`Spec::options`]): it is then the
//! host's `choice`, and what the field holds is the text of the option
//! chosen, as a typed field holds its text.
//!
//! **A field may be a time** ([`Spec::time`]): it is then the host's `number`
//! written as the window's time ruler counts ([`Dialogs::ruler`]), and what
//! the field holds is seconds, whole, whatever unit it is typed in.
//!
//! [`Dialogs`] is the whole mechanism held for one window: the ids, the form
//! that is up and what it holds. An application that holds one opens, reads
//! and hides its forms through it, and a window drawn again shows the form
//! that was up.

use std::collections::BTreeMap;

use serde_json::{Map, Value, json};

/// The caller's widget id for each widget of the dialogs it numbered.
pub type Ids = BTreeMap<String, i32>;

/// **What an application's form is**: everything the mechanism needs to name,
/// build, show and read it.
pub trait Spec: Copy + PartialEq {
    /// **What the field `name` waits for**: another field, and what that one
    /// holds while this one is asked. While it holds anything else, this one
    /// is shown disabled, as it is while that one waits itself. `None` for a
    /// field always asked.
    fn needs(self, name: &str) -> Option<(&'static str, &'static [&'static str])> {
        let _ = name;
        None
    }

    /// **Whether it asks for a grid of ticks** in place of its fields: which
    /// columns each row takes, as many of each as the window draws it with
    /// ([`Dialogs::dialogs_over`]), up to [`GRID`]. A cell is a field named by
    /// [`cell`], holding `1` or `0`.
    fn grid(self) -> Option<Grid> {
        None
    }
    /// **The prefix its widgets are named under**, and so the dialog it is
    /// asked in: forms that share a prefix share one dialog, drawn as the
    /// question that is up.
    fn prefix(self) -> &'static str;
    /// What its dialog is titled.
    fn title(self) -> &'static str;
    /// Its fields, by name, each with what it is labelled; none for a file
    /// request. **A label is the option's name**, brief and exact: what the
    /// option does, or how it is typed, is its [`tip`](Self::tip).
    fn fields(self) -> Vec<(&'static str, &'static str)>;
    /// What the field `name` says under a resting pointer: how it is typed,
    /// or what it does where its name leaves it open.
    fn tip(self, _name: &str) -> Option<&'static str> {
        None
    }
    /// The caption a form that asks several questions corrects when it is
    /// shown (`prefix:label`), or `None` for a form whose captions stand.
    fn label(self) -> Option<&'static str> {
        None
    }
    /// **The question a form asks before something is lost**, for the form
    /// that is one, and what it says under its title: it is built by
    /// [`crate::closing::asking`], every application's. One that says
    /// something else each time is opened holding it ([`SAYS`]).
    fn question(self) -> Option<(crate::closing::Question<'static>, &'static str)> {
        None
    }
    /// **What its accepting button says**: `OK`, or the verb a file form
    /// performs (`Open`, `Save`, `Export`).
    fn accept(self) -> &'static str {
        "OK"
    }
    /// Props a field adds to the text widget it is (a multiline one).
    fn field(self, _name: &str, _widget: &mut Map<String, Value>) {}
    /// **Whether the form is a file request**, asked in the host's file
    /// dialog, and what it asks for; `None` (the default) for a form of
    /// fields.
    fn file(self) -> Option<FileRequest> {
        None
    }
    /// **The options field `name` is chosen among** rather than typed: each
    /// the text the field then holds, shown in the host's `choice`. `None`
    /// (the default) for a text field.
    fn options(self, _name: &str) -> Option<&'static [&'static str]> {
        None
    }
    /// **What time field `name` holds**, for one that is a time: it is then
    /// written as the window's ruler counts, and holds seconds. `None` (the
    /// default) for every other.
    fn time(self, _name: &str) -> Option<Time> {
        None
    }
    /// **Whether its dialog is a popover**: the host's dialog standing where
    /// the gesture that asked for it was, with nothing dimmed behind it,
    /// rather than centred over the window. `false` (the default) for a
    /// dialog.
    fn popover(self) -> bool {
        false
    }
}

/// **What a time field holds**, in seconds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Time {
    /// A place on the window's axis.
    Place,
    /// A length that starts where the form's value of this name says, since
    /// its bars and beats depend on where it lies.
    From(&'static str),
}

/// The widget no ruler has: a time that names it is written in clock time.
const NO_RULER: i32 = -1;

/// The seconds a form's value `text` holds: 0 for one that holds none.
fn seconds(text: &str) -> f64 {
    text.parse().unwrap_or(0.0)
}

/// Where `text` is among `options`: the first when it is none of them.
fn option_index(options: &[&str], text: &str) -> usize {
    options.iter().position(|o| *o == text).unwrap_or(0)
}

/// **A kind of file a request opens or saves**: what it is called and the
/// extensions its files have, without the dot -- the first the one a save
/// gives a name that has none of them. None is every file
/// ([`ALL_FILES`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileType {
    pub name: &'static str,
    pub extensions: &'static [&'static str],
}

impl FileType {
    /// The kind `name`, whose files have `extensions`.
    #[must_use]
    pub const fn new(name: &'static str, extensions: &'static [&'static str]) -> Self {
        FileType { name, extensions }
    }
}

/// **The extensions of `kinds`**, which name the files used recently an
/// application's Open Recent lists: every kind's but every file's, which
/// names none (an open always offers it, and its files are any).
#[must_use]
pub fn extensions(kinds: &[FileType]) -> Vec<String> {
    kinds
        .iter()
        .flat_map(|k| k.extensions.iter().map(|e| (*e).to_string()))
        .collect()
}

/// **Every file, whatever its extension**: among a save's kinds, it says
/// the application writes whatever name it is given, as an editor of text
/// does. An open always offers it.
pub const ALL_FILES: FileType = FileType::new("All files", &[]);

/// **What a file request chooses.**
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileMode {
    /// A file to read, or several.
    Open,
    /// The file to write.
    Save,
    /// A folder.
    Folder,
}

/// **A file request**: what it chooses, among which kinds, and whether
/// several files at once. The host's dialog says the rest.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FileRequest {
    pub mode: FileMode,
    /// The kinds of file it opens, or the kinds a save writes.
    pub types: &'static [FileType],
    /// Whether Ctrl and Shift choose several files.
    pub multiple: bool,
}

/// **What a question says under its title**, among the values it is opened
/// with, where that is not always the same; of a file request, its title.
pub const SAYS: &str = "says";

/// **The fields a form shows and does not ask**, by name with a space
/// between, among the values it is opened with: what they hold is known, so
/// they are shown disabled beside the ones it asks.
pub const KNOWN: &str = "known";

/// **The kind of file a save starts at**, by its name, among the values it is
/// opened with: the first of its request's otherwise.
pub const KIND: &str = "kind";

/// **Where a file form starts**, among the values it is opened with: a
/// folder, or for a save the file it writes.
pub const PATH: &str = "path";

impl FileRequest {
    /// **A request that opens** files of `types`: one, or several with
    /// Ctrl and Shift.
    #[must_use]
    pub const fn open(types: &'static [FileType], multiple: bool) -> Self {
        FileRequest {
            mode: FileMode::Open,
            types,
            multiple,
        }
    }

    /// **A request that saves** a file of one of `types`.
    #[must_use]
    pub const fn save(types: &'static [FileType]) -> Self {
        FileRequest {
            mode: FileMode::Save,
            types,
            multiple: false,
        }
    }

    /// **A request for a folder.**
    #[must_use]
    pub const fn folder() -> Self {
        FileRequest {
            mode: FileMode::Folder,
            types: &[],
            multiple: false,
        }
    }

    /// **What the `file_dialog` element is asked**, titled `title`, its
    /// accepting button saying `accept`, starting at `path`.
    #[must_use]
    pub fn props(&self, title: &str, accept: &str, path: &str) -> Value {
        let kinds: Vec<Value> = self
            .types
            .iter()
            .filter(|t| !t.extensions.is_empty())
            .map(|t| json!([t.name, t.extensions]))
            .collect();
        let all_files = match self.mode {
            FileMode::Open => true,
            FileMode::Save => self.types.iter().any(|t| t.extensions.is_empty()),
            FileMode::Folder => false,
        };
        let mode = match self.mode {
            FileMode::Open => "open",
            FileMode::Save => "save",
            FileMode::Folder => "folder",
        };
        json!({
            "mode": mode,
            "kinds": kinds,
            "all_files": all_files,
            "multiple": self.multiple,
            "path": path,
            "title": title,
            "accept": accept,
        })
    }
}

/// **The `file_dialog` element a request is**, numbered `id`, closed.
#[must_use]
pub fn file_dialog(id: Option<i32>, request: &FileRequest, title: &str, accept: &str) -> Value {
    let mut element = request.props(title, accept, "");
    if let Some(map) = element.as_object_mut() {
        map.insert("type".into(), json!("file_dialog"));
        map.insert("id".into(), json!(id));
    }
    element
}

/// **A meter as a hand writes one**, `7/8`: how many of which value.
///
/// # Errors
/// When it is not one.
pub fn meter(typed: &str) -> Result<(i64, i64), String> {
    let typed = typed.trim();
    typed
        .split_once('/')
        .and_then(|(n, d)| Some((n.trim().parse::<i64>().ok()?, d.trim().parse::<i64>().ok()?)))
        .filter(|(count, unit)| *count > 0 && *unit > 0 && (*unit as u64).is_power_of_two())
        .ok_or_else(|| format!("a meter is written as 3/4, not {typed:?}"))
}

/// **A field's caption**, in the caption's weight.
#[must_use]
pub fn caption(text: &str) -> Value {
    json!({"type": "label", "text": text, "variant": "caption"})
}

/// **The sentence under a field that says what it is for**, quieter.
#[must_use]
pub fn help(text: &str) -> Value {
    json!({"type": "label", "text": text, "wrap": 1, "variant": "help"})
}

/// **A field of a dialog, of its parts**: its caption, the widget, the
/// sentence that helps and the buttons beside it, over each other as the
/// design system's form sets them.
#[must_use]
pub fn field(parts: &[Value]) -> Value {
    json!({
        "type": "layout",
        "flow": "col",
        "hug": true,
        "margin": 0,
        "gap": CAPTION_GAP,
        "children": parts,
    })
}

/// **A row of buttons**, as wide as what they say.
#[must_use]
pub fn buttons(children: &[Value]) -> Value {
    json!({
        "type": "layout",
        "flow": "row",
        "pack": true,
        "hug": true,
        "margin": 0,
        "gap": crate::closing::FOOTER_GAP,
        "children": children,
    })
}

/// **Gives every node of `tree` that has none an id**, counting from
/// `next`, and answers the next one free: the host skips a node it cannot
/// address, and a form's captions, rows and spacers have no role of their
/// own to be named by.
pub fn number(tree: &mut Value, mut next: i32) -> i32 {
    if let Some(node) = tree.as_object_mut() {
        if !node.contains_key("id") {
            node.insert("id".into(), json!(next));
            next += 1;
        }
        if let Some(Value::Array(children)) = node.get_mut("children") {
            for child in children {
                next = number(child, next);
            }
        }
    }
    next
}

/// **A dialog's footer of `buttons`**: at its end.
#[must_use]
pub fn footer_of(buttons: &[Value]) -> Value {
    let mut children = vec![json!({"type": "separator", "weight": 1, "line": false})];
    children.extend(buttons.iter().cloned());
    self::buttons(&children)
}

/// How wide the captions beside a form's fields are.
pub const CAPTION_W: &str = "form_caption_w";

/// **A question of a dialog**: its caption over the widget, none for an empty
/// one. `caption_id` is the caption's, for a form that corrects it.
fn asked(caption: &str, caption_id: Option<i32>, widget: Value) -> Value {
    if caption.is_empty() {
        return field(&[widget]);
    }
    let mut label = self::caption(caption);
    if let (Some(id), Some(map)) = (caption_id, label.as_object_mut()) {
        map.insert("id".into(), json!(id));
    }
    field(&[label, widget])
}

/// **A dialog's footer**: the buttons at its end, `Cancel` and the one
/// that accepts, saying `accept`.
#[must_use]
pub fn footer(cancel: Option<i32>, ok: Option<i32>, accept: &str) -> Value {
    let cancel = json!({"type": "button", "id": cancel, "label": "Cancel", "variant": "outline"});
    let ok = json!({"type": "button", "id": ok, "label": accept, "default": true,
        "variant": "default"});
    footer_of(&[cancel, ok])
}

/// **Every widget of the dialogs, by name**, for a caller to number: for
/// each form its dialog (`text`), its fields (`text:title`),
/// the caption a form corrects (`param:label`) and its two buttons
/// (`text:ok`, `text:cancel`) -- three for a question with a button apart
/// (`close:discard`, which closes without saving). A file request is its dialog alone,
/// the host's `file_dialog`.
#[must_use]
pub fn names<F: Spec>(forms: &[F]) -> Vec<String> {
    let mut out = Vec::new();
    for form in forms {
        let prefix = form.prefix();
        out.push(prefix.to_string());
        if form.file().is_some() {
            continue;
        }
        out.extend(
            form.fields()
                .iter()
                .map(|(name, _)| format!("{prefix}:{name}")),
        );
        if form.grid().is_some() {
            let cells = (0..GRID).flat_map(|row| (0..GRID).map(move |column| cell(row, column)));
            out.extend(cells.map(|cell| format!("{prefix}:{cell}")));
        }
        if form.label().is_some() {
            out.push(format!("{prefix}:label"));
        }
        out.push(format!("{prefix}:ok"));
        out.push(format!("{prefix}:cancel"));
        if form.question().is_some_and(|(q, _)| q.apart.is_some()) {
            out.push(format!("{prefix}:{}", crate::closing::DISCARD));
        }
    }
    out
}

/// Whether `ids` numbers every widget of the dialogs: a window has all of
/// them or none.
#[must_use]
pub fn numbered<F: Spec>(forms: &[F], ids: &Ids) -> bool {
    names(forms).iter().all(|name| ids.contains_key(name))
}

/// Between a field's caption and the field under it.
const CAPTION_GAP: &str = "label_to_field";

/// Between the fields of a form.
const BODY_GAP: &str = "gap_xl";

/// How many rows and columns a grid of ticks has at most.
pub const GRID: usize = 16;

/// **What a grid of ticks says**: over it, and of a cell the pointer is on.
/// Its rows and its columns are numbered.
#[derive(Clone, Copy, Debug)]
pub struct Grid {
    /// How it is read.
    pub help: &'static str,
    /// What a row is.
    pub row: &'static str,
}

/// The field a grid's cell is.
#[must_use]
pub fn cell(row: usize, column: usize) -> String {
    format!("{row}x{column}")
}

/// Whether `name` is a grid's cell.
fn is_cell(name: &str) -> bool {
    let numbers = name.split_once('x');
    numbers.is_some_and(|(row, column)| {
        [row, column]
            .iter()
            .all(|n| n.parse::<usize>().is_ok_and(|n| n < GRID))
    })
}

/// What a window draws its forms around: the ruler their times are written by,
/// and how many rows and columns a grid has.
#[derive(Clone, Copy, Default)]
struct Around {
    ruler: Option<i32>,
    grid: (usize, usize),
}

/// Between the fields of one with its captions beside them.
const BESIDE_GAP: &str = "gap";

/// One form as a dialog, up while `up` holds it: a row per field, and
/// `Cancel` and `OK` under them -- or, for a question, the alert dialog every
/// application asks in ([`crate::closing::asking`]). A file request is the
/// host's dialog, and is built by [`dialogs`].
fn dialog<F: Spec>(form: F, ids: &Ids, around: Around, up: Option<&Open<F>>) -> Value {
    let prefix = form.prefix();
    let id = |name: &str| ids.get(&format!("{prefix}:{name}")).copied();
    if let Some((question, says)) = form.question() {
        let says = up.map_or(says, |open| open.says(says));
        let dialog = ids.get(prefix).copied();
        let mut card = crate::closing::asking(dialog, &question, says, json!({}), id);
        card["open"] = json!(up.is_some());
        return card;
    }
    // what a field holds: the form's text when it is the one up, else nothing
    let held = |name: &str| up.map_or("", |open| open.value(name));
    // the fields of a form of several stand a line each, their captions in a
    // column beside them; a lone one is a question, with its words over it
    let several = form.fields().len() > 1 && !form.popover();
    let mut rows: Vec<Value> = form
        .fields()
        .iter()
        .map(|(name, label)| {
            let mut field = match (form.options(name), form.time(name)) {
                (Some(options), _) => json!({
                    "type": "choice",
                    "id": id(name),
                    "options": options,
                    "index": option_index(options, held(name)),
                }),
                (None, Some(time)) => {
                    let mut field = json!({
                        "type": "number",
                        "id": id(name),
                        "stepper": true,
                        "ruler": around.ruler.unwrap_or(NO_RULER),
                        "step": 0.1,
                        "value": seconds(held(name)),
                    });
                    if let Time::From(start) = time {
                        field["start"] = json!(seconds(held(start)));
                    }
                    field
                }
                (None, None) => json!({"type": "text", "id": id(name), "value": held(name)}),
            };
            if let Some(map) = field.as_object_mut() {
                form.field(name, map);
                if let Some(tip) = form.tip(name) {
                    map.insert("tip".into(), json!(tip));
                }
                if up.is_some_and(|open| !open.asks(name)) {
                    map.insert("enabled".into(), json!(false));
                }
            }
            // the caption a form corrects is the question it is asking
            let caption = form.label().and_then(|_| id("label"));
            let lines = field["multiline"] == true;
            match several && !lines && !label.is_empty() {
                true => {
                    field["label"] = json!(label);
                    field["label_w"] = json!(CAPTION_W);
                    field
                }
                false => asked(label, caption, field),
            }
        })
        .collect();
    if let Some(grid) = form.grid() {
        let (down, across) = around.grid;
        let head = |text: String| crate::panels::part_heading(&text);
        let mut cells = vec![head(String::new())];
        cells.extend((1..=across).map(|n| head(n.to_string())));
        for row in 0..down {
            cells.push(head((row + 1).to_string()));
            cells.extend((0..across).map(|column| {
                let name = cell(row, column);
                json!({"type": "toggle", "id": id(&name), "value": u8::from(held(&name) == "1"),
                    "tip": format!("{} {} takes {}", grid.row, row + 1, column + 1)})
            }));
        }
        rows.push(help(grid.help));
        rows.push(crate::panels::unstretched(
            json!({"type": "layout", "flow": "grid",
            "cols": across + 1, "margin": 0, "gap": "gap_lg", "hug": true, "children": cells}),
        ));
    }
    let buttons = footer(id("cancel"), id("ok"), form.accept());
    // the fields are the dialog's body, closer to each other than the
    // dialog's parts are, and what scrolls in a window too short for them
    let body = json!({
        "type": "plane",
        "flow": "col",
        "axis": "y",
        "zoom": false,
        "bars": true,
        "hug": true,
        "margin": 0,
        "gap": if several { BESIDE_GAP } else { BODY_GAP },
        "children": rows,
    });
    let mut dialog = json!({
        "type": "layout",
        "id": ids.get(prefix),
        "modal": true,
        "open": up.is_some(),
        "hug": true,
        "title": form.title(),
        "flow": "col",
        "children": [body, buttons],
    });
    if form.popover() {
        dialog["popover"] = json!(true);
    }
    dialog
}

/// **The dialogs, as the window holds them** -- or `None` when the caller
/// did not number them: one per prefix, in the order `forms` gives, each
/// closed. They are children of the window, which places none of them in
/// its flow: a dialog stands over the window while it is up.
#[must_use]
pub fn dialogs<F: Spec>(forms: &[F], ids: &Ids) -> Option<Vec<Value>> {
    dialogs_with(forms, ids, Around::default(), None)
}

/// The dialogs, the one of the form `up` open with its fields holding what
/// it holds -- the window drawn again while a dialog is up. **Forms may
/// share a dialog**, one that serves several questions: `forms` names it by
/// one of them, and it is drawn as the question it is asking.
fn dialogs_with<F: Spec>(
    forms: &[F],
    ids: &Ids,
    around: Around,
    up: Option<&Open<F>>,
) -> Option<Vec<Value>> {
    if !numbered(forms, ids) {
        return None;
    }
    let mut seen: Vec<&str> = Vec::new();
    let mut out = Vec::new();
    for form in forms {
        let prefix = form.prefix();
        if seen.contains(&prefix) {
            continue;
        }
        seen.push(prefix);
        let open = up.filter(|open| open.form.prefix() == prefix);
        let id = ids.get(prefix).copied();
        let Some(request) = form.file() else {
            let form = open.map_or(*form, |open| open.form);
            out.push(dialog(form, ids, around, open));
            continue;
        };
        // the file requests: one host dialog each prefix, open while its
        // form is up
        out.push(match open {
            Some(open) => {
                let request = open.form.file().unwrap_or(request);
                let mut element = file_dialog(id, &request, open.form.title(), open.form.accept());
                if let Some(map) = element.as_object_mut() {
                    map.insert("path".into(), json!(open.value(PATH)));
                    map.insert("open".into(), json!(true));
                }
                element
            }
            None => file_dialog(id, &request, form.title(), form.accept()),
        });
    }
    Some(out)
}

/// **What a widget of the dialogs said.**
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Said {
    /// A field now holds this text.
    Field(String, String),
    /// `OK`, or a file request's dialog chose ([`Open::paths`]).
    Accept,
    /// `Cancel`, Escape, or the dialog's close mark.
    Cancel,
    /// A question's button apart: the close form's `Don't save`.
    Apart,
}

/// The texts a report carries after its tag, whether as arguments or as one
/// array of them.
fn texts(values: &[Value]) -> Vec<String> {
    values
        .iter()
        .flat_map(|v| v.as_array().cloned().unwrap_or_else(|| vec![v.clone()]))
        .filter_map(|v| v.as_str().map(str::to_string))
        .collect()
}

/// **What the widget `name` reporting `tag` said**, with the `values` after
/// the tag -- or `None` for a name that is no widget of `form`, and for a
/// report that says nothing: a button's value, which rises and falls with the
/// hand, and a field's **focus**, which reports `"focus" 1|0` where its text
/// reports the text alone. The trailing number is what tells the two apart, so
/// a field holding the word `focus` is still a field.
///
/// A file request's dialog reports `"chosen" <kind> <path>...`, which is
/// its `OK` ([`Dialogs::read`] keeps the paths), and `"cancel"`.
#[must_use]
pub fn read<F: Spec>(form: F, name: &str, tag: &str, values: &[Value]) -> Option<Said> {
    if crate::turn::of_focus(tag, values) {
        return None;
    }
    let prefix = form.prefix();
    if name == prefix {
        return match tag {
            "cancel" => Some(Said::Cancel),
            "chosen" if form.file().is_some() => Some(Said::Accept),
            _ => None,
        };
    }
    let part = name.strip_prefix(prefix)?.strip_prefix(':')?;
    // a cell of a grid reports whether it is ticked
    if form.grid().is_some() && is_cell(part) {
        let on = tag.parse::<f64>().ok()? != 0.0;
        return Some(Said::Field(part.to_string(), u8::from(on).to_string()));
    }
    // A choice reports the index of what was chosen, which the field holds
    // as the option's text.
    if let Some(options) = form.options(part) {
        let index = tag.parse::<f64>().ok()?.round().max(0.0) as usize;
        let option = options.get(index)?;
        return Some(Said::Field(part.to_string(), (*option).to_string()));
    }
    // A time reports its seconds, and nothing else it says is one.
    if form.time(part).is_some() {
        tag.parse::<f64>().ok()?;
    }
    match part {
        "ok" => (tag == "click").then_some(Said::Accept),
        "cancel" => (tag == "click").then_some(Said::Cancel),
        crate::closing::DISCARD if form.question().is_some() => {
            (tag == "click").then_some(Said::Apart)
        }
        field if form.fields().iter().any(|(name, _)| *name == field) => {
            Some(Said::Field(field.to_string(), tag.to_string()))
        }
        _ => None,
    }
}

/// **A form that is up**: which, what its fields hold as they are typed,
/// and for a file request what its dialog chose.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Open<F> {
    pub form: F,
    pub values: BTreeMap<String, String>,
    /// The kind a file request's dialog chose, by its name.
    pub kind: String,
    /// The paths it chose: the files to open, the one to write, a folder.
    pub chosen: Vec<String>,
}

impl<F: Spec> Open<F> {
    /// **`form`, up**, its fields holding `values`, nothing chosen yet.
    #[must_use]
    pub fn new(form: F, values: BTreeMap<String, String>) -> Self {
        Open {
            form,
            values,
            kind: String::new(),
            chosen: Vec::new(),
        }
    }

    /// What the field `name` holds.
    #[must_use]
    pub fn value(&self, name: &str) -> &str {
        self.values.get(name).map_or("", String::as_str)
    }

    /// Whether the field `name` is asked, or shown as known ([`KNOWN`]) or
    /// waiting for another ([`Spec::needs`]).
    #[must_use]
    pub fn asks(&self, name: &str) -> bool {
        let known = self.value(KNOWN).split(' ').any(|known| known == name);
        !known && !self.waits(name)
    }

    /// Whether what the field `name` needs is not there.
    fn waits(&self, name: &str) -> bool {
        (self.form.needs(name))
            .is_some_and(|(of, holding)| !holding.contains(&self.value(of)) || self.waits(of))
    }

    /// Whether the field `name` waits for `of`, or for one that does.
    fn follows(&self, name: &str, of: &str) -> bool {
        (self.form.needs(name)).is_some_and(|(needed, _)| needed == of || self.follows(needed, of))
    }

    /// **What the window is corrected with as the field `name` changes**: the
    /// fields that wait for it, asked or not.
    #[must_use]
    pub fn follow(&self, name: &str, ids: &Ids) -> Vec<(i32, Value)> {
        let prefix = self.form.prefix();
        (self.form.fields().iter())
            .filter(|(field, _)| self.follows(field, name))
            .filter_map(|(field, _)| {
                let id = *ids.get(&format!("{prefix}:{field}"))?;
                Some((id, json!({"enabled": self.asks(field)})))
            })
            .collect()
    }

    /// What a question says under its title, or a file request as its title:
    /// what it was opened with, or what it always does.
    fn says<'a>(&'a self, always: &'a str) -> &'a str {
        self.values.get(SAYS).map_or(always, String::as_str)
    }

    /// **The paths a file request's dialog chose**, as it said them: the
    /// files to open, or the one file a save writes (its kind's extension
    /// added where it had none), or a folder.
    #[must_use]
    pub fn paths(&self) -> &[String] {
        &self.chosen
    }

    /// **The one path a file request chose**: the first.
    #[must_use]
    pub fn path(&self) -> Option<String> {
        self.chosen.first().cloned()
    }

    /// **What the window is corrected with to show it**: every field's text,
    /// the caption it asks with, its title, and its dialog opened -- for a
    /// file request, its dialog asked and opened.
    #[must_use]
    pub fn shown(&self, ids: &Ids) -> Vec<(i32, Value)> {
        let prefix = self.form.prefix();
        if let Some(request) = self.form.file() {
            let mut out = Vec::new();
            if let Some(id) = ids.get(prefix) {
                let mut props = request.props(
                    self.says(self.form.title()),
                    self.form.accept(),
                    self.value(PATH),
                );
                if let Some(kinds) = props["kinds"].as_array_mut() {
                    kinds.sort_by_key(|kind| kind[0] != self.value(KIND));
                }
                if let Some(map) = props.as_object_mut() {
                    map.insert("open".into(), json!(1));
                }
                out.push((*id, props));
            }
            return out;
        }
        if let Some((question, says)) = self.form.question() {
            let widget = |name: Option<&str>| {
                let name = name.map_or(prefix.to_string(), |name| format!("{prefix}:{name}"));
                ids.get(&name).copied()
            };
            return (question.props(self.says(says)).into_iter())
                .filter_map(|(name, props)| Some((widget(name)?, props)))
                .chain(widget(None).map(|id| (id, json!({"open": 1}))))
                .collect();
        }
        let cells = self.values.iter().filter(|(name, _)| is_cell(name));
        let cells: Vec<(i32, Value)> = cells
            .filter(|_| self.form.grid().is_some())
            .filter_map(|(name, held)| {
                let id = *ids.get(&format!("{prefix}:{name}"))?;
                Some((id, json!({"value": u8::from(held == "1")})))
            })
            .collect();
        let mut out: Vec<(i32, Value)> = self
            .form
            .fields()
            .iter()
            .filter_map(|(name, _)| {
                let id = *ids.get(&format!("{prefix}:{name}"))?;
                let held = self.value(name);
                let mut props = match (self.form.options(name), self.form.time(name)) {
                    (Some(options), _) => json!({"index": option_index(options, held)}),
                    (None, Some(Time::Place)) => json!({"value": seconds(held)}),
                    (None, Some(Time::From(start))) => {
                        json!({"value": seconds(held), "start": seconds(self.value(start))})
                    }
                    (None, None) => json!({"value": held}),
                };
                if self.values.contains_key(KNOWN) || self.form.needs(name).is_some() {
                    props["enabled"] = json!(self.asks(name));
                }
                // one that serves several questions says how this one is typed
                if self.form.label().is_some() {
                    props["tip"] = json!(self.form.tip(name).unwrap_or_default());
                }
                Some((id, props))
            })
            .collect();
        if let (Some(label), Some(id)) = (self.form.label(), ids.get(&format!("{prefix}:label"))) {
            out.push((*id, json!({"text": label})));
        }
        out.extend(cells);
        // a dialog that serves several questions says which it is asking,
        // and what its accepting button does
        if let Some(id) = ids.get(prefix) {
            out.push((*id, json!({"title": self.form.title()})));
        }
        if let Some(id) = ids.get(&format!("{prefix}:ok")) {
            out.push((*id, json!({"label": self.form.accept()})));
        }
        // last, so it comes up holding what it holds
        if let Some(id) = ids.get(prefix) {
            out.push((*id, json!({"open": 1})));
        }
        out
    }
}

/// **What a window is corrected with**, as the editor's answer carries it:
/// the pairs [`Dialogs::open`] and [`Dialogs::hide`] answer.
#[must_use]
pub fn corrections(list: Vec<(i32, Value)>) -> Vec<clausters_editing::conversation::Correction> {
    list.into_iter()
        .map(
            |(widget, props)| clausters_editing::conversation::Correction {
                widget: i64::from(widget),
                props,
            },
        )
        .collect()
}

/// What the window is corrected with to take `form`'s dialog down.
#[must_use]
pub fn hidden<F: Spec>(form: F, ids: &Ids) -> Vec<(i32, Value)> {
    ids.get(form.prefix())
        .map(|id| (*id, json!({"open": 0})))
        .into_iter()
        .collect()
}

/// **The dialogs of one window**, held whole: the ids its widgets are
/// numbered with and the form that is up. Where a file request's dialog
/// opens again is the host's dialog's to keep.
#[derive(Clone, Debug, PartialEq)]
pub struct Dialogs<F> {
    pub ids: Ids,
    /// The window's time ruler, by its widget id: what its forms' times are
    /// written by. Clock time with none.
    pub ruler: Option<i32>,
    up: Option<Open<F>>,
}

impl<F> Default for Dialogs<F> {
    fn default() -> Self {
        Dialogs {
            ids: Ids::new(),
            ruler: None,
            up: None,
        }
    }
}

impl<F: Spec> Dialogs<F> {
    /// Whether the window numbered every widget of `forms`.
    #[must_use]
    pub fn numbered(&self, forms: &[F]) -> bool {
        numbered(forms, &self.ids)
    }

    /// The form that is up, and what its fields hold.
    #[must_use]
    pub fn up(&self) -> Option<&Open<F>> {
        self.up.as_ref()
    }

    /// The name of the widget of the dialogs numbered `widget`.
    #[must_use]
    pub fn name(&self, widget: i64) -> Option<&str> {
        self.ids
            .iter()
            .find(|(_, id)| i64::from(**id) == widget)
            .map(|(name, _)| name.as_str())
    }

    /// Whether the widget numbered `widget` is a button of a form's footer.
    #[must_use]
    pub fn is_button(&self, widget: i64) -> bool {
        let part = self.name(widget).and_then(|name| name.split_once(':'));
        part.is_some_and(|(_, part)| matches!(part, "ok" | "cancel" | crate::closing::DISCARD))
    }

    /// **The dialogs for a window drawn now**: the form that is up open,
    /// its fields holding what they hold.
    pub fn dialogs(&self, forms: &[F]) -> Option<Vec<Value>> {
        self.dialogs_over(forms, (0, 0))
    }

    /// The same, a grid of ticks drawn of `grid` rows and columns.
    #[must_use]
    pub fn dialogs_over(&self, forms: &[F], grid: (usize, usize)) -> Option<Vec<Value>> {
        let ruler = self.ruler;
        dialogs_with(forms, &self.ids, Around { ruler, grid }, self.up.as_ref())
    }

    /// **Opens `form`**, its fields holding `values`, and answers what the
    /// window is corrected with to show it. A file request starts where
    /// [`PATH`] says: a folder, or for a save the file the window writes;
    /// with none, where the host's dialog was last left.
    pub fn open(&mut self, form: F, values: BTreeMap<String, String>) -> Vec<(i32, Value)> {
        let open = Open::new(form, values);
        // one dialog at a time: another that was up goes first
        let mut out = match &self.up {
            Some(was) if was.form.prefix() != form.prefix() => hidden(was.form, &self.ids),
            _ => Vec::new(),
        };
        out.extend(open.shown(&self.ids));
        self.up = Some(open);
        out
    }

    /// **Takes the dialog down**, and answers the window's correction.
    pub fn hide(&mut self) -> Vec<(i32, Value)> {
        self.up
            .take()
            .map(|open| hidden(open.form, &self.ids))
            .unwrap_or_default()
    }

    /// **An answer the application refused**: a form of fields stays up,
    /// holding what was typed, to be corrected; a file request's dialog
    /// went down with its answer, and the form goes with it. Answers the
    /// window's correction.
    pub fn refused(&mut self) -> Vec<(i32, Value)> {
        match &self.up {
            Some(open) if open.form.file().is_some() => self.hide(),
            _ => Vec::new(),
        }
    }

    /// What the window is corrected with once the field `name` of the form up
    /// changed ([`Open::follow`]).
    #[must_use]
    pub fn follow(&self, name: &str) -> Vec<(i32, Value)> {
        let open = self.up.as_ref();
        open.map(|open| open.follow(name, &self.ids))
            .unwrap_or_default()
    }

    /// The window is gone, and no dialog is up in it.
    pub fn closed(&mut self) {
        self.up = None;
    }

    /// **What the widget `name` of the form up said**, kept as it says it: a
    /// field's text, and what a file request's dialog chose. `None` when no
    /// form is up, for a widget of another form, and for a report that says
    /// nothing. Taking the dialog down is the caller's, once it has read
    /// what it needs.
    pub fn read(&mut self, name: &str, tag: &str, values: &[Value]) -> Option<Said> {
        let open = self.up.as_mut()?;
        let said = read(open.form, name, tag, values)?;
        match &said {
            Said::Field(field, text) => {
                open.values.insert(field.clone(), text.clone());
            }
            Said::Accept if open.form.file().is_some() && tag == "chosen" => {
                let mut said = texts(values).into_iter();
                open.kind = said.next().unwrap_or_default();
                open.chosen = said.collect();
            }
            Said::Accept | Said::Cancel | Said::Apart => {}
        }
        Some(said)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every node gets an id, and the ones that had one keep it.
    #[test]
    fn every_node_is_numbered() {
        let mut tree = json!({"id": 5, "type": "layout", "children": [
            {"type": "label"},
            {"id": 9, "type": "layout", "children": [{"type": "separator"}]},
        ]});
        let next = number(&mut tree, 100);
        assert_eq!(next, 102);
        assert_eq!(tree["id"], 5);
        assert_eq!(tree["children"][0]["id"], 100);
        assert_eq!(tree["children"][1]["id"], 9);
        assert_eq!(tree["children"][1]["children"][0]["id"], 101);
    }

    /// A form with a text field and a file request, as an application would
    /// have.
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Form {
        Name,
        Load,
        Keep,
    }

    impl Spec for Form {
        fn prefix(self) -> &'static str {
            match self {
                Form::Name => "name",
                Form::Load => "load",
                Form::Keep => "keep",
            }
        }
        fn title(self) -> &'static str {
            match self {
                Form::Keep => "Save as",
                _ => "Form",
            }
        }
        fn fields(self) -> Vec<(&'static str, &'static str)> {
            match self {
                Form::Name => vec![("text", "Text")],
                Form::Load | Form::Keep => Vec::new(),
            }
        }
        fn file(self) -> Option<FileRequest> {
            match self {
                Form::Name => None,
                Form::Load => Some(FileRequest::open(WAVS, true)),
                Form::Keep => Some(FileRequest::save(WAVS)),
            }
        }
        fn accept(self) -> &'static str {
            match self {
                Form::Keep => "Save",
                _ => "OK",
            }
        }
    }

    const FORMS: [Form; 3] = [Form::Name, Form::Load, Form::Keep];

    /// The one kind the tests' requests open.
    const WAVS: &[FileType] = &[FileType::new("WAV", &["wav"])];

    fn dialogs() -> Dialogs<Form> {
        Dialogs {
            ids: names(&FORMS)
                .into_iter()
                .enumerate()
                .map(|(i, name)| (name, 100 + i as i32))
                .collect(),
            ..Dialogs::default()
        }
    }

    /// The node numbered `id` in a tree, or in a list of them.
    fn find_in(tree: &Value, id: i32) -> Option<&Value> {
        if let Some(list) = tree.as_array() {
            return list.iter().find_map(|node| find_in(node, id));
        }
        if tree["id"] == id {
            return Some(tree);
        }
        tree["children"]
            .as_array()?
            .iter()
            .find_map(|child| find_in(child, id))
    }

    /// **A file request is the host's dialog**: one element, named by the
    /// form's prefix alone, asking for its kinds; no chooser of its own.
    #[test]
    fn a_file_request_is_the_host_s_file_dialog() {
        let d = dialogs();
        assert!(names(&FORMS).iter().all(|n| !n.starts_with("load:")));
        let stack = json!(super::dialogs(&FORMS, &d.ids).unwrap());
        let load = find_in(&stack, d.ids["load"]).unwrap();
        assert_eq!(load["type"], "file_dialog");
        assert_eq!(load["mode"], "open");
        assert_eq!(load["kinds"], json!([["WAV", ["wav"]]]));
        assert_eq!(load["multiple"], true);
        assert_eq!(load["all_files"], true);
        let keep = find_in(&stack, d.ids["keep"]).unwrap();
        assert_eq!(keep["mode"], "save");
        assert_eq!(keep["all_files"], false, "a save writes its kinds");
        assert_eq!(keep["accept"], "Save");
        assert!(
            !stack.to_string().contains("\"files\""),
            "no chooser of the forms' own"
        );
    }

    /// **Opened, it is asked and opened; chosen, its paths are the form's
    /// `OK`; hidden, it is closed.**
    #[test]
    fn a_file_request_opens_reads_its_choice_and_closes() {
        let mut d = dialogs();
        let id = d.ids["keep"];
        let shown = d.open(
            Form::Keep,
            BTreeMap::from([(PATH.into(), "/takes/a.wav".into())]),
        );
        let (_, props) = shown.iter().find(|(w, _)| *w == id).unwrap();
        assert_eq!(props["open"], 1);
        assert_eq!(props["path"], "/takes/a.wav");
        assert_eq!(
            d.read("keep", "chosen", &[json!("WAV"), json!("/takes/b.wav")]),
            Some(Said::Accept)
        );
        let open = d.up().unwrap();
        assert_eq!(open.kind, "WAV");
        assert_eq!(open.path().as_deref(), Some("/takes/b.wav"));
        assert!(d.hide().contains(&(id, json!({"open": 0}))));
        d.open(Form::Load, BTreeMap::new());
        d.read(
            "load",
            "chosen",
            &[json!("WAV"), json!("/a.wav"), json!("/b.wav")],
        );
        assert_eq!(d.up().unwrap().paths(), ["/a.wav", "/b.wav"]);
        d.hide();
        d.open(Form::Load, BTreeMap::new());
        assert_eq!(d.read("load", "cancel", &[]), Some(Said::Cancel));
    }

    #[test]
    fn a_window_drawn_again_shows_the_dialog_that_was_up() {
        let mut d = dialogs();
        let drawn = |d: &Dialogs<Form>| json!(d.dialogs(&FORMS).unwrap());
        assert_eq!(find_in(&drawn(&d), d.ids["name"]).unwrap()["open"], false);
        d.open(Form::Load, BTreeMap::new());
        assert_eq!(find_in(&drawn(&d), d.ids["load"]).unwrap()["open"], true);
        assert_eq!(find_in(&drawn(&d), d.ids["name"]).unwrap()["open"], false);
        d.hide();
        d.open(Form::Name, BTreeMap::from([("text".into(), "x".into())]));
        let shown = drawn(&d);
        assert_eq!(find_in(&shown, d.ids["name"]).unwrap()["open"], true);
        assert_eq!(find_in(&shown, d.ids["name:text"]).unwrap()["value"], "x");
        assert!(
            find_in(&shown, d.ids["load"])
                .unwrap()
                .get("open")
                .is_none()
        );
        d.closed();
        assert_eq!(
            find_in(&drawn(&d), d.ids["name"]).unwrap()["open"],
            false,
            "a closed window has none up"
        );
    }

    /// **One dialog at a time**: opening another takes the one up down, and
    /// a dialog opens last, holding what it holds.
    #[test]
    fn opening_a_dialog_takes_the_one_up_down() {
        let mut d = dialogs();
        let shown = d.open(Form::Name, BTreeMap::new());
        assert_eq!(shown.last(), Some(&(d.ids["name"], json!({"open": 1}))));
        let shown = d.open(Form::Keep, BTreeMap::new());
        assert_eq!(shown.first(), Some(&(d.ids["name"], json!({"open": 0}))));
        assert_eq!(d.hide(), vec![(d.ids["keep"], json!({"open": 0}))]);
        assert!(d.hide().is_empty(), "none is up");
    }

    /// **Two questions of one dialog**: the page is named by one and drawn
    /// as whichever is up.
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Asked {
        First,
        Second,
    }

    impl Spec for Asked {
        fn prefix(self) -> &'static str {
            "asked"
        }
        fn title(self) -> &'static str {
            match self {
                Asked::First => "First",
                Asked::Second => "Second",
            }
        }
        fn fields(self) -> Vec<(&'static str, &'static str)> {
            match self {
                Asked::First => vec![("value", "One")],
                Asked::Second => vec![("value", "Two")],
            }
        }
        fn label(self) -> Option<&'static str> {
            Some("asked")
        }
    }

    #[test]
    fn a_window_drawn_again_shows_the_question_a_shared_dialog_was_asking() {
        let forms = [Asked::First];
        let mut d = Dialogs {
            ids: names(&forms)
                .into_iter()
                .enumerate()
                .map(|(i, name)| (name, 100 + i as i32))
                .collect(),
            ..Dialogs::default()
        };
        d.open(
            Asked::Second,
            BTreeMap::from([("value".into(), "typed".into())]),
        );
        let stack = json!(d.dialogs(&forms).unwrap());
        let dialog = find_in(&stack, d.ids["asked"]).unwrap();
        assert_eq!(dialog["open"], true);
        assert_eq!(dialog["title"], "Second");
        assert_eq!(
            dialog["children"][0]["children"][0]["children"][0]["text"],
            "Two"
        );
        assert_eq!(
            find_in(&stack, d.ids["asked:value"]).unwrap()["value"],
            "typed"
        );
    }

    #[test]
    fn a_report_from_another_form_than_the_one_up_is_ignored() {
        let mut d = dialogs();
        d.open(Form::Name, BTreeMap::new());
        assert_eq!(
            d.read("load", "chosen", &[json!("WAV"), json!("/a.wav")]),
            None
        );
        assert_eq!(
            d.read("name:text", "typed", &[]),
            Some(Said::Field("text".into(), "typed".into()))
        );
        assert_eq!(d.up().unwrap().value("text"), "typed");
    }

    /// **What a menu, a dialog or a preference is labelled is a name**: brief,
    /// with no question, sentence, article or state in it. How it is typed or
    /// what it does is its tip.
    #[test]
    fn a_label_is_the_name_of_its_option() {
        fn asked<F: Spec>(forms: &[F], out: &mut Vec<String>) {
            for form in forms.iter().filter(|form| form.question().is_none()) {
                out.push(form.title().to_string());
                out.push(form.accept().to_string());
                for (name, label) in form.fields() {
                    out.push(label.to_string());
                    let options = form.options(name).unwrap_or_default();
                    out.extend(options.iter().map(|o| (*o).to_string()));
                }
            }
        }
        use clausters_editing::verbs;
        let tables = [
            verbs::WINDOW,
            verbs::AUDIO,
            verbs::MULTITRACK,
            verbs::NOTES,
            verbs::EDITOR,
            verbs::SCORE,
        ];
        let mut labels: Vec<String> = (tables.iter())
            .flat_map(|table| table.iter().map(|verb| verb.label.to_string()))
            .collect();
        asked(crate::audio::dialogs::forms(), &mut labels);
        asked(crate::multitrack::dialogs::forms(), &mut labels);
        asked(crate::notes::dialogs::forms(), &mut labels);
        #[cfg(feature = "notation")]
        asked(crate::score::dialogs::forms(), &mut labels);
        let sections = (crate::editing::preferences::table().iter()).flat_map(|(_, held)| held);
        for row in sections.flat_map(|section| section.rows()) {
            labels.push(row.label.clone());
            if let crate::preferences::Kind::Choice(options) = &row.kind {
                labels.extend(options.iter().map(|(_, words)| words.clone()));
            }
        }
        let wrong: Vec<&String> = (labels.iter())
            .filter(|label| {
                let words: Vec<String> =
                    (label.split_whitespace()).map(str::to_lowercase).collect();
                let article = |word: &String| ["the", "a", "an"].contains(&word.as_str());
                let asks = ["what", "where", "how", "which", "whether"];
                label.contains('?')
                    || label.contains("on or off")
                    || words.iter().any(article)
                    || words.first().is_some_and(|w| asks.contains(&w.as_str()))
                    || words.len() > 6
            })
            .collect();
        assert!(wrong.is_empty(), "{wrong:#?}");
    }
}
