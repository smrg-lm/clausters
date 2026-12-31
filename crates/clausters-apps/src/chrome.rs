//! **The chrome of the audio, multitrack and notes editors**: the menu
//! bar and the toolbar, in one vocabulary. The score editor builds its own
//! bar of its notation's menus, and takes from here its File menu, its
//! transport and the words of every verb the tables name.
//!
//! The three applications share most of what a hand asks of them, so they
//! share its words: a verb names the same act in every window -- `cut` is a
//! cut of samples, of boxes or of notes, whichever the window holds -- and an
//! entry or a tool names the verb and nothing else. The host performs a verb
//! it knows on what the window's focus is on (or the window's `main` view),
//! and hands the owner what it does not; so a menu entry, its key and its tool
//! are one command, and none of them is written twice.
//!
//! **The common vocabulary**, every one of them the host's or the history's:
//!
//! | Verb | What it does |
//! |---|---|
//! | `undo`, `redo` | a walk through the history |
//! | `cut`, `copy`, `paste`, `delete` | the clipboard over what is selected |
//! | `select_all` | everything the view holds, selected |
//! | `view_all` | the whole extent in view |
//! | `play` | play, or stop and go back to the position cursor |
//! | `pause` | the play tool: play, or pause where it stands |
//! | `stop` | stop, and go back to the position cursor |
//! | `to_start`, `to_end` | the position cursor to either end |
//! | `loop` | the loop switch |
//! | `snap` | the snap-to-grid switch (not the audio editor's) |
//! | `close` | the window, asked first where something would be lost |
//! | `keys` | the window's keys |
//!
//! **What each adds**: the audio editor `save`, `mix` (a paste that adds)
//! and its processes (`reverse`, the gain curve and the choice of the body
//! the hand edits), under a Process menu of its own;
//! the multitrack and the roll `split`, `join` and `quantize`; the
//! multitrack, the roll and the score where a pass ends (`stop_at_end`, the
//! transport's end switch); the multitrack
//! the rows' own commands (`add_track`, `reset_heights`, `compact_tracks`),
//! how its boxes of samples are
//! drawn (`view_wave`, `view_spectrogram`), and `save` where the window is the work's
//! only holder. A curve's window is no application's and has none of this:
//! it is the curve's view alone (`crate::points::editor`).
//!
//! What has a gesture and no meaning without one -- moving a box, trimming
//! it, drawing a curve -- is the hand's, and is in no menu. What is about one
//! thing under the pointer -- which of a clip's curves are shown -- is the
//! element's own context menu, not the bar's.
//!
//! The menus follow the order audio programs keep: File, Edit, View,
//! Transport, the application's own (Process, Track), Help.

use clausters_document::history::GO_TO_STATE;
use serde_json::{Map, Value, json};

use clausters_editing::verbs::{self, ActionState, ActionTarget, PasteTarget, Verb};

use crate::forms::{self, FileType};

/// Which application a chrome is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum App {
    /// The audio editor, over a take.
    Audio,
    /// The multitrack editor.
    Multitrack,
    /// The notes editor, over a roll.
    Notes,
}

/// **The edit tools' icons**, by the name the host carries them under:
/// the roll's tools (the pointer, the pencil, the eraser, the scissors and
/// the stretch), which its pointer is drawn from too, the snap switch, and
/// the audio editor's clipboard.
const POINTER: &str = "mouse-pointer-2";
const PENCIL: &str = "pencil";
const ERASER: &str = "eraser";
const SCISSORS: &str = "scissors";
const STRETCH: &str = "unfold-horizontal";
const SNAP: &str = "magnet";
const CUT: &str = "scissors";
const COPY: &str = "copy";
const PASTE: &str = "clipboard-paste";
const DELETE: &str = "trash";

/// **What a drag over the audio editor's spectrogram is**: each tool's verb
/// with its icon.
const SPECTROGRAM_TOOLS: [(&str, &str); 4] = [
    ("tool_time", "text-cursor"),
    ("tool_box", "square-dashed"),
    ("tool_lasso", "lasso"),
    ("tool_brush", "brush"),
];

/// **The views' zoom, on every application's bar**: each verb with its icon,
/// the time's and the vertical's.
const ZOOM: [(&str, &str); 4] = [
    ("zoom_time_out", "zoom-out"),
    ("zoom_time_in", "zoom-in"),
    ("zoom_height_out", "fold-vertical"),
    ("zoom_height_in", "unfold-vertical"),
];

/// The host's own symbols the tools use.
pub(crate) const PLAY: &str = "\u{25B6}";

/// The verbs `app` adds to the window's: where its entries and tools find
/// their words.
fn scope(app: App) -> &'static [Verb] {
    match app {
        App::Multitrack => verbs::MULTITRACK,
        App::Audio => verbs::AUDIO,
        App::Notes => verbs::NOTES,
    }
}

/// A menu entry: the verb, in the words the verb table gives it.
fn entry(app: App, verb: &str) -> Value {
    word(scope(app), verb)
}

fn sub(label: &str, entries: Vec<Value>) -> Value {
    json!({"label": label, "menu": entries})
}

/// **The Ruler submenu**: the units, then the timecodes at each standard
/// frame rate in a submenu of their own.
fn ruler_menu(app: App) -> Value {
    sub("Ruler", ruler_units(app))
}

/// The Ruler submenu's entries.
fn ruler_units(app: App) -> Vec<Value> {
    let (units, timecodes) = crate::ruler::VERBS.split_at(crate::ruler::TIMECODE);
    let mut entries: Vec<Value> = units.iter().map(|(v, _)| entry(app, v)).collect();
    entries.push(sub(
        "Timecode",
        timecodes.iter().map(|(v, _)| entry(app, v)).collect(),
    ));
    entries
}

/// **The Follow submenu**: how the views follow the playing cursor.
fn follow_menu(app: App) -> Value {
    sub(
        "Follow",
        crate::follow::VERBS
            .iter()
            .map(|(v, _)| entry(app, v))
            .collect(),
    )
}

/// **The menus a time ruler's secondary button opens**, after its own
/// entries (`docs/app-behavior.md`, "A context menu is its item's"): the
/// bar's View > Ruler, its Follow and Zoom to fit (`ruler_menu`), and over a
/// section of the multitrack's, the bar's verbs over one section
/// (`span_menu`), which act on the section the menu was opened over. The
/// strip's props.
#[must_use]
pub fn ruler_menus(app: App) -> Map<String, Value> {
    let mut ruler = ruler_units(app);
    ruler.extend([sep(), follow_menu(app), entry(app, "view_all")]);
    let mut out = Map::new();
    out.insert("ruler_menu".into(), verbs::titled(Value::Array(ruler)));
    if app == App::Multitrack {
        out.insert(
            "span_menu".into(),
            verbs::titled(Value::Array(section_verbs(app))),
        );
    }
    out
}

/// The verbs over one section: a copy of it at the position cursor, and its
/// deletion.
fn section_verbs(app: App) -> Vec<Value> {
    ["copy_section", "delete_section"]
        .map(|v| entry(app, v))
        .to_vec()
}

/// **The Amplitude ruler submenu's entries**: what a value ruler counts an
/// amplitude in.
fn amplitude_units(app: App) -> Vec<Value> {
    crate::ruler::VALUE_VERBS
        .iter()
        .map(|(v, _)| entry(app, v))
        .collect()
}

/// **The Frequency scale submenu's entries**: the spectrogram's axis, by the
/// names its settings give it.
fn frequency_scales(app: App) -> Vec<Value> {
    crate::ruler::SCALE_VERBS
        .iter()
        .map(|(v, _)| entry(app, v))
        .collect()
}

/// **The menu a value ruler's secondary button opens**
/// (`docs/app-behavior.md`, "A context menu is its item's"), by what it
/// rules: the bar's View > Amplitude ruler over a waveform, its Frequency
/// scale and the spectrogram's settings over a spectrogram, and over any the
/// bar's vertical zoom and Zoom to fit. The ruler's `item_menu` prop.
#[must_use]
pub fn value_ruler_menu(app: App, rules: crate::ruler::Rules) -> Value {
    use crate::ruler::Rules;
    let mut menu = match rules {
        Rules::Amplitude => amplitude_units(app),
        Rules::Frequency => {
            let mut scales = frequency_scales(app);
            scales.extend([sep(), entry(app, "toggle_panel:spectrogram_settings")]);
            scales
        }
        Rules::Curve => Vec::new(),
    };
    if !menu.is_empty() {
        menu.push(sep());
    }
    menu.extend(["zoom_height_in", "zoom_height_out", "view_all"].map(|v| entry(app, v)));
    verbs::titled(Value::Array(menu))
}

