//! What a gesture *delivers*: turning a widget's new value or edited payload
//! into the effects the front carries out.
//!
//! Every interaction that produces something the outside world should see ends
//! here, so the bound-vs-event decision (`/gui_bind` to the audio server, else a
//! `/gui_event` to the script) is made in one place rather than at each gesture.

use crate::host::diag;
use clausters_core::wire::osc::OscType;
use clausters_editing::parameter::Report;

use super::super::parameters::Written;
use super::super::status;
use super::super::widget::element::Wrote;
use super::super::{Host, HostEffect};
use super::GestureEffect;
use super::nav::group_view;

/// Emits `/gui_event widget_id seq <args...>` (as an effect for the front to
/// send), **stamping it** so the owner's acknowledgement can name it.
///
/// The stamp is issued here rather than at either front because a gesture is
/// implemented once: two fronts numbering their own edits would be two
/// sequences, and an acknowledgement would not know which it answered. The
/// counter is behind a `RefCell` for the same reason it is here at all -- this
/// is where an edit is produced, and the tree is borrowed immutably at that
/// point.
pub(super) fn emit(
    host: &Host,
    out: &mut Vec<GestureEffect>,
    def_id: i32,
    widget_id: i32,
    args: Vec<OscType>,
) -> i32 {
    emit_as(host, out, def_id, widget_id, widget_id, args)
}

/// [`emit`], under the id `name`: what widget `widget_id` writes is a
/// parameter with an id of its own, and the window says it of the widget the
/// hand was on.
fn emit_as(
    host: &Host,
    out: &mut Vec<GestureEffect>,
    def_id: i32,
    widget_id: i32,
    name: i32,
    args: Vec<OscType>,
) -> i32 {
    // **The window says what it just did.** Here rather than at each gesture
    // for the reason the stamp is here: this is the one place an edit is
    // produced, so the status bar reads every verb the host emits -- a refusal
    // included, since the host refuses by emitting one -- without a line of it
    // crossing the wire (see `crate::host::status`).
    let empty = serde_json::Map::new();
    let (kind, props) = host
        .registry
        .get(widget_id)
        .map_or(("", &empty), |w| (w.kind.as_str(), &w.props));
    let written = host
        .window_def(def_id)
        .and_then(|tree| tree.find(widget_id))
        .and_then(|w| w.kind.as_element())
        .and_then(|el| match el.held() {
            Some((_, crate::host::widget::Held::Written(text))) => Some(text),
            _ => None,
        });
    let window = host.registry.get(def_id).map_or(&empty, |w| &w.props);
    let line = host
        .performing()
        .and_then(|verb| status::Line::of_edit(widget_id, &verb, window, &args))
        .or_else(|| status::Line::of_event(widget_id, kind, props, &args, written));
    if let Some(line) = line {
        host.say(def_id, line);
    }
    // a parameter's report is answered whatever becomes of the window
    let seq = host.stamp(if name == widget_id { def_id } else { name }, name);
    out.push(GestureEffect::Emit {
        def_id,
        widget_id: name,
        seq,
        args,
    });
    seq
}

/// **What a gesture on a parameter says beside its value**: its begin, its
/// end, another writer's end. Navigation's silence: the value's line says it.
fn acts(
    host: &mut Host,
    out: &mut Vec<GestureEffect>,
    def_id: i32,
    reports: impl IntoIterator<Item = (i32, Report)>,
) {
    for (key, report) in reports {
        if let Some((seq, args)) = host.act_of(key, &report) {
            out.push(GestureEffect::Emit {
                def_id,
                widget_id: key,
                seq,
                args,
            });
        }
    }
}

/// **What goes before a hand's value**, sent.
fn before(host: &mut Host, out: &mut Vec<GestureEffect>, def_id: i32, written: &mut Written) {
    use clausters_editing::parameter::Waiting;
    if let Waiting::State(key) | Waiting::Act(Some(key)) = &written.about {
        let reports: Vec<(i32, Report)> = std::mem::take(&mut written.before)
            .into_iter()
            .map(|report| (*key, report))
            .collect();
        acts(host, out, def_id, reports);
    }
}

