//! **A marker on a ruler**, written once: where it stands, what it looks
//! like, what a press or a pointer finds of it, and where its name is typed.
//!
//! A marker is a labelled point on an axis ([`Marker`]). It is the ruler's,
//! and a ruler is a strip every timeline view can carry -- a free-standing
//! time ruler over an application's views, or one a view draws at its own
//! edge -- so every ruler of every application draws, hits and names its
//! markers through this module, and nothing else knows their geometry. What
//! the hand does to them is the gesture machine's (`gestures::nav`, `press`,
//! `drag`), what their name is typed in is `gestures::in_place`, and what
//! they mean is the owner's, which is handed the time and the label.
//!
//! **How it reads.** A marker stands in a **lane of its own** beside the
//! ticks (`ruler::lanes`), where nothing else is drawn: a **mark** across
//! the lane at the exact time it names, and after it its **name on a
//! rounded tag**, so it reads `|name`. Both are in the marker's colour and
//! the name in the ink that reads on it. A marker names its own colour, or
//! takes one of the series palette by its place on the axis, so two
//! neighbours are told apart at a glance. The tag holds the name whole, up
//! to the next marker's mark ([`Tag`]); where it is cut there, the name
//! shows whole as a tab of the marker's colour over the tag while the
//! pointer is on it ([`tab`], drawn as the host's tooltip). While the name
//! is typed it is typed on that same tab, which the popup layer draws over
//! everything (where the tag was last drawn is [`Naming::tab`]).
//!
//! It draws no line down the picture: a playhead and a selection band are
//! the two things that do, and a third would make three vertical lines mean
//! three different things.

use clausters_gui_draw::draw::Draw;
use clausters_gui_draw::font;
use clausters_gui_draw::metrics::Metrics;
use clausters_gui_draw::rect::Rect;
use clausters_gui_draw::theme::{Color, Theme};

use crate::host::widget::{Marker, Naming};
use crate::viewport::View;

/// **How wide a tag is at least**: two character cells of the ruler's
/// caption, so a marker with a short name, or none, is still a thing to see
/// and to press.
pub fn width(m: &Metrics) -> f32 {
    2.0 * font::advance(m.caption_scale)
}

/// How wide the mark at a marker's time is.
fn mark_w(m: &Metrics) -> f32 {
    (2.0 * m.divider_w).max(2.0).round()
}

/// The room between a marker's mark and its tag, and between a tag and the
/// next marker's mark.
fn gap(m: &Metrics) -> f32 {
    m.divider_w.max(1.0)
}

/// How far a name stands in from the ends of its tag.
fn pad(m: &Metrics) -> f32 {
    (0.5 * font::advance(m.caption_scale)).round()
}

/// Where on `strip` the time `time` falls, on the axis `nav` shows; `None`
/// off it.
fn x_of(strip: Rect, nav: &View, time: f64) -> Option<f32> {
    let frac = (time - nav.start) / nav.len.max(1e-9);
    (0.0..=1.0)
        .contains(&frac)
        .then_some(strip.x + strip.w * frac as f32)
}

/// **A marker as it is drawn** in its lane: the mark at its time, the tag
/// after it, and where on the tag its name is written.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tag {
    /// The mark across the lane, at the marker's time.
    pub mark: Rect,
    /// The rounded tag after it.
    pub tag: Rect,
    /// The part of the tag the name is written in.
    pub text: Rect,
}

impl Tag {
    /// The mark and the tag together: what the tab of the marker stands
    /// over, and what a press finds.
    pub fn rect(&self) -> Rect {
        let right = self.tag.x + self.tag.w;
        Rect::new(
            self.mark.x,
            self.mark.y,
            (right - self.mark.x).max(self.mark.w),
            self.mark.h,
        )
    }
}

/// **Marker `i` as it is drawn in `lane`**, on the axis `nav` shows: its tag
/// as wide as its name, at least [`width`], and never past the next marker's
/// mark or the lane's end. `None` off the axis.
pub fn tag(lane: Rect, nav: &View, markers: &[Marker], i: usize, m: &Metrics) -> Option<Tag> {
    let marker = markers.get(i)?;
    let x = x_of(lane, nav, marker.time)?;
    let (mw, gap, pad) = (mark_w(m), gap(m), pad(m));
    let mark = Rect::new((x - mw * 0.5).round(), lane.y, mw, lane.h);
    let after = |other: &Marker| {
        other.time > marker.time || (other.time == marker.time && other.label > marker.label)
    };
    let next = markers
        .iter()
        .filter(|other| after(other))
        .map(|other| lane.x + lane.w * ((other.time - nav.start) / nav.len.max(1e-9)) as f32)
        .fold(f32::INFINITY, f32::min);
    let limit = (next - mw * 0.5 - gap).min(lane.x + lane.w);
    let left = mark.x + mark.w + gap;
    let wanted = (font::width(&marker.label, m.caption_scale) + 2.0 * pad).max(width(m));
    let right = (left + wanted).min(limit).max(left);
    let tag = Rect::new(left, lane.y, right - left, lane.h);
    let text = Rect::new(left + pad, lane.y, (tag.w - 2.0 * pad).max(0.0), lane.h);
    Some(Tag { mark, tag, text })
}

