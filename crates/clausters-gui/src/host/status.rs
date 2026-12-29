//! **The status bar**: the last thing the host did, and the last thing it or
//! the owner refused.
//!
//! A host says things out loud that nothing was listening for. It refuses a
//! stroke where a pixel is more than one sample; it refuses a press on a body
//! that draws a rendering rather than the thing itself; and an owner answers
//! an edit with a `reason` the protocol has always carried and the mechanism
//! has never read ([`super::ack::Acked::reason`]). All of it was said into a
//! log file nobody has open, so a refused edit sprang back and taught "it
//! sometimes does not work" instead of "not here".
//!
//! This is where it lands instead. It is a **band along the bottom of the
//! window**, drawn by the host as chrome -- not a widget, not a prop a script
//! writes, and nothing on the wire carries a line of it. That is the whole
//! design decision: the host already knows what it just did and what it
//! refused, so making the client re-send it would be asking the wire to carry
//! a fact back to the machine that produced it.
//!
//! # What goes in it
//!
//! Every `/gui_event` the host emits that says something to whoever uses the
//! window, read at the one place it is stamped (`gestures::effects::emit`)
//! and written in the window's words ([`Line::of_event`]: a button by its
//! label, a choice by its option, a control by its tip or its label and its
//! value; an element's own payload leaves none), every **bound** value, which
//! leaves by the other road and is just as much something the hand did
//! (`gestures::effects::deliver`), plus every owner's reason as its
//! acknowledgement is retired ([`super::Host::settle`]). So the line is the
//! **hand's own history**: what the last gesture asked for, and what came back.
//!
//! **A file dialog's own widgets are not in it** ([`super::Host::say`]): they
//! answer to the host, which draws the dialog, and what was chosen is what
//! the owner does next.
//!
//! **Navigation is not in it** (`gestures::effects::report`): where the
//! cursor was put, a selection swept, what a view shows. The picture says
//! each of those as it happens, none of them is an edit, and a line of one
//! could only repeat the payload -- a raw sample count, a fraction of an
//! axis -- which reads as a diagnostic rather than as what the hand did.
//!
//! And, in a debug build only, the host's notes about its own working
//! ([`super::diag::note!`]) -- a third [`Kind`], colored apart, because a bar
//! that shows what the hand did is where somebody debugging is already looking.
//! Nothing of that survives a release build, arguments included; the two kinds
//! above are product and do.
//!
//! Consecutive lines from one widget with one verb **replace** rather than
//! stack, because a drag emits per motion and a log of four hundred `clip`
//! lines is a log of one.
//!
//! # One row of sections
//!
//! The band is **one line**, never taller, made of sections in two groups:
//! the owner's tools and places at the left, its readings and their buttons
//! at the right, and the last thing done filling what is between them
//! ([`row`], the one placement the frame draws and the hit test reads). A
//! section is what its owner says of the work it holds -- the interpreter's
//! state, a file's sample rate, a button that switches the look -- and
//! crosses as the window's `status_items` prop ([`Section`]); the last thing
//! done, what is under the pointer and the work in progress are the host's
//! own sections, with reserved keys ([`HISTORY`], [`READING`]). A section that
//! names a verb is pressed as a flat tool is, and the verb is the window's,
//! performed as a menu entry naming it would be.
//!
//! A press on the last thing done opens the window's recent lines **over**
//! the bar, in the popup layer: read, never picked, scrolled, newest at the
//! bottom. The work under it does not move.
//!
//! **Which sections a reader sees is the reader's**: a right press on the bar
//! lists them with a check each, and what is hidden is kept by the host, once
//! for every window ([`Hidden`]). The last thing done is one of them, so a
//! window that says each act on its bar is a choice. A window that wants no
//! bar at all says `status: false`, and the band is not carved.
//!
//! # What the owner puts there
//!
//! Its sections, and the window's `progress` prop, work the owner is doing
//! for it (an offline render an edit waits on), drawn at the band's right end
//! as its name and a bar. The host cannot know how far a render in the owner
//! has got, so that fact crosses as the prop it is; the log stays the host's
//! own.
//!
//! # What the element under the pointer says
//!
//! Beside them, and not as a line either: what the element the pointer is
//! over says of the point under it (`Element::reading`: a roll's note with its
//! pitch, velocity and channel, a waveform's time and value, a curve's value,
//! a score's element as its model says it), or, where it is a control, its
//! name and what it holds (`Element::held`, said by [`control_said`] in the
//! words a line says the control in), drawn at the band's right end while the
//! pointer is there. **It is said here and nowhere else**: no view writes a
//! reading over its own picture, so one mechanism says what is under the
//! pointer in every application. It is read each frame the band is drawn and
//! enters no history, since a hover is no act.
//!
//! It is per window and it does not travel. A status line is what this window
//! just did, in the same sense a selection is what this window is holding, and
//! the document is explicit that neither is part of what is edited.

use std::collections::VecDeque;

use clausters_core::graphs::node_editor::format_value;
use clausters_core::wire::osc::OscType;

use super::protocol::string_arg;
use super::widget::{Range, Warp, Widget, WidgetKind};
use clausters_gui_draw::font;
use clausters_gui_draw::metrics::Metrics;
use clausters_gui_draw::rect::Rect;

/// How many lines one window keeps. Past it the oldest is dropped: this is a
/// window's recent history, not a transcript -- a session's transcript is the
/// log the host already writes.
pub const KEEP: usize = 128;

/// How many of the window's recent lines the list opened over the bar shows
/// before it scrolls.
pub const OPEN_ROWS: usize = 12;

/// What kind of thing a line reports, which is the only thing that colors it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Something was done: an edit went out.
    Did,
    /// Something was refused, by this host or by the owner that answered it.
    Refused,
    /// **A note about the host's own working** ([`super::diag::note!`]), which
    /// nobody asked for and which is there only in a debug build.
    ///
    /// A third kind rather than a quieter `Did` because it reports on a
    /// different subject: the two above are the *hand's* history -- what it
    /// asked for, what came back -- and this one is the machine's. Colored
    /// apart for the same reason, so a reader can tell at a glance which lines
    /// are the work and which are the instrumentation.
    Note,
}