/// **What comes after it**: the end of a gesture that was the value alone,
/// and what it moved elsewhere.
fn after(
    host: &mut Host,
    out: &mut Vec<GestureEffect>,
    (def_id, widget_id): (i32, i32),
    written: Option<Written>,
    stamp: Option<i32>,
) {
    if let Some(written) = written {
        let end = host.hand_sent(widget_id, written.about, stamp);
        acts(host, out, def_id, end);
    }
    let mut effects = Vec::new();
    host.spread(&mut effects);
    redraws(out, effects);
}

/// **The hand lets go of widget `widget_id`**: the end of its gesture is said,
/// and whatever was stated under it shows.
pub(super) fn let_go(host: &mut Host, out: &mut Vec<GestureEffect>, def_id: i32, widget_id: i32) {
    let ends = host.hand_off(widget_id);
    acts(host, out, def_id, ends);
    after(host, out, (def_id, widget_id), None, None);
}

/// [`emit`] without the status line, from the window itself: for a report the
/// window already said in its own words (the loop's "loop on"), or one that is
/// not an edit at all (the transport's play, which the multitrack's playhead
/// shows).
pub(super) fn tell(host: &Host, out: &mut Vec<GestureEffect>, def_id: i32, args: Vec<OscType>) {
    report(host, out, def_id, def_id, args);
}

/// [`emit`] without the status line, from widget `widget_id`: **navigation**,
/// which the picture shows as it happens -- where the cursor was put
/// (`"locate"`), what a view shows (`"view"`, `"view_y"`). None of it is an
/// edit, and a line of it said only a raw sample count or a fraction of an
/// axis, which reads as a diagnostic rather than as what the hand did.
pub(super) fn report(
    host: &Host,
    out: &mut Vec<GestureEffect>,
    def_id: i32,
    widget_id: i32,
    args: Vec<OscType>,
) {
    let seq = host.stamp_report(def_id, widget_id);
    out.push(GestureEffect::Emit {
        def_id,
        widget_id,
        seq,
        args,
    });
}

/// **Refuses the gesture this arm resolved to**, out loud, and consumes the
/// press.
///
/// The other half of the plan's fall-through rule. `GestureMap::plan` resolves
/// `ctrl -> alt -> shift -> plain`, and an arm that returns `false` is saying
/// *this press was not mine* -- the press walks on down the chain and the plain
/// arm sweeps a selection. That is right for a press outside the surface an arm
/// acts on, and wrong for every other way an arm gives up: a pencil that
/// resolved and then could not act would become a selection tool, silently.
///
/// So the rule this expresses is **the press is mine once the plan named my
/// gesture and the pointer is inside the surface I act on** -- after that, every
/// failure is mine, is said, and is consumed. `docs/gui-protocol.md` has
/// specified it since the pencil's zoom gate was written; this is the door that
/// makes it cheap enough to hold everywhere rather than in the one arm that
/// spelled it out by hand.
pub(super) fn refuse(
    host: &Host,
    out: &mut Vec<GestureEffect>,
    def_id: i32,
    widget_id: i32,
    verb: &str,
    why: String,
) -> bool {
    emit(
        host,
        out,
        def_id,
        widget_id,
        super::super::widget::element::refusal(verb, &why),
    );
    true // consumed: a plan that resolved does not fall through to a sweep
}

