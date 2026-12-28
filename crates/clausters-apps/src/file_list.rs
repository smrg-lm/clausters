//! **A list of sound files**: the one view an application lists the files
//! it holds in, as a `table`.
//!
//! A row is a file: a mark, its name, how many regions read it and its
//! shape -- the rate, the depth, the channels and the length, as the
//! field's Info column says them. A list is derived from this one by its
//! properties ([`List`]): which of those columns it shows, whether several
//! rows are selected at once, and whether its rows give a carry of the
//! application's kind when dragged. The audio editor's list of its open
//! files shows the mark and the name; the multitrack's sources show them
//! all and are dragged onto the tracks. None of them finds a row by a name
//! typed over it: a letter there is the window's shortcut.

use clausters_core::timing::counting;
use serde_json::{Value, json};

/// How wide the mark column is.
pub const MARK_W: &str = "control_h";

/// **What a file is shaped like**, as its Info column says it.
#[derive(Clone, Debug, PartialEq)]
pub struct Shape {
    /// Its rate.
    pub rate: f64,
    /// Its sample format, as a save names it (`int24`, `float`), where it
    /// is known.
    pub format: Option<String>,
    /// Its channels.
    pub channels: u32,
    /// Its frames.
    pub frames: u64,
}

impl Shape {
    /// **The Info column's text**: `48 kHz 24-bit stereo 1:02.500`.
    pub fn info(&self) -> String {
        let mut parts = vec![rate(self.rate)];
        if let Some(depth) = self.format.as_deref().and_then(depth) {
            parts.push(depth.to_string());
        }
        parts.push(channels(self.channels));
        parts.push(duration(self.frames, self.rate));
        parts.join(" ")
    }
}

/// A rate as the field writes it: `48 kHz`, `44.1 kHz`.
pub fn rate(rate: f64) -> String {
    let khz = rate / 1000.0;
    if (khz - khz.round()).abs() < 1e-9 {
        format!("{} kHz", khz.round() as i64)
    } else {
        format!("{} kHz", (khz * 1000.0).round() / 1000.0)
    }
}

/// The depth a sample format names, as the bit-depth field shows it.
pub fn depth(format: &str) -> Option<&'static str> {
    crate::kinds::FORMATS
        .iter()
        .find(|(_, name)| *name == format || (format == "float32" && *name == "float"))
        .map(|(shown, _)| *shown)
}

/// A count of channels as words: mono, stereo, `N ch`.
pub fn channels(channels: u32) -> String {
    match channels {
        1 => "mono".into(),
        2 => "stereo".into(),
        n => format!("{n} ch"),
    }
}

/// A length in frames at `rate` as minutes, seconds and milliseconds,
/// hours in front past one.
pub fn duration(frames: u64, rate: f64) -> String {
    let secs = if rate > 0.0 {
        frames as f64 / rate
    } else {
        0.0
    };
    counting::clock(secs, 3, true)
}

/// **One file of a list.**
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    /// What a choice of the row names: the application's own identity of
    /// the file.
    pub key: Value,
    /// Its mark: the transport's play sign, or what says it is outside or
    /// missing; empty for none.
    pub mark: String,
    /// Its name.
    pub name: String,
    /// How many regions read it, for a list that counts them.
    pub used: Option<usize>,
    /// Its shape, where it is known.
    pub shape: Option<Shape>,
    /// What a drag of it carries, for a list whose rows give a carry.
    pub item: Value,
}

/// A column a list may show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Column {
    /// The mark.
    Mark,
    /// The name, under the list's title.
    Name,
    /// How many regions read the file.
    Used,
    /// The file's shape.
    Info,
}

/// **The properties a list is derived with.**
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct List<'a> {
    /// The table's name in the window.
    pub name: &'a str,
    /// The title of the name column.
    pub title: &'a str,
    /// The columns, in order.
    pub columns: &'a [Column],
    /// Whether several rows are selected at once.
    pub multiple: bool,
    /// The kind of carry a drag of rows gives, and the icon it is shown
    /// by; `None` for rows that stay where they are.
    pub carry: Option<(&'a str, &'a str)>,
    /// **The files a drop on the list takes** ([`crate::kinds::takes`]),
    /// whose owner hears `"dropped"`; none takes nothing.
    pub takes: &'a [crate::forms::FileType],
    /// **The application whose menus its secondary button opens**
    /// ([`crate::chrome::file_list_menus`]): over a row, what is done with the
    /// files chosen, and over the rest of the list, with the list.
    pub menus: Option<crate::chrome::App>,
    /// **Whether Delete, with the keys on the list, is about the rows chosen**,
    /// whose owner hears `"delete"`. Not where the list chooses which file the
    /// window works on, whose keys stay that file's.
    pub deletes: bool,
}