/// One line the window has to say.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub kind: Kind,
    /// The widget it came from, when it came from one. What the collapse rule
    /// reads, so two widgets reporting the same verb keep two lines.
    pub widget: Option<i32>,
    /// The verb: the event's tag, or `"refused"`. The other half of the
    /// collapse key, and the first word of the drawn line.
    pub verb: String,
    /// The line as drawn, verb included.
    pub text: String,
}

impl Line {
    /// **What the hand did, in the window's words**, or nothing: the line an
    /// event leaves, read against what the widget that sent it is (`kind`,
    /// the def's type) and says (`props`).
    ///
    /// A refusal says what was refused and why. A verb (a menu entry, a
    /// key's) is named by its entry's label or the verb table's, a button by
    /// its label, a choice by the option chosen, and a labeled control by
    /// its label and value. **A control's `tip` names it before its label
    /// does**: a strip's mute is drawn `M` and its fader with no label at
    /// all, and the tip is where the window already says what each is.
    /// **An element's edit of its own structure is said in words** ([`EDITS`]),
    /// never by its tag and its payload; one a verb made is named by the verb
    /// ([`Self::of_edit`]). So the line is always of the last edit, and a
    /// refusal does not stand over one that came after it. What is no edit
    /// leaves no line: what is held or folded, the focus moving, a press or a
    /// release, nor does a control with no label, since the picture says each
    /// of those.
    ///
    /// `written` is the value as its control writes it, for one that does not
    /// show the plain number: a time, in its ruler's unit.
    pub fn of_event(
        widget: i32,
        kind: &str,
        props: &serde_json::Map<String, serde_json::Value>,
        args: &[OscType],
        written: Option<&str>,
    ) -> Option<Line> {
        let tag = match args.first() {
            Some(OscType::String(s)) => s.as_str(),
            _ => "",
        };
        if tag == "refused" {
            let what = string_arg(args, 1).unwrap_or_default();
            let why = string_arg(args, 2).unwrap_or_default();
            let text = match (what.is_empty(), why.is_empty()) {
                (true, true) => "refused".to_string(),
                (false, true) => format!("refused {what}"),
                (true, false) => format!("refused: {why}"),
                (false, false) => format!("refused {what}: {why}"),
            };
            return Some(Line {
                kind: Kind::Refused,
                widget: Some(widget),
                verb: tag.to_string(),
                text,
            });
        }
        let said = |key: &str| {
            props
                .get(key)
                .and_then(serde_json::Value::as_str)
                .filter(|l| !l.is_empty())
        };
        let label = said("tip").or_else(|| said("label"));
        let number = args.iter().find_map(number_arg);
        let held = |held: Held| control_said(label, held);
        let text = match (kind, tag) {
            (_, "menu") => {
                let verb = string_arg(args, 1)?;
                props
                    .get("menu")
                    .and_then(|menu| entry_label(menu, verb))
                    .map_or_else(|| crate::host::keymap::describe(verb), str::to_string)
            }
            ("button", "click") => held(Held::Nothing)?,
            ("choice", "") => {
                let options = props.get("options")?.as_array()?;
                held(Held::Option(options.get(number? as usize)?.as_str()?))?
            }
            ("toggle", "") => held(Held::Switch(number? != 0.0))?,
            ("slider" | "knob" | "number", "") => {
                let number = number?;
                let change = props
                    .get("change")
                    .and_then(crate::host::widget::parse::truthy);
                let range = Range::parse(props);
                // a measure is said in its unit, as it is written beside it
                let measure = (!range.suffix.is_empty() && range.law() != Warp::Fader)
                    .then(|| format!("{}{}", format_value(number, ""), range.suffix));
                let plain = match change {
                    Some(true) => Held::Change(number),
                    _ if range.law() == Warp::Fader => Held::Level(number as f32),
                    _ => (measure.as_deref()).map_or(Held::Number(number), Held::Written),
                };
                held(written.map_or(plain, Held::Written))?
            }
            // what is typed in a field is its tag, whatever it spells
            ("text" | "code", _) => return None,
            _ => edit_said(tag)?.to_string(),
        };
        Some(Line {
            kind: Kind::Did,
            widget: Some(widget),
            // a verb told to the owner is that verb, whatever carried it
            verb: match tag {
                "" => "value",
                "menu" => string_arg(args, 1)?,
                tag => tag,
            }
            .to_string(),
            text,
        })
    }

    /// **A hand moved part `part` of widget `widget`**, said in `text`: one
    /// line for a drag of it, and one per part.
    pub fn of_part(widget: i32, part: &str, text: String) -> Line {
        Line {
            kind: Kind::Did,
            widget: Some(widget),
            verb: part.to_string(),
            text,
        }
    }

    /// **An edit the verb `performing` made**, by the label of the entry it
    /// was picked by, else by the verb's: its entry's in the window's `props`,
    /// or the verb table's. `None` for a report that says no edit was made.
    pub fn of_edit(
        widget: i32,
        performing: &Performing,
        props: &serde_json::Map<String, serde_json::Value>,
        args: &[OscType],
    ) -> Option<Line> {
        let tag = args.first().and_then(|a| match a {
            OscType::String(s) => Some(s.as_str()),
            _ => None,
        })?;
        if NO_EDIT.contains(&tag) {
            return None;
        }
        Some(Self::of_verb(widget, performing, props))
    }

    /// **The verb `performing` performed by widget `widget`**, whether or not
    /// it had anything to report.
    pub fn of_verb(
        widget: i32,
        performing: &Performing,
        props: &serde_json::Map<String, serde_json::Value>,
    ) -> Line {
        let Performing { verb, picked } = performing;
        Line {
            kind: Kind::Did,
            widget: Some(widget),
            verb: verb.clone(),
            text: picked.clone().unwrap_or_else(|| verb_label(verb, props)),
        }
    }

    /// **What the window's owner did**, in its history's words.
    pub fn of_owner(what: &str) -> Line {
        Line {
            kind: Kind::Did,
            widget: None,
            verb: what.to_string(),
            text: what.to_string(),
        }
    }