/// **A marker's colour, as it is stated**: its own, or a place in the
/// theme's series palette, resolved against the theme it is drawn under --
/// what a marker's tab carries until the frame draws it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Hue {
    /// The colour the marker names.
    Own(Color),
    /// The series palette's colour at this place.
    Series(usize),
}

impl Hue {
    /// The colour, under `theme`.
    pub fn on(self, theme: &Theme) -> Color {
        match self {
            Hue::Own(color) => color,
            Hue::Series(n) => theme.series(n),
        }
    }
}

/// **The colour marker `i` of `markers` draws in**: its own, or the series
/// palette's by its place on the axis, so a marker and the next one differ.
pub fn hue(markers: &[Marker], i: usize) -> Hue {
    let marker = &markers[i];
    if let Some(own) = marker
        .color
        .as_deref()
        .and_then(clausters_gui_draw::theme::parse_hex)
    {
        return Hue::Own(own);
    }
    let order = markers
        .iter()
        .filter(|m| m.time < marker.time || (m.time == marker.time && m.label < marker.label))
        .count();
    Hue::Series(order)
}

/// **The markers in their `lane`**, on the axis `nav` shows: each its mark
/// and its tag in its colour, the name on the tag in the ink that reads
/// there. Where one is named its tag is drawn empty, and where it stands is
/// kept on the name ([`Naming::tab`]), for the popup layer to type it on its
/// tab.
pub fn draw(d: &mut Draw, lane: Rect, nav: &View, markers: &[Marker], naming: Option<&Naming>) {
    if let Some(naming) = naming {
        naming.set_tab(None);
    }
    if lane.h <= 2.0 {
        return;
    }
    let scale = d.m.caption_scale;
    for i in 0..markers.len() {
        let Some(tag) = tag(lane, nav, markers, i, d.m) else {
            continue;
        };
        let fill = hue(markers, i).on(d.theme);
        d.mesh.rect(tag.mark, fill);
        if tag.tag.w > 0.0 {
            let radius = d.m.radius_sm.min(tag.tag.h * 0.5).min(tag.tag.w * 0.5);
            d.mesh.round_rect(tag.tag, radius, fill);
        }
        if let Some(naming) = naming.filter(|n| n.index == i) {
            naming.set_tab(Some((tag.rect(), fill)));
            continue;
        }
        let y = tag.text.y + ((tag.text.h - font::height(scale)) * 0.5).max(0.0);
        let ink = d.theme.text_on(fill);
        font::text_ellipsis(
            d.mesh,
            &markers[i].label,
            tag.text.x,
            y,
            tag.text.w,
            scale,
            ink,
        );
    }
}

/// **The marker at `x`**, as an index into `markers`: the one whose tag the
/// point is on, else the nearest whose mark it is within reach of, from the
/// geometry the drawing uses, so what can be pressed is what is drawn.
///
/// **A mark is a target too**, plus `hit_slop`, the allowance every small
/// target gets: a marker is a moment, and the hand aims at the moment.
pub fn at(lane: Rect, nav: &View, markers: &[Marker], x: f64, m: &Metrics) -> Option<usize> {
    let x = x as f32;
    let tags: Vec<(usize, Tag)> = (0..markers.len())
        .filter_map(|i| tag(lane, nav, markers, i, m).map(|t| (i, t)))
        .collect();
    if let Some((i, _)) = tags
        .iter()
        .find(|(_, t)| t.tag.w > 0.0 && x >= t.tag.x && x <= t.tag.x + t.tag.w)
    {
        return Some(*i);
    }
    let reach = mark_w(m) * 0.5 + gap(m) + m.hit_slop;
    tags.iter()
        .map(|(i, t)| (*i, (t.mark.x + t.mark.w * 0.5 - x).abs()))
        .filter(|(_, d)| *d <= reach)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(i, _)| i)
}

