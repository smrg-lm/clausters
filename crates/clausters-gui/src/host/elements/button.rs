//! `button` -- a push whose **press is the event**, in the two shapes a control
//! signal comes in: a gate that is held, or one message and nothing after it.
//!
//! The smallest thing that has to know it is **being pressed**. Its held state
//! used to travel the other way round the world -- into the gesture machine as a
//! `Drag::Button`, and back down into the frame as a `FrameInputs` field -- for
//! no reason but that a `WidgetKind` arm is data the host matches on and cannot
//! own anything. Here it is a `bool` on the thing that is held.
//!
//! **Press and release are the primitives**, and everything else a pointer does
//! to a button is composed from them: a click is a press and a release that
//! landed inside, a double click is two of those inside a window. Those are
//! *gestures*, they belong to the gesture machine, and none of them is a mode
//! here -- what a mode says is only which of the two primitives reaches the
//! server.
//!
//! **A button says two things at once, to two audiences.** Its **value** is a
//! control signal -- `on`/`off`, which `/gui_bind` forwards to the audio server
//! without the script ever seeing it. Its **interface events** are what the
//! hand did -- `"press"`, `"release"`, and `"click"` when the release landed on
//! the button rather than off it -- which go to the script whether the widget is
//! bound or not ([`Events::and_interface`]). That is why one element serves
//! both an instrument's gate and a panel's command: the two readings are two
//! vocabularies, not two widgets.

use serde_json::{Map, Value};

use clausters_core::wire::osc::OscType;
use clausters_editing::verbs::ActionState;

use crate::host::graphics::controls;
use crate::host::keymap::Chord;
use crate::host::pointer::Pointer;
use crate::host::widget::element::{Claim, Ctx, Element, Events, Input};
use crate::host::widget::size::{Natural, control_box};
use crate::host::widget::{TextSize, parse};
use clausters_gui_draw::draw::Draw;
use clausters_gui_draw::metrics::Metrics;

use super::switch_value;

/// **When a button emits** -- the whole of what separates the two control
/// signals one element serves.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Mode {
    /// `on` at the press, `off` when it is let go: the value lasts exactly as
    /// long as the button is held. What an envelope's gate reads, and what a
    /// trigger control ignores the tail of by definition.
    #[default]
    Gate,
    /// `on` at the press and nothing after it: one message, the bang.
    ///
    /// **A widget cannot make a value instantaneous.** What is sent is held by
    /// whoever receives it, so this is a bang only against something that
    /// returns to zero on its own: a `tr` control, which the server resets
    /// after one block, or a script, for which one message *is* an event. On a
    /// plain control it leaves `on` standing, which is why the clients refuse
    /// to build that pair.
    Press,
}

/// The interface events a button reports, named once so the host and the two
/// clients cannot spell them apart (`docs/gui-protocol.md` is the reference).
pub const PRESS: &str = "press";
pub const RELEASE: &str = "release";
pub const CLICK: &str = "click";