fn sep() -> Value {
    json!("-")
}

/// **What a window's File menu holds.** Every application's File menu is
/// built here, the score's and the code editor's with the others', so its
/// section on the window's file is the same section everywhere, in one
/// order and in the verb table's words:
///
/// | | |
/// |---|---|
/// | the file | New, Open..., Open Recent (the files of its kinds used recently, which the host lists), Close File |
/// | its writing | Save, Save As... |
/// | the application's own | each group between separators: a page's setup, an export, a conversion |
/// | what it starts as | Preferences... |
/// | the window | Close, or the program's Quit |
///
/// What a window does not have is left out rather than disabled: a roll a
/// client holds writes no file.
pub struct File<'a> {
    /// The verbs whose words the entries take: the application's scope,
    /// and the window's under it.
    pub scope: &'a [Verb],
    /// Whether the window has a file of its own: New, Open, Close File.
    pub files: bool,
    /// **What else it opens**, each group between separators: after the
    /// files' opening and before the saving, so what opens stays together
    /// (the code editor's projects).
    pub opens: Vec<Vec<Value>>,
    /// Whether it writes its work itself: Save and Save As.
    pub saves: bool,
    /// **The kinds of file its Open opens**, whose files used recently its
    /// Open Recent lists: the host keeps them and fills the entry as the
    /// menu opens (its `recent`, the kinds' extensions).
    pub recent: Option<&'a [FileType]>,
    /// The verb that lets go of the file in view: `close_file`, or a tab's.
    pub close_file: &'a str,
    /// Whether the files it has are in a page's own storage, which nothing
    /// else manages: the entry that opens it then, a group of its own.
    pub storage: bool,
    /// The application's own entries, each group between separators.
    pub own: Vec<Vec<Value>>,
    /// What ends the menu: the window's `close`, by default.
    pub last: Vec<Value>,
}

impl<'a> File<'a> {
    /// A File menu with nothing but the window's close, in `scope`'s words.
    #[must_use]
    pub fn new(scope: &'a [Verb]) -> Self {
        File {
            scope,
            files: false,
            opens: Vec::new(),
            saves: false,
            recent: None,
            close_file: "close_file",
            storage: !clausters_core::platform::files::STORAGE_IS_THE_DISK,
            own: Vec::new(),
            last: vec![word(scope, "close")],
        }
    }
}

/// **The verbs a window with no file open takes**, in every application:
/// what makes or opens one, the storage, the keys' sheet, the look and the
/// close. The rest refuse with why.
pub const NEEDS_NO_FILE: &[&str] = &[
    "new_file",
    "open_file",
    OPEN_RECENT,
    "opfs",
    "keys",
    // the look is the host's, chosen for every window whatever it holds
    "theme_light",
    "theme_dark",
    "theme_system",
    "theme_toggle",
    // and so are the application's preferences
    crate::preferences::VERB,
    "close",
];

/// What a window with no file open says where its contents would be.
pub const NO_FILE: &str = "No file is open. New and Open are in the File menu.";

/// **What stands for the contents of a window with no file open**, under the
/// id `widget` they would have: a line that says so, which takes the files of
/// `kinds` the contents would.
pub fn nothing_open(widget: i32, kinds: &[crate::forms::FileType]) -> Value {
    json!({"type": "label", "id": widget, "text": NO_FILE, "align": "center",
        "weight": 1.0, "takes": crate::kinds::takes(kinds)})
}

/// **Whether what a window reported is one of [`NEEDS_NO_FILE`]**: `args` as
/// `/gui_event` carries them, `<id> <seq> <version> ["menu"] <verb>`.
#[must_use]
pub fn needs_no_file(args: &[Value]) -> bool {
    let word = |at: usize| args.get(at).and_then(Value::as_str);
    let verb = match word(3) {
        Some(crate::turn::MENU) => word(4),
        verb => verb,
    };
    verb.is_some_and(|verb| NEEDS_NO_FILE.contains(&verb))
}

/// What a pick of a file of Open Recent reports, with the file's path.
pub use clausters_editing::verbs::OPEN_RECENT;

/// **The file a pick of Open Recent asks to open**: its path, when the
/// event's `args` are that pick -- `<id> <seq> <version> ["menu"]
/// "open_recent" <path>`, the `"menu"` read as the verb or not.
#[must_use]
pub fn recent_pick(args: &[Value]) -> Option<String> {
    let at = (3..5).find(|&i| args.get(i).and_then(Value::as_str) == Some(OPEN_RECENT))?;
    args.get(at + 1)
        .and_then(Value::as_str)
        .filter(|path| !path.is_empty())
        .map(str::to_string)
}

/// **The kinds of file `app`'s Open opens**, which its Open Recent lists.
fn opens(app: App) -> Option<&'static [FileType]> {
    match app {
        App::Audio => Some(crate::kinds::AUDIO),
        App::Multitrack => Some(crate::kinds::MULTITRACKS),
        App::Notes => Some(crate::kinds::ROLLS),
    }
}

/// An entry of `scope`'s: the verb, in the words the table gives it there.
#[must_use]
pub fn word(scope: &[Verb], verb: &str) -> Value {
    json!({"label": verbs::label(scope, verb), "verb": verb})
}

/// **The look's verbs**: light, dark, the system's and the switch between
/// the first two. The host performs them itself and no application hears
/// them.
pub const LOOK: [&str; 4] = ["theme_light", "theme_dark", "theme_system", "theme_toggle"];

/// **The Theme submenu every window's View menu ends with**: light, dark or
/// the system's, the host's choice in every window, which the host shows
/// checked as the list opens.
#[must_use]
pub fn theme_menu() -> Value {
    sub(
        "Theme",
        LOOK[..3].iter().map(|v| word(verbs::WINDOW, v)).collect(),
    )
}

/// **The File menu** ([`File`]), as an entry of the bar.
#[must_use]
pub fn file_menu(file: &File<'_>) -> Value {
    let word = |verb: &str| word(file.scope, verb);
    let mut groups: Vec<Vec<Value>> = Vec::new();
    if file.files {
        let mut group = vec![word("new_file"), word("open_file")];
        if let Some(kinds) = file.recent {
            group.push(json!({
                "label": "Open recent",
                "verb": OPEN_RECENT,
                "recent": forms::extensions(kinds),
            }));
        }
        group.push(word(file.close_file));
        groups.push(group);
    }
    groups.extend(file.opens.iter().cloned());
    if file.saves {
        groups.push(vec![word("save"), word("save_as")]);
    }
    if file.storage {
        groups.push(vec![word("opfs")]);
    }
    groups.extend(file.own.iter().cloned());
    // **the application's preferences**, which the host shows
    groups.push(vec![word(crate::preferences::VERB)]);
    groups.push(file.last.clone());
    let mut entries = Vec::new();
    for group in groups.into_iter().filter(|g| !g.is_empty()) {
        if !entries.is_empty() {
            entries.push(sep());
        }
        entries.extend(group);
    }
    sub("File", entries)
}

/// **The menu bar**, as the window's `menu` value, its labels in header
/// capitalization (`verbs::titled`). `files` says whether the window has a
/// document of its own -- File has New, Open... and Close File then, whoever
/// holds it: only a view of another window's document has none -- and
/// `saves` whether it writes its work itself -- File has Save then.
#[must_use]
pub fn menu(app: App, files: bool, saves: bool) -> Value {
    verbs::titled(entries(app, files, saves))
}

