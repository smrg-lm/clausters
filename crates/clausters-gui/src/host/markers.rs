//! **A marker on a ruler**, written once: where it stands, what it looks
//! like, what a press or a pointer finds of it, and the line it draws down
//! the views it rules.
//!
//! A marker is a labelled point on an axis ([`Marker`]). It is the ruler's,
//! and a ruler is a strip every timeline view can carry (a free-standing
//! time ruler over an application's views, or one a view draws at its own
//! edge), so every ruler of every application draws and hits its markers
//! through this module, and nothing else knows their geometry. What the hand
//! does to them is the gesture machine's (`gestures::nav`, `press`, `drag`),
//! and what they mean is the owner's, which is handed the time and the
//! label.
//!
//! **How it reads.** A marker stands in a **lane of its own** beside the
//! ticks (`ruler::lanes`): a **tag** of the marker's colour holding its
//! **number**, its place on the axis counted from one, and ending in a point
//! toward the ticks at the exact time it names. From the point a **line**
//! runs through the ticks and down every view the ruler rules, as the
//! position cursor's does, in the marker's colour ([`line()`]). Its text, which
//! a marker may have or not, is written after the tag, up to where the next
//! marker's tag begins; where it is cut there it shows whole on a tab of the
//! marker's colour while the pointer is on the tag ([`tab`], drawn as the
//! host's tooltip). **A tag keeps its size at every zoom**: zoomed out, tags
//! overlap, a later one over an earlier one, and none shrinks or goes.
//!
//! A marker names its own colour, or takes one of the series palette by its
//! place on the axis, so two neighbours are told apart at a glance.

use clausters_gui_draw::draw::Draw;
use clausters_gui_draw::font;
use clausters_gui_draw::metrics::Metrics;
use clausters_gui_draw::rect::Rect;
use clausters_gui_draw::theme::{Color, Theme, Tint};

use crate::host::menu::Entry;
use crate::host::ruler::lanes;
use crate::host::values::RulerDir;
use crate::host::widget::{Marker, Span};
use crate::viewport::View;
use clausters_core::wire::osc::OscType;

/// **How wide a tag is at least**: a character cell and a half of the
/// ruler's caption, so a tag of one digit is still a thing to see and to
/// press.
pub fn width(m: &Metrics) -> f32 {
    (1.5 * font::advance(m.caption_scale)).round()
}

/// The room between a tag and its text, and between a text and the next
/// tag.
fn gap(m: &Metrics) -> f32 {
    (0.25 * font::advance(m.caption_scale)).round().max(1.0)
}

/// How far a number stands in from the sides of its tag.
fn pad(m: &Metrics) -> f32 {
    (0.25 * font::advance(m.caption_scale)).round()
}

/// Where on `strip` the time `time` falls, on the axis `nav` shows, on it
/// or not.
fn x_at(strip: Rect, nav: &View, time: f64) -> f32 {
    strip.x + strip.w * ((time - nav.start) / nav.len.max(1e-9)) as f32
}

/// Opens a marker's card: `marker_edit:<index>`.
pub(crate) const MARKER_EDIT: &str = "marker_edit";
/// Removes a marker: `marker_remove:<index>`.
pub(crate) const MARKER_REMOVE: &str = "marker_remove";
/// Places the position cursor: `locate:<time>`.
pub(crate) const LOCATE: &str = "locate";
/// Removes the markers chosen in a list of them, which holds which they are.
pub(crate) const REMOVE_LISTED: &str = "markers_remove";

/// Adds a marker: `marker_add:<time>`.
pub(crate) const MARKER_ADD: &str = "marker_add";

/// **What each verb of a marker is called**, in the menus that offer it and
/// in the status line that says it was done.
const LABELS: [(&str, &str); 5] = [
    (MARKER_EDIT, "Edit Marker..."),
    (MARKER_REMOVE, "Remove Marker"),
    (LOCATE, "Move the Cursor to the Marker"),
    (REMOVE_LISTED, "Remove Markers"),
    (MARKER_ADD, "Add a Marker Here"),
];

/// What `verb` is called, with or without what it is over after its name,
/// where it is a marker's.
pub(crate) fn label(verb: &str) -> Option<&'static str> {
    let word = verb.split_once(':').map_or(verb, |(word, _)| word);
    LABELS.iter().find(|(v, _)| *v == word).map(|(_, l)| *l)
}

