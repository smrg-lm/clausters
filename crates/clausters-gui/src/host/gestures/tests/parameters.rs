//! **A control's value, with everyone writing it at once**: a hand, the
//! owner's answers, unasked pushes, a bus, another owner
//! (`crate::host::parameters`).

use crate::host::widget::element::Mods;
use serde_json::{Value, json};

use super::*;
use crate::host::GUI_FREE;
use crate::host::live::Moved;
use crate::host::seams::BusSource;
use clausters_core::wire::osc::{IMMEDIATE, OscBundle};
use clausters_editing::conversation::{Answer, Correction};

/// A window whose owner answers, of the children `json` lists.
fn answering(json: &str) -> Host {
    host_from(&format!(
        r#"{{"type":"window","answers":true,"children":[{json}]}}"#
    ))
}

/// A knob over the unit range: its drag is read from the press, and it stands
/// at the middle.
const KNOB: &str = r#"{"id":10,"type":"knob","min":0.0,"max":1.0,"value":0.5}"#;

fn ctx() -> GestureCtx {
    GestureCtx::new(1, 400, 300)
}

/// The middle of widget `id`.
fn middle(host: &Host, id: i32) -> (f64, f64) {
    let r = placed_rect(host, &ctx(), id);
    (f64::from(r.x + r.w * 0.5), f64::from(r.y + r.h * 0.5))
}

/// What widget `id` shows.
fn shown(host: &Host, id: i32, key: &str) -> Value {
    host.live_props(id)[key].clone()
}

/// The stamp of the last event of `effects`.
fn stamp(effects: &[GestureEffect]) -> i32 {
    effects
        .iter()
        .rev()
        .find_map(|e| match e {
            GestureEffect::Emit { seq, .. } => Some(*seq),
            _ => None,
        })
        .expect("an event")
}

fn message(addr: &str, args: Vec<OscType>) -> OscPacket {
    OscPacket::Message(OscMessage {
        addr: addr.into(),
        args,
    })
}

/// What an owner answers in one bundle: what it sets, then the stamp.
fn answer(host: &mut Host, sets: &[(i32, &str, f32)], seq: i32, who: ClientId) {
    let mut content: Vec<OscPacket> = sets
        .iter()
        .map(|(id, key, v)| {
            let key = OscType::String((*key).into());
            message(GUI_SET, vec![OscType::Int(*id), key, OscType::Float(*v)])
        })
        .collect();
    content.push(message(
        "/gui_ack",
        vec![OscType::Int(seq), OscType::Int(1)],
    ));
    host.handle_packet(
        OscPacket::Bundle(OscBundle {
            timetag: IMMEDIATE,
            content,
        }),
        who,
    );
}

fn near(a: &Value, b: f64) {
    let a = a.as_f64().unwrap();
    assert!((a - b).abs() < 1e-6, "{a} is not {b}");
}

/// **An answer to an old step does not move what the hand moved since**, by
/// either road an answer takes, and the rest of it is set; the answer to the
/// newest step settles the control, a transformed value included.
#[test]
fn an_old_answer_waits_under_the_hand() {
    let mut host = answering(&format!(
        "{KNOB},{}",
        r#"{"id":11,"type":"slider","value":0.0}"#
    ));
    let (mut g, ctx) = (Gestures::default(), ctx());
    let (x, y) = middle(&host, 10);
    g.press(&mut host, &ctx, x, y);
    let first = stamp(&g.drag_to(&mut host, &ctx, x, y - 10.0));
    let second = stamp(&g.drag_to(&mut host, &ctx, x, y - 20.0));
    let hand = shown(&host, 10, "value");

    let sets = [(10, "value", 0.1), (10, "max", 2.0), (11, "value", 0.3)];
    answer(&mut host, &sets, first, from());
    assert_eq!(shown(&host, 10, "value"), hand, "the hand's");
    assert_eq!(host.registry.get(10).unwrap().props["max"], json!(2.0));
    near(&shown(&host, 11, "value"), f64::from(0.3_f32));

    g.release(&mut host, &ctx, x, y - 20.0);
    assert_eq!(shown(&host, 10, "value"), hand, "until it is answered");
    answer(&mut host, &[(10, "value", 0.8)], second, from());
    near(&shown(&host, 10, "value"), f64::from(0.8_f32));
    assert!(host.outbox.borrow().pending().is_empty());
}