/// **The multitrack's Track menu**: the verbs over the tracks held -- what
/// a track is and holds, how it is linked and soloed, its timebase, its
/// automation and its take lanes -- then the timeline's sections and the
/// mixer's snapshots, and the templates. `midi` is where its notes come in and
/// go out, which a track's own menu has at its top ([`track_midi`]).
fn track_menu(app: App, midi: Vec<Value>) -> Vec<Value> {
    let mut menu = vec![
        entry(app, "add_track"),
        entry(app, "add_notes_track"),
        entry(app, "add_notes"),
        sep(),
        entry(app, "add_bus"),
        entry(app, "make_group"),
        entry(app, "make_folder"),
        entry(app, "set_folder"),
        entry(app, "folder_sum"),
        entry(app, "folder_view"),
        entry(app, "measure_sum"),
        entry(app, "fold"),
        sep(),
        entry(app, "hide_tracks"),
        entry(app, "show_every_track"),
        sep(),
        entry(app, "make_link"),
        entry(app, "make_vca"),
        entry(app, "quick_link"),
        sep(),
        entry(app, "solo_exclusive"),
        sep(),
        sub(
            "Timebase",
            vec![
                entry(app, "track_timebase_time"),
                entry(app, "track_timebase_beats"),
                entry(app, "track_timebase_stretched"),
            ],
        ),
        sub(
            "Automation",
            [
                "automation_off",
                "automation_read",
                "automation_touch",
                "automation_latch",
                "automation_write",
                "automation_trim",
            ]
            .map(|v| entry(app, v))
            .to_vec(),
        ),
        entry(app, "arm"),
        entry(app, "record_safe"),
        entry(app, "monitor"),
        entry(app, "record_inputs"),
    ];
    menu.extend(midi);
    menu.extend([
        sep(),
        sub("Curves", curve_verbs(app)),
        sub("Take lanes", lane_verbs(app)),
        sep(),
        sub("Sections", {
            let mut sections = vec![entry(app, "add_section")];
            sections.extend(section_verbs(app));
            sections.push(entry(app, "play_chain"));
            sections.push(entry(app, "flatten_chain"));
            sections
        }),
        sub(
            "Snapshots",
            ["take_snapshot", "recall_snapshot"]
                .map(|v| entry(app, v))
                .to_vec(),
        ),
        sep(),
        entry(app, "save_template"),
        entry(app, "add_from_template"),
    ]);
    menu
}

/// **Where a track's notes come in and go out**: the MIDI inputs and outputs
/// there are, and the program's own ports.
fn track_midi(app: App) -> Vec<Value> {
    let mut midi = vec![crate::transport::midi_inputs(scope(app))];
    midi.extend(crate::transport::midi_outputs(scope(app)));
    midi
}

/// The Track menu's Curves: the verbs over the curves shown on the tracks
/// held.
fn curve_verbs(app: App) -> Vec<Value> {
    [
        "curve_enable",
        "curve_arm",
        "curve_remove",
        "add_trim",
        "coalesce_trims",
        "make_curve_region",
        "copy_curve_regions",
        "link_curve_regions",
        "unlink_curve_regions",
        "dissolve_curve_regions",
    ]
    .map(|v| entry(app, v))
    .to_vec()
}

/// The Track menu's Take lanes: the verbs over the take lanes of the
/// tracks held.
fn lane_verbs(app: App) -> Vec<Value> {
    [
        "play_lane",
        "next_alternate",
        "explode_lanes",
        "collapse_tracks",
        "crop_to_comp",
        "show_lanes",
    ]
    .map(|v| entry(app, v))
    .to_vec()
}

/// **The verbs over the time range**, as the bar spreads them over its
/// Transport, Edit, View, Region and Track menus: it played or looped, cut,
/// copied or deleted, time taken out or put in, kept alone, made a section
/// or a curve region, and the boxes held trimmed to it or filled across it.
fn area_verbs(app: App) -> Vec<Value> {
    let entries = |verbs: &[&str]| verbs.iter().map(|v| entry(app, v)).collect::<Vec<_>>();
    let mut menu = entries(&["play", "loop", "view_selection"]);
    menu.push(sep());
    menu.extend(entries(&["cut", "copy", "delete"]));
    menu.push(sep());
    menu.extend(entries(&["delete_time", "insert_time", "crop"]));
    menu.push(sep());
    menu.extend(entries(&["add_notes", "add_section", "make_curve_region"]));
    menu.push(sep());
    menu.extend(entries(&["trim_to_range", "fill"]));
    menu
}

/// **The menus of the multitrack's items**, which the secondary button
/// opens over one, held: over a box, the Edit menu's verbs over what is held
/// and the Region menu; over a track, a group or a folder, where its notes come
/// in and go out, what of the Edit menu acts on a track, a paste onto it and
/// its deletion, and the Track menu, after its Take lanes over a take lane and
/// its Curves over an automation row; over the time range, the verbs over
/// it -- the bar's own lists, in its words, so the
/// two never differ (`docs/app-behavior.md`, "A context menu is its
/// item's"). The multitrack widget's `box_menu`, `track_menu`, `lane_menu`,
/// `curve_menu` and `area_menu` props.
#[must_use]
pub fn item_menus(app: App) -> Map<String, Value> {
    let mut out = Map::new();
    let mut of_box = selection_verbs(app);
    of_box.push(sep());
    of_box.extend(region_menu(app));
    out.insert("box_menu".into(), verbs::titled(Value::Array(of_box)));
    // over a fade of a box, that fade's shapes before what is its box's
    for (prop, title, side) in FADES {
        let shapes = vec![sub(title, fade_shapes(app, side))];
        out.insert(prop.into(), verbs::titled(Value::Array(shapes)));
    }
    let mut of_track = track_midi(app);
    of_track.extend([sep(), entry(app, "paste"), entry(app, "delete"), sep()]);
    of_track.extend(track_menu(app, Vec::new()));
    out.insert("track_menu".into(), verbs::titled(Value::Array(of_track)));
    out.insert(
        "lane_menu".into(),
        verbs::titled(Value::Array(lane_verbs(app))),
    );
    out.insert(
        "curve_menu".into(),
        verbs::titled(Value::Array(curve_verbs(app))),
    );
    out.insert(
        "area_menu".into(),
        verbs::titled(Value::Array(area_verbs(app))),
    );
    out
}

/// **The two fades of a box**, by the prop their menu is, what it is called
/// and what the verbs of its shapes begin with.
const FADES: [(&str, &str, &str); 2] = [
    ("fade_in_menu", "Fade in", "fade_in"),
    ("fade_out_menu", "Fade out", "fade_out"),
];

/// **The two menus of an application's list of sound files**
/// ([`crate::file_list`]): over a row, the verbs over the files chosen, and
/// over the rest of the list, those over the list. The `item_menu` and
/// `list_menu` props of its table.
#[must_use]
pub fn file_list_menus(app: App) -> (Value, Value) {
    let (item, list) = if app == App::Audio {
        (
            vec![
                entry(app, "save"),
                entry(app, "save_as"),
                sep(),
                entry(app, "analyze"),
                sep(),
                entry(app, "close_file"),
            ],
            vec![
                entry(app, "new_file"),
                entry(app, "open_file"),
                sep(),
                entry(app, UNCHANGED),
            ],
        )
    } else {
        let mut list = vec![import_menu(app), sep()];
        list.extend(UNUSED.map(|verb| entry(app, verb)));
        (source_verbs(app), list)
    };
    let titled = |menu| verbs::titled(Value::Array(menu));
    (titled(item), titled(list))
}

/// The open files with nothing to save, closed.
const UNCHANGED: &str = "close_unchanged_files";

/// The verbs over the sources no box reads.
const UNUSED: [&str; 2] = ["select_unused_sources", "remove_unused_sources"];

/// The verbs over the sources chosen in a multitrack's list.
fn source_verbs(app: App) -> Vec<Value> {
    vec![
        entry(app, "place_sources"),
        entry(app, "open_source"),
        entry(app, "select_source_boxes"),
        entry(app, "find_source"),
        sep(),
        entry(app, "analyze"),
        sep(),
        entry(app, "remove_sources"),
    ]
}

/// The files a multitrack is brought, each kind asking which and then how.
fn import_menu(app: App) -> Value {
    sub(
        "Import",
        vec![entry(app, "import_audio"), entry(app, "import_midi")],
    )
}

/// The shapes a fade is given, by the verbs that begin with `side`.
fn fade_shapes(app: App, side: &str) -> Vec<Value> {
    clausters_editing::multitrack::FADE_SHAPES
        .iter()
        .map(|(name, ..)| entry(app, &format!("{side}_{name}")))
        .collect()
}

