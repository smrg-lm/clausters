//! **The audio editor's dialogs**: a new file's shape, the path a file is
//! saved under and then its bit depth, the file to open and the question
//! unsaved work asks -- forms of the shared mechanism ([`crate::forms`]).
//! The host's file dialog chooses where and which kind; the kind's
//! parameter, the depth, is asked after it.

use crate::kinds::{FLOAT, FORMATS};
use clausters_core::dsp::dither::Dither;
use std::collections::BTreeMap;

use crate::forms::{self, FileRequest, Spec};

/// **One of the forms.**
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    /// A file not written yet: at what rate, how many channels, in which
    /// bit depth -- the one it is saved in. It has no samples: what it
    /// holds, the edits put there.
    New,
    /// The path the take is written to, from now on: the host's file
    /// dialog.
    SaveAs,
    /// **The bit depth it is written in**, asked once the path is chosen.
    Depth,
    /// Files to open in this editor, chosen in the host's chooser.
    Open,
    /// **Whether to save the file in focus before it goes**: the window has
    /// it in view, so the question names it by showing it.
    Close,
    /// **Whether to save over a file that would lose something by it**
    /// ([`crate::on_disk`]): another name, or over it all the same.
    Over,
    /// **Which to keep of a file another program changed while the window
    /// had unsaved work in it** ([`crate::on_disk::CHANGED`]): the file read
    /// again, or this window's under another name.
    Changed,
    /// **Whether what is gone from the disk is saved again**
    /// ([`crate::on_disk::GONE_FILES`]), or left as it is.
    Gone,
    /// By how many decibels the selection is raised, or lowered.
    Gain,
    /// Where the loudest sample of the selection goes, in decibels.
    Normalize,
    /// **Which channels each channel of the take is made of**, a grid of
    /// ticks: another order, fewer of them or more.
    Matrix,
    /// The sample rate the take is taken to.
    Resample,
    /// The bit depth its samples are taken to, and the dither.
    Convert,
}

/// What the close form asks.
pub const UNSAVED: &str = "This file has changes that are not saved.";

impl Spec for Form {
    fn prefix(self) -> &'static str {
        match self {
            Form::New => "new",
            Form::SaveAs => "file",
            Form::Depth => "depth",
            Form::Open => "open",
            Form::Close => "close",
            Form::Over => "over",
            Form::Changed => "changed",
            Form::Gone => "gone",
            Form::Gain => "gain",
            Form::Normalize => "normalize",
            Form::Matrix => "matrix",
            Form::Resample => "resample",
            Form::Convert => "convert",
        }
    }

    fn title(self) -> &'static str {
        match self {
            Form::New => "New",
            Form::SaveAs => "Save as",
            Form::Depth => "File format",
            Form::Open => "Open",
            Form::Close => "Close",
            Form::Over => crate::closing::OVER.title,
            Form::Changed => crate::on_disk::CHANGED.title,
            Form::Gone => crate::on_disk::GONE_FILES.title,
            Form::Gain => "Gain",
            Form::Normalize => "Normalize",
            Form::Matrix => "Channel matrix",
            Form::Resample => "Resample",
            Form::Convert => "Convert bit depth",
        }
    }

    fn fields(self) -> Vec<(&'static str, &'static str)> {
        match self {
            Form::New => vec![
                ("rate", "Sample rate (Hz)"),
                ("channels", "Channels"),
                ("format", "Bit depth"),
            ],
            Form::Depth => vec![
                ("rate", "Sample rate (Hz)"),
                ("format", "Bit depth"),
                (DITHER, "Dither (16 and 8-bit)"),
            ],
            Form::Convert => {
                vec![("format", "Bit depth"), (DITHER, "Dither (16 and 8-bit)")]
            }
            Form::Resample => vec![("rate", "Sample rate (Hz)")],
            Form::Gain => vec![(DB, "Gain (dB), below 0 to lower")],
            Form::Normalize => vec![(DB, "Peak (dB), 0 for full scale")],
            Form::SaveAs
            | Form::Open
            | Form::Close
            | Form::Over
            | Form::Changed
            | Form::Gone
            | Form::Matrix => Vec::new(),
        }
    }

    fn grid(self) -> Option<forms::Grid> {
        (self == Form::Matrix).then_some(forms::Grid {
            help: "Each row is a channel of the result: the average of the channels ticked \
                   in it. Empty rows at the end are left out.",
            row: "Channel",
        })
    }

    fn question(self) -> Option<(crate::closing::Question<'static>, &'static str)> {
        match self {
            Form::Close => Some((crate::closing::UNSAVED, UNSAVED)),
            Form::Over => Some((crate::closing::OVER, "")),
            Form::Changed => Some((crate::on_disk::CHANGED, "")),
            Form::Gone => Some((crate::on_disk::GONE_FILES, "")),
            _ => None,
        }
    }

    /// A file's bit depth is chosen among those a file is written in, as
    /// it is made and as it is saved as another.
    fn options(self, name: &str) -> Option<&'static [&'static str]> {
        match (self, name) {
            (Form::New | Form::Depth | Form::Convert, "format") => Some(&FORMAT_NAMES),
            (Form::Depth | Form::Convert, DITHER) => Some(&crate::kinds::DITHER_WORDS),
            _ => None,
        }
    }

    /// Only 16 and 8 bits take a dither.
    fn needs(self, name: &str) -> Option<(&'static str, &'static [&'static str])> {
        (name == DITHER).then_some(("format", &[FORMATS[4].0, FORMATS[5].0]))
    }

    /// The files to open are chosen in the host's file dialog, where Ctrl
    /// and Shift select several, and the file to save as in it too.
    fn file(self) -> Option<FileRequest> {
        match self {
            Form::Open => Some(FileRequest::open(AUDIO, true)),
            Form::SaveAs => Some(FileRequest::save(WRITES)),
            Form::New
            | Form::Depth
            | Form::Close
            | Form::Over
            | Form::Changed
            | Form::Gone
            | Form::Gain
            | Form::Normalize
            | Form::Matrix
            | Form::Resample
            | Form::Convert => None,
        }
    }

    fn accept(self) -> &'static str {
        match self {
            Form::Open => "Open",
            Form::SaveAs | Form::Depth => "Save",
            Form::New
            | Form::Close
            | Form::Over
            | Form::Changed
            | Form::Gone
            | Form::Gain
            | Form::Normalize
            | Form::Matrix
            | Form::Resample
            | Form::Convert => "OK",
        }
    }
}