/// **A push nobody asked for does not move the control under the hand**, and
/// a step answered with nothing to say was taken as it was reported.
#[test]
fn an_unasked_push_waits_under_the_hand() {
    let mut host = answering(KNOB);
    let (mut g, ctx) = (Gestures::default(), ctx());
    let (x, y) = middle(&host, 10);
    g.press(&mut host, &ctx, x, y);
    let first = stamp(&g.drag_to(&mut host, &ctx, x, y - 10.0));
    let hand = shown(&host, 10, "value");
    let push = |seq: i32, v: f64| Answer::Push {
        seq: i64::from(seq),
        doc_version: 2,
        reason: None,
        corrections: vec![Correction {
            widget: 10,
            props: json!({ "value": v }),
        }],
    };
    host.tell(push(0, 0.2));
    assert_eq!(shown(&host, 10, "value"), hand);
    answer(&mut host, &[], first, from());
    g.release(&mut host, &ctx, x, y - 10.0);
    assert_eq!(shown(&host, 10, "value"), hand, "taken as reported");

    // one that comes after the hand's last step is the later write, and shows
    // as the hand leaves
    g.press(&mut host, &ctx, x, y);
    let last = stamp(&g.drag_to(&mut host, &ctx, x, y + 10.0));
    answer(&mut host, &[], last, from());
    host.tell(push(0, 0.2));
    g.release(&mut host, &ctx, x, y + 10.0);
    near(&shown(&host, 10, "value"), 0.2_f32.into());
}

/// **An owner that does not answer** -- a script that only listens -- leaves
/// the hand's value where the hand left it, and any set moves it at once.
#[test]
fn a_script_that_only_listens_is_not_waited_for() {
    let mut host = host_from(&format!(r#"{{"type":"window","children":[{KNOB}]}}"#));
    let (mut g, ctx) = (Gestures::default(), ctx());
    let (x, y) = middle(&host, 10);
    g.press(&mut host, &ctx, x, y);
    g.drag_to(&mut host, &ctx, x, y - 10.0);
    let hand = shown(&host, 10, "value");
    g.release(&mut host, &ctx, x, y - 10.0);
    assert_eq!(shown(&host, 10, "value"), hand);
    let set = vec![
        OscType::Int(10),
        OscType::String("value".into()),
        OscType::Float(0.25),
    ];
    host.handle_packet(message(GUI_SET, set), from());
    near(&shown(&host, 10, "value"), 0.25);
}

/// **One owner's answer is of its own windows**: another client's, at a later
/// stamp, neither retires this one's edit nor settles its control.
#[test]
fn another_owner_s_answer_settles_nothing_here() {
    let mut host = answering(KNOB);
    let other = ClientId::Web(7);
    host.handle_packet(
        message(
            GUI_DEF,
            vec![
                OscType::Int(2),
                OscType::String(r#"{"type":"window","answers":true,"children":[]}"#.into()),
            ],
        ),
        other,
    );
    let (mut g, ctx) = (Gestures::default(), ctx());
    let (x, y) = middle(&host, 10);
    g.press(&mut host, &ctx, x, y);
    let mine = stamp(&g.drag_to(&mut host, &ctx, x, y - 10.0));
    g.release(&mut host, &ctx, x, y - 10.0);
    let theirs = host.stamp(2, 2);
    answer(&mut host, &[], theirs, other);
    assert!(host.outbox.borrow().is_pending(1, 10));
    // an edit names the version of the owner it goes to
    assert_eq!(host.event_message(10, 9, vec![]).args[2], OscType::Long(0));
    assert_eq!(host.event_message(2, 9, vec![]).args[2], OscType::Long(1));
    answer(&mut host, &[(10, "value", 0.1)], mine, from());
    near(&shown(&host, 10, "value"), f64::from(0.1_f32));
}

/// **A def sent again under the hand** goes on with the drag: what it states
/// shows once the hand's own value is answered.
#[test]
fn a_window_defined_again_keeps_the_drag() {
    let mut host = answering(KNOB);
    let (mut g, ctx) = (Gestures::default(), ctx());
    let (x, y) = middle(&host, 10);
    g.press(&mut host, &ctx, x, y);
    g.drag_to(&mut host, &ctx, x, y - 10.0);
    let before = shown(&host, 10, "value");
    let again = format!(r#"{{"type":"window","answers":true,"children":[{KNOB}]}}"#);
    host.handle_packet(
        message(GUI_DEF, vec![OscType::Int(1), OscType::String(again)]),
        from(),
    );
    no_status_bar(&mut host, 1);
    assert_eq!(shown(&host, 10, "value"), before);
    let seq = stamp(&g.drag_to(&mut host, &ctx, x, y - 20.0));
    let after = shown(&host, 10, "value");
    assert!(after.as_f64() > before.as_f64(), "the same drag, further");
    g.release(&mut host, &ctx, x, y - 20.0);
    answer(&mut host, &[(10, "value", 0.4)], seq, from());
    near(&shown(&host, 10, "value"), f64::from(0.4_f32));
}

/// A curve's points replaced while a hand drags one wait for the hand.
#[test]
fn a_curve_under_the_hand_keeps_its_points() {
    let mut host = answering(
        r#"{"id":10,"type":"curve","min":0.0,"max":1.0,"duration":1.0,
            "points":[0.0,0.5,1,0.0, 0.5,0.5,1,0.0, 1.0,0.5,1,0.0]}"#,
    );
    let (mut g, ctx) = (Gestures::default(), ctx());
    let (x, y) = middle(&host, 10);
    g.press(&mut host, &ctx, x, y);
    g.drag_to(&mut host, &ctx, x, y - 30.0);
    let hand = shown(&host, 10, "points");
    set_prop(&mut host, 10, "points", "[0,0,1,0, 1,0,1,0]");
    assert_eq!(shown(&host, 10, "points"), hand);
    let seq = stamp(&g.release(&mut host, &ctx, x, y - 30.0));
    assert_eq!(shown(&host, 10, "points"), hand, "reported, not answered");
    answer(&mut host, &[], seq, from());
    assert_eq!(shown(&host, 10, "points"), hand, "and taken");
}

/// A bus and how far the engine has run.
struct Bus(std::sync::Mutex<(f32, f64)>);

impl Bus {
    fn new() -> Self {
        Bus(std::sync::Mutex::new((0.0, 0.0)))
    }

    fn at(&self) -> (f32, f64) {
        *self.0.lock().unwrap()
    }
}

impl BusSource for Bus {
    fn control(&self, index: usize) -> f32 {
        if index == 7 { self.at().0 } else { 0.0 }
    }
    fn mark(&self) -> f64 {
        self.at().1
    }
    fn passed(&self, mark: f64) -> bool {
        crate::host::seams::block_passed(self.at().1, mark)
    }
}

/// A window whose owner answers for parameter 50, over bus 7, of the control
/// `json` is.
fn driven(value: f64, json: &str) -> Host {
    host_from(&format!(
        r#"{{"type":"window","answers":true,"params":[
            {{"id":50,"value":{value},"reads":7,"answers":1}}],"children":[{json}]}}"#
    ))
}