impl List<'_> {
    /// The columns as the table states them.
    fn columns(&self) -> Vec<Value> {
        self.columns
            .iter()
            .map(|column| match column {
                Column::Mark => json!({"title": "", "w": MARK_W}),
                Column::Name => json!(self.title),
                Column::Used => json!({"title": "Used", "w": "fit"}),
                Column::Info => json!("Info"),
            })
            .collect()
    }

    /// The rows' cells.
    fn cells(&self, rows: &[Row]) -> Vec<Value> {
        rows.iter()
            .map(|row| {
                let cells: Vec<Value> = self
                    .columns
                    .iter()
                    .map(|column| match column {
                        Column::Mark => json!(row.mark),
                        Column::Name => json!(row.name),
                        Column::Used => json!(row.used.map(|n| n.to_string()).unwrap_or_default()),
                        Column::Info => {
                            json!(row.shape.as_ref().map(Shape::info).unwrap_or_default())
                        }
                    })
                    .collect();
                Value::Array(cells)
            })
            .collect()
    }

    /// What a drag of the rows carries, when they give one.
    fn carry(&self, rows: &[Row]) -> Value {
        match self.carry {
            Some((kind, icon)) => {
                let name = self
                    .columns
                    .iter()
                    .position(|c| *c == Column::Name)
                    .unwrap_or(0);
                let items: Vec<Value> = rows.iter().map(|row| row.item.clone()).collect();
                json!({"kind": kind, "icon": icon, "name": name, "items": items})
            }
            None => Value::Null,
        }
    }

    /// **What the list is corrected with**: its rows, the ones selected and
    /// what they carry.
    pub fn props(&self, rows: &[Row], selected: &[usize]) -> Value {
        let mut props = json!({"rows": self.cells(rows), "selected": selected});
        if self.carry.is_some() {
            props["carry"] = self.carry(rows);
        }
        props
    }

    /// **The list as a `table`**, numbered `id`.
    pub fn table(&self, id: i32, rows: &[Row], selected: &[usize]) -> Value {
        let mut table = json!({"type": "table", "id": id, "name": self.name,
            "columns": self.columns(), "rows": self.cells(rows), "selected": selected,
            "multiple": self.multiple, "type_ahead": false});
        if self.carry.is_some() {
            table["carry"] = self.carry(rows);
        }
        if !self.takes.is_empty() {
            table["takes"] = crate::kinds::takes(self.takes);
        }
        if self.deletes {
            table["deletes"] = json!(1);
        }
        if let Some(app) = self.menus {
            let (item, list) = crate::chrome::file_list_menus(app);
            table["item_menu"] = item;
            table["list_menu"] = list;
        }
        table
    }
}

/// **The rows a choice of the table names**, by their indices.
pub fn chosen<'a>(rows: &'a [Row], args: &[Value]) -> Vec<&'a Row> {
    args.iter()
        .filter_map(Value::as_u64)
        .filter_map(|i| rows.get(i as usize))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// **A file's shape reads as the field's Info column does.**
    #[test]
    fn a_shape_reads_as_the_info_column() {
        let shape = Shape {
            rate: 44_100.0,
            format: Some("int24".into()),
            channels: 2,
            frames: 44_100 * 62 + 22_050,
        };
        assert_eq!(shape.info(), "44.1 kHz 24-bit stereo 1:02.500");
        let long = Shape {
            rate: 48_000.0,
            format: None,
            channels: 6,
            frames: 48_000 * 3_725,
        };
        assert_eq!(long.info(), "48 kHz 6 ch 1:02:05.000");
    }

    /// **A list is derived by its properties**: the columns it shows, and
    /// the carry its rows give with an item each.
    #[test]
    fn a_list_is_derived_by_its_properties() {
        let rows = vec![Row {
            key: json!(4),
            mark: String::new(),
            name: "one.wav".into(),
            used: Some(2),
            shape: Some(Shape {
                rate: 48_000.0,
                format: Some("float".into()),
                channels: 1,
                frames: 48_000,
            }),
            item: json!({"source": 4}),
        }];
        let plain = List {
            name: "files",
            title: "Files",
            columns: &[Column::Mark, Column::Name],
            multiple: false,
            carry: None,
            takes: &[],
            menus: None,
            deletes: false,
        };
        assert_eq!(
            plain.table(20, &rows, &[0]),
            json!({"type": "table", "id": 20, "name": "files",
                "columns": [{"title": "", "w": MARK_W}, "Files"],
                "rows": [["", "one.wav"]], "selected": [0], "multiple": false,
                "type_ahead": false})
        );
        let sources = List {
            name: "sources",
            title: "Name",
            columns: &[Column::Mark, Column::Name, Column::Used, Column::Info],
            multiple: true,
            carry: Some(("sources", "music")),
            takes: &[],
            menus: Some(crate::chrome::App::Multitrack),
            deletes: true,
        };
        let table = sources.table(21, &rows, &[]);
        let first = |menu: &str| table[menu][0]["verb"].clone();
        assert_eq!(first("item_menu"), "place_sources");
        assert_eq!(table["list_menu"][0]["label"], "Import");
        let props = sources.props(&rows, &[]);
        assert_eq!(
            props["rows"][0],
            json!(["", "one.wav", "2", "48 kHz 32-bit float mono 0:01.000"])
        );
        assert_eq!(props["carry"]["items"], json!([{"source": 4}]));
        assert_eq!(props["carry"]["name"], 1);
    }
}