/// **The multitrack's Region menu**: the verbs over the boxes held, in
/// the order of use -- where they are, copies of them, what holds them, what
/// they show and read, and what they are related to.
fn region_menu(app: App) -> Vec<Value> {
    let entries = |verbs: &[&str]| verbs.iter().map(|v| entry(app, v)).collect::<Vec<_>>();
    let mut menu = entries(&["nudge_earlier", "nudge_later", "spot", "spot_stamp"]);
    menu.push(sep());
    menu.extend(entries(&["duplicate", "repeat", "fill"]));
    menu.push(sep());
    menu.push(entry(app, "mute_regions"));
    menu.push(sub(
        "Lock",
        entries(&["lock_position", "lock_length", "lock_all", "unlock"]),
    ));
    menu.push(sep());
    menu.extend(entries(&[
        "trim_to_range",
        "trim_start",
        "trim_end",
        "slip_earlier",
        "slip_later",
    ]));
    menu.push(sep());
    menu.extend(entries(&[
        "align_start",
        "align_end",
        "align_snap",
        "snap_point",
    ]));
    menu.push(sep());
    menu.extend(entries(&[
        "split_grid",
        "split_transients",
        "strip_silence",
    ]));
    menu.push(sep());
    menu.extend(FADES.map(|(_, title, side)| sub(title, fade_shapes(app, side))));
    menu.push(sep());
    menu.push(entry(app, "reverse"));
    menu.extend(entries(&["keep_pitch", "keep_formants"]));
    // how a box kept at its pitch is read while the multitrack plays: the
    // multitrack's default
    menu.push(sub(
        "Stretch while playing",
        entries(&["stretch_vocoder", "stretch_wsola"]),
    ));
    menu.push(sub(
        "Channels",
        entries(&[
            "channels_normal",
            "channels_swap",
            "channels_mono",
            "channels_left",
            "channels_right",
            "polarity",
        ]),
    ));
    menu.push(entry(app, "normalize"));
    menu.push(crate::transport::midi_output(
        scope(app),
        "region_midi_output",
        "As Its Track",
    ));
    menu.push(sep());
    menu.extend(entries(&[
        "paste_attributes",
        "propagate",
        "replace_source",
        "replace_source_all",
    ]));
    menu.push(sep());
    menu.extend(entries(&["group", "ungroup", "regroup", "link", "unique"]));
    menu.push(sub(
        "Timebase",
        entries(&["timebase_time", "timebase_beats", "timebase_stretched"]),
    ));
    menu
}

/// **The bar's Edit verbs over what is selected**: the clipboard's, the
/// selection's, and what an application does with a selection of its own
/// (a roll's split, join and steps, its selections by what a note holds).
/// The Edit menu holds them after Undo and Redo, and the context menu over
/// what a view selects ends with them.
fn selection_verbs(app: App) -> Vec<Value> {
    let mut edit = vec![entry(app, "cut"), entry(app, "copy"), entry(app, "paste")];
    if app == App::Audio {
        edit.push(entry(app, "mix"));
    }
    edit.extend([entry(app, "delete"), sep(), entry(app, "select_all")]);
    if app != App::Audio {
        edit.extend([sep(), entry(app, "split"), entry(app, "join")]);
        if app == App::Notes {
            edit.push(entry(app, "unjoin"));
        }
        if app == App::Multitrack {
            // the boxes held made one, and rendered where they are
            edit.extend([entry(app, "glue"), entry(app, "render_in_place")]);
        }
        edit.push(entry(app, "quantize"));
    }
    if app == App::Notes {
        // the selection moved, and the selection by what it holds
        edit.push(sep());
        edit.extend(["step_up", "step_down", "octave_up", "octave_down"].map(|v| entry(app, v)));
        edit.push(sep());
        edit.extend(
            [
                "select_pitch",
                "select_channel",
                "select_voice",
                "select_staff",
            ]
            .map(|v| entry(app, v)),
        );
    }
    edit
}

/// **The audio editor's Process menu**: what renders into new samples --
/// the selection reversed; the region of the spectrum selected made quieter,
/// louder, erased or filled, heard alone or measured, and how; the gain curve and the processes' list, each a
/// panel beside the take; and what is done with the one in hand.
fn process_verbs(app: App) -> Vec<Value> {
    vec![
        entry(app, "gain"),
        entry(app, "normalize"),
        entry(app, "reverse"),
        sub(
            "Channels",
            ["swap_channels", "to_mono", "channel_matrix"]
                .map(|verb| entry(app, verb))
                .into(),
        ),
        entry(app, "resample"),
        entry(app, "convert_bit_depth"),
        sep(),
        entry(app, "spectral_attenuate"),
        entry(app, "spectral_boost"),
        entry(app, "spectral_erase"),
        entry(app, "spectral_fill"),
        entry(app, "hear_region"),
        entry(app, "measure_region"),
        entry(app, "toggle_panel:spectral_edit"),
        sep(),
        entry(app, "envelope"),
        entry(app, "toggle_panel:processes"),
        sep(),
        entry(app, "hear_process"),
        entry(app, "apply"),
        entry(app, "reset_process"),
        entry(app, "cancel_process"),
        sep(),
        entry(app, "analyze"),
    ]
}

/// **The menu over what a view selects**, which the secondary button opens
/// over it (`docs/app-behavior.md`, "A context menu is its item's"): the
/// bar's Edit verbs over a selection, over a take its Process menu, and over
/// a roll's note its curves and what is written on it --
/// the bar's own lists, in its words. The view's `item_menu` prop.
#[must_use]
pub fn item_menu(app: App) -> Value {
    let mut menu = selection_verbs(app);
    if app == App::Audio {
        menu.push(sep());
        menu.extend(process_verbs(app));
    }
    if app == App::Notes {
        menu.push(sep());
        menu.push(sub("Curves", roll_curves(app)));
        menu.push(sub("Notation", written_verbs(app)));
    }
    verbs::titled(Value::Array(menu))
}

/// **The menu over a lane of a roll**, which the secondary button opens over
/// a curve's: the bar's verbs over the roll's curves. The roll's `curve_menu`
/// prop.
#[must_use]
pub fn roll_curve_menu() -> Value {
    verbs::titled(Value::Array(roll_curves(App::Notes)))
}

/// The curves a sequence's format allows, a channel's and a note's.
fn roll_curves(app: App) -> Vec<Value> {
    clausters_editing::notes::lanes::CURVE_VERBS
        .iter()
        .map(|v| entry(app, v))
        .collect()
}

/// What a page writes over the notes of a roll that are selected.
fn written_verbs(app: App) -> Vec<Value> {
    let mut out: Vec<Value> = [
        "slur",
        "slur_join",
        "tie",
        "staccato",
        "tenuto",
        "accent",
        "marcato",
        "breath",
        "pedal",
    ]
    .map(|v| entry(app, v))
    .to_vec();
    out.push(sub(
        "Dynamic",
        [
            "dynamic_pp",
            "dynamic_p",
            "dynamic_mp",
            "dynamic_mf",
            "dynamic_f",
            "dynamic_ff",
            "dynamic_none",
        ]
        .map(|v| entry(app, v))
        .to_vec(),
    ));
    out
}