/// **Marker `i`'s tab**: its name, its colour and the rectangle of its mark
/// and tag in its `lane`, which the tab stands over: what the host shows as
/// a tooltip of the marker's colour while the pointer is on it. `None` for a
/// marker with no name, off the axis, or whose tag holds its name whole.
pub fn tab(
    lane: Rect,
    nav: &View,
    markers: &[Marker],
    i: usize,
    m: &Metrics,
) -> Option<(String, Hue, Rect)> {
    let marker = markers.get(i)?;
    if marker.label.is_empty() {
        return None;
    }
    let tag = tag(lane, nav, markers, i, m)?;
    if font::width(&marker.label, m.caption_scale) <= tag.text.w {
        return None;
    }
    Some((marker.label.clone(), hue(markers, i), tag.rect()))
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

    /// **A marker reads `|name`**: its mark across the lane at its time, its
    /// tag after it holding the name whole, and never reaching the next
    /// marker's mark; a short name, or none, still has a tag of a couple of
    /// characters.
    #[test]
    fn a_tag_holds_the_name_after_the_mark() {
        let m = Metrics::default();
        let lane = Rect::new(0.0, 0.0, 1000.0, crate::host::ruler::lanes::lane_h(&m));
        let nav = View {
            start: 0.0,
            len: 100.0,
        };
        let markers = [
            marker(10.0, "intro"),
            marker(12.0, "verse"),
            marker(50.0, ""),
        ];
        let t = tag(lane, &nav, &markers, 0, &m).unwrap();
        assert!(t.mark.x <= 100.0 && t.mark.x + t.mark.w >= 100.0, "{t:?}");
        assert_eq!(t.mark.h, lane.h);
        assert!(
            t.tag.x > t.mark.x + t.mark.w - 1e-3,
            "the name starts after the mark"
        );
        assert!(t.tag.x + t.tag.w < 120.0, "and stops before the next mark");
        let empty = tag(lane, &nav, &markers, 2, &m).unwrap();
        assert!(empty.tag.w >= width(&m));
    }

    /// **A press finds the tag it lands on, or the nearest mark within
    /// reach**, and nothing between two. A tab says a name its tag cuts,
    /// and only that.
    #[test]
    fn a_press_finds_the_tag_and_a_cut_name_has_a_tab() {
        let m = Metrics::default();
        let lane = Rect::new(0.0, 0.0, 1000.0, 14.0);
        let nav = View {
            start: 0.0,
            len: 100.0,
        };
        let markers = [
            marker(10.0, "intro"),
            marker(50.0, ""),
            marker(80.0, "the long name of a verse"),
            marker(81.0, "b"),
        ];
        assert_eq!(at(lane, &nav, &markers, 100.0, &m), Some(0), "the mark");
        assert_eq!(at(lane, &nav, &markers, 115.0, &m), Some(0), "the tag");
        assert_eq!(at(lane, &nav, &markers, 300.0, &m), None);
        assert_eq!(at(lane, &nav, &markers, 499.0, &m), Some(1));
        assert!(
            tab(lane, &nav, &markers, 0, &m).is_none(),
            "held whole, it needs no tab"
        );
        assert!(tab(lane, &nav, &markers, 1, &m).is_none());
        let (text, fill, anchor) = tab(lane, &nav, &markers, 2, &m).unwrap();
        assert_eq!(text, "the long name of a verse");
        assert_eq!(fill, Hue::Series(2));
        assert!(
            anchor.x <= 800.0 && anchor.x + anchor.w > 800.0,
            "{anchor:?}"
        );
    }

    /// **A tag is measured against the numbers beside it**: at least a
    /// character of the ruler's row wide at every scale the metrics are
    /// generated at, so it is no speck, and as tall as its lane.
    #[test]
    fn a_tag_is_read_against_the_rulers_own_text() {
        for scale in [0.75, 1.0, 1.5, 2.0, 3.0] {
            let m = Metrics::default().at(scale);
            let cell = clausters_gui_draw::font::advance(m.caption_scale);
            assert!(width(&m) >= cell, "scale {scale}");
            let lane = Rect::new(0.0, 10.0, 500.0, crate::host::ruler::lanes::lane_h(&m));
            let nav = View {
                start: 0.0,
                len: 100.0,
            };
            let t = tag(lane, &nav, &[marker(20.0, "")], 0, &m).unwrap();
            assert_eq!(t.tag.h, lane.h, "scale {scale}");
        }
    }
}