/// The menu's entry for `verb` over `subject`, a marker's index or a time.
pub(crate) fn entry(verb: &str, subject: &str) -> Entry {
    let command = if subject.is_empty() {
        verb.to_string()
    } else {
        format!("{verb}:{subject}")
    };
    Entry::action(label(verb).unwrap_or(verb), &command)
}

/// **What the secondary button offers over marker `i`, at `time`**, on the
/// ruler's strip and in a list of its markers.
pub(crate) fn menu(i: usize, time: f64) -> Vec<Entry> {
    vec![
        entry(MARKER_EDIT, &i.to_string()),
        entry(MARKER_REMOVE, &i.to_string()),
        entry(LOCATE, &time.to_string()),
    ]
}

/// Whether `verb` is one of [`menu`]'s.
pub(crate) fn is_menu_verb(verb: &str) -> bool {
    let word = verb.split_once(':').map_or(verb, |(word, _)| word);
    [MARKER_EDIT, MARKER_REMOVE, LOCATE].contains(&word)
}

/// The indices of `markers` in their order on the axis: by time, and by
/// label where two share one.
pub(crate) fn order(markers: &[Marker]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..markers.len()).collect();
    order.sort_by(|&a, &b| {
        let (a, b) = (&markers[a], &markers[b]);
        a.time
            .total_cmp(&b.time)
            .then_with(|| a.label.cmp(&b.label))
    });
    order
}

/// **A marker as it is drawn** in its lane.
#[derive(Debug, Clone, PartialEq)]
pub struct Tag {
    /// Its index in the list it was drawn from.
    pub index: usize,
    /// Its number: its place on the axis, counted from one.
    pub number: usize,
    /// The body of the tag, where its number is written.
    pub body: Rect,
    /// The point the tag ends in, on the lane's edge toward the ticks, at
    /// the marker's time: where its line starts.
    pub point: [f32; 2],
    /// Where its text is written, up to the next tag; `None` with no room.
    pub text: Option<Rect>,
}

impl Tag {
    /// The body and the point together: what a tab stands over and what a
    /// press finds first.
    pub fn rect(&self) -> Rect {
        let top = self.body.y.min(self.point[1]);
        let bottom = (self.body.y + self.body.h).max(self.point[1]);
        Rect::new(self.body.x, top, self.body.w, bottom - top)
    }
}

/// How wide the tag of number `number` is.
fn tag_w(number: usize, m: &Metrics) -> f32 {
    (font::width(&number.to_string(), m.caption_scale) + 2.0 * pad(m))
        .ceil()
        .max(width(m))
}

/// **The markers as they are drawn in `lane`**, on the axis `nav` shows, in
/// their order on the axis (the order they are drawn in, a later one over an
/// earlier one): each a tag of the same size at every zoom, its point toward
/// the ticks (`dir` says which edge they are on), its text up to the next
/// tag. The markers off the axis are left out.
pub fn tags(lane: Rect, nav: &View, markers: &[Marker], dir: RulerDir, m: &Metrics) -> Vec<Tag> {
    let order = order(markers);
    let point_h = lanes::point_h(m).min(lane.h * 0.4);
    let body_h = (lane.h - point_h).max(0.0);
    let (body_y, point_y) = if dir == RulerDir::Up {
        (lane.y + point_h, lane.y)
    } else {
        (lane.y, lane.y + lane.h)
    };
    let left_of = |n: usize| {
        let i = order[n];
        x_at(lane, nav, markers[i].time) - tag_w(n + 1, m) * 0.5
    };
    let end = lane.x + lane.w;
    let mut out = Vec::new();
    for (n, &i) in order.iter().enumerate() {
        let marker = &markers[i];
        if !(nav.start..=nav.start + nav.len).contains(&marker.time) {
            continue;
        }
        let x = x_at(lane, nav, marker.time);
        let w = tag_w(n + 1, m);
        let body = Rect::new((x - w * 0.5).round(), body_y, w, body_h);
        let from = body.x + body.w + gap(m);
        let to = order
            .get(n + 1)
            .map_or(end, |_| left_of(n + 1) - gap(m))
            .min(end);
        let text = (!marker.label.is_empty() && to > from)
            .then(|| Rect::new(from, body_y, to - from, body_h));
        out.push(Tag {
            index: i,
            number: n + 1,
            body,
            point: [x, point_y],
            text,
        });
    }
    out
}