/// One tick of window 1 with the bus at `value`, some blocks on.
fn tick(host: &mut Host, bus: &Bus, value: f32, blocks: f64) -> Moved {
    let (_, clock) = bus.at();
    *bus.0.lock().unwrap() = (value, clock + blocks * 64.0);
    let (tree, parameters) = host.tree_ticked(1).unwrap();
    parameters.tick(tree, bus)
}

/// **A control that reads a bus stands where it is**, under a hand where the
/// hand puts it, and after it until a reading made after the owner's answer:
/// the one under way still says what the curve did.
#[test]
fn a_control_that_reads_a_bus_waits_for_a_reading_after_the_answer() {
    let bus = Bus::new();
    let mut host = driven(0.2, r#"{"id":10,"type":"knob","value":{"param":50}}"#);
    assert!(tick(&mut host, &bus, 0.75, 10.0).live, "on its live layer");
    near(&shown(&host, 10, "value"), 0.75);
    assert_eq!(tick(&mut host, &bus, 0.75, 10.0), Moved::default());
    // what its owner states is under the bus, and is what is kept of it
    let set = vec![
        OscType::Int(50),
        OscType::String("value".into()),
        OscType::Float(0.25),
    ];
    let drawn = host.handle_packet(message(GUI_SET, set), from());
    assert!(drawn.is_empty(), "nothing moved: {drawn:?}");
    near(&shown(&host, 10, "value"), 0.75);
    assert_eq!(host.parameters.kept(10), Some(&json!(0.25)));

    let (mut g, ctx) = (Gestures::default(), ctx());
    let (x, y) = middle(&host, 10);
    g.press(&mut host, &ctx, x, y);
    g.drag_to(&mut host, &ctx, x, y + 20.0);
    let hand = shown(&host, 10, "value");
    tick(&mut host, &bus, 0.5, 10.0);
    assert_eq!(shown(&host, 10, "value"), hand, "the hand's");
    let released = g.release(&mut host, &ctx, x, y + 20.0);
    assert!(has_emit_tag(&released, 50, "end"));
    tick(&mut host, &bus, 0.5, 10.0);
    assert_eq!(shown(&host, 10, "value"), hand, "not answered yet");
    answer(&mut host, &[], stamp(&released), from());
    tick(&mut host, &bus, 0.5, 1.0);
    tick(&mut host, &bus, 0.5, 1.0);
    assert_eq!(shown(&host, 10, "value"), hand, "read before it");
    tick(&mut host, &bus, 0.5, 1.0);
    near(&shown(&host, 10, "value"), 0.5);

    // with nothing driving it, it stands at what is stated
    let set = vec![
        OscType::Int(50),
        OscType::String("reads".into()),
        OscType::Int(-1),
    ];
    host.handle_packet(message(GUI_SET, set), from());
    near(&shown(&host, 10, "value"), 0.25);
}

/// A switch over a bus follows the same rule: a click stands until the bus
/// says what came of it.
#[test]
fn a_switch_over_a_bus_stands_where_a_click_left_it() {
    let bus = Bus::new();
    let mut host = driven(0.0, r#"{"id":10,"type":"toggle","value":{"param":50}}"#);
    tick(&mut host, &bus, 1.0, 10.0);
    assert_eq!(shown(&host, 10, "value"), json!(true));
    let (mut g, ctx) = (Gestures::default(), ctx());
    let r = placed_rect(&host, &ctx, 10);
    let at = (f64::from(r.x + 8.0), f64::from(r.y + r.h * 0.5));
    let mut clicked = g.press(&mut host, &ctx, at.0, at.1);
    clicked.extend(g.release(&mut host, &ctx, at.0, at.1));
    for _ in 0..40 {
        tick(&mut host, &bus, 1.0, 10.0);
    }
    assert_eq!(shown(&host, 10, "value"), json!(false), "however long");
    answer(&mut host, &[], stamp(&clicked), from());
    tick(&mut host, &bus, 0.0, 10.0);
    tick(&mut host, &bus, 0.0, 10.0);
    assert_eq!(shown(&host, 10, "value"), json!(false));
    tick(&mut host, &bus, 1.0, 10.0);
    assert_eq!(shown(&host, 10, "value"), json!(true), "followed again");
}

/// **A queue is told what each report is**: a drag's steps, a wheel's and a
/// key's are values, and a switch's click is an act.
#[test]
fn a_report_says_what_it_is_to_a_queue() {
    use clausters_editing::parameter::Waiting;
    let mut host = answering(&format!("{KNOB},{}", r#"{"id":11,"type":"toggle"}"#));
    let (mut g, ctx) = (Gestures::default(), ctx());
    let (x, y) = middle(&host, 10);
    let turned = g.wheel(&mut host, &ctx, x, y, 1.0);
    let about = host.outbox.borrow().about(stamp(&turned));
    assert!(matches!(&about, Waiting::State(10)), "{about:?}");
    let r = placed_rect(&host, &ctx, 11);
    let at = (f64::from(r.x + 8.0), f64::from(r.y + r.h * 0.5));
    let clicked = g.press(&mut host, &ctx, at.0, at.1);
    let about = host.outbox.borrow().about(stamp(&clicked));
    assert!(matches!(&about, Waiting::Act(Some(11))));
    let verb = host.stamp(1, 1);
    assert_eq!(host.outbox.borrow().about(verb), Waiting::Act(None));
}

/// The parameter most of the tests below declare.
const LEVEL: &str = r#"{"id":50,"value":0.5,"min":0.0,"max":1.0,"label":"level"}"#;

/// What the events of `effects` say of widget or parameter `id`, in order.
fn said(effects: &[GestureEffect], id: i32) -> Vec<Vec<OscType>> {
    effects
        .iter()
        .filter_map(|e| match e {
            GestureEffect::Emit {
                widget_id, args, ..
            } if *widget_id == id => Some(args.clone()),
            _ => None,
        })
        .collect()
}

/// The first word of each of them, `value` for a number.
fn words(effects: &[GestureEffect], id: i32) -> Vec<String> {
    said(effects, id)
        .iter()
        .map(|args| match &args[0] {
            OscType::String(word) => word.clone(),
            _ => "value".into(),
        })
        .collect()
}

/// A knob and a slider over one parameter, and a plot whose `max` reads it.
fn shared() -> Host {
    host_from(&format!(
        r#"{{"type":"window","params":[{LEVEL}],"children":[
            {{"id":10,"type":"knob","value":{{"param":50}}}},
            {{"id":11,"type":"slider","max":2.0,"value":{{"param":50}}}},
            {{"id":12,"type":"signal","view":"trace","data":[0.0,1.0],"min":0.0,
              "max":{{"param":50}}}}]}}"#
    ))
}

/// **A parameter has several views**: one written by the hand is seen on the
/// others and on the props that read it, and is reported once, under the
/// parameter's id, between a begin and an end that say who wrote.
#[test]
fn a_hand_on_one_view_moves_every_other() {
    let mut host = shared();
    let widget = |host: &Host, id: i32| host.registry().get(id).unwrap().props.clone();
    assert_eq!(
        widget(&host, 10)["label"],
        "level",
        "what it does not state"
    );
    assert_eq!(widget(&host, 10)["max"], json!(1.0));
    assert_eq!(
        widget(&host, 11)["max"],
        json!(2.0),
        "what it states is its own"
    );
    near(&widget(&host, 12)["max"], 0.5);

    let mut g = Gestures::default();
    let (x, y) = middle(&host, 10);
    let mut out = g.press(&mut host, &ctx(), x, y);
    out.extend(g.drag_to(&mut host, &ctx(), x, y - 10.0));
    out.extend(g.drag_to(&mut host, &ctx(), x, y - 20.0));
    let at = shown(&host, 10, "value").as_f64().unwrap();
    assert!(at > 0.5);
    near(&shown(&host, 11, "value"), at);
    near(&widget(&host, 12)["max"], at);
    near(&shown(&host, 50, "value"), at);
    out.extend(g.release(&mut host, &ctx(), x, y - 20.0));
    assert_eq!(words(&out, 50), ["begin", "value", "value", "end"]);
    assert_eq!(said(&out, 50)[0][1], OscType::Int(10), "who writes it");
    assert!(said(&out, 10).is_empty() && said(&out, 11).is_empty());
}

/// A press that changes nothing says nothing.
#[test]
fn a_still_press_is_silent() {
    let mut host = shared();
    let mut g = Gestures::default();
    let (x, y) = middle(&host, 10);
    let mut out = g.press(&mut host, &ctx(), x, y);
    out.extend(g.release(&mut host, &ctx(), x, y));
    assert!(words(&out, 50).is_empty());
}

/// **A run of notches is one gesture, over once the wheel is still**: what an
/// owner does as the hand lets go is done once, with the last of them. One on
/// another control ends it, and so does a press.
#[test]
fn a_run_of_notches_is_a_gesture_until_the_wheel_is_still() {
    let mut host = shared();
    let mut g = Gestures::default();
    let (x, y) = middle(&host, 10);
    let at = |ms: f64| GestureCtx {
        now_ms: ms,
        ..ctx()
    };
    let mut out = Vec::new();
    for ms in [1000.0, 1200.0, 1500.0] {
        out.extend(g.wheel(&mut host, &at(ms), x, y, 1.0));
        assert!(g.pending(), "the front keeps its clock");
    }
    out.extend(g.elapsed(&mut host, &at(1700.0)));
    assert_eq!(words(&out, 50), ["begin", "value", "value", "value"]);
    let out = g.elapsed(&mut host, &at(1900.0));
    assert_eq!(words(&out, 50), ["end"]);
    assert!(!g.pending());
    assert!(g.elapsed(&mut host, &at(3000.0)).is_empty());

    let mut out = g.wheel(&mut host, &at(4000.0), x, y, -1.0);
    let (x, y) = middle(&host, 11);
    out.extend(g.wheel(&mut host, &at(4010.0), x, y, -1.0));
    let begun = words(&out, 50);
    assert_eq!(begun.iter().filter(|w| *w == "begin").count(), 2);
    assert_eq!(begun.iter().filter(|w| *w == "end").count(), 1);
    let out = g.press(&mut host, &at(4020.0), 1.0, 1.0);
    assert_eq!(words(&out, 50), ["end"]);
}

/// The owner of a parameter that answers is waited for, and what it states
/// shows on every view; one that does not leaves what the hand left.
#[test]
fn the_owner_of_a_parameter_answers_for_every_view() {
    for answers in [false, true] {
        let mut host = shared();
        host.set_props(
            50,
            vec![("answers".into(), json!(answers))],
            &mut Vec::new(),
        );
        let mut g = Gestures::default();
        let (x, y) = middle(&host, 10);
        g.press(&mut host, &ctx(), x, y);
        let step = stamp(&g.drag_to(&mut host, &ctx(), x, y - 20.0));
        let at = shown(&host, 10, "value").as_f64().unwrap();
        answer(&mut host, &[(50, "value", 0.25)], step, from());
        near(&shown(&host, 11, "value"), at);
        let end = stamp(&g.release(&mut host, &ctx(), x, y - 20.0));
        if answers {
            near(&shown(&host, 10, "value"), at);
            answer(&mut host, &[(50, "value", 0.25)], end, from());
            near(&shown(&host, 10, "value"), 0.25);
            near(&shown(&host, 11, "value"), 0.25);
        } else {
            near(&shown(&host, 11, "value"), at);
        }
    }
}

/// **A parameter outlives its def while something shows it**, and what it was
/// shown by is a control of its own once it is freed.
#[test]
fn a_parameter_stays_while_it_is_shown() {
    let free = |host: &mut Host, id: i32| {
        host.handle_packet(message(GUI_FREE, vec![OscType::Int(id)]), ClientId::own());
    };
    let def = |host: &mut Host, id: i32, json: &str| {
        let args = vec![OscType::Int(id), OscType::String(json.into())];
        host.handle_packet(message(GUI_DEF, args), ClientId::own());
    };
    let mut host = Host::new();
    def(
        &mut host,
        3,
        &format!(r#"{{"type":"params","params":[{LEVEL}]}}"#),
    );
    for (window, knob) in [(1, 10), (2, 20)] {
        def(
            &mut host,
            window,
            &format!(
                r#"{{"type":"window","children":[
                {{"id":{knob},"type":"knob","value":{{"param":50}}}}]}}"#
            ),
        );
    }
    free(&mut host, 3);
    host.set_props(50, vec![("value".into(), json!(0.75))], &mut Vec::new());
    near(&shown(&host, 10, "value"), 0.75);
    near(&shown(&host, 20, "value"), 0.75);
    free(&mut host, 1);
    assert!(host.registry().contains(50));
    free(&mut host, 50);
    near(&shown(&host, 20, "value"), 0.75);
    host.set_props(20, vec![("value".into(), json!(0.1))], &mut Vec::new());
    near(&shown(&host, 20, "value"), 0.1);

    let mut host = shared();
    free(&mut host, 1);
    assert!(
        !host.registry().contains(50),
        "with nothing left to name it"
    );
}

