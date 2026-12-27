//! The pointer's shape: what a press would do, said before it and held by it,
//! and the tip of the place under the pointer.

use super::*;
use crate::host::pointer::Pointer;

/// The props of a page of one note on one staff line, in a 1000x400 view box.
#[cfg(feature = "notation")]
macro_rules! page {
    () => {
        r#""vb":[1000,400],
           "glyphs":{"E0A4":"M0 -39c0 68 73 172 200 172c66 0 114 -37 114 -95c0 -84 -106 -171 -218 -171c-58 0 -96 34 -96 93Z"},
           "prims":[{"k":"line","pts":[[0,200],[1000,200]],"w":13,"id":"staff"},
                    {"k":"glyph","cp":"E0A4","xf":[500,200,0.72,-0.72],"id":"n1"}],
           "kinds":{"n1":"note","staff":"staff"}"#
    };
}

/// The body of the time axis widget `id` is drawn against, in window 1.
fn axis_body(host: &Host, ctx: &GestureCtx, id: i32) -> Rect {
    let r = placed_rect(host, ctx, id);
    let (x, y) = ((r.x + r.w * 0.5) as f64, (r.y + r.h * 0.5) as f64);
    let h = interact::hit(host, 1, ctx.fb_w, ctx.fb_h, x, y, &|_, _| 1).unwrap();
    interact::time_of(&h.chain).unwrap().1.body
}

/// **Text a press puts a caret in shows the I-beam**, a button the arrow,
/// and off the window the pointer is the arrow again.
#[test]
fn a_text_field_shows_the_i_beam_and_a_button_the_arrow() {
    let mut host = host_from(
        r#"{"type":"window","margin":0,"layout":"col","children":[
            {"id":5,"type":"text","value":"abc"},
            {"id":6,"type":"button","label":"Go"}]}"#,
    );
    let ctx = GestureCtx::new(1, 400, 200);
    let mut g = Gestures::default();
    let field = placed_rect(&host, &ctx, 5);
    let button = placed_rect(&host, &ctx, 6);
    let mid = |r: Rect| ((r.x + r.w * 0.5) as f64, (r.y + r.h * 0.5) as f64);
    let at = mid(field);
    g.motion(&mut host, &ctx, at.0, at.1);
    assert_eq!(g.pointer(), Pointer::Text);
    let at = mid(button);
    g.motion(&mut host, &ctx, at.0, at.1);
    assert_eq!(g.pointer(), Pointer::Default);
    let at = mid(field);
    g.motion(&mut host, &ctx, at.0, at.1);
    g.hover(&mut host, &ctx, None);
    assert_eq!(g.pointer(), Pointer::Default, "off the window");
}

