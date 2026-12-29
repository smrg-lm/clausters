//! **What the menu over a curve offers of the curve itself**: over a
//! break-point its removal, and over a point or the line the shape of the
//! segment there. Whoever draws the curve puts these before the entries of its
//! own, so a segment is shaped in one way on a track's row, over a box, in a
//! roll's lane and on a curve standing alone.
//!
//! An entry names the curve it is of (`point_shape:<curve>:<point>:<shape>`),
//! empty on a curve standing alone, so a pick needs nothing remembered of where
//! the menu was opened.

use clausters_core::math::envshape::{CHOICES, shape_fits, shape_title};
use clausters_editing::verbs::title_case;

use super::*;
use crate::host::menu::Entry;

/// Removes a break-point, as Ctrl and a click on it does:
/// `point_remove:<curve>:<point>`.
const REMOVE: &str = "point_remove";
/// Shapes the segment that leaves a break-point:
/// `point_shape:<curve>:<point>:<shape>`, the shape by its `envshape` number.
const SHAPE: &str = "point_shape";

/// **What an entry of the menu asks of its curve.**
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PointEdit {
    /// The break-point removed.
    Remove(usize),
    /// The segment that leaves the point in a shape.
    Shape(usize, i32),
}

impl PointEdit {
    /// **The curve a command names and what it asks of it**, `None` for a word
    /// that is no entry's of these.
    pub(crate) fn named(command: &str) -> Option<(&str, PointEdit)> {
        let (word, rest) = command.split_once(':')?;
        match word {
            REMOVE => {
                let (curve, i) = rest.rsplit_once(':')?;
                Some((curve, PointEdit::Remove(i.parse().ok()?)))
            }
            SHAPE => {
                let (rest, shape) = rest.rsplit_once(':')?;
                let (curve, i) = rest.rsplit_once(':')?;
                let edit = PointEdit::Shape(i.parse().ok()?, shape.parse().ok()?);
                Some((curve, edit))
            }
            _ => None,
        }
    }
}

impl Curve {
    /// **The segment under `at`**, by the point it leaves: the one whose line
    /// is there, and over a point the one that leaves it, or for the last
    /// point the one that ends at it. On a trapezoid one of its two sides, or
    /// its top. `None` on a curve that is read-only, and off its line.
    pub(crate) fn segment_under(&self, at: (f64, f64), input: &Input) -> Option<usize> {
        if !self.editable {
            return None;
        }
        let ax = self.axes(input.rect, input.indent, input.metrics, input.time);
        let point = self.grab_point(&ax, at, input.metrics);
        if self.trapezoid {
            return match point {
                Some(1) => Some(0),
                Some(_) => Some(2),
                None => self.grab_segment(&ax, at, input.metrics),
            };
        }
        if let Some(i) = point {
            return Some(i.min(self.points.len().checked_sub(2)?));
        }
        (ax.body.contains(at.0, at.1) && ax.on_line(&self.points, at.0, at.1, input.metrics))
            .then(|| ax.hit_segment(&self.points, at.0))
            .flatten()
    }

    /// **The entries over `at` on the curve its view calls `name`**: the
    /// removal of the break-point there, disabled on a curve that has none to
    /// spare ([`points::LEAST_POINTS`]), and the shapes of the segment there,
    /// the one it has marked. A shape its two values admit no ratio or root
    /// for is disabled; a bent segment marks none, and a curve that only steps
    /// has no shape to choose. A trapezoid's shapes are its owner's to offer.
    pub(crate) fn entries_at(&self, name: &str, at: (f64, f64), input: &Input) -> Vec<Entry> {
        let mut out = Vec::new();
        if let Some(i) = self.point_under(at, input) {
            let entry = Entry::action("Remove the Point", &format!("{REMOVE}:{name}:{i}"));
            out.push(if self.points.len() > points::LEAST_POINTS {
                entry
            } else {
                entry.disabled()
            });
        }
        if self.trapezoid || self.steps > 0 {
            return out;
        }
        let Some(i) = self.segment_under(at, input) else {
            return out;
        };
        if !out.is_empty() {
            out.push(Entry::separator());
        }
        let (from, to) = (self.points[i], self.points[i + 1]);
        out.extend(CHOICES.iter().map(|&shape| {
            let entry = Entry {
                verb: Some(format!("{SHAPE}:{name}:{i}:{shape}")),
                ..Entry::option(&title_case(shape_title(shape)), from.shape == shape)
            };
            if shape_fits(shape, from.value, to.value) {
                entry
            } else {
                entry.disabled()
            }
        }));
        out
    }

    /// **What an entry asked for, done**: whether the curve is another one.
    pub(crate) fn point_edited(&mut self, edit: PointEdit) -> bool {
        let edited = match edit {
            PointEdit::Remove(i) => self.remove_point(i),
            PointEdit::Shape(i, shape) => {
                if i + 1 >= self.points.len() || self.points[i].shape == shape {
                    return false;
                }
                (self.points[i].shape, self.points[i].curve) = (shape, 0.0);
                self.stepped();
                true
            }
        };
        if edited {
            self.told();
        }
        edited
    }

    /// The menu of a curve standing alone, which selects the segment it is
    /// over, as a press on it does.
    pub(super) fn own_menu(
        &mut self,
        at: (f64, f64),
        input: &Input,
    ) -> Option<(Vec<Entry>, Events)> {
        let entries = self.entries_at("", at, input);
        if entries.is_empty() {
            return None;
        }
        let segment = self.segment_under(at, input);
        let said = self.select_segment(segment);
        Some((entries, said.map_or_else(Events::none, Events::message)))
    }

    /// A command of [`Self::own_menu`]'s, `None` for another word.
    pub(super) fn own_command(&mut self, name: &str) -> Option<Events> {
        let ("", edit) = PointEdit::named(name)? else {
            return None;
        };
        Some(if self.point_edited(edit) {
            self.points_event()
        } else {
            Events::none()
        })
    }
}
