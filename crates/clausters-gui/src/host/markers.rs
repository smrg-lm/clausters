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
//! **How it reads.** An arrow in the ticks' row at the exact time it names,
//! two character cells wide and pointing the way the ticks
//! grow, so it stands among them and covers none of their numbers; filled in
//! the marker's colour and edged in the ruler's ground, so it reads against
//! the ticks and against a neighbour.
//! A marker names its own colour, or takes one of the series palette by its
//! place on the axis, so two neighbours are told apart at a glance. **Its
//! name is not drawn on the tick row**, where it read as one more number:
//! it shows as a tab of the marker's colour over the arrow while the pointer
//! is on it ([`tab`], drawn as the host's tooltip), and while it is typed it
//! is a field beside the arrow.
//!
//! It draws no line down the picture: a playhead and a selection band are
//! the two things that do, and a third would make three vertical lines mean
//! three different things.

use clausters_gui_draw::draw::Draw;
use clausters_gui_draw::font;
use clausters_gui_draw::metrics::Metrics;
use clausters_gui_draw::rect::Rect;
use clausters_gui_draw::theme::{Color, Theme};

use crate::host::values::RulerDir;
use crate::host::widget::{Marker, Naming};
use crate::viewport::View;

/// **How wide a marker's arrow is**: two character cells of the ruler's
/// caption, the size its numbers are drawn at, so it is read among them --
/// wide, since it is no taller than a tick.
pub fn width(m: &Metrics) -> f32 {
    2.0 * font::advance(m.caption_scale)
}

/// Where on `strip` the time `time` falls, on the axis `nav` shows; `None`
/// off it.
fn x_of(strip: Rect, nav: &View, time: f64) -> Option<f32> {
    let frac = (time - nav.start) / nav.len.max(1e-9);
    (0.0..=1.0)
        .contains(&frac)
        .then_some(strip.x + strip.w * frac as f32)
}

