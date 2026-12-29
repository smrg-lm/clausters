//! **The inspector**: what a sound file is, shown under an editor's list
//! of its files -- the audio editor's and the multitrack's alike.
//!
//! It is one panel ([`crate::panels::parted`]), the spectrogram's settings'
//! kind, of two parts. **File**: the name and the path, the container and
//! the sample format, the channels, the rate, the frames and the length,
//! the size on disk and the tags its header holds -- read when the file is
//! chosen, from the header alone. **Statistics**: asked for, as the
//! field's Statistics command is, since they read the whole file -- by an
//! *Analyze statistics* button at the panel's head, where no File table
//! however long pushes it out of view, and once a measure has run
//! (`clausters_core::analysis::statistics`) per channel the lowest and the
//! highest sample, the peak, the true peak, the DC offset and the average
//! RMS, and for the file its loudness. Nothing is computed here but how a
//! number is written.
//!
//! Its widgets are the window's, named by [`names`] and numbered by the
//! caller with the dialogs'; a window that numbered none has no inspector.

use clausters_core::analysis::statistics::{Report, db, db_aes17};
use clausters_editing::conversation::Correction;
use serde_json::{Value, json};

use crate::file_list::{self, Shape};

/// What its widgets' names start with.
pub const PREFIX: &str = "inspector";
/// The table of what the file is.
pub const FILE: &str = "inspector:file";
/// The table of its statistics.
pub const STATISTICS: &str = "inspector:statistics";
/// The button that asks for them.
pub const ANALYZE: &str = "inspector:analyze";

/// **Every widget of the inspector, by name**, for a caller to number.
#[must_use]
pub fn names() -> Vec<String> {
    [FILE, STATISTICS, ANALYZE].map(str::to_string).to_vec()
}

/// **What a file's header said when it was read**, for a file the core
/// cannot read the header of itself -- a compressed one: its codec, its
/// sample format and its tags.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Said {
    /// Its codec, as the probe names it (`mp3`, `flac`).
    pub codec: Option<String>,
    /// Its sample format, where it states one.
    pub sample_format: Option<String>,
    /// Its tags, named.
    pub tags: Vec<(String, String)>,
}

impl Said {
    /// What a caller handed over: `codec`, `sample_format` and `tags`
    /// (`[[name, value], ...]`) of `facts`.
    pub fn read(facts: &Value) -> Said {
        Said {
            codec: facts["codec"].as_str().map(str::to_string),
            sample_format: facts["sample_format"].as_str().map(str::to_string),
            tags: tags_of(&facts["tags"]),
        }
    }
}

