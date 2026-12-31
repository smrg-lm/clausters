//! **The window the preferences are chosen in**: the sections in a list at
//! its side and the page of the one chosen beside it, whatever the sections
//! are and whoever keeps what is chosen.
//!
//! It is a dialog of the design system's, composed of what every dialog is
//! ([`crate::forms`]): a preference is its name, its control and the
//! sentence that says what it is for, over each other. Its holder numbers
//! it from a base of its own, defines what [`Shown::dialog`] answers and
//! hands it the reports of its widgets ([`Shown::event`]), which say what to
//! keep. **What is chosen is in force at once**: there is nothing to
//! accept, only a window to close.

use serde_json::{Map, Value, json};

use super::{Kind, Row, Section, listed_names};
use crate::forms;

/// How wide the list of the sections is.
const LIST_W: &str = "sidebar_w";
/// The widest a control is drawn with its name, so a word's choice does not
/// run the page.
const CONTROL_W: &str = "dialog_w";
/// Between a page's preferences, and around them.
const GAP: &str = "gap_xl";

/// A widget of the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Dialog,
    List,
    Pages,
    Close,
    /// What there is to say of section `0`'s last choice.
    Note(usize),
    /// The button that gives section `0`'s preferences back.
    Restore(usize),
    /// The control of a section's preference.
    Control(usize, usize),
    /// Button `2` of a preference.
    Button(usize, usize, usize),
    /// Name `2` of a preference that is several: its line, its field and the
    /// button that takes it out.
    Line(usize, usize, usize),
    Name(usize, usize, usize),
    Out(usize, usize, usize),
}

/// **What a hand asked in the window.**
#[derive(Clone, Debug, PartialEq)]
pub enum Said {
    /// Preference `key` is `value` now.
    Chosen { key: String, value: Value },
    /// Button `name` of preference `key` was pressed.
    Pressed { key: String, name: String },
    /// These preferences go back to what they were until chosen.
    Restored(Vec<String>),
    /// The window goes.
    Closed,
}

/// **What a report comes to**: the window's own widgets to correct, each
/// with its props, and what was asked, if anything was.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Change {
    pub set: Vec<(i32, Map<String, Value>)>,
    pub said: Option<Said>,
    /// The word the preferences it names are kept under, where that is not
    /// the window's own ([`Section::of`]); empty for its own.
    pub of: &'static str,
}

/// **The window, up**: the sections it shows, what each preference is and
/// the page it is on.
#[derive(Clone, Debug)]
pub struct Shown {
    sections: Vec<Section>,
    values: Vec<Vec<Value>>,
    /// What each section says of its last choice, or nothing.
    notes: Vec<String>,
    parts: Vec<Part>,
    page: usize,
    /// The name being typed, until its field is left: the text of [`Part::Name`].
    typed: Option<(usize, usize, usize, String)>,
    base: i32,
    /// How many nodes it holds past its parts, which no report names and
    /// the host still addresses: numbered after them.
    spare: usize,
}

impl Shown {
    /// **The window over `sections`**, each preference what `value` says,
    /// numbered from `base` ([`Shown::ids`] says how many), at the section
    /// named `at`, or the first.
    #[must_use]
    pub fn new(
        sections: &[Section],
        base: i32,
        at: Option<&str>,
        value: &dyn Fn(&Section, &Row) -> Value,
    ) -> Self {
        let mut parts = vec![Part::Dialog, Part::List, Part::Pages, Part::Close];
        for (s, section) in sections.iter().enumerate() {
            parts.push(Part::Restore(s));
            if !section.of.is_empty() {
                parts.push(Part::Note(s));
            }
            for (r, row) in section.rows().enumerate() {
                parts.push(Part::Control(s, r));
                parts.extend((0..row.buttons.len()).map(|b| Part::Button(s, r, b)));
                if let Kind::Names { most, .. } = &row.kind {
                    parts.extend((0..*most).flat_map(|i| {
                        [Part::Line(s, r, i), Part::Name(s, r, i), Part::Out(s, r, i)]
                    }));
                }
            }
        }
        let mut shown = Self {
            values: sections
                .iter()
                .map(|s| s.rows().map(|row| value(s, row)).collect())
                .collect(),
            page: at
                .and_then(|name| sections.iter().position(|s| s.name == name))
                .unwrap_or(0),
            notes: vec![String::new(); sections.len()],
            sections: sections.to_vec(),
            parts,
            typed: None,
            base,
            spare: 0,
        };
        shown.spare = unnumbered(&shown.drawn());
        shown
    }

    /// How many ids a window over `sections` takes.
    #[must_use]
    pub fn ids(sections: &[Section]) -> usize {
        let shown = Self::new(sections, 0, None, &|_, _| Value::Null);
        shown.parts.len() + shown.spare
    }