    /// This line of an undo or a redo with the entry it stepped over, `step`;
    /// `None` for a line of anything else, or that names one.
    pub fn stepped(&self, step: &str) -> Option<Line> {
        let walks = self.kind == Kind::Did && matches!(self.verb.as_str(), "undo" | "redo");
        (walks && !self.text.contains(": ")).then(|| Line {
            text: format!("{}: {step}", self.text),
            ..self.clone()
        })
    }

    /// **Whether a report says what is held or where the focus is**, which is
    /// nothing done.
    pub fn holds(args: &[OscType]) -> bool {
        matches!(args.first(), Some(OscType::String(tag))
            if ["marked", "tracks_marked", "curves_marked", "focus"].contains(&tag.as_str()))
    }

    /// **Verb `verb` not performed, for `why`**, called as its entry in the
    /// window's `props` calls it.
    pub fn of_refused(
        verb: &str,
        props: &serde_json::Map<String, serde_json::Value>,
        why: &str,
    ) -> Line {
        let label = verb_label(verb, props);
        let label = label.trim_end_matches("...");
        Line::of_reason(None, &format!("{label}: {why}"))
    }

    /// **What was not done, and why.** Work a hand called off was refused by
    /// nobody: its line is what the hand did.
    pub fn of_reason(widget: Option<i32>, reason: &str) -> Line {
        if reason == clausters_core::platform::CALLED_OFF {
            return Line::of_owner(reason);
        }
        Line {
            kind: Kind::Refused,
            widget,
            verb: "refused".to_string(),
            text: format!("{REFUSED}{reason}"),
        }
    }

    /// The reason a refusal gives ([`Self::of_reason`]), or none for a line
    /// that refuses nothing.
    pub fn refusal(&self) -> Option<&str> {
        match self.kind {
            Kind::Refused => Some(self.text.strip_prefix(REFUSED).unwrap_or(&self.text)),
            _ => None,
        }
    }

    /// Whether it refuses something for work under way, which stops being so
    /// when the work ends.
    fn waits(&self) -> bool {
        (self.refusal()).is_some_and(|why| why.ends_with(clausters_core::platform::PENDING_WORK))
    }

    /// A line for a value that left by the **binding** road rather than as a
    /// `/gui_event` -- a knob wired straight to the audio server or to another
    /// widget's prop.
    ///
    /// The same `Did` a reported value is, said apart only in its text: what
    /// the hand did is the same act whichever road the value took, and a bar
    /// that showed one and not the other would make the most direct control in
    /// the window the one with no history.
    pub fn of_bound(widget: i32, value: &OscType) -> Line {
        Line {
            kind: Kind::Did,
            widget: Some(widget),
            verb: "value".to_string(),
            text: format!("value {} (bound)", one_arg(value)),
        }
    }

    /// A line for a **note about the host's own working** -- what
    /// [`super::diag::note!`] writes, and the only kind of line that reports on
    /// the machine rather than on the work.
    ///
    /// `verb` is the first word and the collapse key, so a note said once per
    /// motion of a drag stays one line exactly as an event's verb does. The
    /// widget is `None`: a note is the window's, and the thing it is about is
    /// named in its own text rather than by an id the collapse would key on.
    pub fn of_note(verb: &str, text: String) -> Line {
        Line {
            kind: Kind::Note,
            widget: None,
            verb: verb.to_string(),
            text,
        }
    }
}

/// The reports that say no edit was made.
const NO_EDIT: &[&str] = &[
    "refused",
    "menu",
    "marked",
    "tracks_marked",
    "curves_marked",
    "focus",
];

/// What the edit reported as `tag` is called ([`EDITS`]).
fn edit_said(tag: &str) -> Option<&'static str> {
    EDITS.iter().find(|(t, _)| *t == tag).map(|(_, said)| *said)
}

/// **What an element's own edit is called**, by the tag it reports it with:
/// the hand moved, drew or wrote it in the picture, and no verb names it.
const EDITS: &[(&str, &str)] = &[
    ("clips", "Boxes edited"),
    ("stretch", "Box stretched"),
    ("promote", "Take promoted"),
    ("tracks", "Tracks edited"),
    ("track_moved", "Track moved"),
    ("rename_track", "Track renamed"),
    ("notes", "Notes edited"),
    ("points", "Curve edited"),
    ("draw", "Samples drawn"),
    ("sample", "Sample moved"),
    ("paint", "Spectrum painted"),
    ("band", "Band edited"),
    ("enter", "Note written"),
    ("transpose", "Note moved"),
    ("text", "Text written"),
    ("cut", "Cut"),
    ("paste", "Paste"),
    ("join", "Join"),
    ("markers", "Markers edited"),
    ("spans", "Sections edited"),
    ("punch", "Punch moved"),
    ("change", "Tempo or meter moved"),
    ("change_remove", "Tempo or meter removed"),
];

/// **What `verb` is called**: by its entry in the window's `props`, else by
/// the verb table. An entry of an element's menu carries what it is over after
/// its name (`add_track:1`).
fn verb_label(verb: &str, props: &serde_json::Map<String, serde_json::Value>) -> String {
    let entry = props.get("menu").and_then(|menu| entry_label(menu, verb));
    if let Some(label) = entry.or_else(|| super::markers::label(verb)) {
        return label.to_string();
    }
    let bare = verb.strip_prefix("beside:").unwrap_or(verb);
    crate::host::keymap::describe(bare.split(':').next().unwrap_or(bare))
}

/// **A verb being performed**, and what the entry of a list it was picked by
/// says, where it was.
#[derive(Debug, Clone, PartialEq)]
pub struct Performing {
    pub verb: String,
    pub picked: Option<String>,
}

/// The label of the entry of `menu` that names `verb`, in it or in a menu
/// inside it.
fn entry_label<'a>(menu: &'a serde_json::Value, verb: &str) -> Option<&'a str> {
    menu.as_array()?.iter().find_map(|entry| {
        if entry["verb"] == verb {
            return entry["label"].as_str();
        }
        entry_label(entry.get("menu")?, verb)
    })
}