/// Routes a widget's new `value` where it is bound (`/gui_bind`: the audio
/// server, the low-latency path), or to the script as a `/gui_event` otherwise. Every interaction that produces a value goes
/// through here, so a single binding check covers them all.
pub(super) fn deliver(
    host: &mut Host,
    out: &mut Vec<GestureEffect>,
    def_id: i32,
    widget_id: i32,
    value: OscType,
) {
    // **What the hand did is an entry** of the window's own order, when it
    // keeps one; a walk of that order delivers through [`route`] and records
    // nothing.
    host.panel_record(def_id, widget_id, &value);
    // it writes the control's value, until whoever has it answers
    let mut written = host.hand_wrote(def_id, widget_id, None);
    if let Some(written) = &mut written {
        before(host, out, def_id, written);
    }
    let stamp = route(host, out, def_id, widget_id, value);
    after(host, out, (def_id, widget_id), written, stamp);
}

/// **A value put on one part of widget `widget_id`** goes where its parameter
/// does, as a control's one value does: no widget's own history keeps it, since
/// the parameter's owner does.
pub(super) fn deliver_part(
    host: &mut Host,
    out: &mut Vec<GestureEffect>,
    def_id: i32,
    widget_id: i32,
    wrote: Wrote,
) {
    use clausters_editing::parameter::Waiting;
    let Some(value) = super::super::bind::json_to_osc(&wrote.value) else {
        return;
    };
    let part = wrote.part.clone();
    let Some(mut written) = host.hand_wrote(def_id, widget_id, Some(wrote)) else {
        return;
    };
    let (Waiting::State(name) | Waiting::Act(Some(name))) = written.about else {
        return;
    };
    before(host, out, def_id, &mut written);
    let stamp = route_as(host, out, def_id, widget_id, name, value);
    // the element names its parts, so it is what says one was moved
    let said = host
        .window_def(def_id)
        .and_then(|tree| tree.find(widget_id))
        .and_then(|w| w.kind.as_element())
        .and_then(|el| el.part_said(&part));
    if let Some(text) = said.filter(|_| stamp.is_some()) {
        host.say(def_id, status::Line::of_part(widget_id, &part.1, text));
    }
    after(host, out, (def_id, widget_id), Some(written), stamp);
}

/// [`deliver`] without the record: where a value goes, bound or not. Answers
/// the stamp it went out under, none for one a binding took.
pub(super) fn route(
    host: &mut Host,
    out: &mut Vec<GestureEffect>,
    def_id: i32,
    widget_id: i32,
    value: OscType,
) -> Option<i32> {
    let name = host.value_id(widget_id);
    route_as(host, out, def_id, widget_id, name, value)
}

/// [`route`], for parameter `name`, which what widget `widget_id` wrote is of.
fn route_as(
    host: &mut Host,
    out: &mut Vec<GestureEffect>,
    def_id: i32,
    widget_id: i32,
    name: i32,
    value: OscType,
) -> Option<i32> {
    if host.forward(name, value.clone()) {
        // **Bound: the value went straight to the server, and the window says
        // it anyway.** A binding is the one road a value takes that never
        // passes through `emit`, so the bar went quiet for exactly the
        // controls that act most directly -- a knob wired to the server has a
        // history like every other widget's, and it is the same act whichever
        // road the value took.
        host.say(def_id, status::Line::of_bound(widget_id, &value));
        // and every other control of the same thing shows it
        let mut effects = Vec::new();
        host.bound_wrote(name, &value, &mut effects);
        redraws(out, effects);
        return None;
    }
    Some(emit_as(host, out, def_id, widget_id, name, vec![value]))
}

/// Turns the host effects an apply produced into gesture effects. What a
/// parameter moves elsewhere is a `/gui_set` without the wire, so the only thing
/// it can ask for is a repaint; anything else would be a window opening behind a
/// knob turn, which it has no business doing.
pub(super) fn redraws(out: &mut Vec<GestureEffect>, effects: Vec<HostEffect>) {
    for effect in effects {
        match effect {
            HostEffect::Redraw(root) | HostEffect::RedrawLive(root) => {
                out.push(GestureEffect::Redraw(root))
            }
            HostEffect::RedrawParts(root) => out.push(GestureEffect::Parts(root)),
            other => diag::warn!("a parameter's apply asked for {other:?}, which it cannot do"),
        }
    }
}