    /// The dialog's own id.
    #[must_use]
    pub fn id(&self) -> i32 {
        self.base
    }

    /// Every id it was numbered with.
    pub fn widgets(&self) -> impl Iterator<Item = i32> + use<> {
        (self.base..).take(self.parts.len() + self.spare)
    }

    /// Whether `widget` is one of its own.
    #[must_use]
    pub fn owns(&self, widget: i32) -> bool {
        widget
            .checked_sub(self.base)
            .and_then(|at| usize::try_from(at).ok())
            .is_some_and(|at| at < self.parts.len() + self.spare)
    }

    fn part(&self, widget: i32) -> Option<Part> {
        let at = usize::try_from(widget.checked_sub(self.base)?).ok()?;
        self.parts.get(at).copied()
    }

    fn at(&self, part: Part) -> i32 {
        let index = self.parts.iter().position(|p| *p == part).unwrap_or(0);
        self.base + i32::try_from(index).unwrap_or(0)
    }

    fn row(&self, section: usize, row: usize) -> Option<&Row> {
        self.sections.get(section)?.rows().nth(row)
    }

    /// **The window's dialog, up**, as a GuiDef node, every node of it
    /// numbered.
    #[must_use]
    pub fn dialog(&self) -> Value {
        let mut dialog = self.drawn();
        let next = self.base + i32::try_from(self.parts.len()).unwrap_or(0);
        forms::number(&mut dialog, next);
        dialog
    }

    /// The dialog, its parts numbered.
    fn drawn(&self) -> Value {
        let titles: Vec<&str> = self.sections.iter().map(|s| s.title.as_str()).collect();
        let pages: Vec<Value> = (0..self.sections.len()).map(|s| self.page(s)).collect();
        let list = json!({"type": "layout", "flow": "col", "w": LIST_W, "margin": 0, "gap": 0,
        "pack": true, "children": [
            {"type": "choice", "view": "list", "weight": 1, "id": self.at(Part::List),
                "options": titles, "index": self.page},
        ]});
        let pages = json!({"type": "layout", "flow": "stack", "weight": 1, "margin": 0,
            "id": self.at(Part::Pages), "index": self.page, "children": pages});
        json!({
            "id": self.at(Part::Dialog), "type": "layout", "modal": true, "large": true,
            "open": true, "title": super::TITLE, "flow": "col",
            "children": [
                {"type": "layout", "flow": "row", "weight": 1, "margin": 0, "gap": GAP,
                    "children": [list, {"type": "separator"}, pages]},
                forms::footer_of(&[json!({"id": self.at(Part::Close), "type": "button",
                    "label": "Close", "default": true, "variant": "outline"})]),
            ],
        })
    }

    /// One section's page: its groups, each headed where it has a title,
    /// and the button that gives its preferences back.
    fn page(&self, s: usize) -> Value {
        let mut children = Vec::new();
        let mut r = 0;
        for group in &self.sections[s].groups {
            if !group.title.is_empty() {
                if !children.is_empty() {
                    children.push(json!({"type": "separator"}));
                }
                children.push(crate::panels::part_heading(&group.title));
            }
            for row in &group.rows {
                children.push(self.field(s, r, row));
                r += 1;
            }
        }
        if !self.sections[s].of.is_empty() {
            let mut note = forms::help(self.noted(s));
            note["id"] = json!(self.at(Part::Note(s)));
            // over the rows, since the page is longer than a small window
            children.insert(0, note);
        }
        // what a page holds that a button changes has nothing to go back to
        if self.sections[s].rows().any(|row| !row.factory.is_null()) {
            children.push(forms::buttons(&[json!({"type": "button",
                "id": self.at(Part::Restore(s)), "label": "Restore defaults",
                "variant": "ghost"})]));
        }
        json!({"type": "plane", "flow": "col", "axis": "y", "zoom": false, "bars": true,
            "pack": true, "margin": 0, "gap": GAP, "children": children})
    }

    /// One preference: its name, its control, its sentence and its buttons.
    fn field(&self, s: usize, r: usize, row: &Row) -> Value {
        let id = self.at(Part::Control(s, r));
        // a path is read whole, under its name
        let path = row.kind == Kind::Path;
        let mut control = row.widget(id, &self.values[s][r], !path);
        let mut parts = Vec::new();
        if path {
            parts.push(forms::caption(&row.label));
        } else if row.kind != Kind::Switch {
            control["label_w"] = json!(forms::CAPTION_W);
            control["max_w"] = json!(CONTROL_W);
            control["anchor"] = json!("left");
        }
        parts.push(control);
        if let Kind::Names { most, .. } = &row.kind {
            parts.extend((0..*most).map(|i| self.line(s, r, i)));
        }
        if !row.help.is_empty() {
            parts.push(forms::help(&row.help));
        }
        if !row.buttons.is_empty() {
            let buttons: Vec<Value> = row
                .buttons
                .iter()
                .enumerate()
                .map(|(b, (_, words))| {
                    json!({"type": "button", "id": self.at(Part::Button(s, r, b)),
                        "label": words, "variant": "outline"})
                })
                .collect();
            parts.push(forms::buttons(&buttons));
        }
        forms::field(&parts)
    }