/// **A control, said**: its name and what it holds -- `Mute on`, `Level
/// 0.5`, `Mode: Sine`, `Play` -- the one wording a line of the bar says a
/// control in, whether a hand moved it ([`Line::of_event`]) or the pointer
/// is over it (`Element::held`). `name` is its tip, else its label: a
/// strip's mute is drawn `M` and its fader with no label at all, and the
/// tip is where the window says what each is. A control with no name says
/// nothing, but a choice, which says the option chosen.
pub fn control_said(name: Option<&str>, held: Held) -> Option<String> {
    Some(match held {
        Held::Nothing => name?.to_string(),
        Held::Switch(on) => format!("{} {}", name?, if on { "on" } else { "off" }),
        Held::Number(v) => format!("{} {}", name?, trim_zeros(&format!("{v:.3}"))),
        Held::Level(gain) => format!(
            "{} {} dB",
            name?,
            crate::host::graphics::controls::decibels(gain)
        ),
        Held::Change(v) => format!("{} {:+}", name?, (v * 1000.0).round() / 1000.0 + 0.0),
        Held::Written(text) => format!("{} {text}", name?),
        Held::Option(chosen) => {
            name.map_or_else(|| chosen.to_string(), |n| format!("{n}: {chosen}"))
        }
    })
}

/// What a refusal's line says before its reason.
const REFUSED: &str = "refused: ";

/// The longest string argument a line shows as it is.
const SHOWN_CHARS: usize = 32;

/// One OSC argument, short. A float keeps three decimals and drops the tail of
/// zeros a placement in samples is full of.
/// A numeric argument as `f64`, whichever width the event carries it in.
fn number_arg(arg: &OscType) -> Option<f64> {
    match arg {
        OscType::Int(n) => Some(f64::from(*n)),
        OscType::Long(n) => Some(*n as f64),
        OscType::Float(f) => Some(f64::from(*f)),
        OscType::Double(f) => Some(*f),
        _ => None,
    }
}

fn one_arg(arg: &OscType) -> String {
    match arg {
        OscType::Int(n) => n.to_string(),
        OscType::Long(n) => n.to_string(),
        OscType::Float(f) => trim_zeros(&format!("{f:.3}")),
        OscType::Double(f) => trim_zeros(&format!("{f:.3}")),
        // a word is shown; a document (a paste's clipboard rides as one) is
        // counted, as a blob is, or it fills the line before its verb's end
        OscType::String(s) if s.chars().count() > SHOWN_CHARS || s.contains('\n') => {
            format!("<{} characters>", s.chars().count())
        }
        OscType::String(s) => s.clone(),
        OscType::Blob(b) => format!("<{} bytes>", b.len()),
        OscType::Bool(b) => b.to_string(),
        OscType::Nil => "nil".to_string(),
        other => format!("{other:?}"),
    }
}

/// `1.500` -> `1.5`, `2.000` -> `2`. Only for a string this module formatted,
/// so there is always a decimal point to find.
fn trim_zeros(s: &str) -> String {
    match s.find('.') {
        None => s.to_string(),
        Some(_) => s.trim_end_matches('0').trim_end_matches('.').to_string(),
    }
}

/// One window's status: what it has said.
#[derive(Debug, Default)]
pub struct Status {
    lines: VecDeque<Line>,
    /// **The hand's last report left no line**, so what its owner did with it
    /// is still to be said.
    pub unsaid: bool,
}

impl Status {
    /// Adds a line, **collapsing** it onto the last one when it is the same
    /// verb from the same widget.
    ///
    /// Without the collapse a drag would write a line per motion event: a clip
    /// pulled across a lane emits `clip` at every pointer sample, and the log
    /// of the gesture is one entry, not four hundred. Two *different* widgets
    /// reporting the same verb are two entries, which is why the widget is
    /// half the key.
    pub fn say(&mut self, line: Line) {
        if let Some(last) = self.lines.back_mut()
            && last.widget == line.widget
            && last.verb == line.verb
        {
            *last = line;
            return;
        }
        if self.lines.len() >= KEEP {
            self.lines.pop_front();
        }
        self.lines.push_back(line);
    }

    /// **Work under way ended**: what was refused for it is no longer said.
    /// Answers whether the newest line moved.
    pub fn settle(&mut self) -> bool {
        let stood = self.lines.back().is_some_and(Line::waits);
        self.lines.retain(|line| !line.waits());
        stood
    }

    /// The newest line, which is what the bar draws.
    pub fn last(&self) -> Option<&Line> {
        self.lines.back()
    }

    /// Every line kept, oldest first.
    pub fn lines(&self) -> impl DoubleEndedIterator<Item = &Line> {
        self.lines.iter()
    }

    /// How many lines are kept.
    pub fn len(&self) -> usize {
        self.lines.len()
    }

    /// Whether nothing has been said yet.
    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    /// Forgets every line.
    pub fn clear(&mut self) {
        self.lines.clear();
    }
}

/// The reserved key of **the last thing done**: the host's section that
/// shows the newest line and opens the others.
pub const HISTORY: &str = "history";

/// The reserved key of **what the element under the pointer says** of the
/// point it is over.
pub const READING: &str = "reading";

/// The verb of a check in the list of sections, the section's key after
/// it: the host's own, never reported.
pub const SHOW: &str = "status_show:";

/// The host's own sections a reader may hide, with what the list of
/// sections calls each.
pub const OWN: &[(&str, &str)] = &[
    (HISTORY, "Last action"),
    (READING, "Under the pointer"),
    (SERVER, "Server"),
];

/// The reserved key of **the server's state**: its rate, its load and its
/// synths, read from its `/server_status` reply while a bar shows it.
pub const SERVER: &str = "server";

/// How often the server is asked how it is, while a shown bar says it, in
/// milliseconds.
pub const SERVER_MS: u32 = 1000;

/// **Which server a bar speaks of**: the one that plays what its window
/// shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Player {
    /// The server the host is attached to.
    Attached,
    /// The applications' engine, which an application's window plays on.
    Applications,
}