/// The kinds of file an audio editor opens and writes, and the one it
/// writes a take as ([`crate::kinds`]).
pub use crate::kinds::{AUDIO, AUDIO_WRITES as WRITES, WAV};

/// The field of the forms that ask for a level.
pub const DB: &str = "db";

/// Why `format` is none a file is written in.
#[must_use]
pub fn not_written(format: &str) -> String {
    let names: Vec<&str> = FORMATS.iter().map(|(_, f)| *f).collect();
    format!("'{format}' is not a sample format ({})", names.join(", "))
}

/// The field of what a depth is rounded with.
pub const DITHER: &str = "dither";

/// **The dither the form `open` chose**, none where its depth takes none.
#[must_use]
pub fn chosen_dither(open: &Open) -> Dither {
    match open.asks(DITHER) {
        true => crate::kinds::dither_of(open.value(DITHER)),
        false => Dither::None,
    }
}

/// **What a save as writes, as the form `open` chose it**: the depth, the
/// rate and the dither.
///
/// # Errors
/// When no depth is chosen, or the rate typed is none.
pub fn chosen(open: &Open) -> Result<(&'static str, f64, Dither), String> {
    Ok((chosen_format(open)?, typed_rate(open)?, chosen_dither(open)))
}

/// **What a form of a depth opens on**: `format` and `dither`.
#[must_use]
pub fn depth_of(format: &str, dither: Dither) -> BTreeMap<String, String> {
    [
        ("format", format_name(format)),
        (DITHER, crate::kinds::dither_word(dither)),
    ]
    .map(|(name, value)| (name.to_string(), value.to_string()))
    .into()
}

/// **The rate typed in `open`**, in whole hertz.
///
/// # Errors
/// When it is no whole number from 1.
pub fn typed_rate(open: &Open) -> Result<f64, String> {
    // a file states its rate in whole hertz, any of them
    let typed = open.value("rate").trim().replace(',', ".");
    (typed.parse::<u32>().ok())
        .filter(|r| *r >= 1)
        .map(f64::from)
        .ok_or_else(|| format!("a rate is a whole number of hertz from 1, not {typed:?}"))
}

/// What the bit-depth field shows for [`FLOAT`].
const FLOAT_NAME: &str = FORMATS[1].0;