/// **A marker's colour, as it is stated**: its own, or a place in the
/// theme's series palette, resolved against the theme it is drawn under --
/// what a marker's tab carries until the frame draws it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Hue {
    /// The colour the marker names.
    Own(Tint),
    /// The series palette's colour at this place.
    Series(usize),
}

impl Hue {
    /// The colour, under `theme`.
    pub fn on(self, theme: &Theme) -> Color {
        match self {
            Hue::Own(tint) => tint.on(theme),
            Hue::Series(n) => theme.series(n),
        }
    }
}

/// **The colour marker `i` of `markers` draws in**: its own, or the series
/// palette's by its place on the axis, so a marker and the next one differ.
pub fn hue(markers: &[Marker], i: usize) -> Hue {
    match markers[i].color.as_deref().and_then(Tint::parse) {
        Some(own) => Hue::Own(own),
        None => placed(markers, i),
    }
}

/// **The colour marker `i`'s place on the axis gives it**: the series
/// palette's at its place, whatever colour it names.
pub fn placed(markers: &[Marker], i: usize) -> Hue {
    let marker = &markers[i];
    let order = markers
        .iter()
        .filter(|m| m.time < marker.time || (m.time == marker.time && m.label < marker.label))
        .count();
    Hue::Series(order)
}

/// **A tag's outline**, grown by `grow` all round: a body with square
/// corners and the point it ends in, from the full width of its edge, as an
/// arrow-shaped sticky tab.
fn fill_tag(d: &mut Draw, tag: &Tag, grow: f32, color: Color) {
    let b = tag.body;
    let body = Rect::new(b.x - grow, b.y - grow, b.w + 2.0 * grow, b.h + 2.0 * grow);
    if body.w <= 0.0 || body.h <= 0.0 {
        return;
    }
    d.mesh.rect(body, color);
    let toward = (tag.point[1] - (b.y + b.h * 0.5)).signum();
    let edge = if toward > 0.0 {
        body.y + body.h
    } else {
        body.y
    };
    let point = [tag.point[0], tag.point[1] + toward * grow];
    d.mesh
        .tri([body.x, edge], [body.x + body.w, edge], point, color);
}

/// **The markers in their `lane`**, on the axis `nav` shows, each a tag in
/// its colour with its number on it and its text after it, edged in the
/// lane's `ground` so overlapping tags read apart; and each one's line from
/// its point across `ticks`, the row it points into.
pub fn draw(
    d: &mut Draw,
    (lane, ground): (Rect, Color),
    ticks: Rect,
    nav: &View,
    markers: &[Marker],
    dir: RulerDir,
) {
    if lane.h <= 2.0 {
        return;
    }
    let scale = d.m.caption_scale;
    let edge = d.m.divider_w.max(1.0);
    for tag in tags(lane, nav, markers, dir, d.m) {
        let fill = hue(markers, tag.index).on(d.theme);
        line(d, ticks, tag.point[0], fill);
        fill_tag(d, &tag, edge, ground);
        fill_tag(d, &tag, 0.0, fill);
        let number = tag.number.to_string();
        let y = tag.body.y + ((tag.body.h - font::height(scale)) * 0.5).max(0.0);
        let w = font::width(&number, scale);
        let x = tag.body.x + ((tag.body.w - w) * 0.5).max(0.0);
        font::text(d.mesh, &number, x, y, scale, d.theme.text_on(fill));
        if let Some(room) = tag.text {
            let label = &markers[tag.index].label;
            font::text_ellipsis(d.mesh, label, room.x, y, room.w, scale, d.theme.text);
        }
    }
}

/// **A ruler's markers as its owner is told them**: the flat `time label
/// color` list, the same shape a `/gui_set markers` takes and a `/gui_query`
/// gives back, after its tag -- what every hand on the ruler reports.
pub fn report(markers: &[Marker]) -> Vec<OscType> {
    std::iter::once(OscType::String("markers".into()))
        .chain(markers.iter().flat_map(|m| {
            [
                OscType::Double(m.time),
                OscType::String(m.label.clone()),
                OscType::String(m.color.clone().unwrap_or_default()),
            ]
        }))
        .collect()
}

/// **A ruler's punch as its owner is told it**: `start end`, after its tag.
pub fn punch_report(punch: &[Span]) -> Vec<OscType> {
    std::iter::once(OscType::String("punch".into()))
        .chain(
            punch
                .iter()
                .flat_map(|p| [OscType::Double(p.start), OscType::Double(p.end)]),
        )
        .collect()
}