/// What the server is asked how it is with.
pub fn server_status_ask() -> clausters_core::wire::osc::OscMessage {
    clausters_core::wire::osc::OscMessage {
        addr: "/server_status".into(),
        args: Vec::new(),
    }
}

/// **How the server is**, as its `/server_status.reply` says it
/// (`ugens synths groups defs avgCPU peakCPU nominal_sr actual_sr
/// late_blocks starved`): what a bar says of it in one section, and every
/// figure in the list a press on that section opens over the bar.
///
/// The three a server with no clock cannot say (the two loads and the late
/// blocks, nil on the wire) are `None`, never zero, as the reply's own
/// reference has it: zero would read as an idle engine.
#[derive(Debug, Clone, PartialEq)]
pub struct ServerStatus {
    pub ugens: i64,
    pub synths: i64,
    pub groups: i64,
    pub defs: i64,
    pub avg_cpu: Option<f64>,
    pub peak_cpu: Option<f64>,
    /// The rate the server was started at.
    pub nominal_sr: f64,
    /// The rate its device is measured to run at.
    pub actual_sr: f64,
    pub late_blocks: Option<i64>,
    pub starved: Option<i64>,
}

impl ServerStatus {
    /// Read from the reply's arguments; `None` for one too short to read.
    pub fn read(args: &[OscType]) -> Option<Self> {
        let int = |i: usize| match args.get(i)? {
            OscType::Int(n) => Some(i64::from(*n)),
            OscType::Long(n) => Some(*n),
            _ => None,
        };
        let number = |i: usize| args.get(i).and_then(number_arg);
        Some(Self {
            ugens: int(0)?,
            synths: int(1)?,
            groups: int(2)?,
            defs: int(3)?,
            avg_cpu: number(4),
            peak_cpu: number(5),
            nominal_sr: number(6)?,
            actual_sr: number(7).unwrap_or(f64::NAN),
            late_blocks: int(8),
            starved: int(9),
        })
    }

    /// **What a bar says of the server**: its rate, its average DSP load
    /// where it has a clock (the audio thread's time per block against its
    /// budget, not the process's CPU), and how many synths run, with a dot
    /// that warns past 80 percent of the block budget.
    pub fn section(&self) -> Section {
        let mut text = format!(
            "{} kHz",
            trim_zeros(&format!("{:.1}", self.nominal_sr / 1000.0))
        );
        if let Some(load) = self.avg_cpu {
            text.push_str(&format!(" | {}% DSP", load.round() as i64));
        }
        let synths = self.synths;
        text.push_str(&format!(
            " | {synths} synth{}",
            if synths == 1 { "" } else { "s" }
        ));
        let busy = self.avg_cpu.is_some_and(|l| l >= 80.0);
        Section {
            key: SERVER.into(),
            text,
            dot: Some(if busy { "warning" } else { "success" }.into()),
            tip: Some("Server".into()),
            side: Side::Right,
            live: true,
            ..Default::default()
        }
    }

    /// **Every figure, a row each** (what it is, and its value), in groups
    /// split by `None`: the node tree, the load, the rate. What the list a
    /// press on the bar's section opens shows.
    pub fn rows(&self) -> Vec<Option<(&'static str, String)>> {
        let percent =
            |v: Option<f64>| v.map_or_else(|| NO_CLOCK.to_string(), |v| format!("{v:.1}%"));
        let count = |v: Option<i64>| v.map_or_else(|| NO_CLOCK.to_string(), |v| v.to_string());
        let hz = |v: f64| {
            if v.is_finite() {
                format!("{} Hz", trim_zeros(&format!("{v:.2}")))
            } else {
                "-".to_string()
            }
        };
        vec![
            Some(("Synths", self.synths.to_string())),
            Some(("Groups", self.groups.to_string())),
            Some(("UGens", self.ugens.to_string())),
            Some(("Defs loaded", self.defs.to_string())),
            None,
            Some(("Average DSP load", percent(self.avg_cpu))),
            Some(("Peak DSP load", percent(self.peak_cpu))),
            Some(("Late blocks", count(self.late_blocks))),
            None,
            Some(("Sample rate", hz(self.nominal_sr))),
            Some(("Actual sample rate", hz(self.actual_sr))),
            Some(("Starved samples", count(self.starved))),
        ]
    }
}

/// What a figure a server with no clock cannot give reads as.
const NO_CLOCK: &str = "no clock";

pub use super::widget::{Held, Section, Side, sections_of};

/// **The sections a reader has hidden**, by key: the host's, once for every
/// window, kept among what it remembers.
pub type Hidden = std::collections::BTreeSet<String>;

/// What a part of the row is, for the hand.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    /// The section at this index of the bar's sections ([`Row::sections`]).
    Section(usize),
    /// The last thing done, which opens the others.
    History,
    /// What is under the pointer.
    Reading,
    /// The owner's work in progress.
    Progress,
}

/// **What one bar shows**: the owner's sections, what the reader hid, the
/// window's lines, what is under the pointer and the work in progress.
#[derive(Clone, Copy, Default)]
pub struct Row<'a> {
    /// Each section with the window whose verb it performs.
    pub sections: &'a [(i32, Section)],
    pub hidden: Option<&'a Hidden>,
    pub status: Option<&'a Status>,
    pub reading: Option<&'a str>,
    pub progress: Option<&'a (f32, String)>,
}

impl Row<'_> {
    fn shows(&self, key: &str) -> bool {
        !self.hidden.is_some_and(|h| h.contains(key))
    }
}

/// The size a section's icon is drawn at: a tool's.
pub fn icon_size(m: &Metrics) -> f32 {
    font::em_scale(font::Family::Ui, m.type_sm)
}

/// The character of a section's icon, where the host carries it.
fn icon_char(section: &Section) -> Option<char> {
    section
        .icon
        .as_deref()
        .and_then(clausters_gui_draw::font::outline::icon)
}

