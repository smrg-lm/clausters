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
//! # Closed, open, hidden
//!
//! Closed it is one line: the newest. Clicking it **opens** it into the app's
//! log area -- the last several lines, newest at the bottom -- and clicking
//! again closes it. A window that wants neither says `status: false`, and the
//! band is not carved at all: the content gets the pixels back.
//!
//! # What the owner puts there
//!
//! One thing, and not as a line: the window's `progress` prop, work the owner
//! is doing for it (an offline render an edit waits on), drawn at the band's
//! right end as its name and a bar. The host cannot know how far a render in
//! the owner has got, so that fact crosses as the prop it is; the log stays
//! the host's own.
//!
//! # What the element under the pointer says
//!
//! Beside them, and not as a line either: what the element the pointer is
//! over says of the point under it (`Element::reading`, a roll's note with its
//! pitch, velocity and channel), drawn at the band's right end while the
//! pointer is there. It is read each frame the band is drawn and enters no
//! history, since a hover is no act.
//!
//! It is per window and it does not travel. A status line is what this window
//! just did, in the same sense a selection is what this window is holding, and
//! the document is explicit that neither is part of what is edited.

use std::collections::VecDeque;

use clausters_core::wire::osc::OscType;

use super::protocol::string_arg;
use super::widget::{Widget, WidgetKind};
use clausters_gui_draw::font;
use clausters_gui_draw::metrics::Metrics;
use clausters_gui_draw::rect::Rect;

/// How many lines one window keeps. Past it the oldest is dropped: this is a
/// window's recent history, not a transcript -- a session's transcript is the
/// log the host already writes.
pub const KEEP: usize = 128;

