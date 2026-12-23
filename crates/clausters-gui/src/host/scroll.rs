//! **A scrolled view, and the 2D workspace's navigation math** -- pure,
//! window-free.
//!
//! Every view that holds more than it shows scrolls by one model: an axis
//! is a [`Span`] (how much there is, how much is seen, in the view's own
//! unit), and its offset is clamped, moved by a notch of the wheel and
//! brought to what must be seen by the span's methods. What a notch asks
//! at all is [`notch`]'s: Ctrl is never a scroll and Shift turns it
//! sideways. Each view gives its extent and its line; the bar is
//! `controls::ScrollBar`.
//!
//! A `scroll` container shows its virtual content area through a 2D window:
//! per axis a pan offset in content units ([`ScrollView::view_x`]/`view_y`,
//! the content coordinate at the widget's top-left edge) plus one **uniform
//! scale** ([`ScrollView::zoom`], physical pixels per content unit, defaulting
//! to the window's UI scale) shared
//! by both axes so the plane never distorts. The zoom keeps the content point
//! under the cursor fixed -- the same pivot math as [`View::zoom`], expressed
//! on the scale factor because the two axes share it (a per-axis [`View`]
//! window would let the clamp de-couple the scales). Pan clamps each axis to
//! `[0, content - visible]`; when the window shows more than the content
//! (zoomed out past it) the axis pins to `0` and the slack stays empty, so a
//! wide-but-short plane zooms out freely.
//!
//! [`View`]: crate::viewport::View
//! [`View::zoom`]: crate::viewport::View::zoom
//! [`ScrollView`]: super::widget::ScrollView
//! [`ScrollView::view_x`]: super::widget::ScrollView::view_x
//! [`ScrollView::zoom`]: super::widget::ScrollView::zoom

use clausters_gui_draw::rect::Rect;

/// **How many lines one notch of the wheel moves a scrolled view**: three,
/// the desktop's figure for a list and for a document alike, and never more
/// than the lines the view shows ([`Span::notch_lines`]).
pub const NOTCH_LINES: f32 = 3.0;

/// **What one notch of a zoom multiplies a row's height by**, under the wheel
/// and by a verb.
pub const ROW_ZOOM: f32 = 1.1;

/// **What one notch of the wheel asks of a scrolled view.**
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Notch {
    /// Not a scroll: Ctrl and the wheel is a zoom, the window's or the
    /// axis' under it, so the view declines it.
    Zoom,
    /// Down the view, `steps` notches (positive up).
    Down(f64),
    /// Across it, `steps` notches (positive towards the start).
    Across(f64),
}

/// **The notch `(dx, dy)` asks of a view**, with the modifiers held: Ctrl
/// is never a scroll; a sideways wheel (a trackpad's) is across; Shift turns
/// the wheel sideways where the view scrolls sideways there (`across`), and
/// where it does not the wheel stays the view's own, down.
pub fn notch((dx, dy): (f64, f64), ctrl: bool, shift: bool, across: bool) -> Notch {
    if ctrl {
        Notch::Zoom
    } else if dx.abs() > dy.abs() {
        Notch::Across(dx)
    } else if shift && across {
        Notch::Across(dy)
    } else {
        Notch::Down(dy)
    }
}

/// **One axis of a scrolled view**, in the view's own unit: how much there
/// is and how much of it is seen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Span {
    pub content: f32,
    pub seen: f32,
}

impl Span {
    /// An axis holding `content`, of which `seen` shows.
    pub fn new(content: f32, seen: f32) -> Self {
        Span { content, seen }
    }

    /// The farthest it scrolls: what is not seen.
    pub fn most(self) -> f32 {
        (self.content - self.seen).max(0.0)
    }

    /// Whether there is anything to scroll to.
    pub fn scrolls(self) -> bool {
        self.most() > 0.0
    }

    /// `offset` kept inside the axis: from its first line to where its last
    /// is seen at the end.
    pub fn clamp(self, offset: f32) -> f32 {
        offset.clamp(0.0, self.most())
    }

    /// **How many lines of `line` one notch moves**: [`NOTCH_LINES`], or
    /// the lines seen where fewer are, so a notch never jumps past what was
    /// on screen.
    pub fn notch_lines(self, line: f32) -> f32 {
        let seen = (self.seen / line.max(f32::EPSILON)).floor().max(1.0);
        NOTCH_LINES.min(seen)
    }

    /// **The offset `steps` notches leave from `offset`**, `line` units a
    /// line, positive up (towards the start).
    pub fn wheeled(self, offset: f32, steps: f64, line: f32) -> f32 {
        self.clamp(offset - steps as f32 * self.notch_lines(line) * line)
    }

    /// **The offset that shows `[start, start + len)`**, moving the least
    /// from `offset`, with `margin` kept on its sides where there is room.
    pub fn reveal(self, offset: f32, start: f32, len: f32, margin: f32) -> f32 {
        let to = if start - margin < offset {
            start - margin
        } else if start + len + margin > offset + self.seen {
            start + len + margin - self.seen
        } else {
            offset
        };
        self.clamp(to)
    }
}