/// A window defined again under the hand keeps the gesture on its parameter,
/// and a range set on the parameter reaches the views that take it.
#[test]
fn a_parameter_defined_again_keeps_the_hand_on_it() {
    let mut host = shared();
    let mut g = Gestures::default();
    let (x, y) = middle(&host, 10);
    g.press(&mut host, &ctx(), x, y);
    g.drag_to(&mut host, &ctx(), x, y - 20.0);
    let at = shown(&host, 10, "value").as_f64().unwrap();
    let again = format!(
        r#"{{"type":"window","params":[{LEVEL}],"children":[
            {{"id":10,"type":"knob","value":{{"param":50}}}},
            {{"id":11,"type":"slider","max":2.0,"value":{{"param":50}}}}]}}"#
    );
    let args = vec![OscType::Int(1), OscType::String(again)];
    host.handle_packet(message(GUI_DEF, args), ClientId::own());
    near(&shown(&host, 10, "value"), at);
    near(&shown(&host, 11, "value"), at);
    let out = g.release(&mut host, &ctx(), x, y - 20.0);
    assert_eq!(words(&out, 50), ["end"]);

    host.set_props(50, vec![("max".into(), json!(4.0))], &mut Vec::new());
    let max = |host: &Host, id: i32| host.registry().get(id).unwrap().props["max"].clone();
    assert_eq!((max(&host, 10), max(&host, 11)), (json!(4.0), json!(2.0)));
}