/// Delivers an edited flat structure -- the edit-back pattern: a **bound**
/// widget forwards `args[1..]` (without the leading tag, which names the event
/// payload, not a server argument) straight to the audio server; an unbound one
/// emits the whole tagged list as a `/gui_event`. A list tagged with the
/// element's own value is of that.
pub(super) fn deliver_args(
    host: &mut Host,
    out: &mut Vec<GestureEffect>,
    def_id: i32,
    widget_id: i32,
    args: Vec<OscType>,
) {
    let its_value = match args.first() {
        Some(OscType::String(tag)) => host
            .widget_kind(def_id, widget_id)
            .and_then(|kind| kind.as_element())
            .and_then(|el| el.value_prop())
            .is_some_and(|prop| prop == tag),
        _ => false,
    };
    let mut written = if its_value {
        host.hand_wrote(def_id, widget_id, None)
    } else {
        None
    };
    if let Some(written) = &mut written {
        before(host, out, def_id, written);
    }
    let stamp = if host.is_bound(widget_id) {
        host.forward_args(widget_id, args[1..].to_vec());
        None
    } else {
        // what is not its value is the widget's own to say
        let name = if its_value {
            host.value_id(widget_id)
        } else {
            widget_id
        };
        Some(emit_as(host, out, def_id, widget_id, name, args))
    };
    after(host, out, (def_id, widget_id), written, stamp);
}

/// Repaints every window in `roots` (the windows a group mutation touched).
pub(super) fn redraw_all(out: &mut Vec<GestureEffect>, roots: &[i32]) {
    for root in roots {
        out.push(GestureEffect::Redraw(*root));
    }
}

/// The parts of every window in `roots` asked again: what a group's cursor
/// or selection moved is read by the views on it, and drawn where they are.
pub(super) fn parts_all(out: &mut Vec<GestureEffect>, roots: &[i32]) {
    for root in roots {
        out.push(GestureEffect::Parts(*root));
    }
}

/// Emits a timeline view's visible range as a `/gui_event id "view" start len`
/// -- once per gesture step, carrying the interacted member's id (linked
/// members repaint but do not re-emit).
pub(crate) fn emit_view(host: &Host, out: &mut Vec<GestureEffect>, def_id: i32, id: i32) {
    if let Some(args) = view_args(host, id) {
        report(host, out, def_id, id, args);
    }
}

/// **The `"view" start len` event's arguments** for timeline view `id`'s
/// group: the one shape of it, whoever tells it (a gesture, the follow at
/// the end of a pass).
pub(crate) fn view_args(host: &Host, id: i32) -> Option<Vec<OscType>> {
    let (start, len, _) = group_view(host, id)?;
    Some(vec![
        OscType::String("view".into()),
        // Doubles, as a selection's are: a float holds a whole frame only up
        // to 2^24 of them, and a view of hours is placed by its frames.
        OscType::Double(start),
        OscType::Double(len),
    ])
}

/// **The marks the hand changed, told**: every element of window `def_id`
/// that follows its selection for its owner ([`Element::take_marks`]) and has
/// something new to say reports it, as navigation is reported -- no status
/// line, since a selection is no edit.
///
/// [`Element::take_marks`]: crate::host::widget::Element::take_marks
pub(super) fn tell_marks(host: &mut Host, out: &mut Vec<GestureEffect>, def_id: i32) {
    let mut said = Vec::new();
    // taking the reports out changes nothing drawn
    if let Some(tree) = host.tree_unmarked(def_id) {
        tree.walk_mut(&mut |widget| {
            if let (Some(id), crate::host::widget::WidgetKind::Custom(element)) =
                (widget.id, &mut widget.kind)
            {
                said.extend(element.take_marks().into_iter().map(|args| (id, args)));
            }
        });
    }
    for (id, args) in said {
        report(host, out, def_id, id, args);
    }
}