    /// Name `i` of a preference that is several, out of the page where there
    /// are fewer.
    fn line(&self, s: usize, r: usize, i: usize) -> Value {
        let names = listed_names(&self.values[s][r]);
        json!({"type": "layout", "flow": "row", "hug": true, "margin": 0,
        "gap": crate::closing::FOOTER_GAP, "max_w": CONTROL_W, "anchor": "left",
        "id": self.at(Part::Line(s, r, i)), "shown": u8::from(i < names.len()),
        "children": [
            {"type": "text", "id": self.at(Part::Name(s, r, i)), "weight": 1,
                "value": names.get(i).cloned().unwrap_or_default()},
            {"type": "button", "id": self.at(Part::Out(s, r, i)), "label": "Close port",
                "variant": "outline"},
        ]})
    }

    /// **What preference `r` of section `s` is shown by**: its control, and the
    /// lines of one that is several names.
    fn showing(&self, s: usize, r: usize) -> Vec<(i32, Map<String, Value>)> {
        let (Some(row), value) = (self.row(s, r), &self.values[s][r]) else {
            return Vec::new();
        };
        let mut set = vec![(self.at(Part::Control(s, r)), row.showing(value))];
        if let Kind::Names { most, .. } = &row.kind {
            let names = listed_names(value);
            for i in 0..*most {
                let prop = |key: &str, value: Value| Map::from_iter([(key.to_string(), value)]);
                let shown = json!(u8::from(i < names.len()));
                set.push((self.at(Part::Line(s, r, i)), prop("shown", shown)));
                if let Some(name) = names.get(i) {
                    set.push((self.at(Part::Name(s, r, i)), prop("value", json!(name))));
                }
            }
        }
        set
    }

    /// **The names of preference `r` of section `s` are `names`**, whose lines
    /// are corrected: one it does not take is put back as it was.
    fn renamed(&mut self, s: usize, r: usize, names: Value, change: &mut Change) {
        let taken = self
            .row(s, r)
            .and_then(|row| Some((row.key.clone(), row.accept(&names).ok()?)));
        if let Some((key, value)) = taken
            && value != self.values[s][r]
        {
            self.values[s][r] = value.clone();
            change.of = self.sections[s].of;
            change.said = Some(Said::Chosen { key, value });
        }
        change.set.extend(self.showing(s, r));
    }

    /// **The name being typed is the one it has now**: its field was left, or
    /// the window goes with it there. Nothing where none is.
    pub fn leave(&mut self) -> Option<Change> {
        let (s, r, i, text) = self.typed.take()?;
        let mut names = listed_names(&self.values[s][r]);
        *names.get_mut(i)? = text.trim().to_string();
        let mut change = Change::default();
        self.renamed(s, r, json!(names), &mut change);
        Some(change)
    }