/// A parameter driven by a bus is read once for its views, each as it shows a
/// reading, and the props that read it follow.
#[test]
fn a_parameter_over_a_bus_moves_its_views_and_its_readers() {
    let level = LEVEL.replace("\"value\"", "\"reads\":7,\"value\"");
    let mut host = host_from(&format!(
        r#"{{"type":"window","params":[{level}],"children":[
            {{"id":10,"type":"knob","value":{{"param":50}}}},
            {{"id":11,"type":"toggle","value":{{"param":50}}}},
            {{"id":12,"type":"signal","view":"trace","data":[0.0,1.0],"min":0.0,
              "max":{{"param":50}}}}]}}"#
    ));
    let bus = Bus::new();
    assert!(tick(&mut host, &bus, 0.75, 10.0).live);
    assert_eq!(tick(&mut host, &bus, 0.75, 10.0), Moved::default(), "once");
    crate::host::gestures::told_readers(&mut host);
    near(&shown(&host, 10, "value"), 0.75);
    assert_eq!(
        shown(&host, 11, "value"),
        json!(true),
        "the state nearest it"
    );
    near(&host.registry().get(12).unwrap().props["max"], 0.75);
}

/// A binding on a control is its parameter's: every view writes the same
/// place, and the owner hears none of it.
#[test]
fn a_bound_parameter_is_the_servers() {
    let mut host = shared();
    host.handle_packet(
        message(
            "/gui_bind",
            vec![
                OscType::Int(10),
                OscType::String("server".into()),
                OscType::String("/node_set".into()),
                OscType::Int(1000),
                OscType::String("gain".into()),
            ],
        ),
        ClientId::own(),
    );
    assert!(host.is_bound(50) && host.is_bound(11));
    let mut g = Gestures::default();
    let (x, y) = middle(&host, 10);
    let mut out = g.press(&mut host, &ctx(), x, y);
    out.extend(g.drag_to(&mut host, &ctx(), x, y - 20.0));
    out.extend(g.release(&mut host, &ctx(), x, y - 20.0));
    assert!(words(&out, 50).is_empty());
    let at = shown(&host, 10, "value").as_f64().unwrap();
    near(&shown(&host, 11, "value"), at);
}

