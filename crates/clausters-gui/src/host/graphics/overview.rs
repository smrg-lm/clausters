//! **The window over a whole axis**: a strip that spans everything an axis
//! holds, and on it the rectangle of what a view shows of it.
//!
//! A keyboard's strip over its pitches and a time axis' over its frames are
//! this one, whatever each draws under the rectangle: it is held by its
//! middle to scroll and by an edge to zoom, and a press outside it brings its
//! middle there and holds it. Pure, in the axis' own unit from 0 to `total`;
//! whoever owns the axis rounds and clamps what a drag asks for.

use clausters_gui_draw::draw::Draw;
use clausters_gui_draw::metrics::Metrics;
use clausters_gui_draw::rect::Rect;
use clausters_gui_draw::theme::with_alpha;

/// The least the rectangle is drawn and taken at, so a view of a moment of a
/// long axis is still seen.
const LEAST_W: f32 = 2.0;

/// A strip over an axis `total` long, showing `[start, start + len)` of it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Overview {
    pub strip: Rect,
    pub total: f64,
    pub start: f64,
    pub len: f64,
}

/// What a press on the strip holds of the rectangle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// The rectangle whole: a drag scrolls.
    Window,
    /// Its left edge: a drag zooms, the right one still.
    Start,
    /// Its right edge: a drag zooms, the left one still.
    End,
}

/// A press held: the strip as it was, the part taken and where on the axis,
/// so every step is measured from the press and a drag past an end returns
/// with the hand.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grip {
    pub from: Overview,
    pub part: Part,
    anchor: f64,
}

impl Overview {
    /// The x pixel of `at` on the strip.
    pub fn x_of(&self, at: f64) -> f32 {
        self.strip.x + (at / self.total.max(f64::MIN_POSITIVE)) as f32 * self.strip.w
    }

    /// The place on the axis under pixel `x`, unclamped.
    pub fn at(&self, x: f64) -> f64 {
        (x - f64::from(self.strip.x)) / f64::from(self.strip.w.max(1.0)) * self.total
    }

    /// The rectangle over what is shown, never thinner than can be seen and
    /// never past the strip.
    pub fn window(&self) -> Rect {
        let (x0, x1) = (self.x_of(self.start), self.x_of(self.start + self.len));
        let w = (x1 - x0).max(LEAST_W).min(self.strip.w);
        let x = x0.min(self.strip.x + self.strip.w - w).max(self.strip.x);
        Rect::new(x, self.strip.y, w, self.strip.h)
    }

    /// The part of the rectangle at pixel `x`, or `None` outside it. An edge
    /// answers a slop to either side, and inside it no more than a quarter of
    /// the rectangle, so its middle can always be held.
    pub fn part_at(&self, x: f64, m: &Metrics) -> Option<Part> {
        let w = self.window();
        let (x, x0, x1) = (x as f32, w.x, w.x + w.w);
        let inner = m.hit_slop.min(w.w * 0.25);
        if x < x0 - m.hit_slop || x > x1 + m.hit_slop {
            None
        } else if x < x0 + inner {
            Some(Part::Start)
        } else if x > x1 - inner {
            Some(Part::End)
        } else {
            Some(Part::Window)
        }
    }

    /// **A press at pixel `x`**: what it holds, and off the rectangle, with
    /// the rectangle's middle brought there first.
    pub fn press(&self, x: f64, m: &Metrics) -> Grip {
        let anchor = self.at(x);
        match self.part_at(x, m) {
            Some(part) => Grip {
                from: *self,
                part,
                anchor,
            },
            None => {
                let most = (self.total - self.len).max(0.0);
                let start = (anchor - self.len * 0.5).clamp(0.0, most);
                Grip {
                    from: Overview { start, ..*self },
                    part: Part::Window,
                    anchor,
                }
            }
        }
    }

    /// **What the wheel at pixel `x` zooms about**: where the view starts and
    /// the fraction of it that stays, which the view's own zoom takes. It is
    /// the place under the pointer, the rectangle brought there first as a
    /// press brings it ([`press`](Self::press)).
    ///
    /// **An end of the strip nearer than a hand can point is the end**: the
    /// view is held against it, so no sliver of the axis is left out. Zooming
    /// in (`closer`) it is the pointer that is near it, and zooming out the
    /// rectangle's edge.
    pub fn aim(&self, x: f64, closer: bool, m: &Metrics) -> (f64, f64) {
        let from = self.press(x, m).from;
        let w = f64::from(self.strip.w.max(1.0));
        let near = f64::from(m.grip_w * 2.0).min(w * 0.125) / w * self.total;
        let end = from.start + from.len;
        let (before, after) = if closer {
            (self.at(x), self.total - self.at(x))
        } else {
            (from.start, self.total - end)
        };
        if before < near {
            (0.0, 0.0)
        } else if after < near && (closer || end < self.total) {
            (self.total - from.len, 1.0)
        } else {
            let along = (self.at(x) - from.start) / from.len.max(f64::MIN_POSITIVE);
            (from.start, along.clamp(0.0, 1.0))
        }
    }

    /// Draws the rectangle over whatever the strip shows, and the strip's
    /// frame.
    pub fn draw(&self, d: &mut Draw) {
        let (mesh, m, theme) = d.parts();
        let window = self.window();
        mesh.rect(window, with_alpha(theme.accent, 0.35));
        mesh.border(window, m.divider_w, theme.hilite);
        mesh.border(self.strip, m.divider_w, theme.frame);
    }
}