/// The menu bar's entries, in the verb table's words.
fn entries(app: App, files: bool, saves: bool) -> Value {
    // a conversion opens a copy in another format in a roll of its own
    let own = if app == App::Notes {
        vec![
            [
                "convert_midi1",
                "convert_mpe",
                "convert_midi2",
                "convert_events",
            ]
            .map(|v| entry(app, v))
            .to_vec(),
        ]
    } else if app == App::Multitrack {
        // files brought in, and what is done with the ones its list holds
        let mut sources = source_verbs(app);
        sources.push(sep());
        sources.extend(UNUSED.map(|verb| entry(app, verb)));
        vec![vec![
            import_menu(app),
            sub("Sources", sources),
            // what a render writes to files
            sub("Export", vec![entry(app, "mixdown"), entry(app, "stems")]),
        ]]
    } else if app == App::Audio {
        vec![vec![entry(app, UNCHANGED)]]
    } else {
        Vec::new()
    };
    let file = file_menu(&File {
        files,
        saves,
        recent: opens(app),
        own,
        ..File::new(scope(app))
    });

    let mut edit = vec![entry(app, "undo"), entry(app, "redo"), sep()];
    edit.extend(selection_verbs(app));
    if app == App::Notes {
        // what a plain press does, as the toolbar's tools say it
        edit.push(sub(
            "Tool",
            clausters_editing::notes::TOOLS
                .iter()
                .map(|(v, _)| entry(app, v))
                .collect(),
        ));
        // the channel the events mode edits, as the notation mode edits a voice
        edit.push(sub(
            "Channel",
            clausters_editing::notes::CHANNEL_VERBS
                .iter()
                .map(|v| entry(app, v))
                .collect(),
        ));
    }
    if app == App::Notes {
        // the curves the sequence's format allows, a channel's and a note's
        edit.push(sep());
        edit.push(sub("Curves", roll_curves(app)));
        // how a gesture edits a line: the window's, like the snap switch
        edit.extend([sep(), entry(app, "monophonic"), entry(app, "keep_to_box")]);
    }
    if app == App::Multitrack {
        // the verbs over the area a sweep left, and the policies every verb
        // is passed: the overlap's crossfade and layers are the multitrack's
        // default, which a client also sets as `Multitrack.crossfade`
        edit.push(sep());
        edit.extend(["delete_time", "insert_time", "crop"].map(|v| entry(app, v)));
        edit.push(sep());
        let group =
            |label: &str, verbs: [&str; 3]| sub(label, verbs.map(|v| entry(app, v)).to_vec());
        edit.push(group(
            "Ripple",
            ["ripple_off", "ripple_track", "ripple_all"],
        ));
        edit.push(group(
            "Overlap",
            ["overlap_layer", "overlap_replace", "overlap_crossfade"],
        ));
        edit.push(entry(app, "auto_fades"));
        edit.push(group(
            "Paste mode",
            ["paste_merge", "paste_overwrite", "paste_insert"],
        ));
        edit.push(entry(app, "follows"));
    }

    // what the window's time ruler counts in
    let mut view = vec![
        entry(app, "view_all"),
        entry(app, "view_selection"),
        entry(app, "zoom_time_in"),
        entry(app, "zoom_time_out"),
        entry(app, "zoom_height_in"),
        entry(app, "zoom_height_out"),
        ruler_menu(app),
    ];
    // the ruler on the other axis: an amplitude's unit, a frequency's scale
    if app == App::Audio {
        view.push(sub("Amplitude ruler", amplitude_units(app)));
        view.push(sub("Frequency scale", frequency_scales(app)));
    }
    // how the views follow the playing cursor over that ruler
    view.push(follow_menu(app));
    view.push(entry(app, crate::overview::VERB));
    if app == App::Audio {
        view.extend([
            sep(),
            entry(app, "view_wave"),
            entry(app, "view_spectrogram"),
            entry(app, "view_both"),
            entry(app, "next_view"),
            entry(app, "view_rms"),
            sub(
                "Spectrogram tool",
                SPECTROGRAM_TOOLS
                    .iter()
                    .map(|(verb, _)| entry(app, verb))
                    .chain([
                        sep(),
                        entry(app, "brush_smaller"),
                        entry(app, "brush_larger"),
                    ])
                    .collect(),
            ),
            entry(app, "toggle_panel:files"),
            entry(app, "toggle_panel:spectrogram_settings"),
            entry(app, "toggle_panel:markers"),
            entry(app, "toggle_panel:history"),
        ]);
    }
    if app != App::Audio {
        // the snap-to-grid switch: a take has no grid
        view.push(entry(app, "snap"));
        view.push(sub("Grid", crate::grid::entries(scope(app))));
        view.push(entry(app, crate::grid::LINES));
    }
    if app == App::Multitrack {
        // whether a box moves by whole steps of that grid
        view.push(entry(app, "grid_relative"));
        // what the tracks' headers show
        view.push(sub(
            "Track headers",
            crate::track_headers::CONTROLS
                .iter()
                .map(|(_, verb, _)| entry(app, verb))
                .collect(),
        ));
    }
    if app == App::Notes {
        view.push(entry(app, "toggle_panel:events"));
        view.push(entry(app, "toggle_panel:display"));
        view.push(entry(app, "toggle_panel:markers"));
        view.push(entry(app, "toggle_panel:tempo"));
        view.push(entry(app, "toggle_panel:history"));
    }
    if app == App::Multitrack {
        view.extend([
            sep(),
            entry(app, "toggle_panel:tracks"),
            entry(app, "toggle_panel:sources"),
            entry(app, "toggle_panel:inspector"),
            entry(app, "toggle_panel:effects"),
            entry(app, "toggle_panel:arrange"),
            entry(app, "toggle_panel:markers"),
            entry(app, "toggle_panel:tempo"),
            entry(app, "toggle_panel:history"),
            entry(app, "toggle_panel:mixer"),
            entry(app, "toggle_panel:routing"),
            entry(app, "toggle_panel:links"),
            entry(app, "reset_heights"),
            entry(app, "compact_tracks"),
        ]);
        // how a box of samples is drawn, the audio editor's two pictures of
        // a take: the window's own, like its zoom
        view.extend([
            sep(),
            entry(app, "view_wave"),
            entry(app, "view_spectrogram"),
        ]);
    }

    view.extend([sep(), theme_menu()]);

    // **the one transport** ([`crate::transport`])
    let transport = crate::transport::entries(scope(app));

    let mut bar = vec![
        file,
        sub("Edit", edit),
        sub("View", view),
        sub("Transport", transport),
    ];
    if app == App::Audio {
        // what renders into new samples: the selection reversed, the
        // processes' list and the gain curve, each a panel beside the take
        // and the render of what it holds
        bar.push(sub("Process", process_verbs(app)));
    }
    if app == App::Multitrack {
        bar.push(sub("Track", track_menu(app, track_midi(app))));
        // the verbs over the boxes held, after the tracks, as the field
        // keeps its clip menu
        bar.push(sub("Region", region_menu(app)));
        // the renders, a track frozen, a box's processes forgotten, and
        // the statistics of the source chosen in the list
        bar.push(sub(
            "Process",
            vec![
                entry(app, "render"),
                sep(),
                entry(app, "freeze"),
                entry(app, "unfreeze"),
                sep(),
                entry(app, "clear_processes"),
                sep(),
                entry(app, "analyze"),
            ],
        ));
    }
    if app == App::Notes {
        // the mode, and what it shows, edits and writes
        let mut notation = vec![
            entry(app, "notation_mode"),
            sep(),
            entry(app, "show_system"),
            entry(app, "show_part"),
            entry(app, "show_staff"),
            entry(app, "staff_up"),
            entry(app, "staff_down"),
            sep(),
        ];
        notation.extend(["voice_1", "voice_2", "voice_3", "voice_4"].map(|v| entry(app, v)));
        notation.push(sep());
        notation.extend(["color_voice", "color_staff", "color_part"].map(|v| entry(app, v)));
        notation.extend([
            sep(),
            entry(app, "write_voices"),
            entry(app, "write_ties"),
            sep(),
        ]);
        notation.extend(written_verbs(app));
        bar.push(sub("Notation", notation));
    }
    bar.push(sub("Help", vec![entry(app, "keys")]));
    Value::Array(bar)
}

/// Why a walk to a state of the history is refused where it has none.
pub(crate) const NO_HISTORY: &str = "the history is empty";

/// **The actions of a window over a grid** -- the multitrack's and the
/// roll's -- as they read now: every verb of the window's and of `app`'s,
/// a paste that adds (`mix`) aside, available but for a walk through a history
/// that has nothing to walk over, the file verbs of a window with no document
/// of its own (`files`) and a `save` that writes nowhere (`saves`);
/// the snap switch, and whatever `checked` reads of the application's own
/// switches and choices. A switch the host keeps (`loop`) is read where it
/// is kept.
pub(crate) fn grid_actions(
    app: App,
    files: bool,
    saves: bool,
    undo: bool,
    redo: bool,
    checked: &dyn Fn(&str) -> Option<bool>,
) -> std::collections::BTreeMap<&'static str, ActionState> {
    verbs::WINDOW
        .iter()
        .chain(scope(app))
        .filter(|verb| verb.name != "mix")
        .map(|verb| {
            let mut state = ActionState::new(verb, ActionTarget::Window);
            state.checked = checked(verb.name);
            match verb.name {
                "undo" if !undo => state.refuse("there is nothing to undo"),
                "redo" if !redo => state.refuse("there is nothing to redo"),
                GO_TO_STATE if !undo && !redo => state.refuse(NO_HISTORY),
                // a roll's over another window's sequence: never a file of
                // its own
                "new_file" | "open_file" | "save" | "save_as" | "close_file" if !files => {
                    state.refuse_absent("this window has no file of its own");
                }
                "save" | "save_as" if !saves => state.refuse("this window writes no file"),
                "paste" => {
                    state.paste = Some(match app {
                        App::Notes => PasteTarget::Notes,
                        _ => PasteTarget::Regions,
                    });
                }
                _ => {}
            }
            (verb.name, state)
        })
        .collect()
}