/// A canvas redefined in place keeps the numbers of its shader, which go by
/// the same word as a def's parameters.
#[test]
fn a_canvas_s_own_params_are_no_parameters() {
    let mut host =
        host_from(r#"{"type":"window","children":[{"id":10,"type":"canvas","params":[0.5]}]}"#);
    let again = r#"{"type":"canvas","params":[0.25]}"#;
    let args = vec![OscType::Int(10), OscType::String(again.into())];
    host.handle_packet(message(GUI_DEF, args), ClientId::own());
    assert_eq!(
        host.registry().get(10).unwrap().props["params"],
        json!([0.25])
    );
}

/// Two windows over one control of a node: a slider and a choice of numbers
/// in one, a number beside them, a slider in the other.
fn over_a_node() -> Host {
    let mut host = host_from(
        r#"{"type":"window","history":true,"children":[
            {"id":10,"type":"slider","min":0.0,"max":10.0,"value":2.0,
             "bind":["/node_set",1000,"freq"]},
            {"id":11,"type":"number","min":0.0,"max":10.0,"value":2.0,
             "bind":["/node_set",1000,"freq"]},
            {"id":12,"type":"choice","options":["a","b","c"],"values":[0.0,5.0,10.0],
             "bind":["/node_set",1000,"freq"]},
            {"id":13,"type":"slider","min":0.0,"max":10.0,"value":2.0,
             "bind":["/node_set",1001,"freq"]}]}"#,
    );
    let other = r#"{"type":"window","children":[
        {"id":20,"type":"slider","min":0.0,"max":10.0,"value":2.0,
         "bind":["/node_set",1000,"freq"]}]}"#;
    let args = vec![OscType::Int(2), OscType::String(other.into())];
    host.handle_packet(message(GUI_DEF, args), ClientId::own());
    host
}

