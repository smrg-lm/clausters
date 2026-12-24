//! **The times that are an axis' own**: the elements that show where the marks
//! of a ruler's axis stand (`shows`: the play cursor, the selection's edges
//! and length, the tempo and the meter there) or list its markers, told
//! before each frame, so no owner writes a clock.

use crate::host::Host;
use crate::host::widget::element::Marks;
use crate::host::world::HeadClocks;

/// One element that shows a mark: its window, its id and its ruler's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ShownTime {
    pub(crate) def: i32,
    pub(crate) id: i32,
    pub(crate) ruler: i32,
}

impl Host {
    /// **Where the marks of ruler `id`'s axis stand**, in seconds, with the
    /// play cursor read off `clocks`; `None` for a widget on no axis.
    pub fn marks_of(&self, id: i32, clocks: &HeadClocks) -> Option<Marks> {
        let key = self.timeline_key(id)?;
        let state = self.timelines.state(key)?;
        let rate = self.timelines.rate(key)?;
        let cursor = state.cursor().unwrap_or(0.0);
        let (start, len) = state.selection().unwrap_or((cursor, 0.0));
        Some(Marks {
            head: state.head_at(clocks.at(Some(id))).unwrap_or(cursor) / rate,
            start: start / rate,
            end: (start + len) / rate,
        })
    }

    /// **Every element of window `def` that shows a mark told where it
    /// stands**, as a frame is about to be drawn with `clocks`. Answers
    /// whether the picture of any moved, which is marked for the frame; the
    /// play cursor's is on the live layer and moves no picture.
    pub(crate) fn stand_times(&mut self, def: i32, clocks: &HeadClocks) -> bool {
        let shown: Vec<ShownTime> = self
            .shown_times
            .iter()
            .filter(|t| t.def == def)
            .copied()
            .collect();
        let mut moved = false;
        let mut last: Option<(i32, Option<Marks>)> = None;
        for time in shown {
            if self.list_markers(&time) {
                self.damage_widget(def, time.id);
                moved = true;
            }
            let marks = match last {
                Some((ruler, marks)) if ruler == time.ruler => marks,
                _ => self.marks_of(time.ruler, clocks),
            };
            last = Some((time.ruler, marks));
            let Some(marks) = marks else {
                continue;
            };
            let news = self
                .window_defs
                .get_mut(&def)
                .and_then(|tree| tree.find_mut(time.id))
                .and_then(|widget| widget.kind.as_element_mut())
                .is_some_and(|el| el.stand(&marks));
            if news {
                self.damage_widget(def, time.id);
                moved = true;
            }
        }
        moved
    }

    /// An element that lists its ruler's markers told them, where they are
    /// others than the ones it holds; whether they were.
    fn list_markers(&mut self, time: &ShownTime) -> bool {
        let listed = self
            .widget_kind(time.def, time.id)
            .and_then(|kind| kind.as_element()?.lists());
        let Some(listed) = listed else {
            return false;
        };
        let markers = self
            .registry
            .root_of(time.ruler)
            .and_then(|root| self.widget_kind(root, time.ruler)?.editor())
            .map_or(&[][..], |editor| editor.marks());
        if listed == markers {
            return false;
        }
        let markers = markers.to_vec();
        self.window_defs
            .get_mut(&time.def)
            .and_then(|tree| tree.find_mut(time.id)?.kind.as_element_mut())
            .map(|el| el.list(&markers))
            .is_some()
    }
}