/// **Over every bar, the arrow**: the host answers it for each element
/// from the bars the element shows ([`Element::bars`]), whatever the element
/// answers over its text -- the code's I-beam stops at its bar.
///
/// [`Element::bars`]: crate::host::widget::element::Element::bars
#[test]
fn every_scroll_bar_shows_the_arrow() {
    let mut host = host_from(
        r#"{"type":"window","margin":0,"children":[
            {"id":9,"type":"code","weight":1,"text":"line 0\nline 1\nline 2\nline 3\nline 4\nline 5\nline 6\nline 7\nline 8\nline 9\nline 10\nline 11\nline 12\nline 13\nline 14\nline 15\nline 16\nline 17\nline 18\nline 19\nline 20\nline 21\nline 22\nline 23\nline 24\nline 25\nline 26\nline 27\nline 28\nline 29\nline 30\nline 31\nline 32\nline 33\nline 34\nline 35\nline 36\nline 37\nline 38\nline 39\nline 40\nline 41\nline 42\nline 43\nline 44\nline 45\nline 46\nline 47\nline 48\nline 49\nline 50\nline 51\nline 52\nline 53\nline 54\nline 55\nline 56\nline 57\nline 58\nline 59\nline 60\nline 61\nline 62\nline 63\nline 64\nline 65\nline 66\nline 67\nline 68\nline 69\nline 70\nline 71\nline 72\nline 73\nline 74\nline 75\nline 76\nline 77\nline 78\nline 79\nline 80\nline 81\nline 82\nline 83\nline 84\nline 85\nline 86\nline 87\nline 88\nline 89\nline 90\nline 91\nline 92\nline 93\nline 94\nline 95\nline 96\nline 97\nline 98\nline 99\nline 100\nline 101\nline 102\nline 103\nline 104\nline 105\nline 106\nline 107\nline 108\nline 109\nline 110\nline 111\nline 112\nline 113\nline 114\nline 115\nline 116\nline 117\nline 118\nline 119\nline 120\nline 121\nline 122\nline 123\nline 124\nline 125\nline 126\nline 127\nline 128\nline 129\nline 130\nline 131\nline 132\nline 133\nline 134\nline 135\nline 136\nline 137\nline 138\nline 139\nline 140\nline 141\nline 142\nline 143\nline 144\nline 145\nline 146\nline 147\nline 148\nline 149\nline 150\nline 151\nline 152\nline 153\nline 154\nline 155\nline 156\nline 157\nline 158\nline 159\nline 160\nline 161\nline 162\nline 163\nline 164\nline 165\nline 166\nline 167\nline 168\nline 169\nline 170\nline 171\nline 172\nline 173\nline 174\nline 175\nline 176\nline 177\nline 178\nline 179\nline 180\nline 181\nline 182\nline 183\nline 184\nline 185\nline 186\nline 187\nline 188\nline 189\nline 190\nline 191\nline 192\nline 193\nline 194\nline 195\nline 196\nline 197\nline 198\nline 199"}]}"#,
    );
    let ctx = GestureCtx::new(1, 400, 200);
    let mut g = Gestures::default();
    let r = placed_rect(&host, &ctx, 9);
    let text = ((r.x + r.w * 0.4) as f64, (r.y + r.h * 0.5) as f64);
    g.motion(&mut host, &ctx, text.0, text.1);
    assert_eq!(g.pointer(), Pointer::Text);
    let m = clausters_gui_draw::metrics::Metrics::default();
    let bar = (
        (r.x + r.w - m.scrollbar_w * 0.5) as f64,
        (r.y + r.h * 0.3) as f64,
    );
    g.motion(&mut host, &ctx, bar.0, bar.1);
    assert_eq!(g.pointer(), Pointer::Default, "the arrow over its bar");
}

/// **The code element's text is an I-beam and its line numbers an arrow**,
/// and a selection swept from the text keeps the I-beam over the numbers
/// until the release.
#[test]
fn a_selection_keeps_the_i_beam_until_its_release() {
    let mut host = host_from(
        r#"{"type":"window","margin":0,"children":[
            {"id":5,"type":"code","h":200,"text":"one\ntwo\nthree"}]}"#,
    );
    let ctx = GestureCtx::new(1, 400, 240);
    let mut g = Gestures::default();
    let r = placed_rect(&host, &ctx, 5);
    let y = (r.y + 8.0) as f64;
    let (numbers, text) = ((r.x + 4.0) as f64, (r.x + r.w * 0.5) as f64);
    g.motion(&mut host, &ctx, numbers, y);
    assert_eq!(g.pointer(), Pointer::Default, "the line numbers");
    g.motion(&mut host, &ctx, text, y);
    assert_eq!(g.pointer(), Pointer::Text, "the text");
    g.press(&mut host, &ctx, text, y);
    g.drag_to(&mut host, &ctx, numbers, y);
    assert_eq!(g.pointer(), Pointer::Text, "held over the numbers");
    g.release(&mut host, &ctx, numbers, y);
    assert_eq!(g.pointer(), Pointer::Default, "let go there");
}

/// **A waveform a drag selects over shows the I-beam**: the container's
/// sweep answers where nothing of the element's is under the pointer.
#[test]
fn a_sweep_over_samples_shows_the_i_beam() {
    let mut host = host_from(
        r#"{"type":"window","children":[
            {"id":50,"type":"signal","view":"trace","navigable":1,
             "data":[0.0,0.5,-0.5,1.0,0.25,-0.25,0.75,0.0],"base_bucket":2,
             "gestures":{"drag":"select"}}]}"#,
    );
    host.set_timeline_total(50, 100_000);
    let ctx = GestureCtx::new(1, 800, 300);
    let mut g = Gestures::default();
    let body = axis_body(&host, &ctx, 50);
    let at = (
        (body.x + body.w * 0.5) as f64,
        (body.y + body.h * 0.5) as f64,
    );
    g.motion(&mut host, &ctx, at.0, at.1);
    assert_eq!(g.pointer(), Pointer::Text);
}