/// What the server says of control `freq` of node 1000.
fn node_has(value: f32) -> OscMessage {
    OscMessage {
        addr: "/node_set".into(),
        args: vec![
            OscType::Int(1000),
            OscType::String("freq".into()),
            OscType::Float(value),
        ],
    }
}

/// **A binding names one value**: what a hand writes there shows on every
/// other control of it at once, in every window, each in its own terms, and
/// not on one of another node. An undo walks it the same way.
#[test]
fn what_is_written_on_the_server_every_control_of_it_shows() {
    let mut host = over_a_node();
    let mut g = Gestures::default();
    let (x, y) = middle(&host, 10);
    g.press(&mut host, &ctx(), x, y);
    let out = g.drag_to(&mut host, &ctx(), x + 30.0, y);
    let at = shown(&host, 10, "value").as_f64().unwrap();
    assert!(at > 5.0 && at < 7.4, "{at}");
    near(&shown(&host, 11, "value"), at);
    near(&shown(&host, 20, "value"), at);
    assert_eq!(shown(&host, 12, "index"), json!(1), "the option nearest");
    near(&shown(&host, 13, "value"), 2.0);
    assert!(
        out.iter()
            .any(|e| matches!(e, GestureEffect::Redraw(2) | GestureEffect::Parts(2))),
        "the other window is drawn: {out:?}"
    );
    g.release(&mut host, &ctx(), x + 30.0, y);
    g.command(&mut host, &ctx(), "undo");
    for id in [10, 11, 20] {
        near(&shown(&host, id, "value"), 2.0);
    }
}

/// **A hand on one control keeps it** while another client writes the same
/// place: every other control shows what the server has, and that one does at
/// the first reading after the hand leaves.
#[test]
fn a_hand_on_a_node_s_control_keeps_it_while_another_client_writes() {
    let mut host = over_a_node();
    let mut g = Gestures::default();
    let (x, y) = middle(&host, 10);
    g.press(&mut host, &ctx(), x, y);
    g.drag_to(&mut host, &ctx(), x + 30.0, y);
    let at = shown(&host, 10, "value").as_f64().unwrap();
    host.read_back(&node_has(9.0));
    near(&shown(&host, 10, "value"), at);
    near(&shown(&host, 11, "value"), 9.0);
    near(&shown(&host, 20, "value"), 9.0);
    assert_eq!(shown(&host, 12, "index"), json!(2));
    g.release(&mut host, &ctx(), x + 30.0, y);
    host.read_back(&node_has(9.0));
    near(&shown(&host, 10, "value"), 9.0);
}