/// The zoom bounds: 1/8 of natural size out to 8x in -- generous for a patch
/// canvas or an arrangement plane while keeping the mesh geometry sane.
pub const MIN_ZOOM: f64 = 0.125;
pub const MAX_ZOOM: f64 = 8.0;

/// Device pixels one wheel step pans when zoom is disabled (a plain scroll
/// view's wheel), before the zoom divides it back into content units.
pub const WHEEL_PAN_PX: f64 = NOTCH_LINES as f64 * 16.0;

/// How far past its content edges the **free plane** may pan, as a fraction of
/// the visible size -- see [`clamp_pan`]. Half a viewport all around: enough
/// that every drag direction does something wherever you are (a plane pinned
/// exactly at its content corner reads as broken), and little enough that the
/// content can never be lost off-screen.
pub const SLACK: f64 = 0.5;

/// Clamps a zoom factor into the workspace's bounds (and away from 0/NaN).
pub fn clamp_zoom(zoom: f64) -> f64 {
    if zoom.is_finite() {
        zoom.clamp(MIN_ZOOM, MAX_ZOOM)
    } else {
        1.0
    }
}

/// Clamps one axis' pan offset against the content, with `slack` content units
/// of overscroll allowed past each edge: the window may start anywhere in
/// `[-slack, content - visible + slack]`.
///
/// **The two `scroll` shapes want different bounds, and that is the point.** A
/// *scroll view* is a bounded document -- you cannot scroll above its first row
/// -- so the constrained axes pass `slack = 0` and get the strict
/// `[0, content - visible]`. The *free plane* is conceptually unbounded and
/// `content_w`/`content_h` merely say where its contents happen to sit, so it
/// passes [`SLACK`] and can always be dragged in any direction. That split is
/// the milestone's "general first, constrained by configuration" rule applied
/// to the bounds themselves: the strict clamp is the *constrained* behavior,
/// and applying it to the plane too (as this first did) makes the general case
/// inherit a restriction that only the special case means.
///
/// When the window already shows more than the content, the axis pins to `0`
/// (plus its slack) and the leftover stays empty.
pub fn clamp_pan(start: f64, viewport_px: f32, zoom: f64, content: f32, slack: f64) -> f64 {
    let visible = viewport_px.max(0.0) as f64 / clamp_zoom(zoom);
    let slack = (visible * slack).max(0.0);
    let far = (content as f64 - visible).max(0.0);
    start.clamp(-slack, far + slack)
}

/// **Where a plane is on one axis**: [`clamp_pan`], unless `center` asks
/// for a content shorter than the window to stand in its middle: the pan
/// is then the half of the leftover before it, whatever was asked, and the
/// axis has nothing to pan until the content is longer than the window.
pub fn settle_pan(
    start: f64,
    viewport_px: f32,
    zoom: f64,
    content: f32,
    slack: f64,
    center: bool,
) -> f64 {
    let visible = viewport_px.max(0.0) as f64 / clamp_zoom(zoom);
    if center && (content as f64) < visible {
        return -(visible - content as f64) / 2.0;
    }
    clamp_pan(start, viewport_px, zoom, content, slack)
}