/// **A ruler's spans as its owner is told them**: `start end label color`
/// per span, after its tag.
pub fn spans_report(spans: &[Span]) -> Vec<OscType> {
    std::iter::once(OscType::String("spans".into()))
        .chain(spans.iter().flat_map(|s| {
            [
                OscType::Double(s.start),
                OscType::Double(s.end),
                OscType::String(s.label.clone()),
                OscType::String(s.color.clone().unwrap_or_default()),
            ]
        }))
        .collect()
}

/// **A marker's line at `x` over `body`**: as wide as the position cursor's
/// and down the whole of it, in the marker's colour -- the line a marker
/// draws through its ruler's ticks and down every view the ruler rules.
pub fn line(d: &mut Draw, body: Rect, x: f32, color: Color) {
    if x < body.x || x > body.x + body.w || body.h <= 0.0 {
        return;
    }
    let w = d.m.trace_w;
    d.mesh
        .rect(Rect::new((x - w * 0.5).round(), body.y, w, body.h), color);
}

/// **The marker at `x`**, as an index into `markers`: the topmost tag the
/// point is on (a later one over an earlier one, as they are drawn), else
/// the one whose text is written under it, from the geometry the drawing
/// uses, so what can be pressed is what is drawn.
pub fn at(
    lane: Rect,
    nav: &View,
    markers: &[Marker],
    dir: RulerDir,
    x: f64,
    m: &Metrics,
) -> Option<usize> {
    let x = x as f32;
    let tags = tags(lane, nav, markers, dir, m);
    let on = |r: Rect| x >= r.x - m.hit_slop * 0.5 && x <= r.x + r.w + m.hit_slop * 0.5;
    // a text is pressed where it is written, not across the room it has
    let written = |t: &Tag| {
        t.text.is_some_and(|r| {
            let w = font::width(&markers[t.index].label, m.caption_scale).min(r.w);
            x >= r.x && x <= r.x + w
        })
    };
    tags.iter()
        .rev()
        .find(|t| on(t.body))
        .or_else(|| tags.iter().find(|t| written(t)))
        .map(|t| t.index)
}