/// What the bit-depth field shows, in the order of [`FORMATS`].
const FORMAT_NAMES: [&str; 6] = [
    FORMATS[0].0,
    FORMATS[1].0,
    FORMATS[2].0,
    FORMATS[3].0,
    FORMATS[4].0,
    FORMATS[5].0,
];

/// **Whether a file is written in `format`**, a save's name of it.
#[must_use]
pub fn writes(format: &str) -> bool {
    FORMATS.iter().any(|(_, f)| *f == format)
}

/// **The depth a file stored in `format` is saved in**: its own where a
/// file is written in it; for integers of another width (a 20-bit FLAC),
/// the narrowest integers that hold them; 32-bit float for a file that
/// states none (a lossy one).
#[must_use]
pub fn saved_format(format: Option<&str>) -> &'static str {
    let Some(format) = format else {
        return FLOAT;
    };
    if let Some((_, f)) = FORMATS.iter().find(|(_, f)| *f == format) {
        return f;
    }
    let width = |f: &str| f.strip_prefix("int").and_then(|b| b.parse::<u32>().ok());
    match width(format) {
        Some(bits) => FORMATS
            .iter()
            .rev()
            .map(|(_, f)| *f)
            .find(|f| width(f).is_some_and(|w| w >= bits))
            .unwrap_or(FLOAT),
        None => FLOAT,
    }
}

/// **The words the bit-depth field shows for `format`**, a save's name of
/// it -- 32-bit float for one it does not write.
#[must_use]
pub fn format_name(format: &str) -> &'static str {
    FORMATS
        .iter()
        .find(|(_, f)| *f == format)
        .map_or(FLOAT_NAME, |(name, _)| name)
}

/// **The sample format the bit-depth field of `open` chose**, as a save
/// names it -- or why it holds none a file is written in.
///
/// # Errors
/// When the field holds no depth of [`FORMATS`].
pub fn chosen_format(open: &Open) -> Result<&'static str, String> {
    FORMATS
        .iter()
        .find(|(name, _)| *name == open.value("format").trim())
        .map(|(_, format)| *format)
        .ok_or_else(|| {
            format!(
                "a file is written in {}, not {:?}",
                FORMAT_NAMES.join(", "),
                open.value("format")
            )
        })
}

/// **How many rows and columns the channel matrix has over a take of
/// `channels`**: one of each a channel, and a second row for a mono one, which
/// is made stereo by it. `None` for a take of more than it has room for.
#[must_use]
pub fn matrix_of(channels: u32) -> Option<(usize, usize)> {
    let channels = channels as usize;
    (channels <= forms::GRID).then(|| (channels.max(2), channels))
}

/// **What the matrix opens on**: each channel made of itself.
#[must_use]
pub fn as_it_is((rows, columns): (usize, usize)) -> BTreeMap<String, String> {
    (0..rows)
        .flat_map(|row| (0..columns).map(move |column| (row, column)))
        .map(|(row, column)| {
            let on = u8::from(row == column).to_string();
            (forms::cell(row, column), on)
        })
        .collect()
}

/// **The matrix `open` was ticked as**: a row of gains for each channel of
/// the result, several channels of the take averaged as a mix of them is, so
/// that it never clips. Rows with nothing ticked are silent, and those at the
/// end are left out.
///
/// # Errors
/// When nothing is ticked.
pub fn ticked(open: &Open, (rows, columns): (usize, usize)) -> Result<Vec<Vec<f64>>, String> {
    let mut made: Vec<Vec<f64>> = (0..rows)
        .map(|row| {
            let on: Vec<bool> = (0..columns)
                .map(|column| open.value(&forms::cell(row, column)) == "1")
                .collect();
            let gain = 1.0 / on.iter().filter(|on| **on).count().max(1) as f64;
            on.into_iter()
                .map(|on| f64::from(u8::from(on)) * gain)
                .collect()
        })
        .collect();
    while made.last().is_some_and(|row| row.iter().all(|g| *g == 0.0)) {
        made.pop();
    }
    match made.is_empty() {
        true => Err("tick the channels the take is made of".into()),
        false => Ok(made),
    }
}

/// The forms the window holds, in the order of their pages.
const FORMS: [Form; 13] = [
    Form::New,
    Form::SaveAs,
    Form::Open,
    Form::Close,
    Form::Depth,
    Form::Over,
    Form::Changed,
    Form::Gone,
    Form::Gain,
    Form::Normalize,
    Form::Matrix,
    Form::Resample,
    Form::Convert,
];