/// How many lines the **open** bar shows, before the window's own height has
/// its say ([`bar`]).
pub const OPEN_LINES: usize = 8;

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
    /// **What an element reports of its own structure leaves no line** -- a
    /// multitrack's tracks, its boxes held, a curve's
    /// points -- nor does the focus moving, a press or a release, nor a
    /// control with no label: the picture says each of those, and a line of
    /// one could only repeat the owner's tag and its payload, which tells
    /// whoever uses the window nothing *(found 2026-12-10: the line read
    /// `menu open_recent <90 characters>`, `value 1`, `focus 1`)*.
    pub fn of_event(
        widget: i32,
        kind: &str,
        props: &serde_json::Map<String, serde_json::Value>,
        args: &[OscType],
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
        let text = match (kind, tag) {
            (_, "menu") => {
                let verb = string_arg(args, 1)?;
                props
                    .get("menu")
                    .and_then(serde_json::Value::as_array)
                    .and_then(|entries| entries.iter().find(|e| e["verb"] == verb))
                    .and_then(|e| e["label"].as_str())
                    .map_or_else(|| crate::host::keymap::describe(verb), str::to_string)
            }
            ("button", "click") => label?.to_string(),
            ("choice", "") => {
                let options = props.get("options")?.as_array()?;
                let chosen = options.get(number? as usize)?.as_str()?;
                label.map_or_else(|| chosen.to_string(), |l| format!("{l}: {chosen}"))
            }
            ("toggle", "") => format!("{} {}", label?, if number? != 0.0 { "on" } else { "off" }),
            ("slider" | "knob" | "number", "") => {
                format!("{} {}", label?, trim_zeros(&format!("{:.3}", number?)))
            }
            _ => return None,
        };
        Some(Line {
            kind: Kind::Did,
            widget: Some(widget),
            verb: if tag.is_empty() { "value" } else { tag }.to_string(),
            text,
        })
    }

    pub fn of_reason(widget: Option<i32>, reason: &str) -> Line {
        Line {
            kind: Kind::Refused,
            widget,
            verb: "refused".to_string(),
            text: format!("refused: {reason}"),
        }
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

/// One window's status: what it has said, and whether the bar is open.
#[derive(Debug, Default)]
pub struct Status {
    lines: VecDeque<Line>,
    open: bool,
    /// How many lines **above the newest** the open log is anchored at. `0` is
    /// the bottom, which is where a log is read from.
    scroll: usize,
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
        // **A reader who scrolled up is left where they were.** The anchor
        // counts from the newest line, so a line arriving under it would slide
        // the whole log up under the pointer -- which is how a log becomes
        // unreadable exactly while something is happening in it. At the bottom
        // (`0`) it follows, which is the other half of the same rule.
        if self.scroll > 0 {
            self.scroll = (self.scroll + 1).min(KEEP);
        }
    }

    /// The newest line, which is what the closed bar draws.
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

    /// Whether the bar is opened into the log area.
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Opens or closes it. Returns whether that changed anything, so a front
    /// repaints on a toggle and not on a press that landed elsewhere.
    ///
    /// Closing returns it to the bottom: the closed bar draws the newest line
    /// and nothing else, so a bar reopened where it was left would be a bar
    /// showing one thing and then, on the next click, a different one.
    pub fn set_open(&mut self, open: bool) -> bool {
        let moved = self.open != open;
        self.open = open;
        if !open {
            self.scroll = 0;
        }
        moved
    }

    /// Where the open log is anchored: how many lines above the newest.
    pub fn scroll(&self) -> usize {
        self.scroll
    }

    /// Moves the anchor by `lines` (positive is **back through the log**),
    /// with `visible` lines on screen. Returns whether it moved.
    ///
    /// The floor is the bottom and the ceiling is the oldest line still on
    /// screen: scrolling past either end would leave the band blank, and a log
    /// that can be scrolled into nothing reads as a log that lost its contents.
    pub fn scroll_by(&mut self, lines: isize, visible: usize) -> bool {
        let ceiling = self.lines.len().saturating_sub(visible.max(1));
        let want = (self.scroll as isize + lines).clamp(0, ceiling as isize) as usize;
        let moved = want != self.scroll;
        self.scroll = want;
        moved
    }

    /// How many of this log's lines fit in `band` -- what the scroll clamps
    /// against, and what the drawing stops at. One function so the two agree:
    /// a clamp that allowed one line more than the band draws would scroll to
    /// a position that looks like the end of the log and is not.
    pub fn visible_lines(band: Rect, m: &Metrics) -> usize {
        let advance = font::line_advance(text_size(m)).max(1.0);
        (((band.h - m.pad) / advance).floor().max(1.0)) as usize
    }

    /// Forgets every line. The bar stays where it is -- clearing a log is not
    /// closing it.
    pub fn clear(&mut self) {
        self.lines.clear();
    }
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

/// **The size the bar's lines are drawn at**: the smallest of the type
/// scale, a status line's.
pub fn text_size(m: &Metrics) -> f32 {
    font::em_scale(font::Family::Ui, m.type_xs)
}

/// The band the status bar occupies inside `area`, or `None` when this window
/// has none.
///
/// **Both the renderer and the hit test call it**, which is the point of it
/// being one function: a bar drawn over pixels the layout also handed to a
/// widget would be a bar that swallows presses meant for the widget under it,
/// and a bar the layout avoided but the frame did not draw would be a strip of
/// window that does nothing.
///
/// Open, it asks for [`OPEN_LINES`] lines and takes what the window can spare:
/// a log that ate its own window would be a log with nothing to report about.
pub fn bar(tree: &Widget, status: Option<&Status>, area: Rect, m: &Metrics) -> Option<Rect> {
    if !shown(tree) {
        return None;
    }
    let line = m.status_h.max(1.0);
    let want = if status.is_some_and(Status::is_open) {
        line * OPEN_LINES as f32
    } else {
        line
    };
    // A third of the window, and never more than half of it: the bar is chrome
    // over the work, and the work stays the larger half of its own window.
    let h = want.min(area.h * 0.5).min(area.h);
    Some(Rect::new(area.x, area.y + area.h - h, area.w, h))
}

/// The height a **closed** status bar costs a window that is being fitted to
/// its content -- zero when it has none.
///
/// Only the closed height, and deliberately: a window is sized when it opens,
/// and opening the log is a thing a hand does afterwards to a window that
/// already has a size. Growing the OS window under the reader's pointer to
/// make room for a log would move the work they were looking at.
pub fn bar_h(tree: &Widget, m: &Metrics) -> f32 {
    if shown(tree) {
        m.status_h.max(1.0)
    } else {
        0.0
    }
}

/// `area` with the status band taken off -- where the window's tree is laid out.
pub fn content(tree: &Widget, status: Option<&Status>, area: Rect, m: &Metrics) -> Rect {
    match bar(tree, status, area, m) {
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
    fn the_log_scrolls_back_and_stops_at_both_ends() {
        let mut s = Status::default();
        for i in 0..20 {
            s.say(line(&format!("verb{i}")));
        }
        assert_eq!(s.scroll(), 0, "a log opens at its newest line");
        assert!(!s.scroll_by(-1, 5), "and does not scroll past it");
        assert!(s.scroll_by(3, 5));
        assert_eq!(s.scroll(), 3);
        // The ceiling is the oldest line still on screen, so the band never
        // scrolls into nothing.
        assert!(s.scroll_by(100, 5));
        assert_eq!(s.scroll(), 15, "20 lines, 5 of them visible");
        assert!(!s.scroll_by(1, 5));
    }

    #[test]
    fn a_line_arriving_leaves_a_scrolled_reader_where_they_were() {
        let mut s = Status::default();
        for i in 0..20 {
            s.say(line(&format!("verb{i}")));
        }
        s.scroll_by(4, 5);
        s.say(line("something-new"));
        assert_eq!(s.scroll(), 5, "the anchor followed its own lines up");
        // ...and closing it returns to the bottom, which is all the closed bar
        // can show.
        s.set_open(true);
        s.set_open(false);
        assert_eq!(s.scroll(), 0);
    }

    /// A note is the third kind and collapses like the other two, so a note
    /// said once per motion of a drag is one line rather than four hundred.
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

    #[test]
    fn a_refusal_reads_as_one_and_carries_the_reason() {
        let args = vec![
            OscType::String("refused".into()),
            OscType::String("draw".into()),
            OscType::String("zoom in to draw: one pixel is 431 samples".into()),
        ];
        let l = Line::of_event(7, "", &serde_json::Map::new(), &args).expect("a refusal");
        assert_eq!(l.kind, Kind::Refused);
        assert_eq!(
            l.text,
            "refused draw: zoom in to draw: one pixel is 431 samples"
        );
    }

    #[test]
    fn an_owners_reason_is_a_refusal_too() {
        let l = Line::of_reason(Some(3), "a marker is the message it sends");
        assert_eq!(l.kind, Kind::Refused);
        assert_eq!(l.text, "refused: a marker is the message it sends");
    }

    /// The line an event from a widget of `kind` with `props` leaves.
    fn said(kind: &str, props: &str, args: &[OscType]) -> Option<String> {
        let props = serde_json::from_str(props).unwrap();
        Line::of_event(4, kind, &props, args).map(|l| l.text)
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
        assert_eq!(said("multitrack", "{}", &tracks), None);
        let focus = [OscType::String("focus".into()), OscType::Int(1)];
        assert_eq!(said("slider", r#"{"label":"Gain"}"#, &focus), None);
        let press = [OscType::String("press".into())];
        assert_eq!(said("button", r#"{"label":"Group"}"#, &press), None);
        assert_eq!(said("slider", "{}", &[OscType::Float(0.42)]), None);
    }
}