/// A `verb` prop: a non-empty word, or none.
fn verb_of(v: Option<&Value>) -> Option<String> {
    v.and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn mode_from(v: &Value) -> Option<Mode> {
    match v.as_str()? {
        "gate" => Some(Mode::Gate),
        "press" => Some(Mode::Press),
        _ => None,
    }
}

/// A push button.
#[derive(Debug, Clone)]
pub struct Button {
    pub label: Option<String>,
    pub text_size: TextSize,
    pub mode: Mode,
    /// What the press sends, and what the release sends under [`Mode::Gate`].
    /// `1`/`0` unless the def named another pair.
    pub on: f32,
    pub off: f32,
    /// The `icon` prop: a glyph of the font drawn before the label, or in its
    /// place when there is none.
    pub icon: Option<char>,
    /// The `flat` prop: no fill until the pointer is over it -- the look a row
    /// of tools wants, and like a tool it takes no focus.
    pub flat: bool,
    /// The `verb` prop: the button is a **tool** -- a click performs the verb
    /// as a key bound to it would, and reports nothing of its own. A tool
    /// takes no focus, and a press on it leaves the focus where it was: what
    /// it acts on is what the focus is on.
    pub verb: Option<String>,
    /// The `variant` prop: what the button is for, read in its fill, edge
    /// and ink -- the design system's variants. `flat` is the ghost one.
    pub variant: controls::Variant,
    /// The `size` prop: the height of its box.
    pub size: controls::ButtonSize,
    /// Whether its `text_size` was named: one that was not draws at the
    /// interface's size of the type scale, in the medium weight.
    sized: bool,
    /// The `default` prop: the **default action** of the dialog it is in,
    /// which has the keyboard when the dialog comes up and has no field to
    /// give it to.
    pub default: bool,
    /// The `chord` prop: the keys that press it while the dialog it is in is
    /// up (`"Ctrl+L"`), as a platform's dialog has keys of its own.
    pub chord: Option<Chord>,
    /// Whether it is being held right now -- drawn pressed.
    held: bool,
}

/// A `chord` prop: a chord as the key table spells it, or none -- a
/// button's, and a path bar's.
pub(super) fn chord_of(v: Option<&Value>) -> Option<Chord> {
    let text = v.and_then(Value::as_str).filter(|s| !s.is_empty())?;
    match Chord::parse(text) {
        Ok(chord) => Some(chord),
        Err(why) => {
            crate::host::diag::warn!("chord {why}");
            None
        }
    }
}

pub(super) fn build(
    props: &Map<String, Value>,
    _blobs: &[Vec<u8>],
) -> Result<Box<dyn Element>, String> {
    Ok(Box::new(from_props(props)))
}

impl Button {
    /// **Whether it is drawn held**: while the hand holds it, unless its verb
    /// reads a switch or a choice, which is drawn as the reading says and
    /// nothing else. The reading changes when the owner has done the verb,
    /// after the release; drawn held under the hand as well, a click showed
    /// the switch on, off as the hand let go, and on again when the reading
    /// came. A key never held it, and a click now looks as the key does.
    fn active(&self, state: Option<&ActionState>) -> bool {
        match state.and_then(|s| s.checked) {
            Some(on) => on,
            None => self.held,
        }
    }

    /// The scale its words are drawn at.
    fn face(&self, m: &Metrics, scale: f32) -> f32 {
        if self.sized {
            self.text_size.at(m, scale)
        } else {
            controls::ui_size(clausters_gui_draw::font::Family::UiMedium, m)
        }
    }

    /// How tall its box is: its size's, or its text's where that is taller.
    fn box_h(&self, m: &Metrics, scale: f32) -> f32 {
        let h = self.size.height(m);
        if self.sized {
            h.max(control_box(self.face(m, scale), m))
        } else {
            h
        }
    }
}

fn from_props(props: &Map<String, Value>) -> Button {
    Button {
        label: parse::label(props),
        text_size: parse::text_size(props),
        mode: props.get("mode").and_then(mode_from).unwrap_or_default(),
        on: parse::number(props, "on", 1.0),
        off: parse::number(props, "off", 0.0),
        icon: props.get("icon").and_then(crate::host::menu::icon_of),
        flat: props.get("flat").and_then(parse::truthy).unwrap_or(false),
        verb: verb_of(props.get("verb")),
        // **a button naming no variant is an outlined one**: its edge and
        // its shadow read on any ground the host draws, where the
        // `secondary` fill is the `panel` ground's own colour and left a
        // button with no relief in every layout outside a dialog; the
        // primary fill stays a choice the owner makes for its one action
        variant: props
            .get("variant")
            .and_then(Value::as_str)
            .and_then(controls::Variant::from_str)
            .unwrap_or(controls::Variant::Outline),
        size: props
            .get("size")
            .and_then(Value::as_str)
            .and_then(controls::ButtonSize::from_str)
            .unwrap_or_default(),
        sized: props.contains_key("text_size"),
        default: props
            .get("default")
            .and_then(parse::truthy)
            .unwrap_or(false),
        chord: chord_of(props.get("chord")),
        held: false,
    }
}

impl Element for Button {
    /// The button under the pointer says its name.
    fn held(&self) -> Option<(Option<&str>, crate::host::widget::Held<'_>)> {
        Some((self.label.as_deref(), crate::host::widget::Held::Nothing))
    }

    fn kept(&self) -> &'static [&'static str] {
        &[]
    }

    fn set(&mut self, key: &str, v: &Value) -> bool {
        match key {
            "label" => parse::set_label(&mut self.label, v),
            "text_size" => {
                self.sized = true;
                parse::set_size(&mut self.text_size, v)
            }
            "variant" => v
                .as_str()
                .and_then(controls::Variant::from_str)
                .map(|x| self.variant = x)
                .is_some(),
            "size" => v
                .as_str()
                .and_then(controls::ButtonSize::from_str)
                .map(|x| self.size = x)
                .is_some(),
            "mode" => mode_from(v).map(|m| self.mode = m).is_some(),
            "on" => parse::set_f(&mut self.on, v),
            "off" => parse::set_f(&mut self.off, v),
            "icon" => {
                self.icon = crate::host::menu::icon_of(v);
                true
            }
            "flat" => parse::truthy(v).map(|b| self.flat = b).is_some(),
            "verb" => {
                self.verb = verb_of(Some(v));
                true
            }
            "default" => parse::truthy(v).map(|b| self.default = b).is_some(),
            "chord" => {
                self.chord = chord_of(Some(v));
                true
            }
            _ => false,
        }
    }

    fn is_default(&self) -> bool {
        self.default
    }

    fn chord(&self) -> Option<&Chord> {
        self.chord.as_ref()
    }

    fn draw(&self, d: &mut Draw, ctx: &Ctx) {
        self.draw_action(d, ctx, None);
    }

    /// A tool reads its verb's state: a switch that is on, or the choice in
    /// force, is drawn held, and an action that cannot be taken does not
    /// light under the pointer (the frame greys its words).
    fn draw_action(&self, d: &mut Draw, ctx: &Ctx, state: Option<&ActionState>) {
        // **the icon its verb's reading names**, in place of its own: the
        // play tool shows pause while the transport rolls
        let icon = state
            .and_then(|s| s.icon.as_deref())
            .and_then(clausters_gui_draw::font::outline::icon)
            .or(self.icon);
        // and the choice in force of the menu it opens, in place of its words
        let label = state
            .and_then(|s| s.label.as_deref())
            .or(self.label.as_deref());
        let size = controls::symbol_size(
            &controls::button_text(label, icon),
            self.face(ctx.metrics, ctx.scale),
            ctx.text_fit,
            ctx.metrics,
        );
        controls::button(
            d,
            label,
            icon,
            ctx.rect,
            controls::ButtonLook {
                active: state.and_then(|s| s.checked).unwrap_or(false),
                held: self.active(state) && state.and_then(|s| s.checked).is_none(),
                hovered: ctx.hovered && state.is_none_or(|s| s.enabled),
                flat: self.flat,
                variant: self.variant,
            },
            size,
        );
    }

    fn natural(&self, m: &Metrics, scale: f32) -> Natural {
        (None, Some(self.box_h(m, scale)))
    }

    /// A button takes all the room it is given -- a grid of them is a step
    /// sequencer -- and goes no smaller than one line of its box, and as
    /// narrow as its caption cut to an ellipsis (an icon kept whole beside
    /// it): a caption sets no width of its own, and a caption narrower than
    /// the ellipsis -- a tool's one symbol -- floors at itself. Its padding
    /// is what it gives up first.
    fn floor(&self, m: &Metrics, scale: f32) -> Natural {
        let size = self.face(m, scale);
        let caption = controls::button_text(self.label.as_deref(), None);
        let cut = match self.icon {
            Some(icon) if self.label.is_some() => {
                clausters_gui_draw::font::width(&icon.to_string(), size)
                    + m.button_gap
                    + controls::caption_floor(&caption, size, m)
            }
            Some(icon) => clausters_gui_draw::font::width(&icon.to_string(), size),
            None => controls::caption_floor(&caption, size, m),
        };
        // its box is what it reads at: nothing of its height is given up
        (Some(cut), Some(self.box_h(m, scale)))
    }

    /// A button *is* its box, and its caption is a prop: fitted to its content
    /// it is as wide as its icon and its words, inset on both sides by the
    /// button's inset -- or, an icon alone, a square of its height.
    fn hug(&self, m: &Metrics, scale: f32) -> Natural {
        let size = self.face(m, scale);
        let h = self.box_h(m, scale);
        let w = match (self.icon, self.label.as_deref()) {
            (Some(_), None) => h,
            (icon, label) => {
                let font = clausters_gui_draw::font::Family::UiMedium;
                let words =
                    clausters_gui_draw::font::width_in(font, label.unwrap_or("BUTTON"), size);
                let icon = icon.map_or(0.0, |c| {
                    clausters_gui_draw::font::width(&c.to_string(), size) + m.button_gap
                });
                (icon + words + 2.0 * m.button_x).ceil()
            }
        };
        (Some(w), Some(h))
    }

    /// A button is momentary either way: the press *is* the event, so what it
    /// reports between presses is the `on` it last sent rather than a state it
    /// keeps.
    fn lone_symbol(&self) -> Option<(String, TextSize)> {
        controls::as_lone_symbol(
            controls::button_text(self.label.as_deref(), self.icon),
            self.text_size,
        )
    }

    fn value(&self) -> Option<OscType> {
        Some(switch_value(self.on))
    }

    /// The arrow: a press is a click.
    fn pointer(&self, _at: (f64, f64), _input: &Input) -> Option<Pointer> {
        Some(Pointer::Default)
    }

    fn press(&mut self, _at: (f64, f64), _input: &Input) -> Claim {
        self.held = true;
        // A tool's press is the hand on it and nothing else: the click is
        // what performs it.
        if self.verb.is_some() {
            return Claim::take();
        }
        Claim::events(
            Events::value(switch_value(self.on)).and_interface(vec![OscType::String(PRESS.into())]),
        )
    }

    /// The mode changes one line of this -- a gate closes, a press already said
    /// everything it had to say -- and the rest is the interface half, which no
    /// mode touches: the release happened either way, and it was a **click** if
    /// the pointer was still on the button when it came up.
    fn release(&mut self, _at: (f64, f64), inside: bool, _input: &Input) -> Events {
        self.held = false;
        if let Some(verb) = &self.verb {
            return if inside {
                Events::none().and_command(verb)
            } else {
                Events::none()
            };
        }
        let value = match self.mode {
            Mode::Gate => Events::value(switch_value(self.off)),
            Mode::Press => Events::none(),
        };
        let out = value.and_interface(vec![OscType::String(RELEASE.into())]);
        if inside {
            out.and_interface(vec![OscType::String(CLICK.into())])
        } else {
            out
        }
    }

    /// **A tool takes no focus**, a verb's or a flat one: a press on it must
    /// leave the keys where they were, or the space bar after a press on
    /// Rewind would press Rewind again instead of playing.
    fn accepts_focus(&self) -> bool {
        self.verb.is_none() && !self.flat
    }

    /// Any other keeps the keys in a form alone, for the same reason: in a
    /// panel the space bar is the window's, and Tab reaches the button.
    fn press_takes_focus(&self, form: bool) -> bool {
        form
    }

    fn tool_verb(&self) -> Option<&str> {
        self.verb.as_deref()
    }

    fn reports_focus(&self) -> bool {
        false
    }

    /// Space or Enter is a click: the press and the release it is made of, one
    /// after the other, so a gate opens and closes and a command fires once.
    fn activate(&mut self, input: &Input) -> Option<Events> {
        let Claim::Take(take) = self.press((0.0, 0.0), input) else {
            return None;
        };
        Some(take.events.chain(self.release((0.0, 0.0), true, input)))
    }

    fn clone_box(&self) -> Box<dyn Element> {
        Box::new(self.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::widget::element::{Mods, Take};
    use clausters_gui_draw::rect::Rect;

    fn props(json: &str) -> Map<String, Value> {
        serde_json::from_str(json).unwrap()
    }

    fn input<'a>(m: &'a Metrics) -> Input<'a> {
        Input {
            metrics: m,
            indent: 0.0,
            rect: Rect::new(0.0, 0.0, 80.0, 24.0),
            scale: 1.0,
            mods: Mods::default(),
            viewport: (400.0, 300.0),
            clicks: 1,
            time: None,
            header: None,
        }
    }

    /// The two vocabularies of one press, read apart: what the widget is worth
    /// and what the hand did.
    fn parts(mut events: Events) -> (Vec<Vec<OscType>>, Vec<String>) {
        let hand = events
            .take_interface()
            .into_iter()
            .map(|mut args| match args.remove(0) {
                OscType::String(s) => s,
                other => panic!("an interface event is a tag, not {other:?}"),
            })
            .collect();
        (events.into_messages(), hand)
    }

    fn on_press(b: &mut Button, m: &Metrics) -> (Vec<Vec<OscType>>, Vec<String>) {
        match b.press((10.0, 10.0), &input(m)) {
            Claim::Take(Take { events, .. }) => parts(events),
            Claim::Pass(_) | Claim::Decline => panic!("a button takes its press"),
        }
    }

    /// One press, two values, and in between the button knows it is held --
    /// which is the whole of what used to be a drag variant and a frame input.
    #[test]
    fn it_holds_itself_down_between_the_one_and_the_zero() {
        let m = Metrics::default();
        let mut b = from_props(&props(r#"{"label":"go"}"#));
        assert!(!b.held);
        let (values, _) = on_press(&mut b, &m);
        assert_eq!(values, vec![vec![OscType::Int(1)]]);
        assert!(b.held, "drawn pressed while it is");
        let (values, _) = parts(b.release((10.0, 10.0), true, &input(&m)));
        assert_eq!(values, vec![vec![OscType::Int(0)]]);
        assert!(!b.held);
    }

    /// **A tool over a switch is drawn as the switch reads**, held or not: the
    /// reading moves only once the owner has done the verb, after the release,
    /// so drawing the hand as well flickered on, off and on again. A tool with
    /// no reading to show is drawn held while the hand holds it.
    #[test]
    fn a_tool_over_a_switch_draws_the_reading_not_the_hand() {
        let m = Metrics::default();
        let reading = |checked: Option<bool>| -> ActionState {
            serde_json::from_value(serde_json::json!({
                "kind": if checked.is_some() { "toggle" } else { "command" },
                "enabled": true,
                "checked": checked,
                "target": {"kind": "document", "member": 0, "object": 1},
            }))
            .unwrap()
        };
        let mut b = from_props(&props(r#"{"label":"loop","verb":"loop"}"#));
        on_press(&mut b, &m);
        assert!(!b.active(Some(&reading(Some(false)))), "off while held");
        assert!(b.active(Some(&reading(Some(true)))));
        assert!(b.active(Some(&reading(None))), "a command shows the hand");
        assert!(b.active(None));
        let _ = b.release((10.0, 10.0), true, &input(&m));
        assert!(!b.active(Some(&reading(Some(false)))));
        assert!(
            b.active(Some(&reading(Some(true)))),
            "on once the reading is"
        );
        assert!(!b.active(None));
    }

    /// **A button naming no variant is an outlined one**, whose edge reads
    /// on the panel ground every layout is filled with; a variant named
    /// is kept.
    #[test]
    fn a_button_naming_no_variant_is_outlined() {
        assert_eq!(
            from_props(&props(r#"{"label":"go"}"#)).variant,
            controls::Variant::Outline
        );
        assert_eq!(
            from_props(&props(r#"{"label":"go","variant":"secondary"}"#)).variant,
            controls::Variant::Secondary
        );
    }

    /// The bang: one value at the press, and a release that is worth nothing
    /// while still letting the box back up.
    #[test]
    fn a_press_button_reports_the_press_and_nothing_after_it() {
        let m = Metrics::default();
        let mut b = from_props(&props(r#"{"label":"go","mode":"press"}"#));
        let (values, _) = on_press(&mut b, &m);
        assert_eq!(values, vec![vec![OscType::Int(1)]]);
        assert!(b.held);
        let (values, _) = parts(b.release((10.0, 10.0), true, &input(&m)));
        assert!(values.is_empty(), "the mode said everything at the press");
        assert!(!b.held, "drawn up again even though it was worth nothing");
    }

    /// The two values are the def's to name: a button that drives an amplitude
    /// sends that amplitude, not the `1` OSC has instead of a bool.
    #[test]
    fn it_sends_the_pair_it_was_given() {
        let m = Metrics::default();
        let mut b = from_props(&props(r#"{"on":0.7,"off":0.0}"#));
        let (values, _) = on_press(&mut b, &m);
        assert_eq!(values, vec![vec![OscType::Float(0.7)]]);
        let (values, _) = parts(b.release((10.0, 10.0), true, &input(&m)));
        assert_eq!(
            values,
            vec![vec![OscType::Int(0)]],
            "a whole number stays the int every reader already parses"
        );
    }

    /// Both live, since a mode is a prop like any other.
    #[test]
    fn the_mode_and_the_pair_are_set_live() {
        let mut b = from_props(&props(r#"{}"#));
        assert!(b.set("mode", &Value::from("press")));
        assert_eq!(b.mode, Mode::Press);
        assert!(!b.set("mode", &Value::from("click")), "not a mode here");
        assert!(b.set("on", &Value::from(2.0)));
        assert_eq!(b.on, 2.0);
    }

    /// The interface half: what the hand did, reported whatever the value was
    /// worth -- a click is the release that landed on the button.
    #[test]
    fn a_release_on_the_button_is_a_click() {
        let m = Metrics::default();
        let mut b = from_props(&props(r#"{"label":"go"}"#));
        let (_, hand) = on_press(&mut b, &m);
        assert_eq!(hand, vec!["press"]);
        let (_, hand) = parts(b.release((10.0, 10.0), true, &input(&m)));
        assert_eq!(hand, vec!["release", "click"]);
    }

    /// ...and a release the hand slid off the button first is the cancellation
    /// every desktop convention gives a command button: it happened, and it was
    /// not a click.
    #[test]
    fn a_release_off_the_button_is_a_release_and_not_a_click() {
        let m = Metrics::default();
        let mut b = from_props(&props(r#"{"label":"go"}"#));
        on_press(&mut b, &m);
        let (values, hand) = parts(b.release((500.0, 500.0), false, &input(&m)));
        assert_eq!(hand, vec!["release"]);
        assert_eq!(
            values,
            vec![vec![OscType::Int(0)]],
            "a gate still closes: an abandoned press must not leave a note sounding"
        );
        assert!(!b.held);
    }

    /// The mode is the server's half and the click is the interface's, so
    /// neither reads the other: a bang reports the same three things.
    #[test]
    fn the_mode_does_not_change_what_the_hand_did() {
        let m = Metrics::default();
        let mut b = from_props(&props(r#"{"mode":"press"}"#));
        let (_, hand) = on_press(&mut b, &m);
        assert_eq!(hand, vec!["press"]);
        let (_, hand) = parts(b.release((10.0, 10.0), true, &input(&m)));
        assert_eq!(hand, vec!["release", "click"]);
    }
}