/// **Every widget of the dialogs, by name**, for a caller to number.
#[must_use]
pub fn names() -> Vec<String> {
    forms::names(&FORMS)
}

/// The forms the window holds, in the order of their pages.
#[must_use]
pub fn forms() -> &'static [Form] {
    &FORMS
}

/// **The window's dialogs**, held whole ([`forms::Dialogs`]).
pub type Dialogs = forms::Dialogs<Form>;

/// **A form that is up**: which, and what its fields hold as they are typed.
pub type Open = forms::Open<Form>;

/// **The new-file form, opening on the shape of the file in the window**:
/// its rate, its channels and its bit depth (`format`, as a save names it).
#[must_use]
pub fn new_of(channels: u32, rate: f64, format: &str) -> BTreeMap<String, String> {
    [
        ("rate", format!("{}", rate.round() as i64)),
        ("channels", channels.to_string()),
        ("format", format_name(format).to_string()),
    ]
    .into_iter()
    .map(|(name, value)| (name.to_string(), value))
    .collect()
}

/// **The shape a new file is**, read from what the form holds: channels,
/// rate and the bit depth it is saved in -- or why a field is not what it
/// can be. It has no frames: a new file holds no samples until an edit
/// puts them there.
///
/// # Errors
/// When the channels or the rate are not a whole number from 1, or the depth is none a file is written in.
pub fn new_shape(open: &Open) -> Result<(u32, f64, &'static str), String> {
    let number = |name: &str| open.value(name).trim().replace(',', ".");
    let channels = number("channels")
        .parse::<u32>()
        .ok()
        .filter(|c| *c >= 1)
        .ok_or_else(|| {
            format!(
                "channels are a whole number from 1, not {:?}",
                number("channels")
            )
        })?;
    let rate = typed_rate(open)?;
    let format = chosen_format(open)?;
    Ok((channels, rate, format))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn ids() -> forms::Ids {
        names()
            .into_iter()
            .enumerate()
            .map(|(i, name)| (name, 300 + i as i32))
            .collect()
    }

    /// **The verbs that open a form end in an ellipsis, and only they**: a
    /// menu entry says it asks for more before it acts, and one that acts at
    /// once (a panel shown, a view chosen) does not.
    #[test]
    fn the_verbs_that_open_a_form_end_in_an_ellipsis() {
        use clausters_editing::verbs::{AUDIO, WINDOW};
        let asks: Vec<&str> = WINDOW
            .iter()
            .chain(AUDIO)
            // the preferences are the host's window, and none of its forms
            .filter(|v| v.name != crate::preferences::VERB)
            .filter_map(|v| v.label.strip_suffix("..."))
            .collect();
        // the close form asks, and no verb opens it; the depth is asked
        // after a Save as
        let titles: Vec<&str> = FORMS
            .iter()
            .filter(|f| {
                !matches!(
                    **f,
                    Form::Close | Form::Depth | Form::Over | Form::Changed | Form::Gone
                )
            })
            .map(|f| f.title())
            .collect();
        assert_eq!(asks.len(), titles.len(), "{asks:?}");
        for title in titles {
            assert!(asks.contains(&title), "{title} opens a form");
        }
    }

    #[test]
    fn the_forms_are_dialogs_held_closed() {
        let ids = ids();
        let held = forms::dialogs(&FORMS, &ids).expect("numbered");
        assert_eq!(
            held.len(),
            13,
            "a new file, a save, an open, the close form, the depth, the one over a file, \
             the ones of a file changed on disk and of files gone, the gain, the normalize, the channel \
             matrix, the resample and the bit depth converted to"
        );
        let of = |name: &str| held.iter().find(|d| d["id"] == ids[name]).unwrap();
        assert_eq!(of("new")["title"], "New");
        assert_eq!(of("depth")["title"], "File format");
        assert!(
            held.iter()
                .filter(|d| d["modal"] == true)
                .all(|d| d["open"] == false),
            "none is up"
        );
        // the open and the save are the host's file dialog
        let open = of("open");
        assert_eq!(open["type"], "file_dialog");
        assert_eq!(open["mode"], "open");
        assert_eq!(open["multiple"], true);
        assert!(open["kinds"].to_string().contains("flac"));
        let save = of("file");
        assert_eq!(save["mode"], "save");
        assert_eq!(save["kinds"], json!([["WAV", ["wav", "wave"]]]));
        let open = Open::new(Form::Depth, BTreeMap::new());
        assert_eq!(
            open.shown(&ids).last(),
            Some(&(ids["depth"], json!({"open": 1})))
        );
    }

    /// **A dither is asked of 16 and 8 bits alone**: the field is disabled
    /// while another depth is chosen, as the depth changes, and what it held
    /// is not taken then.
    #[test]
    fn a_dither_is_asked_of_the_depths_that_take_one() {
        let ids = ids();
        for form in [Form::Depth, Form::Convert] {
            let field = ids[&format!("{}:{DITHER}", forms::Spec::prefix(form))];
            let mut up = forms::Dialogs::default();
            up.ids.extend(ids.clone());
            let shown = up.open(form, depth_of("int24", Dither::Shaped));
            let enabled = |said: &[(i32, serde_json::Value)]| {
                (said.iter().rev())
                    .find_map(|(id, props)| (*id == field).then(|| props["enabled"].clone()))
            };
            assert_eq!(enabled(&shown), Some(json!(false)));
            assert_eq!(chosen_dither(up.up().unwrap()), Dither::None);
            for (index, takes) in [(4, true), (1, false), (5, true)] {
                let name = format!("{}:format", forms::Spec::prefix(form));
                up.read(&name, &index.to_string(), &[]).expect("a depth");
                let said = up.follow("format");
                assert_eq!(
                    enabled(&said),
                    Some(json!(takes)),
                    "{}",
                    FORMAT_NAMES[index]
                );
                let taken = chosen_dither(up.up().unwrap());
                assert_eq!(taken == Dither::Shaped, takes);
            }
        }
    }

    /// **A new file is read from its three fields** -- its rate, its
    /// channels and its bit depth -- and has no length to ask: it holds no
    /// samples until an edit puts them there.
    #[test]
    fn a_new_file_is_read_from_its_three_fields() {
        assert_eq!(
            Form::New.fields().iter().map(|f| f.0).collect::<Vec<_>>(),
            ["rate", "channels", "format"]
        );
        // the bit depth is chosen, as it is after a Save as
        let depths = Some(
            &[
                "64-bit float",
                "32-bit float",
                "32-bit",
                "24-bit",
                "16-bit",
                "8-bit",
            ][..],
        );
        assert_eq!(Form::New.options("format"), depths);
        assert_eq!(Form::Depth.options("format"), depths);
        let mut open = Open::new(Form::New, new_of(2, 44_100.0, "int24"));
        assert_eq!(new_shape(&open), Ok((2, 44_100.0, "int24")));
        // any whole rate, and only a whole one: a file states it in hertz
        open.values.insert("rate".into(), "551".into());
        open.values.insert("format".into(), "16-bit".into());
        assert_eq!(new_shape(&open), Ok((2, 551.0, "int16")));
        open.values.insert("format".into(), "8-bit".into());
        assert_eq!(new_shape(&open), Ok((2, 551.0, "int8")));
        open.values.insert("rate".into(), "22050,5".into());
        assert!(new_shape(&open).is_err());
        open.values.insert("rate".into(), "551".into());
        open.values.insert("format".into(), "12-bit".into());
        assert!(new_shape(&open).is_err());
        open.values.insert("format".into(), "32-bit float".into());
        open.values.insert("channels".into(), "0".into());
        assert!(new_shape(&open).is_err());
        open.values.insert("channels".into(), "1".into());
        open.values.insert("rate".into(), "fast".into());
        assert!(new_shape(&open).is_err());
    }

    /// **A file is saved in the depth it stores**, every depth a file is
    /// read in being one it is written in: integers of a width no file is
    /// written in go to the narrowest that hold them, and a file that
    /// states no depth (a lossy one) to 32-bit float.
    #[test]
    fn a_file_is_saved_in_the_depth_it_stores() {
        for (_, format) in FORMATS {
            assert_eq!(saved_format(Some(format)), format);
            assert!(writes(format));
        }
        assert_eq!(saved_format(Some("int20")), "int24");
        assert_eq!(saved_format(Some("int12")), "int16");
        assert_eq!(saved_format(Some("int4")), "int8");
        assert_eq!(saved_format(Some("int48")), FLOAT);
        assert_eq!(saved_format(None), FLOAT);
        assert_eq!(format_name("ulaw"), "32-bit float");
    }
}