/// **A tool drawn as an icon the host carries** (`icon`, by its name), its
/// verb's words its tip: the edit tools, square and as large as the
/// interface's icons.
pub(crate) fn icon_tool(app: App, verb: &str, icon: &str) -> Value {
    let words = verbs::label(scope(app), verb);
    json!({"type": "button", "flat": true, "verb": verb, "icon": icon, "tip": words})
}

/// **The transport's tools**, every application's ([`crate::transport`]):
/// back to the start, play or pause, stop, on to the end, the loop.
fn transport(app: App) -> Vec<Value> {
    crate::transport::tools(scope(app))
}

/// **The edit tools** an application has beside the menu's: the audio
/// editor's over its spectrogram and its clipboard, and where there is a grid the switch a hand's edits
/// snap to it by. What has a key and a menu entry and no state to show
/// (`split`, `join`, `quantize`) stays there.
fn edits(app: App) -> Vec<Value> {
    match app {
        // what a drag over the spectrogram is, then the clipboard
        App::Audio => SPECTROGRAM_TOOLS
            .iter()
            .copied()
            .chain([
                // how those tools work, in their panel
                ("toggle_panel:spectral_edit", "sliders-horizontal"),
                ("cut", CUT),
                ("copy", COPY),
                ("paste", PASTE),
                ("delete", DELETE),
            ])
            .map(|(verb, icon)| icon_tool(app, verb, icon))
            .collect(),
        App::Multitrack => vec![icon_tool(app, "snap", SNAP), crate::grid::tool(scope(app))],
        // the roll's tools, then its snap switch and the grid it snaps to
        App::Notes => [
            ("tool_select", POINTER),
            ("tool_draw", PENCIL),
            ("tool_erase", ERASER),
            ("tool_split", SCISSORS),
            ("tool_stretch", STRETCH),
            ("snap", SNAP),
        ]
        .iter()
        .map(|(verb, icon)| icon_tool(app, verb, icon))
        .chain([crate::grid::tool(scope(app))])
        .collect(),
    }
}

/// **The toolbar**, as a row: the transport, where the window has something
/// to play (`plays`), and the clock beside it; the edit tools and the zoom;
/// and last, so a narrow window cuts them before any tool, the selection's
/// figures. `times` are the window's, over its time ruler
/// ([`crate::times`]); one with no ruler has none. `after` is what the
/// application has beside the clock.
#[must_use]
pub fn toolbar(
    app: App,
    plays: bool,
    times: Option<crate::times::Times>,
    after: Vec<Value>,
) -> Value {
    let mut children = if plays { transport(app) } else { Vec::new() };
    if let Some(times) = &times {
        children.extend(times.clock());
    }
    children.extend(after);
    if !children.is_empty() {
        children.push(json!({"type": "separator"}));
    }
    children.extend(edits(app));
    children.push(json!({"type": "separator"}));
    children.extend(ZOOM.map(|(verb, icon)| icon_tool(app, verb, icon)));
    if let Some(times) = &times {
        children.push(json!({"type": "separator"}));
        children.extend(times.selection());
    }
    json!({
        "type": "layout",
        "flow": "row",
        "h": "bar_h",
        "margin": "gap_xs",
        "gap": "gap_xs",
        "pack": true,
        "children": children,
    })
}

/// **Gives the tool of `verb` in `toolbar` a menu of its own**, `menu`, which
/// the secondary button opens: what the tool may be, by verbs.
pub fn tool_menu(toolbar: &mut Value, verb: &str, menu: Value) {
    let tools = toolbar.get_mut("children").and_then(Value::as_array_mut);
    let tool = tools.and_then(|tools| tools.iter_mut().find(|t| t["verb"] == verb));
    if let Some(tool) = tool {
        tool["context"] = menu;
    }
}

/// **The spacing of an application's window**, in logical pixels: its
/// margin and the gap between what it stacks (the toolbar, the work, a status
/// line), one pixel as the code editor's panes stand apart, so the parts of a
/// window read as panels and the work keeps the room. A window a script
/// composes keeps the host's spacing; this is the applications' alone.
pub const SPACING: &str = "seam";

/// **An application's window**: its `title` and `size`, the [`SPACING`]
/// every application's window keeps and its children in a column, with
/// what the application adds (`rest`, an object: its keys, its verbs, its
/// children). Every one is told when it comes back (`activation`), which is
/// when the files it holds are looked at on disk ([`crate::on_disk`]), and
/// **answers** every report of it, so a control waits under the hand for what
/// the application made of it (`answers`).
pub fn window(title: &str, size: (i64, i64), rest: Value) -> Value {
    let mut window = json!({
        "type": "window",
        "activation": true,
        "answers": true,
        "title": title,
        "w": size.0,
        "h": size.1,
        "margin": SPACING,
        "gap": SPACING,
        "flow": "col",
    });
    if let (Some(window), Value::Object(rest)) = (window.as_object_mut(), rest) {
        window.extend(rest);
    }
    window
}

/// **Dresses `window`**: the menu bar, the toolbar on top of what it holds
/// (none for `null`), the outlines the tools are drawn with, and the view
/// the window's commands address (`main`).
/// **The channel entries of an audio window's menus**, for a take of
/// `channels`: in View, show them all, and a submenu each to fold one (or
/// unfold it) and to show one alone, which begin with the way back to all; in Edit, the channels an edit acts on. The verbs carry the channel after a colon
/// (`fold_channel:2`), since an entry names a verb and nothing else.
pub fn channel_entries(menu: &mut Value, channels: u32) {
    if channels < 2 {
        return;
    }
    let Some(view) = menu
        .as_array_mut()
        .and_then(|titles| titles.iter_mut().find(|t| t["label"] == "View"))
        .and_then(|t| t.get_mut("menu"))
        .and_then(Value::as_array_mut)
    else {
        return;
    };
    let each = |verb: &str| -> Vec<Value> {
        (0..channels)
            .map(|c| json!({"label": format!("Channel {}", c + 1), "verb": format!("{verb}:{c}")}))
            .collect()
    };
    // back from either, where a hand that folded or soloed looks for it
    let all = |label: &str, verb: &str| -> Vec<Value> {
        let mut entries = vec![json!({"label": label, "verb": "show_all_channels"}), sep()];
        entries.extend(each(verb));
        entries
    };
    // before the look, which ends every View menu ([`theme_menu`]) with the
    // separator above it
    let at = view
        .iter()
        .position(|e| e["label"] == "Theme")
        .map_or(view.len(), |theme| theme.saturating_sub(1));
    view.splice(
        at..at,
        [
            sep(),
            entry(App::Audio, "show_all_channels"),
            sub("Fold channel", all("Unfold all", "fold_channel")),
            sub("Solo channel", all("Unsolo all", "solo_channel")),
        ],
    );
    // **What an edit acts on, over the edits**: the Edit menu's, before the
    // separator its last group starts with.
    if let Some(edit) = menu
        .as_array_mut()
        .and_then(|titles| titles.iter_mut().find(|t| t["label"] == "Edit"))
        .and_then(|t| t.get_mut("menu"))
        .and_then(Value::as_array_mut)
    {
        edit.extend([
            sep(),
            entry(App::Audio, "edit_all_channels"),
            sub("Edit channel", each("edit_channel")),
        ]);
    }
}