impl Grip {
    /// **What the view shows with the pointer at pixel `x`**, as a start and
    /// a length: the axis' ends stop it, and an edge stops `least` short of
    /// the other, or where the rectangle is as narrow as it is drawn: what a
    /// hand cannot see on the strip is the wheel's to zoom to.
    pub fn drag(&self, x: f64, least: f64) -> (f64, f64) {
        let Overview {
            total, start, len, ..
        } = self.from;
        let end = start + len;
        let by = self.from.at(x) - self.anchor;
        let drawn = total * f64::from(LEAST_W) / f64::from(self.from.strip.w.max(1.0));
        let least = least.max(drawn).min(len);
        match self.part {
            Part::Window => ((start + by).clamp(0.0, (total - len).max(0.0)), len),
            Part::Start => {
                let to = (start + by).clamp(0.0, end - least);
                (to, end - to)
            }
            Part::End => {
                let to = (end + by).clamp(start + least, total.max(end));
                (start, to - start)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A strip of 200 pixels over 1000 frames, showing 400..600: the
    /// rectangle stands at 80..120.
    fn over() -> Overview {
        Overview {
            strip: Rect::new(0.0, 0.0, 200.0, 20.0),
            total: 1000.0,
            start: 400.0,
            len: 200.0,
        }
    }

    #[test]
    fn the_middle_scrolls_and_the_ends_stop_it() {
        let m = Metrics::default();
        let grip = over().press(100.0, &m);
        assert_eq!(grip.part, Part::Window);
        assert_eq!(grip.drag(110.0, 1.0), (450.0, 200.0));
        assert_eq!(grip.drag(-900.0, 1.0), (0.0, 200.0));
        assert_eq!(grip.drag(900.0, 1.0), (800.0, 200.0));
        // back where it was pressed, it is back where it was
        assert_eq!(grip.drag(100.0, 1.0), (400.0, 200.0));
    }

    #[test]
    fn an_edge_zooms_with_the_other_still() {
        let m = Metrics::default();
        let left = over().press(80.0, &m);
        assert_eq!(left.part, Part::Start);
        assert_eq!(left.drag(60.0, 1.0), (300.0, 300.0));
        assert_eq!(left.drag(190.0, 10.0), (590.0, 10.0));
        let right = over().press(120.0, &m);
        assert_eq!(right.part, Part::End);
        assert_eq!(right.drag(140.0, 1.0), (400.0, 300.0));
        assert_eq!(right.drag(900.0, 1.0), (400.0, 600.0));
        assert_eq!(right.drag(0.0, 10.0), (400.0, 10.0));
    }

    /// **The wheel is about the place under the pointer**, and off the
    /// rectangle the view goes there as a press does.
    #[test]
    fn the_wheel_is_about_the_place_under_the_pointer() {
        let m = Metrics::default();
        for closer in [true, false] {
            assert_eq!(over().aim(90.0, closer, &m), (400.0, 0.25));
            assert_eq!(over().aim(60.0, closer, &m), (200.0, 0.5));
        }
    }

    /// **Near an end the view is held against it**, both ways: zooming in,
    /// where the pointer is near it, and zooming out, where the rectangle is.
    #[test]
    fn the_wheel_near_an_end_is_held_against_it() {
        let m = Metrics::default();
        let whole = Overview {
            start: 0.0,
            len: 1000.0,
            ..over()
        };
        assert_eq!(whole.aim(5.0, true, &m), (0.0, 0.0));
        assert_eq!(whole.aim(195.0, true, &m), (0.0, 1.0));
        assert_eq!(over().aim(5.0, true, &m), (0.0, 0.0));
        assert_eq!(over().aim(195.0, true, &m), (800.0, 1.0));
        let near = |start: f64| Overview {
            start,
            len: 100.0,
            ..over()
        };
        assert_eq!(near(850.0).aim(174.0, false, &m), (900.0, 1.0));
        assert_eq!(near(50.0).aim(26.0, false, &m), (0.0, 0.0));
        // a view that ends where the strip does is not short of it: where
        // nothing bounds the axis it opens past it, about the pointer
        assert_eq!(near(900.0).aim(185.0, false, &m), (900.0, 0.25));
    }

    #[test]
    fn a_press_outside_brings_the_window_there_and_holds_it() {
        let m = Metrics::default();
        let grip = over().press(20.0, &m);
        assert_eq!(grip.part, Part::Window);
        assert_eq!(grip.drag(20.0, 1.0), (0.0, 200.0));
        let grip = over().press(160.0, &m);
        assert_eq!(grip.drag(160.0, 1.0), (700.0, 200.0));
        assert_eq!(grip.drag(150.0, 1.0), (650.0, 200.0));
    }

    /// A view of a moment is still drawn and still held by its middle.
    #[test]
    fn a_narrow_window_is_seen_and_held() {
        let m = Metrics::default();
        let o = Overview {
            start: 999.9,
            len: 0.1,
            ..over()
        };
        let w = o.window();
        assert_eq!((w.w, w.x + w.w), (LEAST_W, 200.0));
        assert_eq!(
            o.part_at(f64::from(w.x + w.w * 0.5), &m),
            Some(Part::Window)
        );
    }
}