/// **How wide a section is**: its dot, its icon and its text, with a pad at
/// each side so the pressed area reaches past what is drawn.
pub fn section_w(section: &Section, m: &Metrics) -> f32 {
    let size = text_size(m);
    let mut w = 2.0 * m.pad;
    let mut parts = 0;
    if section.dot.is_some() {
        w += font::height(size) * 0.8;
        parts += 1;
    }
    if let Some(c) = icon_char(section) {
        w += font::width(&c.to_string(), icon_size(m));
        parts += 1;
    }
    if !section.text.is_empty() {
        w += if section.live {
            font::width_in(font::Family::Figures, &section.text, size)
        } else {
            font::width(&section.text, size)
        };
        parts += 1;
    }
    w + (parts.max(1) - 1) as f32 * m.pad * 0.5
}

/// The progress' share of a band `w` wide: its bar, and its name beside it.
fn progress_w(progress: &(f32, String), band_w: f32, m: &Metrics) -> f32 {
    let bar = (band_w * 0.2).min(6.0 * m.control_h).max(0.0);
    let label = if progress.1.is_empty() {
        0.0
    } else {
        font::width(&progress.1, text_size(m)) + m.pad
    };
    bar + label + m.pad
}

/// **Where each part of the row is in `band`**: the one placement the frame
/// draws and the hit test reads, so a press lands on what was drawn.
///
/// The left group runs from the left edge in order; the right group stands
/// against the right edge in order, the progress last of all and what is
/// under the pointer first, so a reading that comes and goes does not move
/// the buttons beside it. The last thing done takes what is left between
/// them, and is the first to give its room up: a group that does not fit is
/// cut at the far end of the band.
pub fn row(row: &Row, band: Rect, m: &Metrics) -> Vec<(Part, Rect)> {
    let mut parts = Vec::new();
    let line = Rect::new(band.x, band.y, band.w, band.h);
    let start = band.x + m.pad * 0.5;
    let end = band.x + band.w - m.pad * 0.5;
    let at = |x: f32, w: f32| Rect::new(x, line.y, w.max(0.0), line.h);
    // the right group, from the right edge leftward
    let mut right = end;
    if let Some(progress) = row.progress {
        let w = progress_w(progress, band.w, m).min(right - start);
        right -= w;
        parts.push((Part::Progress, at(right, w)));
    }
    let shown = |s: &&(usize, &Section)| row.shows(&s.1.key);
    let rights: Vec<(usize, &Section)> = row
        .sections
        .iter()
        .map(|(_, s)| s)
        .enumerate()
        .filter(|(_, s)| s.side == Side::Right)
        .collect();
    for (i, section) in rights.iter().filter(shown).rev() {
        let w = section_w(section, m);
        if right - w < start {
            break;
        }
        right -= w;
        parts.push((Part::Section(*i), at(right, w)));
    }
    if let Some(reading) = row.reading.filter(|r| !r.is_empty() && row.shows(READING)) {
        // what the sections at the left and the last thing done leave of
        // the line, and six tenths of it where they would take more
        let lefts: f32 = row
            .sections
            .iter()
            .filter(|(_, s)| s.side == Side::Left && row.shows(&s.key))
            .map(|(_, s)| section_w(s, m))
            .sum();
        let said = row
            .status
            .filter(|_| row.shows(HISTORY))
            .and_then(Status::last)
            .map_or(0.0, |line| {
                font::width(&line.text, text_size(m)) + 1.5 * m.pad
            });
        let line = right - start;
        let room = (line * 0.6).max(line - lefts - said).max(0.0);
        let w = font::width_in(font::Family::Figures, reading, text_size(m));
        let w = (w + 2.0 * m.pad).min(room);
        right -= w;
        parts.push((Part::Reading, at(right, w)));
    }
    // the left group, from the left edge rightward, up to the right group
    let mut left = start;
    for (i, (_, section)) in row.sections.iter().enumerate() {
        if section.side != Side::Left || !row.shows(&section.key) {
            continue;
        }
        let w = section_w(section, m);
        if left + w > right {
            break;
        }
        parts.push((Part::Section(i), at(left, w)));
        left += w;
    }
    // what is left is the last thing done's
    if row.shows(HISTORY) && row.status.is_some_and(|s| !s.is_empty()) && right - left > m.pad {
        parts.push((Part::History, at(left, right - left)));
    }
    parts
}

/// The part of the row at `x`, if any.
pub fn part_at(parts: &[(Part, Rect)], x: f32) -> Option<Part> {
    parts
        .iter()
        .find(|(_, r)| x >= r.x && x < r.x + r.w)
        .map(|(p, _)| *p)
}

/// Whether window `tree` carries a status bar at all -- its `status` prop,
/// which is on by default.
///
/// Default **on** because the bar is the host's own voice, and a voice nobody
/// turns on is a voice nobody hears: the refusals this exists to show were
/// already being said, into nothing. A window that wants the pixels back says
/// `status: false`.
pub fn shown(tree: &Widget) -> bool {
    matches!(tree.kind, WidgetKind::Window { status: true, .. })
}

/// **The sections window `tree`'s owner puts on its bar** (`status_items`).
pub fn sections(tree: &Widget) -> &[Section] {
    match &tree.kind {
        WidgetKind::Window { status_items, .. } => status_items,
        _ => &[],
    }
}

/// **The size the bar's lines are drawn at**: the smallest of the type
/// scale, a status line's.
pub fn text_size(m: &Metrics) -> f32 {
    font::em_scale(font::Family::Ui, m.type_xs)
}

/// The band the status bar occupies inside `area`, or `None` when this window
/// has none: one line along its bottom edge.
///
/// **Both the renderer and the hit test call it**, which is the point of it
/// being one function: a bar drawn over pixels the layout also handed to a
/// widget would be a bar that swallows presses meant for the widget under it,
/// and a bar the layout avoided but the frame did not draw would be a strip of
/// window that does nothing.
///
/// `away` is a pane whose bar is its dock's footer's, which carves none.
pub fn bar(tree: &Widget, away: bool, area: Rect, m: &Metrics) -> Option<Rect> {
    if !shown(tree) || away {
        return None;
    }
    let h = m.status_h.max(1.0).min(area.h);
    Some(Rect::new(area.x, area.y + area.h - h, area.w, h))
}