/// **A note is taken by its body and pulled by its end**, the body closes
/// the hand while it is carried, and the pencil places precisely on empty
/// grid.
#[test]
fn a_rolls_note_says_which_part_a_press_takes() {
    let roll = |tool: &str| {
        let mut host = host_from(&format!(
            r#"{{"type":"window","margin":0,"children":[
                {{"id":90,"type":"notes","min":48.0,"max":72.0,"tool":"{tool}",
                 "notes":[0.0,1000.0,60.0,100,0]}}]}}"#
        ));
        host.set_timeline_total(90, 10000);
        host
    };
    let mut host = roll("select");
    let ctx = GestureCtx::new(1, 800, 400);
    let mut g = Gestures::default();
    let grid = axis_body(&host, &ctx, 90);
    let y60 = crate::host::graphics::pianoroll::pitch_to_y(60.0, 48.0, 72.0, grid) as f64;
    let end = (grid.x + grid.w * 0.1) as f64 - 1.0;
    let body = (grid.x + grid.w * 0.05) as f64;
    let empty = (grid.x + grid.w * 0.6) as f64;
    g.motion(&mut host, &ctx, body, y60);
    assert_eq!(g.pointer(), Pointer::Grab, "the body");
    g.motion(&mut host, &ctx, end, y60);
    assert_eq!(g.pointer(), Pointer::EwResize, "the end");
    g.motion(&mut host, &ctx, empty, y60);
    assert_eq!(g.pointer(), Pointer::Default, "empty grid sweeps");
    g.press(&mut host, &ctx, body, y60);
    assert_eq!(g.pointer(), Pointer::Grabbing, "carried");
    g.drag_to(&mut host, &ctx, body + 30.0, y60);
    assert_eq!(g.pointer(), Pointer::Grabbing);
    g.release(&mut host, &ctx, body + 30.0, y60);
    assert_eq!(g.pointer(), Pointer::Grab, "let go on it");

    let mut host = roll("draw");
    let mut g = Gestures::default();
    g.motion(&mut host, &ctx, empty, y60);
    assert_eq!(g.pointer(), Pointer::Draw, "the pencil");
    let mut host = roll("erase");
    let mut g = Gestures::default();
    g.motion(&mut host, &ctx, body, y60);
    assert_eq!(g.pointer(), Pointer::Erase, "the eraser");
    let mut host = roll("split");
    let mut g = Gestures::default();
    g.motion(&mut host, &ctx, body, y60);
    assert_eq!(g.pointer(), Pointer::Cut, "the scissors");
    let mut host = roll("stretch");
    let mut g = Gestures::default();
    g.motion(&mut host, &ctx, body, y60);
    assert_eq!(g.pointer(), Pointer::Stretch, "the stretch");
}

/// **The roll names the note under the pointer** once the pointer rests on
/// it, and the next note's tip shows at once.
#[test]
fn a_rolls_tip_names_the_note_under_the_pointer() {
    let mut host = host_from(
        r#"{"type":"window","margin":0,"children":[
            {"id":90,"type":"notes","min":48.0,"max":72.0,
             "notes":[0.0,1000.0,60.0,100,0, 5000.0,1000.0,62.0,90,0]}]}"#,
    );
    host.set_timeline_total(90, 10000);
    let mut ctx = GestureCtx::new(1, 800, 400);
    let mut g = Gestures::default();
    let grid = axis_body(&host, &ctx, 90);
    let y = |p: f32| crate::host::graphics::pianoroll::pitch_to_y(p, 48.0, 72.0, grid) as f64;
    let tip = |host: &Host| {
        host.popups(1)
            .and_then(|p| p.tip.as_ref())
            .map(|t| t.text.clone())
    };
    ctx.now_ms = 1000.0;
    g.motion(&mut host, &ctx, (grid.x + grid.w * 0.05) as f64, y(60.0));
    assert_eq!(tip(&host), None, "not rested yet");
    ctx.now_ms = 1700.0;
    g.elapsed(&mut host, &ctx);
    assert_eq!(tip(&host).as_deref(), Some("C4, velocity 100"));
    ctx.now_ms = 1800.0;
    g.motion(&mut host, &ctx, (grid.x + grid.w * 0.55) as f64, y(62.0));
    assert_eq!(tip(&host).as_deref(), Some("D4, velocity 90"), "at once");
    g.motion(&mut host, &ctx, (grid.x + grid.w * 0.8) as f64, y(62.0));
    assert_eq!(tip(&host), None, "off the notes");
}