/// Zooms by `factor` (>1 zooms in) keeping the content point under the cursor
/// `(cx, cy)` (device pixels inside `area`) fixed. The pivot math of
/// [`View::zoom`](crate::viewport::View::zoom) on the shared scale: the
/// content coordinate under the cursor before and after the scale change is
/// equated and the pan absorbs the difference. The zoom is clamped here; the
/// pan offsets come back raw and clamp at the one door every scroll write
/// goes through (`interact::scroll_set_view`, which knows the content size).
pub fn zoom_at(
    (view_x, view_y, zoom): (f64, f64, f64),
    area: Rect,
    (cx, cy): (f64, f64),
    factor: f64,
) -> (f64, f64, f64) {
    let old = clamp_zoom(zoom);
    let new = clamp_zoom(old * factor);
    let (px, py) = (cx - area.x as f64, cy - area.y as f64);
    (
        view_x + px / old - px / new,
        view_y + py / old - py / new,
        new,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// **A notch is three lines**, or the lines seen where fewer are, and
    /// the offset stays inside the axis.
    #[test]
    fn a_notch_is_three_lines_and_never_more_than_is_seen() {
        let tall = Span::new(1000.0, 200.0);
        assert_eq!(tall.notch_lines(20.0), 3.0);
        assert_eq!(tall.wheeled(500.0, 1.0, 20.0), 440.0);
        assert_eq!(tall.wheeled(500.0, -1.0, 20.0), 560.0);
        assert_eq!(
            tall.wheeled(10.0, 1.0, 20.0),
            0.0,
            "not above the first line"
        );
        assert_eq!(tall.wheeled(790.0, -1.0, 20.0), 800.0, "nor past the last");
        let short = Span::new(1000.0, 40.0);
        assert_eq!(short.notch_lines(20.0), 2.0, "two lines are seen");
        assert!(!Span::new(100.0, 200.0).scrolls());
    }

    /// **A reveal moves the least**: what is seen stays, what is above comes
    /// to the top, what is below to the bottom, its margin kept.
    #[test]
    fn a_reveal_moves_the_least() {
        let axis = Span::new(1000.0, 200.0);
        assert_eq!(axis.reveal(100.0, 150.0, 20.0, 0.0), 100.0);
        assert_eq!(axis.reveal(100.0, 50.0, 20.0, 0.0), 50.0);
        assert_eq!(axis.reveal(100.0, 400.0, 20.0, 0.0), 220.0);
        assert_eq!(axis.reveal(100.0, 400.0, 0.0, 10.0), 210.0);
        assert_eq!(axis.reveal(100.0, 5.0, 0.0, 10.0), 0.0);
    }

    /// **Ctrl is never a scroll, and Shift turns a notch sideways only where
    /// the view scrolls sideways.**
    #[test]
    fn the_modifiers_decide_what_a_notch_is() {
        assert_eq!(notch((0.0, 1.0), true, false, true), Notch::Zoom);
        assert_eq!(notch((0.0, 1.0), true, true, true), Notch::Zoom);
        assert_eq!(notch((0.0, 1.0), false, true, true), Notch::Across(1.0));
        assert_eq!(notch((0.0, 1.0), false, true, false), Notch::Down(1.0));
        assert_eq!(notch((0.0, -2.0), false, false, true), Notch::Down(-2.0));
        assert_eq!(notch((1.0, 0.0), false, false, false), Notch::Across(1.0));
    }

    #[test]
    fn zoom_keeps_the_content_point_under_the_cursor_fixed() {
        let area = Rect::new(10.0, 10.0, 400.0, 300.0);
        let (vx, vy, z) = (100.0, 50.0, 1.0);
        let (cx, cy) = (210.0, 160.0); // 200, 150 inside the area
        let before = (vx + 200.0 / z, vy + 150.0 / z);
        let (nx, ny, nz) = zoom_at((vx, vy, z), area, (cx, cy), 2.0);
        assert_eq!(nz, 2.0);
        let after = (nx + 200.0 / nz, ny + 150.0 / nz);
        assert!((before.0 - after.0).abs() < 1e-9);
        assert!((before.1 - after.1).abs() < 1e-9);
    }

    #[test]
    fn zoom_clamps_to_the_bounds() {
        let area = Rect::new(0.0, 0.0, 400.0, 300.0);
        let (_, _, z) = zoom_at((0.0, 0.0, 1.0), area, (0.0, 0.0), 1e9);
        assert_eq!(z, MAX_ZOOM);
        let (_, _, z) = zoom_at((0.0, 0.0, 1.0), area, (0.0, 0.0), 1e-9);
        assert_eq!(z, MIN_ZOOM);
        assert_eq!(clamp_zoom(f64::NAN), 1.0);
    }

    #[test]
    fn a_bounded_axis_clamps_hard_to_the_content() {
        // A scroll view (slack 0): 400 px at zoom 2 shows 200 content units of
        // 1000, so the start lives in [0, 800] -- no scrolling above the first
        // row, none past the last.
        assert_eq!(clamp_pan(1e6, 400.0, 2.0, 1000.0, 0.0), 800.0);
        assert_eq!(clamp_pan(-5.0, 400.0, 2.0, 1000.0, 0.0), 0.0);
        // The window shows more than the content: pinned to 0, leftover empty.
        assert_eq!(clamp_pan(50.0, 400.0, 0.25, 1000.0, 0.0), 0.0);
    }

    #[test]
    fn the_free_plane_may_overscroll_by_its_slack() {
        // The plane: 400 px at zoom 1 = 400 visible of 1000, slack half a
        // viewport, so the window lives in [-200, 800]. The point is that at
        // the content's origin the plane still moves *every* way -- pinning it
        // exactly at the corner is what reads as a broken drag.
        assert_eq!(clamp_pan(-1e6, 400.0, 1.0, 1000.0, SLACK), -200.0);
        assert_eq!(clamp_pan(1e6, 400.0, 1.0, 1000.0, SLACK), 800.0);
        assert_eq!(clamp_pan(-50.0, 400.0, 1.0, 1000.0, SLACK), -50.0);
        // Slack scales with the *visible* size, so it survives a zoom: at
        // zoom 2 only 200 units are visible and the slack is 100.
        assert_eq!(clamp_pan(-1e6, 400.0, 2.0, 1000.0, SLACK), -100.0);
    }

    /// A plane that centres stands a short content in the middle of its
    /// window, whatever pan was asked, and pans as any other once the
    /// content is longer than the window.
    #[test]
    fn a_centred_plane_holds_a_short_content_in_the_middle() {
        assert_eq!(settle_pan(37.0, 400.0, 1.0, 100.0, 0.0, true), -150.0);
        assert_eq!(settle_pan(37.0, 400.0, 2.0, 100.0, 0.0, true), -50.0);
        assert_eq!(settle_pan(37.0, 400.0, 1.0, 1000.0, 0.0, true), 37.0);
        assert_eq!(settle_pan(37.0, 400.0, 1.0, 100.0, 0.0, false), 0.0);
    }
}