/// Tags off the wire, `[[name, value], ...]`.
pub fn tags_of(tags: &Value) -> Vec<(String, String)> {
    tags.as_array()
        .map(|tags| {
            tags.iter()
                .filter_map(|tag| {
                    Some((
                        tag.get(0)?.as_str()?.to_string(),
                        tag.get(1)?.as_str()?.to_string(),
                    ))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// **What a file is**, as the inspector shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Inspected {
    /// Its name.
    pub name: String,
    /// Where it is; `None` for a file not written yet.
    pub path: Option<String>,
    /// Its container or codec, as the field names it (`WAV`, `MP3`).
    pub container: String,
    /// Its shape.
    pub shape: Shape,
    /// Its size on disk, where it is on one.
    pub size: Option<u64>,
    /// Its tags.
    pub tags: Vec<(String, String)>,
    /// Whether it is missing from where it should be.
    pub missing: bool,
}

/// **The name the field gives a container or a codec**: the kind of file
/// it is among the ones an audio editor opens, else the name in capitals.
pub(crate) fn container_name(codec: &str) -> String {
    let codec = codec.to_lowercase();
    crate::kinds::AUDIO
        .iter()
        .find(|kind| kind.extensions.contains(&codec.as_str()))
        .map_or_else(|| codec.to_uppercase(), |kind| kind.name.to_string())
}

impl Inspected {
    /// **The file at `path`, read from its header**, called `name`: the
    /// core reads a PCM file's (WAV, W64, RF64) and its tags; for any other
    /// `said` is what its header said, and `shape` the take's.
    pub fn read(path: Option<&str>, name: &str, shape: Shape, said: Option<&Said>) -> Inspected {
        let size = path.and_then(|p| {
            clausters_core::platform::files::metadata(p)
                .ok()
                .map(|m| m.len)
        });
        let missing = path.is_some() && size.is_none();
        let layout = path.and_then(|p| clausters_core::formats::pcm::Layout::open(p).ok());
        match (layout, said) {
            (Some(layout), _) => Inspected {
                name: name.to_string(),
                path: path.map(str::to_string),
                container: container_name(match layout.container {
                    clausters_core::formats::pcm::Container::Wav => "wav",
                    clausters_core::formats::pcm::Container::W64 => "w64",
                    clausters_core::formats::pcm::Container::Rf64 => "rf64",
                }),
                shape: Shape {
                    rate: layout.sample_rate,
                    format: Some(layout.encoding.name().to_string()),
                    channels: layout.channels as u32,
                    frames: layout.frames,
                },
                size,
                tags: clausters_core::formats::pcm::tags(&layout.path),
                missing,
            },
            (None, said) => Inspected {
                name: name.to_string(),
                path: path.map(str::to_string),
                container: said
                    .and_then(|s| s.codec.as_deref())
                    .map_or_else(String::new, container_name),
                shape: Shape {
                    format: said
                        .and_then(|s| s.sample_format.clone())
                        .or(shape.format.clone()),
                    ..shape
                },
                size,
                tags: said.map(|s| s.tags.clone()).unwrap_or_default(),
                missing,
            },
        }
    }

    /// **What a client reads of it**: `file_info`'s answer.
    pub fn json(&self) -> Value {
        let seconds = if self.shape.rate > 0.0 {
            self.shape.frames as f64 / self.shape.rate
        } else {
            0.0
        };
        json!({
            "name": self.name,
            "path": self.path,
            "container": self.container,
            "sample_format": self.shape.format,
            "channels": self.shape.channels,
            "rate": self.shape.rate,
            "frames": self.shape.frames,
            "seconds": seconds,
            "size": self.size,
            "tags": self.tags.iter().map(|(k, v)| json!([k, v])).collect::<Vec<_>>(),
            "missing": self.missing,
        })
    }

    /// The File table's rows.
    fn rows(&self) -> Vec<Value> {
        let mut rows = vec![json!(["Name", self.name])];
        if let Some(path) = &self.path {
            rows.push(json!(["Path", path]));
        }
        if self.missing {
            rows.push(json!(["", "Missing"]));
        }
        if !self.container.is_empty() {
            rows.push(json!(["Format", self.container]));
        }
        if let Some(depth) = self.shape.format.as_deref().and_then(file_list::depth) {
            rows.push(json!(["Sample format", depth]));
        }
        rows.push(json!([
            "Channels",
            format!(
                "{} ({})",
                self.shape.channels,
                file_list::channels(self.shape.channels)
            )
        ]));
        rows.push(json!(["Sample rate", format!("{} Hz", self.shape.rate)]));
        rows.push(json!(["Frames", self.shape.frames.to_string()]));
        rows.push(json!([
            "Duration",
            file_list::duration(self.shape.frames, self.shape.rate)
        ]));
        if let Some(size) = self.size {
            rows.push(json!(["Size", bytes(size)]));
        }
        rows.extend(self.tags.iter().map(|(k, v)| json!([k, v])));
        rows
    }
}

/// A size in bytes as the field writes it.
fn bytes(size: u64) -> String {
    let units = ["bytes", "KB", "MB", "GB", "TB"];
    let mut value = size as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit + 1 < units.len() {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{size} bytes")
    } else {
        format!("{value:.1} {}", units[unit])
    }
}

/// A level in dB, two decimals; minus infinity as such.
pub(crate) fn decibels(value: f64, unit: &str) -> String {
    if value.is_finite() {
        format!("{value:.2} {unit}")
    } else {
        format!("-inf {unit}")
    }
}

/// **The Statistics table's rows**: per channel, then the loudness; none
/// when no measure has run over what is shown.
fn statistics_rows(report: Option<&Report>) -> Vec<Value> {
    let Some(report) = report else {
        return Vec::new();
    };
    let several = report.channels.len() > 1;
    let mut rows = Vec::new();
    for (c, channel) in report.channels.iter().enumerate() {
        let name = |field: &str| {
            if several {
                format!("{field} ({})", c + 1)
            } else {
                field.to_string()
            }
        };
        let dc_percent = channel.dc_offset * 100.0;
        rows.extend([
            json!([
                name("Min sample"),
                decibels(db(f64::from(channel.min)), "dB")
            ]),
            json!([
                name("Max sample"),
                decibels(db(f64::from(channel.max)), "dB")
            ]),
            json!([name("Peak"), decibels(db(f64::from(channel.peak)), "dBFS")]),
            json!([
                name("True peak"),
                decibels(db(f64::from(channel.true_peak)), "dBTP")
            ]),
            json!([
                name("DC offset"),
                format!(
                    "{dc_percent:.3} % ({})",
                    decibels(db(channel.dc_offset), "dB")
                )
            ]),
            json!([name("Average RMS"), decibels(db_aes17(channel.rms), "dB")]),
        ]);
    }
    if let Some(loudness) = report.loudness {
        rows.extend([
            json!(["Integrated", decibels(loudness.integrated, "LUFS")]),
            json!(["Range", format!("{:.1} LU", loudness.range)]),
            json!(["Max momentary", decibels(loudness.momentary_max, "LUFS")]),
            json!(["Max short-term", decibels(loudness.short_term_max, "LUFS")]),
        ]);
    }
    rows
}

/// The columns of the inspector's tables: the field, then its value.
fn columns() -> Value {
    json!([{"title": "", "w": "caption_w"}, ""])
}

/// A table of fields and their values, as tall as its rows.
pub(crate) fn table(id: i32, name: &str, rows: Vec<Value>) -> Value {
    json!({"type": "table", "id": id, "name": name, "fit": true,
        "columns": columns(), "rows": rows})
}

/// **What the inspector shows**: a file, and its statistics when a measure
/// ran over it as it is.
#[derive(Clone, Copy, Debug, Default)]
pub struct Shown<'a> {
    /// The file chosen, if any is.
    pub file: Option<&'a Inspected>,
    /// Its statistics, when they were measured.
    pub report: Option<&'a Report>,
}

/// **The inspector's panel**, its widgets numbered by `ids`; `None` when
/// the caller numbered none.
pub fn panel(ids: &crate::forms::Ids, shown: Shown<'_>) -> Option<Value> {
    let (file, statistics, analyze) = (*ids.get(FILE)?, *ids.get(STATISTICS)?, *ids.get(ANALYZE)?);
    let file_rows = shown.file.map(Inspected::rows).unwrap_or_default();
    let button = json!({"type": "button", "id": analyze, "name": ANALYZE,
        "label": "Analyze statistics", "enabled": shown.file.is_some()});
    let contents = crate::panels::parted(vec![
        // the head: in view whatever the File table holds
        ("", vec![button]),
        ("File", vec![table(file, FILE, file_rows)]),
        (
            "Statistics",
            vec![table(statistics, STATISTICS, statistics_rows(shown.report))],
        ),
    ])?;
    // scrolled on its own, under the list that takes what it leaves
    Some(
        json!({"type": "plane", "flow": "col", "axis": "y", "zoom": false, "bars": true,
        "margin": crate::panels::MARGIN, "pack": true, "children": contents}),
    )
}

/// **What the inspector is corrected with** when what it shows changes.
pub fn corrections(ids: &crate::forms::Ids, shown: Shown<'_>) -> Vec<Correction> {
    let mut out = Vec::new();
    if let Some(&id) = ids.get(FILE) {
        out.push(Correction {
            widget: i64::from(id),
            props: json!({"rows": shown.file.map(Inspected::rows).unwrap_or_default()}),
        });
    }
    if let Some(&id) = ids.get(STATISTICS) {
        out.push(Correction {
            widget: i64::from(id),
            props: json!({"rows": statistics_rows(shown.report)}),
        });
    }
    if let Some(&id) = ids.get(ANALYZE) {
        out.push(Correction {
            widget: i64::from(id),
            props: json!({"enabled": shown.file.is_some()}),
        });
    }
    out
}

/// **The list and the inspector under it**, as one column on the left of
/// the work: the list takes what the inspector leaves, and a divider
/// between them moves, which stays where the hand left it when the window is
/// composed again.
pub fn under(list: Value, inspector: Option<Value>) -> Value {
    match inspector {
        None => list,
        Some(mut inspector) => {
            let mut list = list;
            list["weight"] = json!(1);
            // each keeps its side of the divider, under the name it has
            // already where it has one
            for (part, name) in [(&mut list, "list"), (&mut inspector, "inspector")] {
                if part.get("remember").is_none() {
                    part["remember"] = json!(format!("list-inspector:{name}"));
                }
            }
            json!({"type": "layout", "flow": "col", "margin": 0, "split": true,
                "children": [list, inspector]})
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids() -> crate::forms::Ids {
        names()
            .into_iter()
            .enumerate()
            .map(|(i, n)| (n, 30 + i as i32))
            .collect()
    }

    /// **A WAV is read from its header**: its format, depth, shape, size
    /// and tags; a compressed file is what its header said.
    #[test]
    fn a_file_is_read_from_its_header() {
        let dir = std::env::temp_dir().join(format!("clausters-inspector-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let wav = dir.join("tone.wav").to_string_lossy().into_owned();
        let mut w =
            clausters_core::formats::pcm::Writer::create(&wav, 2, 48_000.0, "int24").unwrap();
        w.write(&[0.0; 96_000]).unwrap();
        w.finalize().unwrap();
        let shape = Shape {
            rate: 1.0,
            format: None,
            channels: 1,
            frames: 1,
        };
        let read = Inspected::read(Some(&wav), "tone.wav", shape.clone(), None);
        assert_eq!(read.container, "WAV");
        assert_eq!(read.shape.format.as_deref(), Some("int24"));
        assert_eq!((read.shape.channels, read.shape.frames), (2, 48_000));
        assert!(read.size.unwrap() > 288_000);
        let rows = read.rows();
        assert!(rows.contains(&json!(["Sample format", "24-bit"])));
        assert!(rows.contains(&json!(["Duration", "0:01.000"])));
        let said = Said {
            codec: Some("mp3".into()),
            sample_format: None,
            tags: vec![("Track title".into(), "Song".into())],
        };
        let mp3 = Inspected::read(Some("/nowhere/song.mp3"), "song.mp3", shape, Some(&said));
        assert_eq!(mp3.container, "MP3");
        assert!(mp3.missing);
        assert_eq!(mp3.json()["tags"], json!([["Track title", "Song"]]));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// **The panel is numbered by its caller** and shows the statistics
    /// once measured, its button at its head, off with no file.
    #[test]
    fn the_panel_shows_what_was_measured() {
        assert!(panel(&crate::forms::Ids::new(), Shown::default()).is_none());
        let mut fold = clausters_core::analysis::statistics::Statistics::new(1, 48_000.0);
        fold.push(&[0.5, -0.5].repeat(24_000));
        let report = fold.finish();
        let file = Inspected {
            name: "a".into(),
            path: None,
            container: "WAV".into(),
            shape: Shape {
                rate: 48_000.0,
                format: None,
                channels: 1,
                frames: 48_000,
            },
            size: None,
            tags: Vec::new(),
            missing: false,
        };
        let shown = Shown {
            file: Some(&file),
            report: Some(&report),
        };
        let parts = crate::panels::parts_of(
            panel(&ids(), shown).unwrap()["children"]
                .as_array()
                .unwrap(),
        );
        // the button heads the panel, above a File table of any length
        assert_eq!(parts[0].0, "");
        assert_eq!(parts[0].1[0]["name"], ANALYZE);
        assert_eq!(parts[2].0, "Statistics");
        let rows = parts[2].1[0]["rows"].as_array().unwrap().clone();
        assert!(rows.contains(&json!(["Peak", "-6.02 dBFS"])), "{rows:?}");
        assert!(
            rows.contains(&json!(["Average RMS", "-3.01 dB"])),
            "{rows:?}"
        );
        let none = corrections(&ids(), Shown::default());
        assert_eq!(none[1].props["rows"], json!([]));
        assert_eq!(none[2].props["enabled"], false);
    }
}