/// **A box is taken by its body and pulled by its edges** in a multitrack,
/// and a track's bottom edge sizes its row.
#[test]
fn a_multitrack_box_says_which_part_a_press_takes() {
    let mut host = host_from(
        r#"{"type":"window","status":0,"margin":0,"layout":"col","children":[
            {"id":70,"type":"multitrack","link":"a","ruler":"samples",
             "sample_rate":48000,
             "tracks":["one", "", 120, 1],
             "clips":["a","one",0,1000,0,"",-1, "b","one",9000,1000,0,"",-1]}]}"#,
    );
    host.sync_track_totals();
    let ctx = GestureCtx::new(1, 800, 400);
    let mut g = Gestures::default();
    let rect = placed_rect(&host, &ctx, 70);
    let body = axis_body(&host, &ctx, 70);
    let y = rect.y as f64 + 60.0;
    let on_box = body.x as f64 + body.w as f64 * 0.05;
    let on_edge = body.x as f64 + body.w as f64 * 0.1 - 1.0;
    let slack = body.x as f64 + body.w as f64 * 0.5;
    g.motion(&mut host, &ctx, on_box, y);
    assert_eq!(g.pointer(), Pointer::Grab, "the body");
    g.motion(&mut host, &ctx, on_edge, y);
    assert_eq!(g.pointer(), Pointer::EwResize, "the end");
    g.motion(&mut host, &ctx, slack, y);
    assert_eq!(g.pointer(), Pointer::Default, "the slack sweeps");
    g.press(&mut host, &ctx, on_box, y);
    assert_eq!(g.pointer(), Pointer::Grabbing, "carried");
    g.release(&mut host, &ctx, on_box, y);
}

/// **A section's fold mark lights while the pointer is over its bar**, as a
/// dock bar's button does, and goes out off the bar and off the window.
#[test]
fn a_sections_fold_mark_lights_over_its_bar() {
    let mut host = host_from(
        r#"{"type":"window","margin":0,"layout":"col","children":[
            {"id":5,"type":"layout","title":"Display","collapsed":false,
             "children":[{"id":6,"type":"label","text":"inside"}]}]}"#,
    );
    let ctx = GestureCtx::new(1, 400, 200);
    let mut g = Gestures::default();
    let lit = |host: &Host| host.popups(1).and_then(|p| p.fold_hover);
    let section = placed_rect(&host, &ctx, 5);
    let bar = (
        (section.x + section.w * 0.5) as f64,
        (section.y + 4.0) as f64,
    );
    g.hover(&mut host, &ctx, Some(bar));
    assert_eq!(lit(&host), Some(5), "over the bar");
    let inside = placed_rect(&host, &ctx, 6);
    let below = ((inside.x + 4.0) as f64, (inside.y + inside.h * 0.5) as f64);
    g.hover(&mut host, &ctx, Some(below));
    assert_eq!(lit(&host), None, "under the bar");
    g.hover(&mut host, &ctx, Some(bar));
    g.hover(&mut host, &ctx, None);
    assert_eq!(lit(&host), None, "off the window");
}