impl App {
    /// **The page an application's window opens on in a dock**, named by
    /// the application's short name: a window with the application's chrome
    /// is the application, alone on a page of its own; one with none is a
    /// view, a panel among others.
    pub fn page(self) -> &'static str {
        match self {
            App::Audio => "Audio",
            App::Multitrack => "Tracks",
            App::Notes => "Roll",
        }
    }

    /// **The icon its page's tab leads with in a dock** (`dock_icon`), so
    /// the kind reads at a glance beside the document's name.
    pub fn icon(self) -> &'static str {
        match self {
            App::Audio => "audio-waveform",
            App::Multitrack => "layers",
            App::Notes => "keyboard-music",
        }
    }

    /// **The key the host keeps the application's window size under**
    /// (`remember`): the application's kind, apart from the name its page
    /// shows, so renaming a page never loses the sizes the host remembers.
    pub fn remember(self) -> &'static str {
        match self {
            App::Audio => "Audio",
            App::Multitrack => "Multitrack",
            App::Notes => "Notes",
        }
    }
}

/// **The view a window's verbs address** (`main`): what a menu entry, a
/// tool or a script's verb acts on before a hand has been in the window.
/// Every window of an application names it, with its chrome or bare: a
/// window composed without a menu is still reached by its verbs.
pub fn address(window: &mut Value, main: i32) {
    if let Some(map) = window.as_object_mut() {
        map.insert("main".into(), json!(main));
    }
}

/// **Which layer a widget's state is kept by** ([`remember`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kept {
    /// The application's: the same for every document and project, kept by
    /// the host under the window's key (a panel folded, its width).
    Application,
    /// The document's: the view of what the window works on, kept with the
    /// document where its file has room for it and by the project, by its
    /// path, where it has none.
    Document,
}

/// **The window's word for what its widgets that keep with the document
/// were left as**: `"kept" json`, read by every editor's turn
/// ([`crate::turn`]).
pub const KEPT: &str = "kept";

/// **`node` keeps its state under `name`**, by the `layer` that keeps it:
/// what the host takes as its window goes and lays back over it the next
/// time it is drawn. Which props are kept is the element's to declare, so
/// an application names the widget and never its fields.
pub fn remember(node: &mut Map<String, Value>, name: &str, layer: Kept) {
    let value = match layer {
        Kept::Application => json!(name),
        Kept::Document => json!({"name": name, "with": "document"}),
    };
    node.insert("remember".into(), value);
}

/// **A section of a window's status bar** (`status_items`) that says one
/// fact of what the window holds: `key` hides it, `tip` names it in the
/// bar's list of sections and under the pointer, and `text` is the fact.
pub fn fact(key: &str, tip: &str, text: &str) -> Value {
    json!({"key": key, "tip": tip, "text": text})
}

/// **The sample rate a window works at**, as its bar says it.
pub fn rate_fact(rate: f64) -> Value {
    fact("sample_rate", "Sample rate", &crate::file_list::rate(rate))
}

/// **The bit depth of sample format `format`**, as its bar says it, where
/// the format is one a file is written in.
pub fn depth_fact(format: &str) -> Option<Value> {
    crate::file_list::depth(format).map(|depth| fact("bit_depth", "Bit depth", depth))
}

/// **A toolbar as it stands at the top of a window**: the row and a line under
/// it, as under the menu bar over it, so the tools end where the work begins.
pub fn tools(toolbar: Value) -> [Value; 2] {
    [toolbar, json!({"type": "separator", "h": "divider_w"})]
}

