//! **A change of what a ruler counts by**, written once: a tempo, or a meter,
//! where it starts ([`Change`]), as a tag in a lane of the ruler
//! (`ruler::lanes`).
//!
//! The tag begins at the change's time and says it, `120` or `3/4`; two that
//! start together stand one after the other, so each is read and pressed on
//! its own. One that goes gradually to the next has a wedge after its text,
//! rising or falling. What the window counts by with none stated is its text
//! alone, dimmed. **A tag keeps its size at every zoom**, as a marker's does:
//! a later one covers an earlier one.
//!
//! The owner states the changes and is told what a hand did to one by its
//! place in that list: carried to a time (`"change"`), pressed
//! (`"change_select"`), opened (`"change_edit"`) or taken away
//! (`"change_remove"`). The ruler edits none of them itself.

use clausters_gui_draw::draw::Draw;
use clausters_gui_draw::font;
use clausters_gui_draw::metrics::Metrics;
use clausters_gui_draw::rect::Rect;

use crate::host::menu::Entry;
use crate::host::widget::Change;
use crate::viewport::View;

/// A change was carried: its index and the time it was let go at.
pub(crate) const CARRIED: &str = "change";
/// A change was pressed: its index.
pub(crate) const SELECT: &str = "change_select";
/// A change is to be opened: its index.
pub(crate) const EDIT: &str = "change_edit";
/// A change is to be taken away: its index.
pub(crate) const REMOVE: &str = "change_remove";

/// **What the secondary button offers over `change`**, the `i`th.
pub(crate) fn menu(i: usize, change: &Change) -> Vec<Entry> {
    let mut entries = vec![Entry::action("Edit Change...", &format!("{EDIT}:{i}"))];
    if change.stated {
        entries.push(Entry::action("Remove Change", &format!("{REMOVE}:{i}")));
    }
    entries.push(Entry::action(
        "Move the Cursor to the Change",
        &format!("{}:{}", crate::host::markers::LOCATE, change.time),
    ));
    entries
}

/// The room a text has on each side of it in its tag.
fn pad(m: &Metrics) -> f32 {
    (0.25 * font::advance(m.caption_scale)).round() + m.divider_w
}

/// How wide a ramp's wedge is.
fn wedge_w(m: &Metrics) -> f32 {
    font::height(m.caption_scale).round()
}

/// How wide the tag of `change` is.
fn width(change: &Change, m: &Metrics) -> f32 {
    let wedge = if change.ramp == 0 {
        0.0
    } else {
        wedge_w(m) + pad(m)
    };
    (font::width(&change.label, m.caption_scale) + 2.0 * pad(m) + wedge).ceil()
}

/// **The changes as they are drawn in `lane`**, on the axis `nav` shows: the
/// index of each and its tag, in the order they are drawn. Those with no part
/// in the lane are left out.
pub(crate) fn tags(lane: Rect, nav: &View, changes: &[Change], m: &Metrics) -> Vec<(usize, Rect)> {
    let mut order: Vec<usize> = (0..changes.len()).collect();
    order.sort_by(|&a, &b| changes[a].time.total_cmp(&changes[b].time));
    let mut out = Vec::new();
    // where the last one stands, and where its tag ends
    let mut last: Option<(f64, f32)> = None;
    for i in order {
        let change = &changes[i];
        let at = lane.x + lane.w * ((change.time - nav.start) / nav.len.max(1e-9)) as f32;
        let x = match last {
            Some((time, end)) if (time - change.time).abs() < 0.5 => end,
            _ => at.round(),
        };
        let w = width(change, m);
        last = Some((change.time, x + w));
        if x + w > lane.x && x < lane.x + lane.w {
            out.push((i, Rect::new(x, lane.y, w, lane.h)));
        }
    }
    out
}

/// **The change under `x`** in its lane: the one drawn over the others there.
pub(crate) fn at(lane: Rect, nav: &View, changes: &[Change], x: f64, m: &Metrics) -> Option<usize> {
    let x = x as f32;
    tags(lane, nav, changes, m)
        .into_iter()
        .rev()
        .find(|(_, r)| x >= r.x && x < r.x + r.w)
        .map(|(i, _)| i)
}

/// **The changes in their `lane`**, on the axis `nav` shows.
pub(crate) fn draw(d: &mut Draw, lane: Rect, nav: &View, changes: &[Change]) {
    if lane.h <= 2.0 {
        return;
    }
    let (mesh, m, theme) = d.parts();
    let kept = mesh.clip();
    mesh.set_clip(Some(kept.map_or(lane, |clip| clip.intersect(lane))));
    let (scale, edge) = (m.caption_scale, m.divider_w);
    for (i, tag) in tags(lane, nav, changes, m) {
        let change = &changes[i];
        if change.stated {
            // opaque over the tag it covers
            mesh.rect(tag, theme.lane);
            mesh.rect(tag, theme.object_fill);
        }
        let ink = if change.stated {
            theme.text
        } else {
            theme.text_dim
        };
        let line = if change.stated {
            theme.object_edge
        } else {
            theme.text_dim
        };
        mesh.rect(Rect::new(tag.x, tag.y, edge, tag.h), line);
        let high = font::height(scale);
        let y = tag.y + ((tag.h - high) * 0.5).max(0.0);
        font::text(mesh, &change.label, tag.x + pad(m), y, scale, ink);
        if change.ramp != 0 {
            let x1 = tag.x + tag.w - pad(m);
            let x0 = x1 - wedge_w(m);
            let (low, top) = (y + high, y);
            // the tall side is where it is fast
            let tall = if change.ramp > 0 { x1 } else { x0 };
            mesh.tri([x0, low], [x1, low], [tall, top], ink);
        }
    }
    mesh.set_clip(kept);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn change(time: f64, label: &str) -> Change {
        Change {
            time,
            label: label.into(),
            moves: true,
            stated: true,
            ramp: 0,
        }
    }

    /// **Two that start together stand one after the other**, a later one
    /// over an earlier one, and each is found where it is drawn.
    #[test]
    fn changes_that_start_together_stand_side_by_side() {
        let m = Metrics::default();
        let lane = Rect::new(100.0, 0.0, 1000.0, 14.0);
        let nav = View {
            start: 0.0,
            len: 1000.0,
        };
        let changes = [
            change(100.0, "120"),
            change(100.0, "3/4"),
            change(500.0, "60"),
        ];
        let drawn = tags(lane, &nav, &changes, &m);
        assert_eq!(drawn[0].1.x, 200.0, "at its time");
        assert_eq!(drawn[1].1.x, drawn[0].1.x + drawn[0].1.w);
        assert_eq!(drawn[2].1.x, 600.0);
        for (i, tag) in &drawn {
            let middle = f64::from(tag.x + tag.w * 0.5);
            assert_eq!(at(lane, &nav, &changes, middle, &m), Some(*i));
        }
        assert_eq!(at(lane, &nav, &changes, 150.0, &m), None);
        // zoomed out, the later covers the earlier
        let far = View {
            start: 0.0,
            len: 100_000.0,
        };
        assert_eq!(at(lane, &far, &changes, 106.0, &m), Some(2));
        // a ramp's tag has room for its wedge
        let ramp = Change {
            ramp: 1,
            ..change(0.0, "120")
        };
        assert!(width(&ramp, &m) > width(&change(0.0, "120"), &m));
    }
}