/// **The arrow of a marker at `x`**: its apex on the strip's edge and its
/// base where a tick's own stops, so it stands in the ticks' row, as tall as
/// the marks it points among and clear of their numbers, the way they grow.
fn arrow(strip: Rect, x: f32, dir: RulerDir, m: &Metrics) -> ([f32; 2], [f32; 2], [f32; 2]) {
    let w = width(m);
    let h = crate::host::ruler::TICK_H.min(strip.h * 0.5);
    let half = w * 0.5;
    let (apex, base) = if dir == RulerDir::Up {
        (strip.y, strip.y + h)
    } else {
        (strip.y + strip.h, strip.y + strip.h - h)
    };
    ([x, apex], [x - half, base], [x + half, base])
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

/// **The markers on `strip`**, on the axis `nav` shows: each an arrow in its
/// colour, edged in the ruler's ground; and the name being typed, beside
/// its arrow.
pub fn draw(
    d: &mut Draw,
    strip: Rect,
    nav: &View,
    markers: &[Marker],
    dir: RulerDir,
    naming: Option<&Naming>,
) {
    if strip.h <= 2.0 {
        return;
    }
    let m = d.m;
    let edge = m.divider_w.max(1.0);
    for i in 0..markers.len() {
        let Some(x) = x_of(strip, nav, markers[i].time) else {
            continue;
        };
        let fill = hue(markers, i).on(d.theme);
        let ground = d.theme.background;
        let (apex, left, right) = arrow(strip, x, dir, m);
        // the edge first, a ground's width wider, so the arrow reads on the
        // ticks and beside another
        let grow = |p: [f32; 2], toward: f32| [p[0] + toward * edge, p[1]];
        let back = if dir == RulerDir::Up { -edge } else { edge };
        d.mesh.tri(
            [apex[0], apex[1] + back],
            grow([left[0], left[1] - back], -1.0),
            grow([right[0], right[1] - back], 1.0),
            ground,
        );
        d.mesh.tri(apex, left, right, fill);
    }
    if let Some(naming) = naming {
        draw_naming(d, strip, nav, markers, dir, naming);
    }
}

/// **Where a marker's name is typed**: beside its arrow, on the strip, a
/// few characters wide at least so an empty name still shows where it will
/// go, and held inside the strip across.
fn name_rect(strip: Rect, nav: &View, marker: &Marker, text: &str, m: &Metrics) -> Option<Rect> {
    let x = x_of(strip, nav, marker.time)? + width(m) * 0.5 + m.divider_w;
    let scale = m.caption_scale;
    let w =
        (font::width(text, scale).max(font::width("/address", scale)) + 3.0 * m.pad).min(strip.w);
    let left = x.min(strip.x + strip.w - w).max(strip.x);
    Some(Rect::new(left, strip.y, w, strip.h))
}

/// **The name being typed for a marker**, drawn as a field beside its
/// arrow.
fn draw_naming(
    d: &mut Draw,
    strip: Rect,
    nav: &View,
    markers: &[Marker],
    _dir: RulerDir,
    naming: &Naming,
) {
    let Some(marker) = markers.get(naming.index) else {
        return;
    };
    let Some(rect) = name_rect(strip, nav, marker, naming.field.value(), d.m) else {
        return;
    };
    naming.field.draw(d, rect, Some(strip), 1.0);
}

/// **The marker at `x`**, as an index into `markers` -- the nearest whose
/// arrow the point is within reach of, from the geometry the drawing uses,
/// so what can be pressed is what is drawn.
///
/// **The arrow is the target**, plus `hit_slop`, the allowance every small
/// target gets: a marker is a moment, and the hand aims at the moment.
pub fn at(strip: Rect, nav: &View, markers: &[Marker], x: f64, m: &Metrics) -> Option<usize> {
    let reach = width(m) * 0.5 + m.hit_slop;
    markers
        .iter()
        .enumerate()
        .filter_map(|(i, marker)| {
            let d = (x_of(strip, nav, marker.time)? - x as f32).abs();
            (d <= reach).then_some((i, d))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(i, _)| i)
}

/// **Marker `i`'s tab**: its name, its colour and the rectangle of its
/// arrow, which the tab stands over -- what the host shows as a tooltip of
/// the marker's colour while the pointer is on it. `None` for a marker with
/// no name, or off the axis.
pub fn tab(
    strip: Rect,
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
    let x = x_of(strip, nav, marker.time)?;
    let (apex, left, right) = arrow(strip, x, dir, m);
    let top = apex[1].min(left[1]);
    let bottom = apex[1].max(left[1]);
    let anchor = Rect::new(left[0], top, right[0] - left[0], bottom - top);
    Some((marker.label.clone(), hue(markers, i), anchor))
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

    /// **A press finds the nearest arrow within reach**, and nothing between
    /// two; a tab is over the arrow and says the name, and a marker with no
    /// name has none.
    #[test]
    fn a_press_finds_the_arrow_and_the_tab_stands_over_it() {
        let m = Metrics::default();
        let strip = Rect::new(0.0, 0.0, 1000.0, 20.0);
        let nav = View {
            start: 0.0,
            len: 100.0,
        };
        let markers = [marker(10.0, "intro"), marker(50.0, "")];
        assert_eq!(at(strip, &nav, &markers, 101.0, &m), Some(0));
        assert_eq!(at(strip, &nav, &markers, 300.0, &m), None);
        assert_eq!(at(strip, &nav, &markers, 499.0, &m), Some(1));
        let (text, fill, anchor) = tab(strip, &nav, &markers, 0, RulerDir::Down, &m).unwrap();
        assert_eq!(text, "intro");
        assert_eq!(fill, Hue::Series(0));
        assert!(
            anchor.x < 100.0 && anchor.x + anchor.w > 100.0,
            "{anchor:?}"
        );
        assert!(tab(strip, &nav, &markers, 1, RulerDir::Down, &m).is_none());
    }

    /// **A marker is measured against the numbers it stands among**, and
    /// stands clear of them: at least a character of the row wide, so it is
    /// no speck beside the tick labels, and no taller than a tick, so it
    /// covers none of them. The rule is the proportion, asserted at every
    /// scale the metrics are generated at rather than as a pixel count.
    #[test]
    fn a_markers_arrow_is_read_against_the_rulers_own_text() {
        for scale in [0.75, 1.0, 1.5, 2.0, 3.0] {
            let m = Metrics::default().at(scale);
            let cell = clausters_gui_draw::font::advance(m.caption_scale);
            assert!(
                width(&m) >= cell,
                "an arrow narrower than one character of the row it stands on \
                 is a speck (scale {scale})"
            );
            let strip = Rect::new(0.0, 0.0, 500.0, m.ruler_h);
            for dir in [RulerDir::Down, RulerDir::Up] {
                let (apex, left, _) = arrow(strip, 100.0, dir, &m);
                assert!(
                    (apex[1] - left[1]).abs() <= crate::host::ruler::TICK_H,
                    "an arrow taller than a tick reaches the numbers (scale {scale})"
                );
            }
        }
    }
}