/// **A reading that says what a parameter shows changes nothing**: it draws
/// nothing and sets no prop that reads it, however often it comes.
#[test]
fn a_parameter_read_back_where_it_stands_draws_nothing() {
    let mut host = shared();
    let bind = ["server", "/node_set"].map(|s| OscType::String(s.into()));
    let mut args = vec![OscType::Int(50)];
    args.extend(bind);
    args.extend([OscType::Int(1000), OscType::String("freq".into())]);
    host.handle_packet(message("/gui_bind", args), ClientId::own());
    assert_eq!(host.read_back(&node_has(0.25)), Some(vec![1]));
    near(&shown(&host, 10, "value"), 0.25);
    assert_eq!(host.read_back(&node_has(0.25)), Some(vec![]));
}

/// **A figure typed is a gesture of its own**, so two typed one after the
/// other are two entries of the history; the steps of the arrow keys are one
/// gesture, a run.
#[test]
fn a_figure_typed_is_a_gesture_of_its_own() {
    let mut host = host_from(&format!(
        r#"{{"type":"window","params":[{LEVEL}],"children":[
            {{"id":10,"type":"number","value":{{"param":50}}}}]}}"#
    ));
    let mut g = Gestures::default();
    let mut press = |host: &mut Host, key| g.press_key(host, &ctx(), key, None).unwrap_or_default();
    for figure in ['1', '0'] {
        host.focus(ctx().def_id, 10);
        press(&mut host, Key::Char(figure));
        let out = press(&mut host, Key::Enter);
        assert_eq!(words(&out, 50), ["begin", "value", "end"]);
        assert_eq!(host.focused(), None, "the keys are the window's again");
    }
    host.focus(ctx().def_id, 10);
    let mut out = press(&mut host, Key::Up);
    out.extend(press(&mut host, Key::Up));
    assert_eq!(words(&out, 50), ["begin", "value", "value"]);
    let later = GestureCtx {
        now_ms: 1000.0,
        ..ctx()
    };
    assert_eq!(words(&g.elapsed(&mut host, &later), 50), ["end"]);
}

/// **A chord is the window's over a part of a time in hand**, where a letter
/// is not.
#[test]
fn a_chord_passes_a_part_of_a_time_in_hand() {
    let mut host = host_from(
        r#"{"type":"window","children":[{"id":10,"type":"number","ruler":9,"value":4.5}]}"#,
    );
    let mut take = |key, mods| {
        let mut clip = crate::host::clipboard::Clip::default();
        let mut input = crate::host::widget::element::KeyInput {
            mods,
            clipboard: &mut clip,
            cursor: None,
            range: None,
            now_ms: 0.0,
        };
        let widget = host.widget_mut(ctx().def_id, 10).unwrap();
        let element = widget.kind.as_element_mut().unwrap();
        element.key(&key, &mut input).is_some()
    };
    let ctrl = Mods {
        ctrl: true,
        ..Mods::default()
    };
    assert!(take(Key::Home, Mods::default()), "the first part, in hand");
    assert!(take(Key::Char('z'), Mods::default()));
    assert!(!take(Key::Char('z'), ctrl));
    assert!(!take(Key::Char(' '), Mods::default()), "the space plays");
}

/// **A hand on a control of a track's header leaves its line**, as on a
/// control of the window: one for a drag of a dial, one per control.
#[test]
fn a_header_s_control_moved_is_said() {
    let mut host = host_from(
        r#"{"type":"window","params":[{"id":50,"value":1.0},{"id":51,"value":0.0}],
            "children":[{"id":5,"type":"multitrack","tracks":["noise","",160,1],
                "params":["noise","gain",50,"noise","mute",51]}]}"#,
    );
    let mut out = Vec::new();
    for (port, value) in [("gain", 0.7), ("gain", 0.5), ("mute", 1.0)] {
        let wrote = crate::host::widget::element::Wrote {
            part: ("noise".into(), port.into()),
            value: Value::from(value),
            continuous: port == "gain",
        };
        // the element shows what the hand put before it reports it
        let shown = host.tree_unmarked(1).and_then(|tree| tree.find_mut(5));
        let element = shown.and_then(|w| w.kind.as_element_mut());
        let element = element.expect("a multitrack");
        element.show(Some(&wrote.part), &wrote.value);
        super::super::effects::deliver_part(&mut host, &mut out, 1, 5, wrote);
    }
    let lines: Vec<String> = host.status_lines(1).into_iter().map(|e| e.label).collect();
    assert_eq!(lines, ["Volume -6.0 dB", "Mute on"]);
}