/// The height a status bar costs a window that is being fitted to its
/// content -- zero when it has none.
pub fn bar_h(tree: &Widget, m: &Metrics) -> f32 {
    if shown(tree) {
        m.status_h.max(1.0)
    } else {
        0.0
    }
}

/// `area` with the status band taken off -- where the window's tree is laid out.
pub fn content(tree: &Widget, away: bool, area: Rect, m: &Metrics) -> Rect {
    match bar(tree, away, area, m) {
        Some(band) => Rect::new(area.x, area.y, area.w, (area.h - band.h).max(0.0)),
        None => area,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(verb: &str) -> Line {
        Line {
            kind: Kind::Did,
            widget: Some(1),
            verb: verb.to_string(),
            text: verb.to_string(),
        }
    }

    #[test]
    fn one_verb_from_one_widget_collapses_onto_its_own_line() {
        let mut s = Status::default();
        for _ in 0..400 {
            s.say(line("clip"));
        }
        assert_eq!(s.len(), 1, "a drag's motion events are one entry");
        s.say(line("lane"));
        assert_eq!(s.len(), 2, "a different verb is a different entry");
        let mut other = line("lane");
        other.widget = Some(2);
        s.say(other);
        assert_eq!(s.len(), 3, "the same verb from another widget is its own");
    }

    #[test]
    fn the_log_forgets_its_oldest_line_past_the_cap() {
        let mut s = Status::default();
        for i in 0..(KEEP + 10) {
            s.say(line(&format!("verb{i}")));
        }
        assert_eq!(s.len(), KEEP);
        assert_eq!(s.last().unwrap().verb, format!("verb{}", KEEP + 9));
    }

    #[test]
    fn a_note_is_the_machines_line_and_collapses_by_its_verb() {
        let mut s = Status::default();
        s.say(Line::of_note(
            "key",
            "key Char('q'): widget 9 did not take it".into(),
        ));
        s.say(Line::of_note(
            "key",
            "key Char('e'): widget 9 did not take it".into(),
        ));
        assert_eq!(s.len(), 1, "one verb, one line");
        let last = s.last().unwrap();
        assert_eq!(last.kind, Kind::Note);
        assert_eq!(last.widget, None, "a note is the window's, not a widget's");
        assert!(last.text.ends_with("did not take it"));
        // ...and it does not collapse onto what the hand did.
        s.say(line("clip"));
        assert_eq!(s.len(), 2);
    }

    /// **The server's section says its rate, its load and its synths**, a
    /// load of a server with no clock left out, and a busy one marked.
    #[test]
    fn the_server_says_its_rate_its_load_and_its_synths() {
        let reply = |load: OscType| {
            vec![
                OscType::Int(40),
                OscType::Int(3),
                OscType::Int(2),
                OscType::Int(9),
                load.clone(),
                load,
                OscType::Double(48000.0),
                OscType::Double(48000.0),
                OscType::Int(0),
                OscType::Long(0),
            ]
        };
        let s = ServerStatus::read(&reply(OscType::Float(2.6)))
            .unwrap()
            .section();
        assert_eq!(s.text, "48 kHz | 3% DSP | 3 synths");
        assert_eq!(s.dot.as_deref(), Some("success"));
        let s = ServerStatus::read(&reply(OscType::Nil)).unwrap().section();
        assert_eq!(s.text, "48 kHz | 3 synths", "no clock, no load");
        let s = ServerStatus::read(&reply(OscType::Float(91.0)))
            .unwrap()
            .section();
        assert_eq!(s.dot.as_deref(), Some("warning"));
        let mut one = reply(OscType::Float(0.0));
        one[1] = OscType::Int(1);
        one[6] = OscType::Double(44100.0);
        assert_eq!(
            ServerStatus::read(&one).unwrap().section().text,
            "44.1 kHz | 0% DSP | 1 synth"
        );
    }

    /// **Every figure of the reply has a row**, in three groups, and what a
    /// server with no clock cannot say reads as that rather than as zero.
    #[test]
    fn the_server_s_figures_are_each_a_row() {
        let reply = |load: OscType, late: OscType| {
            vec![
                OscType::Int(40),
                OscType::Int(3),
                OscType::Int(2),
                OscType::Int(9),
                load.clone(),
                load,
                OscType::Double(48000.0),
                OscType::Double(47999.5),
                late,
                OscType::Long(12),
            ]
        };
        let rows = |args: &[OscType]| -> Vec<String> {
            ServerStatus::read(args)
                .unwrap()
                .rows()
                .into_iter()
                .map(|r| r.map_or_else(|| "-".into(), |(k, v)| format!("{k}: {v}")))
                .collect()
        };
        assert_eq!(
            rows(&reply(OscType::Float(2.5), OscType::Int(1))),
            [
                "Synths: 3",
                "Groups: 2",
                "UGens: 40",
                "Defs loaded: 9",
                "-",
                "Average DSP load: 2.5%",
                "Peak DSP load: 2.5%",
                "Late blocks: 1",
                "-",
                "Sample rate: 48000 Hz",
                "Actual sample rate: 47999.5 Hz",
                "Starved samples: 12",
            ]
        );
        let none = rows(&reply(OscType::Nil, OscType::Nil));
        assert_eq!(none[5], "Average DSP load: no clock");
        assert_eq!(none[7], "Late blocks: no clock");
        assert!(ServerStatus::read(&[OscType::Int(1)]).is_none());
    }

    /// **The reading and the last thing done share the line**: a reading has
    /// what the last thing done leaves, so both are whole where both fit, and
    /// six tenths of the line where they do not.
    #[test]
    fn a_reading_takes_what_the_last_act_leaves() {
        let m = Metrics::default();
        let band = Rect::new(0.0, 0.0, 1000.0, 24.0);
        let reading = "x".repeat(110);
        let width = |said: &str| {
            let mut status = Status::default();
            status.say(Line::of_note("a", said.into()));
            let row_of = Row {
                sections: &[],
                hidden: None,
                status: Some(&status),
                reading: Some(&reading),
                progress: None,
            };
            let parts = row(&row_of, band, &m);
            let at = |part: Part| parts.iter().find(|(p, _)| *p == part).unwrap().1.w;
            (at(Part::Reading), at(Part::History))
        };
        let need = font::width(&reading, text_size(&m)) + 2.0 * m.pad;
        assert!(need > 600.0 && need < 900.0, "{need}");
        assert!((width("Copy").0 - need).abs() < 0.5, "whole");
        let (shared, said) = width(&"y".repeat(200));
        assert!(shared < need && said > 300.0, "{shared} {said}");
    }

    #[test]
    fn a_refusal_reads_as_one_and_carries_the_reason() {
        let args = vec![
            OscType::String("refused".into()),
            OscType::String("draw".into()),
            OscType::String("zoom in to draw: one pixel is 431 samples".into()),
        ];
        let l = Line::of_event(7, "", &serde_json::Map::new(), &args, None).expect("a refusal");
        assert_eq!(l.kind, Kind::Refused);
        assert_eq!(
            l.text,
            "refused draw: zoom in to draw: one pixel is 431 samples"
        );
    }

    #[test]
    fn an_owners_reason_is_a_refusal_too() {
        let off = Line::of_reason(Some(3), "called off");
        assert_eq!((off.text.as_str(), off.refusal()), ("called off", None));
        let l = Line::of_reason(Some(3), "a marker is the message it sends");
        assert_eq!(l.kind, Kind::Refused);
        assert_eq!(l.text, "refused: a marker is the message it sends");
    }

    /// The line an event from a widget of `kind` with `props` leaves.
    fn said(kind: &str, props: &str, args: &[OscType]) -> Option<String> {
        let props = serde_json::from_str(props).unwrap();
        Line::of_event(4, kind, &props, args, None).map(|l| l.text)
    }

    /// **A line says what the hand did in the window's words**: a verb by its
    /// entry's label or the verb table's, a button by its label, a choice by
    /// the option chosen, a labeled control by its label and value.
    #[test]
    fn a_line_says_the_act_in_the_windows_words() {
        let menu = [
            OscType::String("menu".into()),
            OscType::String("send_to:0".into()),
        ];
        assert_eq!(
            said(
                "button",
                r#"{"menu":[{"label":"Reverb","verb":"send_to:0"}]}"#,
                &menu
            ),
            Some("Reverb".into())
        );
        let verb = [
            OscType::String("menu".into()),
            OscType::String("view_all".into()),
        ];
        assert_eq!(said("window", "{}", &verb), Some("Zoom to fit".into()));
        // an entry of a menu inside a menu says its label too
        let nested = r#"{"menu":[{"label":"File","menu":[
            {"label":"Page","menu":[{"label":"Page Text...","verb":"dialog:text"}]}]}]}"#;
        let pick = ["menu", "dialog:text"].map(|s| OscType::String(s.into()));
        assert_eq!(said("window", nested, &pick), Some("Page Text...".into()));
        let click = [OscType::String("click".into())];
        assert_eq!(
            said("button", r#"{"label":"Group"}"#, &click),
            Some("Group".into())
        );
        let one = [OscType::Int(1)];
        assert_eq!(
            said("choice", r#"{"options":["Mixer","Groups"]}"#, &one),
            Some("Groups".into())
        );
        assert_eq!(
            said("toggle", r#"{"label":"Loop"}"#, &one),
            Some("Loop on".into())
        );
        // **a tip names it before its label**: a strip's `M` is "Mute", and
        // a fader with no label is named by its tip alone
        assert_eq!(
            said("toggle", r#"{"label":"M","tip":"Mute"}"#, &one),
            Some("Mute on".into())
        );
        assert_eq!(
            said("slider", r#"{"tip":"Level"}"#, &[OscType::Float(0.5)]),
            Some("Level 0.5".into())
        );
        assert_eq!(
            said(
                "slider",
                r#"{"tip":"Cutoff","max":20000,"suffix":" Hz"}"#,
                &[OscType::Float(1234.567)]
            ),
            Some("Cutoff 1235 Hz".into())
        );
        let half = [OscType::Float(0.5)];
        assert_eq!(
            said("knob", r#"{"label":"Pan"}"#, &half),
            Some("Pan 0.5".into())
        );
    }

    /// **What says nothing to whoever uses the window leaves no line**: an
    /// element's own payload, the focus, a press and a release, a control
    /// with no label.
    #[test]
    fn a_payload_or_a_tag_leaves_no_line() {
        let tracks = [
            OscType::String("tracks".into()),
            OscType::String("one".into()),
            OscType::Float(100.0),
        ];
        assert_eq!(
            said("multitrack", "{}", &tracks),
            Some("Tracks edited".into()),
            "words, and none of the payload"
        );
        assert_eq!(said("text", "{}", &tracks), None, "a field that says so");
        let held = [OscType::String("tracks_marked".into())];
        assert_eq!(said("multitrack", "{}", &held), None);
        let focus = [OscType::String("focus".into()), OscType::Int(1)];
        assert_eq!(said("slider", r#"{"label":"Gain"}"#, &focus), None);
        let press = [OscType::String("press".into())];
        assert_eq!(said("button", r#"{"label":"Group"}"#, &press), None);
        assert_eq!(said("slider", "{}", &[OscType::Float(0.42)]), None);
    }

    /// **What was refused for work under way is no longer said once it ends**,
    /// and every other line stays.
    #[test]
    fn a_refusal_for_pending_work_goes_with_the_work() {
        let props = serde_json::Map::new();
        let refused = |why: &str| Line::of_refused("normalize", &props, why);
        let mut status = Status::default();
        status.say(Line::of_owner("saved"));
        assert!(!status.settle());
        for what in ["the object", "the file"] {
            status.say(refused(&format!("{what} has pending work")));
        }
        assert!(status.settle(), "the newest line moved");
        let left = status.last().expect("what stood before").text.clone();
        assert_eq!(left, "saved");
        status.say(refused("select the span to normalize"));
        assert!(!status.settle(), "one that is still so stays");
        assert_eq!(status.len(), 2);
    }
}