/// The elements that stand on a plane, each with something under the hand.
/// The plane pans from anywhere a press is not taken, so what it would show
/// there is the open hand.
fn on_a_plane() -> Vec<(&'static str, &'static str)> {
    // a build with neither the patcher nor notation adds nothing to it
    #[allow(unused_mut)]
    let mut all = vec![
        ("button", r#""type":"button","label":"Go""#),
        ("toggle", r#""type":"toggle","label":"On""#),
        (
            "choice",
            r#""type":"choice","view":"segmented","options":["a","b"]"#,
        ),
        ("list", r#""type":"choice","options":["a","b"]"#),
        ("slider", r#""type":"slider""#),
        ("knob", r#""type":"knob""#),
        ("number", r#""type":"number","stepper":1"#),
        ("meter", r#""type":"meter","bus":0"#),
        ("text", r#""type":"text","value":"abc""#),
        ("label", r#""type":"label","text":"abc""#),
        ("separator", r#""type":"separator""#),
        ("progress", r#""type":"progress","value":0.5"#),
        ("canvas", r#""type":"canvas""#),
        ("nodes", r#""type":"nodes""#),
        ("keys", r#""type":"keys""#),
        ("files", r#""type":"files""#),
        ("path bar", r#""type":"path_bar","path":"/a/b/c""#),
        (
            "table",
            r#""type":"table","columns":["a","b"],"rows":[["1","2"],["3","4"]]"#,
        ),
        ("code", r#""type":"code","text":"one\ntwo""#),
        ("post", r#""type":"post","text":"one\ntwo""#),
        ("docs", r#""type":"docs""#),
        (
            "curve",
            r#""type":"curve","duration":100,"points":[0,0.2,1,0,50,0.8,1,0,100,0.2,1,0]"#,
        ),
        (
            "read-only curve",
            r#""type":"curve","editable":false,"duration":100,"points":[0,0.2,1,0,50,0.8,1,0,100,0.2,1,0]"#,
        ),
        (
            "notes",
            r#""type":"notes","min":48.0,"max":72.0,"notes":[0.0,1000.0,60.0,100,0]"#,
        ),
        (
            "read-only notes",
            r#""type":"notes","editable":false,"min":48.0,"max":72.0,"notes":[0.0,1000.0,60.0,100,0]"#,
        ),
        (
            "multitrack",
            r#""type":"multitrack","ruler":"samples","sample_rate":48000,
               "tracks":["one","",120,0,0,1.0,1, 0, 1],"clips":["a","one",0,1000,0,"",-1]"#,
        ),
        (
            "signal",
            r#""type":"signal","view":"trace","navigable":1,"base_bucket":2,
               "data":[0.0,0.5,-0.5,1.0,0.25,-0.25,0.75,0.0],
               "gestures":{"drag":"select","alt":"draw","ctrl":"sample"}"#,
        ),
    ];
    #[cfg(feature = "patcher")]
    all.push((
        "patcher",
        r#""type":"plane","boxes":[{"def":"tone","outlets":["out"]},{"def":"out","inlets":["in"]}],"cords":[]"#,
    ));
    #[cfg(feature = "notation")]
    all.extend([
        (
            "score",
            concat!(r#""type":"score","editable":true,"#, page!()),
        ),
        (
            "note entry",
            concat!(r#""type":"score","editable":true,"entry":true,"#, page!()),
        ),
        ("read-only score", concat!(r#""type":"score","#, page!())),
    ]);
    all
}

/// **The open hand is shown exactly where a press closes it**, over every
/// element, with each modifier: what it carries, or the plane it pans. An
/// element that takes a press and says nothing of its pointer shows the hand
/// of the plane under it, which is the defect this holds against; so is one
/// that says a hand and carries nothing.
#[test]
fn the_open_hand_is_where_a_press_carries_or_pans() {
    let def = |element: &str| {
        format!(
            r#"{{"type":"window","margin":0,"children":[
                {{"id":4,"type":"plane","axis":"both","content_w":2000,"content_h":2000,
                 "weight":1,"children":[{{"id":5,{element},"x":40,"y":40,"w":400,"h":240}}]}}]}}"#
        )
    };
    let mut wrong = Vec::new();
    for (name, element) in on_a_plane() {
        let json = def(element);
        for mods in ["", "shift", "ctrl", "alt"] {
            let mut ctx = GestureCtx::new(1, 600, 400);
            (ctx.shift, ctx.ctrl, ctx.alt) = (mods == "shift", mods == "ctrl", mods == "alt");
            let mut host = host_from(&json);
            assert!(
                host.window_def(1).and_then(|w| w.find(5)).is_some(),
                "{name} is built"
            );
            for at in (0..10 * 8).map(|i| {
                let (col, row) = (i % 10, i / 10);
                (25.0 + 43.0 * f64::from(col), 20.0 + 35.0 * f64::from(row))
            }) {
                let mut g = Gestures::default();
                g.motion(&mut host, &ctx, at.0, at.1);
                let said = g.pointer();
                g.press(&mut host, &ctx, at.0, at.1);
                let held = g.pointer();
                if (said == Pointer::Grab) != (held == Pointer::Grabbing) {
                    wrong.push(format!("{name} {mods} at {at:?}: {said:?}, then {held:?}"));
                }
                // what the press changed is the next one's to find as it was
                host = host_from(&json);
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// **A button keeps the arrow in a column that scrolls**, where the space
/// around it pans.
#[test]
fn a_button_in_a_scrolled_column_keeps_the_arrow() {
    let mut host = host_from(
        r#"{"type":"window","margin":0,"children":[
            {"id":4,"type":"plane","axis":"y","content_h":2000,"weight":1,"children":[
                {"id":5,"type":"button","label":"Go","x":40,"y":40,"w":100,"h":30}]}]}"#,
    );
    let ctx = GestureCtx::new(1, 400, 300);
    let mut g = Gestures::default();
    g.motion(&mut host, &ctx, 80.0, 55.0);
    assert_eq!(g.pointer(), Pointer::Default, "the button");
    g.motion(&mut host, &ctx, 300.0, 200.0);
    assert_eq!(g.pointer(), Pointer::Grab, "the column");
}

/// **A press on a page of notation says what it will do**: a note is carried,
/// what has no pitch is clicked, paper pans; and note entry writes.
#[cfg(feature = "notation")]
#[test]
fn a_score_says_what_a_press_on_it_does() {
    let host = |entry: &str| {
        host_from(&format!(
            r#"{{"type":"window","margin":0,"children":[
                {{"id":4,"type":"plane","axis":"both","content_w":1000,"content_h":400,"weight":1,
                 "children":[{{"id":5,"type":"score","editable":true,{entry}{},
                 "x":0,"y":0,"w":1000,"h":400}}]}}]}}"#,
            page!()
        ))
    };
    let ctx = GestureCtx::new(1, 1000, 400);
    let (note, staff, paper) = ((550.0, 190.0), (200.0, 200.0), (200.0, 350.0));
    let mut page = host("");
    let mut g = Gestures::default();
    let over = |g: &mut Gestures, host: &mut Host, at: (f64, f64)| {
        g.motion(host, &ctx, at.0, at.1);
        g.pointer()
    };
    assert_eq!(over(&mut g, &mut page, note), Pointer::Grab);
    assert_eq!(over(&mut g, &mut page, staff), Pointer::Default);
    assert_eq!(over(&mut g, &mut page, paper), Pointer::Grab, "it pans");
    g.press(&mut page, &ctx, note.0, note.1);
    assert_eq!(g.pointer(), Pointer::Grabbing, "carried");
    g.release(&mut page, &ctx, note.0, note.1);
    assert_eq!(g.pointer(), Pointer::Grab);
    // a press on paper lets go of the note, and the drag it starts pans
    assert_eq!(over(&mut g, &mut page, paper), Pointer::Grab);
    let out = g.press(&mut page, &ctx, paper.0, paper.1);
    assert!(
        out.iter().any(|e| format!("{e:?}").contains("element")),
        "the note is let go: {out:?}"
    );
    assert_eq!(g.pointer(), Pointer::Grabbing, "and the page is held");
    g.release(&mut page, &ctx, paper.0, paper.1);

    let mut page = host(r#""entry":true,"#);
    let mut g = Gestures::default();
    assert_eq!(over(&mut g, &mut page, note), Pointer::Draw);
    assert_eq!(over(&mut g, &mut page, staff), Pointer::Draw);
}

/// **The pointer follows a change made under it while it stands still**: a
/// tool taken from the toolbar, a modifier going down. A press in hand keeps
/// the shape it has.
#[test]
fn a_pointer_standing_still_follows_the_tool() {
    let mut host = host_from(
        r#"{"type":"window","margin":0,"children":[
            {"id":90,"type":"notes","min":48.0,"max":72.0,"tool":"select",
             "notes":[0.0,1000.0,60.0,100,0]}]}"#,
    );
    host.set_timeline_total(90, 10000);
    let mut ctx = GestureCtx::new(1, 800, 400);
    let mut g = Gestures::default();
    let grid = axis_body(&host, &ctx, 90);
    let at = (
        (grid.x + grid.w * 0.6) as f64,
        (grid.y + grid.h * 0.5) as f64,
    );
    g.motion(&mut host, &ctx, at.0, at.1);
    assert_eq!(g.pointer(), Pointer::Default);
    set_prop(&mut host, 90, "tool", "draw");
    g.repoint(&mut host, &ctx, at.0, at.1);
    assert_eq!(g.pointer(), Pointer::Draw, "the pencil was taken");
    ctx.shift = true;
    g.repoint(&mut host, &ctx, at.0, at.1);
    assert_eq!(g.pointer(), Pointer::Grab, "Shift pans");
    g.press(&mut host, &ctx, at.0, at.1);
    ctx.shift = false;
    g.repoint(&mut host, &ctx, at.0, at.1);
    assert_eq!(g.pointer(), Pointer::Grabbing, "the pan in hand");
}

/// **A sample is grabbed, and drawn, where the trace shows it**: over a
/// summary there is none, so the pointer promises none.
#[test]
fn a_sample_is_offered_only_where_it_is_drawn() {
    let mut host = host_from(
        r#"{"type":"window","margin":0,"children":[
            {"id":50,"type":"signal","view":"trace","navigable":1,
             "data":[0.0,0.5,-0.5,1.0,0.25,-0.25,0.75,0.0],"base_bucket":2,
             "gestures":{"drag":"select","alt":"draw","ctrl":"sample select"}}]}"#,
    );
    let mut ctx = GestureCtx::new(1, 800, 300);
    let mut g = Gestures::default();
    let mut over = |host: &mut Host, ctx: &GestureCtx| {
        let body = axis_body(host, ctx, 50);
        g.motion(
            host,
            ctx,
            (body.x + body.w * 0.4) as f64,
            (body.y + body.h * 0.5) as f64,
        );
        g.pointer()
    };
    host.set_timeline_total(50, 8);
    ctx.ctrl = true;
    assert_eq!(over(&mut host, &ctx), Pointer::Crosshair, "a dot to grab");
    (ctx.ctrl, ctx.alt) = (false, true);
    assert_eq!(over(&mut host, &ctx), Pointer::Crosshair, "dots to draw");
    host.set_timeline_total(50, 100_000);
    assert_eq!(over(&mut host, &ctx), Pointer::Default, "a stroke refused");
    (ctx.ctrl, ctx.alt) = (true, false);
    assert_eq!(
        over(&mut host, &ctx),
        Pointer::Text,
        "the sweep it falls to"
    );
}

/// **A pointer that moves measures nothing**: the window is laid out for
/// every question of what is under it, by the sizes its last layout read,
/// and a value fed to a widget leaves them. What changes a size has them
/// measured again, once.
#[test]
fn a_moving_pointer_measures_the_window_once() {
    use crate::host::widget::size::measured;
    let mut host = host_from(
        r#"{"type":"window","flow":"row","children":[
            {"id":2,"type":"layout","flow":"row","hug":true,"children":[
                {"id":3,"type":"button","label":"one"}]},
            {"id":4,"type":"slider","value":0.5},
            {"id":5,"type":"button","label":"two","tip":"a tip"}]}"#,
    );
    let ctx = GestureCtx::new(1, 600, 200);
    let mut g = Gestures::default();
    let mut sweep = |host: &mut Host| {
        let before = measured();
        for x in 0..60 {
            g.motion(host, &ctx, f64::from(x) * 10.0, 20.0);
        }
        measured() - before
    };
    assert_eq!(sweep(&mut host), 1, "sixty moves over the whole window");
    assert_eq!(sweep(&mut host), 0, "and none the next time");
    let was = placed_rect(&host, &ctx, 3);
    set_prop(&mut host, 3, "label", "a much longer caption");
    assert_eq!(sweep(&mut host), 1, "a caption changed");
    assert!(placed_rect(&host, &ctx, 3).w > was.w, "and took its room");
    host.set_ui_scale(1, 2.0);
    assert_eq!(sweep(&mut host), 1, "another size table");
}