/// **A window dressed as `app`**: its menu bar, its toolbar on top, and the
/// page of its own it opens on in a dock ([`App::page`]), and the key the
/// host keeps the window's size under ([`App::remember`]), so an editor
/// opens at the size it was last left at. The view its verbs address is
/// [`address`]'s, dressed or not.
pub fn dress(window: &mut Value, app: App, menu: Value, toolbar: Value) {
    let Some(map) = window.as_object_mut() else {
        return;
    };
    map.insert("dock_page".into(), json!(app.page()));
    map.insert("dock_icon".into(), json!(app.icon()));
    map.insert("remember".into(), json!(app.remember()));
    map.insert("menu".into(), menu);
    // a window with no tools has no row for them
    if !toolbar.is_null()
        && let Some(Value::Array(children)) = map.get_mut("children")
    {
        children.splice(0..0, tools(toolbar));
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Every verb a menu names, its submenus' with them.
    fn verbs(menu: &Value) -> Vec<String> {
        fn walk(entries: &Value, out: &mut Vec<String>) {
            for e in entries.as_array().into_iter().flatten() {
                if let Some(v) = e["verb"].as_str() {
                    out.push(v.to_string());
                }
                walk(&e["menu"], out);
            }
        }
        let mut out = Vec::new();
        walk(menu, &mut out);
        out
    }

    fn titles(menu: &Value) -> Vec<&str> {
        menu.as_array()
            .into_iter()
            .flatten()
            .filter_map(|t| t["label"].as_str())
            .collect()
    }

    /// The bars keep the order audio programs keep, and the application's
    /// own menu stands before Help.
    #[test]
    fn the_menus_keep_the_field_s_order() {
        assert_eq!(
            titles(&menu(App::Audio, true, true)),
            ["File", "Edit", "View", "Transport", "Process", "Help"]
        );
        assert_eq!(
            titles(&menu(App::Multitrack, true, false)),
            [
                "File",
                "Edit",
                "View",
                "Transport",
                "Track",
                "Region",
                "Process",
                "Help"
            ]
        );
    }

    /// **A paste says what lands in the window**, which the host reads the
    /// clipboard against: boxes in a multitrack, notes in a roll.
    #[test]
    fn a_paste_over_a_grid_says_what_it_takes() {
        for (app, target) in [
            (App::Multitrack, PasteTarget::Regions),
            (App::Notes, PasteTarget::Notes),
        ] {
            let actions = grid_actions(app, true, true, true, true, &|_| None);
            assert_eq!(actions["paste"].paste, Some(target));
        }
    }

    /// **The look ends every View menu**, after a separator: a take's
    /// channel entries go above it.
    #[test]
    fn the_look_ends_the_view_menu() {
        let last_of_view = |menu: &Value| -> Vec<Value> {
            let view = menu
                .as_array()
                .unwrap()
                .iter()
                .find(|t| t["label"] == "View")
                .unwrap()["menu"]
                .as_array()
                .unwrap()
                .clone();
            view[view.len() - 2..].to_vec()
        };
        let mut stereo = menu(App::Audio, true, true);
        channel_entries(&mut stereo, 2);
        for bar in [
            menu(App::Audio, true, true),
            stereo,
            menu(App::Multitrack, true, true),
            menu(App::Notes, true, true),
        ] {
            let last = last_of_view(&bar);
            assert_eq!(last[0], "-");
            assert_eq!(last[1]["label"], "Theme");
        }
    }

    /// The vocabulary is one: what the three share is spelled alike, and each
    /// adds only its own words.
    #[test]
    fn the_three_share_their_words() {
        let common = [
            "close",
            "undo",
            "redo",
            "cut",
            "copy",
            "paste",
            "delete",
            "select_all",
            "view_all",
            "play",
            "pause",
            "stop",
            "to_start",
            "to_end",
            "loop",
            "keys",
        ];
        for app in [App::Audio, App::Multitrack, App::Notes] {
            let said = verbs(&menu(app, true, false));
            for verb in common {
                assert!(said.iter().any(|v| v == verb), "{app:?} lacks {verb}");
            }
        }
        let audio = verbs(&menu(App::Audio, true, true));
        assert!(audio.contains(&"save".into()) && audio.contains(&"mix".into()));
        // the processes, in a menu of the audio editor's own
        assert!(audio.contains(&"reverse".into()));
        let bar = menu(App::Audio, true, true);
        let process = bar
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["label"] == "Process")
            .expect("a Process menu");
        let processes: Vec<&str> = process["menu"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|e| e["verb"].as_str())
            .collect();
        assert_eq!(
            processes,
            [
                "gain",
                "normalize",
                "reverse",
                "resample",
                "convert_bit_depth",
                "spectral_attenuate",
                "spectral_boost",
                "spectral_erase",
                "spectral_fill",
                "hear_region",
                "measure_region",
                "toggle_panel:spectral_edit",
                "envelope",
                "toggle_panel:processes",
                "hear_process",
                "apply",
                "reset_process",
                "cancel_process",
                "analyze",
            ]
        );
        let edit = bar
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["label"] == "Edit")
            .unwrap();
        assert!(
            !edit.to_string().contains("envelope"),
            "the gain curve is a process"
        );
        assert!(!audio.contains(&"split".into()));
        let notes = verbs(&menu(App::Notes, true, false));
        assert!(!notes.contains(&"save".into()) && notes.contains(&"quantize".into()));
        let multitrack = verbs(&menu(App::Multitrack, true, false));
        for verb in [
            "add_track",
            "add_notes_track",
            "add_notes",
            "reset_heights",
            "compact_tracks",
            "view_wave",
            "view_spectrogram",
        ] {
            assert!(
                multitrack.contains(&verb.into()),
                "the multitrack lacks {verb}"
            );
        }
    }

    /// **Where the files are a page's own the File menu opens its storage**,
    /// in a group of its own over the application's, whichever it is; a
    /// window's has no such entry.
    #[test]
    fn a_page_s_file_menu_opens_its_storage() {
        let labels = |storage: bool| {
            let menu = file_menu(&File {
                files: true,
                saves: true,
                storage,
                ..File::new(verbs::EDITOR)
            });
            file_labels(&json!([menu]))
        };
        let page = labels(true);
        let at = page.iter().position(|l| l == "OPFS").expect("the entry");
        assert_eq!(page[at - 1..=at + 2], ["-", "OPFS", "-", "Preferences..."]);
        assert!(!labels(false).contains(&"OPFS".to_string()));
        assert!(!File::new(verbs::EDITOR).storage, "a window's is the disk");
    }

    /// **The File menu of a window**, as its labels read: what every
    /// application's begins with, written once for the tests of each.
    pub(crate) fn file_labels(bar: &Value) -> Vec<String> {
        let file = bar
            .as_array()
            .and_then(|titles| titles.iter().find(|t| t["label"] == "File"))
            .expect("a File menu");
        file["menu"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["label"].as_str().or(e.as_str()).unwrap_or("").to_string())
            .collect()
    }

    /// **What every application's File menu begins with**, the score's and
    /// the code editor's too, in this order and these words.
    pub(crate) const FILE_SECTION: [&str; 7] = [
        "New",
        "Open...",
        "Open Recent",
        "Close File",
        "-",
        "Save",
        "Save As...",
    ];

    /// **A file is handled alike everywhere**: the same entries, in the same
    /// order and words, and the window's close at the end.
    #[test]
    fn every_application_s_file_menu_starts_alike() {
        for (app, file) in [
            (App::Multitrack, FILE_SECTION.to_vec()),
            (App::Notes, FILE_SECTION.to_vec()),
        ] {
            let labels = file_labels(&menu(app, true, true));
            assert_eq!(labels[..file.len()], file, "{app:?}");
            assert_eq!(labels.last().map(String::as_str), Some("Close"), "{app:?}");
        }
        // a new take asks its shape first, and says so
        let audio = file_labels(&menu(App::Audio, true, true));
        assert_eq!(audio[0], "New...");
        assert_eq!(audio[1..FILE_SECTION.len()], FILE_SECTION[1..]);
        // a window that does not write its work -- a client holds it -- has
        // the file and no save, the roll as the multitrack
        let file = ["New", "Open...", "Open Recent", "Close File", "-"];
        let multitrack = file_labels(&menu(App::Multitrack, true, false));
        assert_eq!(
            multitrack,
            [
                &file[..],
                &["Import", "Sources", "Export", "-"],
                &["Preferences...", "-", "Close"]
            ]
            .concat()
        );
        let roll = file_labels(&menu(App::Notes, true, false));
        assert_eq!(roll[..file.len()], file);
        assert_eq!(roll[file.len()], "Convert to MIDI 1.0");
        assert_eq!(roll.last().map(String::as_str), Some("Close"));
        // a view of another window's document has none: what the
        // application adds and the close
        let view = file_labels(&menu(App::Notes, false, false));
        assert_eq!(view[0], "Convert to MIDI 1.0");
        assert_eq!(view.last().map(String::as_str), Some("Close"));
    }

    /// **What a menu over an item offers edits the item**: a box is cut,
    /// split and glued from its own, a track is deleted, a roll's note has
    /// its curves and its notation; and each entry is one of the bar's.
    #[test]
    fn a_menu_over_an_item_edits_it() {
        let multitrack = item_menus(App::Multitrack);
        let bar = verbs(&menu(App::Multitrack, true, true));
        for (key, has) in [
            (
                "box_menu",
                &[
                    "cut",
                    "copy",
                    "paste",
                    "delete",
                    "split",
                    "join",
                    "glue",
                    "duplicate",
                ][..],
            ),
            (
                "track_menu",
                &[
                    "paste",
                    "delete",
                    "add_track",
                    "add_notes_track",
                    "add_notes",
                ][..],
            ),
        ] {
            let said = verbs(&multitrack[key]);
            for verb in has {
                assert!(said.iter().any(|v| v == verb), "{verb} over a {key}");
            }
            assert!(said.iter().all(|v| bar.contains(v)), "{key}");
        }
        let note = verbs(&item_menu(App::Notes));
        let bar = verbs(&menu(App::Notes, true, true));
        for verb in ["cut", "delete", "note_bend", "staccato", "dynamic_mf"] {
            assert!(note.iter().any(|v| v == verb), "{verb}");
        }
        assert!(note.iter().all(|v| bar.contains(v)));
        assert!(verbs(&roll_curve_menu()).iter().all(|v| bar.contains(v)));
    }

    /// **The transport's switches are in its menu**, whichever the application
    /// has: the roll arms itself, where a multitrack arms its tracks.
    #[test]
    fn what_arms_is_in_a_menu() {
        for app in [App::Multitrack, App::Notes] {
            let said = verbs(&menu(app, true, true));
            for verb in [
                "record",
                "arm",
                "midi_input",
                "midi_output",
                "midi_ports",
                "metronome",
                "count_in",
                "pre_roll",
            ] {
                let known = scope(app).iter().any(|v| v.name == verb);
                let shown = said.iter().filter(|v| *v == verb).count();
                assert_eq!(shown, usize::from(known), "{verb}");
            }
        }
    }

    /// A tool is a verb, or a chooser's menu of them, and nothing else: no
    /// id, since what it does is the host's to perform rather than the
    /// owner's to read.
    #[test]
    fn every_tool_names_a_verb_the_menu_has() {
        for app in [App::Audio, App::Multitrack, App::Notes] {
            let said = verbs(&menu(app, true, true));
            let times = crate::times::Times {
                ruler: 9,
                tempo: true,
            };
            let next = icon_tool(App::Audio, "next_view", "audio-waveform");
            let after = (app == App::Audio).then_some(next);
            let bar = toolbar(app, true, Some(times), after.into_iter().collect());
            for tool in bar["children"].as_array().into_iter().flatten() {
                if tool["type"] == "button" {
                    let named = match tool["verb"].as_str() {
                        Some(verb) => vec![verb.to_string()],
                        None => verbs(&tool["menu"]),
                    };
                    assert!(!named.is_empty(), "{tool}");
                    for verb in named {
                        assert!(said.contains(&verb), "{verb} is in no menu");
                    }
                    assert!(tool.get("id").is_none());
                }
            }
        }
    }

    /// **A page shows the application's short name, and the size is kept
    /// under its kind**: the key the host remembered a window's size under
    /// before the pages were renamed is the one it still reads.
    #[test]
    fn a_page_is_the_short_name_and_the_size_key_the_kind() {
        let pages = [App::Audio, App::Multitrack, App::Notes].map(App::page);
        assert_eq!(pages, ["Audio", "Tracks", "Roll"]);
        let kept = [App::Audio, App::Multitrack, App::Notes].map(App::remember);
        assert_eq!(kept, ["Audio", "Multitrack", "Notes"]);
    }

    #[test]
    fn a_dressed_window_holds_the_bar_on_top_and_names_its_view() {
        let mut window = json!({"type": "window", "children": [{"type": "notes", "id": 4}]});
        dress(
            &mut window,
            App::Notes,
            menu(App::Notes, true, false),
            toolbar(App::Notes, true, None, Vec::new()),
        );
        address(&mut window, 4);
        assert_eq!(window["main"], 4);
        assert_eq!(window["dock_page"], "Roll");
        assert_eq!(window["dock_icon"], "keyboard-music");
        assert_eq!(window["remember"], "Notes");
        assert_eq!(window["children"][0]["type"], "layout");
        assert_eq!(window["children"][1]["type"], "separator");
        assert_eq!(window["children"][2]["id"], 4);
    }
}