/// **Marker `i`'s tab**: its text, its colour and the rectangle of its tag
/// in its `lane`, which the tab stands over -- what the host shows as a
/// tooltip of the marker's colour while the pointer is on it. `None` for a
/// marker with no text, off the axis, or whose text is written whole after
/// its tag.
pub fn tab(
    lane: Rect,
    nav: &View,
    markers: &[Marker],
    i: usize,
    dir: RulerDir,
    m: &Metrics,
) -> Option<(String, Hue, Rect)> {
    let marker = markers.get(i)?;
    if marker.label.is_empty() {
        return None;
    }
    let tag = tags(lane, nav, markers, dir, m)
        .into_iter()
        .find(|t| t.index == i)?;
    let whole = tag
        .text
        .is_some_and(|r| font::width(&marker.label, m.caption_scale) <= r.w);
    (!whole).then(|| (marker.label.clone(), hue(markers, i), tag.rect()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn marker(time: f64, label: &str) -> Marker {
        Marker {
            time,
            label: label.into(),
            color: None,
        }
    }

    fn nav() -> View {
        View {
            start: 0.0,
            len: 100.0,
        }
    }

    fn lane(m: &Metrics) -> Rect {
        Rect::new(0.0, 0.0, 1000.0, lanes::Lane::Markers.height(m))
    }

    /// **Neighbours differ**: a marker with no colour of its own takes the
    /// series palette by its place on the axis, whatever order the list is
    /// in; one that names a colour keeps it.
    #[test]
    fn neighbours_are_told_apart_by_colour() {
        let theme = Theme::default();
        let markers = [marker(20.0, "b"), marker(10.0, "a"), marker(30.0, "c")];
        assert_eq!(hue(&markers, 1).on(&theme), theme.series(0));
        assert_eq!(hue(&markers, 0).on(&theme), theme.series(1));
        assert_eq!(hue(&markers, 2).on(&theme), theme.series(2));
        let own = Marker {
            color: Some("#ff0000".into()),
            ..marker(10.0, "a")
        };
        assert_eq!(hue(&[own], 0).on(&theme), [1.0, 0.0, 0.0, 1.0]);
    }

    /// **A tag is numbered by its place on the axis and points at its
    /// time**, toward the ticks on either side a strip faces; its text is
    /// after it, up to where the next tag begins.
    #[test]
    fn a_tag_is_numbered_and_its_text_runs_to_the_next() {
        let m = Metrics::default();
        let lane = lane(&m);
        let markers = [
            marker(40.0, ""),
            marker(10.0, "intro"),
            marker(12.0, "verse"),
        ];
        let tags = tags(lane, &nav(), &markers, RulerDir::Down, &m);
        let numbers: Vec<(usize, usize)> = tags.iter().map(|t| (t.index, t.number)).collect();
        assert_eq!(numbers, [(1, 1), (2, 2), (0, 3)]);
        let first = &tags[0];
        assert_eq!(
            first.point,
            [100.0, lane.y + lane.h],
            "at its time, toward the ticks"
        );
        let text = first.text.unwrap();
        assert!(text.x > first.body.x + first.body.w - 1e-3, "after the tag");
        assert!(text.x + text.w <= tags[1].body.x, "up to the next tag");
        assert!(tags[2].text.is_none(), "a marker with no text has none");
        let up = tags_up(&m, &markers);
        assert_eq!(up[0].point[1], lane.y, "toward ticks over the lane");
    }

    fn tags_up(m: &Metrics, markers: &[Marker]) -> Vec<Tag> {
        tags(lane(m), &nav(), markers, RulerDir::Up, m)
    }

    /// **A tag keeps its size at every zoom**: zoomed out until two markers
    /// stand on one pixel, both tags are as wide as they were, overlapping,
    /// and a press finds the one drawn over.
    #[test]
    fn tags_keep_their_size_and_overlap_zoomed_out() {
        let m = Metrics::default();
        let markers = [marker(10.0, ""), marker(11.0, "")];
        let near = tags(lane(&m), &nav(), &markers, RulerDir::Down, &m);
        let far_nav = View {
            start: 0.0,
            len: 1.0e6,
        };
        let far = tags(lane(&m), &far_nav, &markers, RulerDir::Down, &m);
        assert_eq!(near[0].body.w, far[0].body.w);
        assert_eq!(far[1].body.w, near[1].body.w);
        assert!(
            far[0].body.x + far[0].body.w > far[1].body.x,
            "they overlap"
        );
        let x = f64::from(far[1].point[0]);
        assert_eq!(
            at(lane(&m), &far_nav, &markers, RulerDir::Down, x, &m),
            Some(1)
        );
    }

    /// **A press finds a tag, or the text after it**, and nothing between
    /// two; a tab says a text cut at the next tag, and only that.
    #[test]
    fn a_press_finds_the_tag_and_a_cut_text_has_a_tab() {
        let m = Metrics::default();
        let lane = lane(&m);
        let markers = [
            marker(10.0, "intro"),
            marker(50.0, ""),
            marker(80.0, "the long name of a verse"),
            marker(82.0, "b"),
        ];
        let d = RulerDir::Down;
        assert_eq!(at(lane, &nav(), &markers, d, 100.0, &m), Some(0), "the tag");
        assert_eq!(
            at(lane, &nav(), &markers, d, 120.0, &m),
            Some(0),
            "its text"
        );
        assert_eq!(at(lane, &nav(), &markers, d, 300.0, &m), None);
        assert_eq!(at(lane, &nav(), &markers, d, 499.0, &m), Some(1));
        assert!(
            tab(lane, &nav(), &markers, 0, d, &m).is_none(),
            "written whole"
        );
        assert!(tab(lane, &nav(), &markers, 1, d, &m).is_none(), "no text");
        let (text, fill, anchor) = tab(lane, &nav(), &markers, 2, d, &m).unwrap();
        assert_eq!(text, "the long name of a verse");
        assert_eq!(fill, Hue::Series(2));
        assert!(
            anchor.x <= 800.0 && anchor.x + anchor.w >= 800.0,
            "{anchor:?}"
        );
    }

    /// **A tag is measured against the numbers beside it**: at least a
    /// character of the ruler's row wide at every scale the metrics are
    /// generated at, so it is no speck.
    #[test]
    fn a_tag_is_read_against_the_rulers_own_text() {
        for scale in [0.75, 1.0, 1.5, 2.0, 3.0] {
            let m = Metrics::default().at(scale);
            let cell = font::advance(m.caption_scale);
            assert!(width(&m) >= cell, "scale {scale}");
            let t = &tags(lane(&m), &nav(), &[marker(20.0, "")], RulerDir::Down, &m)[0];
            assert!(t.body.h >= font::height(m.caption_scale), "scale {scale}");
        }
    }
}