    /// **A report of widget `widget`**, its `tag` and the `values` after it
    /// as every form reads them: a value alone is the tag. `None` for a
    /// widget of somebody else's.
    pub fn event(&mut self, widget: i32, tag: &str, values: &[Value]) -> Option<Change> {
        if !self.owns(widget) {
            return None;
        }
        let mut change = Change::default();
        // a node of its own that no report means anything of
        let Some(part) = self.part(widget) else {
            return Some(change);
        };
        if crate::turn::of_focus(tag, values) {
            let left = values.first().and_then(Value::as_f64) == Some(0.0);
            let left = left.then(|| self.leave()).flatten();
            return Some(left.unwrap_or(change));
        }
        // a control reports its value alone, which reads as the tag
        let value = values.first().cloned().unwrap_or_else(|| json!(tag));
        let clicked = tag == "click";
        if let Part::Restore(s) | Part::Control(s, _) | Part::Button(s, ..) = part {
            change.of = self.sections.get(s).map_or("", |section| section.of);
        }
        match part {
            Part::Dialog if tag == "cancel" => change.said = Some(Said::Closed),
            Part::Close if clicked => change.said = Some(Said::Closed),
            Part::List => {
                let index = value
                    .as_f64()
                    .or_else(|| value.as_str().and_then(|s| s.parse().ok()));
                if let Some(index) = index {
                    self.page = (index.max(0.0) as usize).min(self.sections.len() - 1);
                    let index = Map::from_iter([("index".to_string(), json!(self.page))]);
                    change.set.push((self.at(Part::Pages), index));
                }
            }
            Part::Restore(s) if clicked => {
                let keys = self.sections[s]
                    .rows()
                    .filter(|row| !row.factory.is_null())
                    .map(|row| row.key.clone())
                    .collect();
                change.said = Some(Said::Restored(keys));
            }
            Part::Name(s, r, i) => {
                let text = value
                    .as_str()
                    .map_or_else(|| tag.to_string(), str::to_string);
                self.typed = Some((s, r, i, text));
            }
            Part::Out(s, r, i) if clicked => {
                let mut names = listed_names(&self.values[s][r]);
                if i < names.len() {
                    names.remove(i);
                    self.renamed(s, r, json!(names), &mut change);
                }
            }
            Part::Control(s, r)
                if self
                    .row(s, r)
                    .is_some_and(|row| matches!(row.kind, Kind::Names { .. })) =>
            {
                let count = value.as_f64().or_else(|| value.as_str()?.parse().ok());
                let names = (self.row(s, r)).zip(count).map(|(row, count)| {
                    row.counted(&self.values[s][r], count.round().max(0.0) as usize)
                });
                if let Some(names) = names {
                    self.renamed(s, r, names, &mut change);
                }
            }
            Part::Control(s, r) => {
                if let Some(row) = self.row(s, r)
                    && let Some(value) = row.read(&value)
                {
                    let key = row.key.clone();
                    self.values[s][r] = value.clone();
                    change.said = Some(Said::Chosen { key, value });
                }
            }
            Part::Button(s, r, b) if clicked => {
                change.said = self.row(s, r).and_then(|row| {
                    Some(Said::Pressed {
                        key: row.key.clone(),
                        name: row.buttons.get(b)?.0.clone(),
                    })
                });
            }
            _ => {}
        }
        Some(change)
    }

    /// **The preferences are what `value` says now**, whoever changed them:
    /// the controls to correct.
    pub fn refresh(
        &mut self,
        value: &dyn Fn(&Section, &Row) -> Value,
    ) -> Vec<(i32, Map<String, Value>)> {
        let mut set = Vec::new();
        for s in 0..self.sections.len() {
            for r in 0..self.values[s].len() {
                let Some(row) = self.row(s, r) else { continue };
                let now = value(&self.sections[s], row);
                if super::same(&now, &self.values[s][r]) {
                    continue;
                }
                self.values[s][r] = now;
                set.extend(self.showing(s, r));
            }
        }
        set
    }
}

impl Shown {
    /// What stands over the rows of section `s`: what is said of its last
    /// choice, or what there is to know of it.
    fn noted(&self, s: usize) -> &str {
        match self.notes[s].as_str() {
            "" => self.sections[s].about,
            said => said,
        }
    }

    /// **What there is to say of the last choice kept under `of`**: why it
    /// was not taken, or nothing.
    pub fn note(&mut self, of: &str, text: &str) -> Vec<(i32, Map<String, Value>)> {
        let mut set = Vec::new();
        for s in 0..self.sections.len() {
            if self.sections[s].of == of && !of.is_empty() && self.notes[s] != text {
                self.notes[s] = text.to_string();
                let said = Map::from_iter([("text".to_string(), json!(self.noted(s)))]);
                set.push((self.at(Part::Note(s)), said));
            }
        }
        set
    }

    /// **The names found for preference `key`** kept under `of`
    /// ([`super::Kind::Named`]): its control offers them.
    pub fn offer(
        &mut self,
        of: &str,
        key: &str,
        names: &[String],
    ) -> Vec<(i32, Map<String, Value>)> {
        let mut set = Vec::new();
        for s in 0..self.sections.len() {
            if self.sections[s].of != of {
                continue;
            }
            for r in 0..self.values[s].len() {
                let rows = self.sections[s].groups.iter_mut().flat_map(|g| &mut g.rows);
                let Some(row) = rows.into_iter().nth(r).filter(|row| row.key == key) else {
                    continue;
                };
                row.kind = Kind::Named(names.to_vec());
                let props = row.showing(&self.values[s][r]);
                set.push((self.at(Part::Control(s, r)), props));
            }
        }
        set
    }
}

/// How many nodes of `tree` have no id.
fn unnumbered(tree: &Value) -> usize {
    usize::from(tree.get("id").is_none())
        + tree["children"]
            .as_array()
            .map_or(0, |children| children.iter().map(unnumbered).sum())
}
