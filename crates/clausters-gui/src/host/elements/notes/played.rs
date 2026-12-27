//! **Notes still being played, drawn as they come**: a run of them, written
//! piece by piece from the one that changed on, and the runs a roll draws over
//! its own notes while a recording goes on.
//!
//! A piece says what its notes **are** (the `grown` prop, an array of pieces:
//! `docs/gui-protocol.md`), so one said twice changes nothing. What draws them
//! is what draws the notes of a roll, and a frame that shows a piece draws the
//! columns it reached and leaves the rest of the picture as it is.

use super::*;

/// **The pieces of `value`** (a `grown` prop): an array of objects, or the
/// JSON text of one.
pub(crate) fn pieces(value: &Value) -> Option<std::borrow::Cow<'_, [Value]>> {
    match value {
        Value::Array(pieces) => Some(pieces.as_slice().into()),
        Value::String(text) => Some(serde_json::from_str::<Vec<Value>>(text).ok()?.into()),
        _ => None,
    }
}

/// The numbers a piece has under `key`.
pub(crate) fn numbers(piece: &Value, key: &str) -> Vec<f64> {
    let list = piece.get(key).and_then(Value::as_array);
    list.map(|v| v.iter().map(|n| n.as_f64().unwrap_or(0.0)).collect())
        .unwrap_or_default()
}

/// **A run of notes being played**: flat quintuples of start, length, pitch,
/// velocity and channel, in the axis' units from where the run starts.
#[derive(Debug, Clone, Default)]
pub(crate) struct Run {
    flat: Vec<f64>,
}

impl Run {
    pub(crate) fn flat(&self) -> &[f64] {
        &self.flat
    }

    pub(crate) fn len(&self) -> usize {
        self.flat.len() / 5
    }

    /// **The notes from the `first` on are `notes`**, the ones before it as
    /// they are. Answers which one that is and the span that changed, or none
    /// where nothing did: a note held for longer changes from where it ended,
    /// however long ago it was struck.
    pub(crate) fn write(&mut self, first: usize, notes: &[f64]) -> (usize, Option<(f64, f64)>) {
        let first = first.min(self.len());
        let was = self.flat.split_off(first * 5);
        self.flat.extend(notes.as_chunks::<5>().0.as_flattened());
        let now = &self.flat[first * 5..];
        let same = |a: &[f64; 5], b: &[f64; 5]| (a[0], a[2], a[4]) == (b[0], b[2], b[4]);
        let (was, now) = (was.as_chunks::<5>().0, now.as_chunks::<5>().0);
        let mut changed: Option<(f64, f64)> = None;
        let mut reach = |from: f64, to: f64| {
            let (a, b) = changed.unwrap_or((from, to));
            changed = Some((a.min(from), b.max(to)));
        };
        for note in now {
            let end = note[0] + note[1];
            match was.iter().find(|old| same(old, note)) {
                Some(old) if old == note => {}
                Some(old) => {
                    let old = old[0] + old[1];
                    reach(old.min(end), old.max(end));
                }
                None => reach(note[0], end),
            }
        }
        for old in was {
            if !now.iter().any(|note| same(old, note)) {
                reach(old[0], old[0] + old[1]);
            }
        }
        (first, changed)
    }
}

/// **What a roll draws of a recording under way**: the runs that stand
/// (`growing`), one for each pass, and the span added since the last picture.
#[derive(Debug, Clone, Default)]
pub(super) struct Growing {
    stand: Vec<String>,
    runs: Vec<Playing>,
    added: Option<(f64, f64)>,
}

#[derive(Debug, Clone)]
struct Playing {
    name: String,
    at: f64,
    run: Run,
    notes: Vec<Note>,
}

impl Notes {
    /// The notes of `flat`, each on its row.
    fn rowed(&self, flat: &[f64]) -> impl Iterator<Item = Note> {
        flat.as_chunks::<5>().0.iter().map(|q| {
            let mut note = Note::new(q[0].max(0.0), q[1].max(0.0), self.row_of(q[2]));
            note.velocity = q[3].round() as i32;
            note.channel = q[4].round() as i32;
            note
        })
    }

    /// **The notes from the `first` on are `flat`**: the end of a body whose
    /// notes are being played, the ones before it kept as they are.
    pub(crate) fn write_from(&mut self, first: usize, flat: &[f64]) {
        self.notes.truncate(first);
        let new: Vec<Note> = self.rowed(flat).collect();
        self.notes.extend(new);
        self.selected.retain(|i| *i < self.notes.len());
    }

    /// The runs that stand are `names`, separated by spaces.
    pub(super) fn set_growing(&mut self, names: &str) {
        self.growing.stand = names.split_whitespace().map(str::to_string).collect();
        let stand = &self.growing.stand;
        self.growing.runs.retain(|run| stand.contains(&run.name));
    }

    /// What `was` drew of a recording, kept by the roll built in its place.
    pub(super) fn carry_growing(&mut self, was: &Notes) {
        for old in &was.growing.runs {
            let stands = self.growing.stand.contains(&old.name);
            if stands && !self.growing.runs.iter().any(|run| run.name == old.name) {
                self.growing.runs.push(old.clone());
            }
        }
    }

    /// The pieces of `value` added.
    pub(super) fn grow(&mut self, value: &Value) -> bool {
        let Some(pieces) = pieces(value) else {
            return false;
        };
        for piece in pieces.iter() {
            let number = |key: &str| piece.get(key).and_then(Value::as_f64).unwrap_or(0.0);
            let name = piece.get("name").and_then(Value::as_str);
            let Some(name) = name.filter(|n| self.growing.stand.iter().any(|s| s == n)) else {
                continue;
            };
            let there = self.growing.runs.iter().position(|run| run.name == name);
            let there = there.unwrap_or_else(|| {
                self.growing.runs.push(Playing {
                    name: name.into(),
                    at: number("at"),
                    run: Run::default(),
                    notes: Vec::new(),
                });
                self.growing.runs.len() - 1
            });
            let flat = numbers(piece, "notes");
            let new: Vec<Note> = self.rowed(&flat).collect();
            let playing = &mut self.growing.runs[there];
            let (first, changed) = playing.run.write(number("first").max(0.0) as usize, &flat);
            playing.notes.truncate(first);
            playing.notes.extend(new);
            if let Some((from, to)) = changed {
                let (from, to) = (playing.at + from, playing.at + to);
                let (a, b) = self.growing.added.unwrap_or((from, to));
                self.growing.added = Some((a.min(from), b.max(to)));
            }
        }
        true
    }

    pub(super) fn growth_drawn(&mut self) {
        self.growing.added = None;
    }

    /// The columns of the grid what was added since the last picture is in.
    pub(super) fn grown_rects(&self, ctx: &Ctx) -> Vec<Rect> {
        let Some((from, to)) = self.growing.added else {
            return Vec::new();
        };
        let grid = self.regions(ctx.rect, ctx.indent, ctx.metrics).grid;
        let nav = self.view(ctx.time);
        let pad = f64::from(ctx.metrics.point_radius);
        let x0 = (pianoroll::to_x(from, &nav, grid) - pad).max(f64::from(grid.x));
        let x1 = (pianoroll::to_x(to, &nav, grid) + pad).min(f64::from(grid.x + grid.w));
        let seen = x1 > x0;
        seen.then(|| Rect::new(x0 as f32, grid.y, (x1 - x0) as f32, grid.h))
            .into_iter()
            .collect()
    }

    /// The runs, drawn as the roll's notes are.
    pub(super) fn draw_growing(&self, d: &mut Draw, grid: Rect, nav: &View, axis: Pitches) {
        for Playing { at, notes, .. } in &self.growing.runs {
            pianoroll::draw_notes(d, grid, grid, nav, *at, notes, axis, true, &[], &|_| true);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// **A key held changes a run from where it ended**, not from where it was
    /// struck, and a piece said twice changes nothing.
    #[test]
    fn a_note_held_longer_changes_from_where_it_ended() {
        let mut run = Run::default();
        let drone = |dur: f64| [0.0, dur, 40.0, 90.0, 0.0];
        assert_eq!(run.write(0, &drone(10.0)), (0, Some((0.0, 10.0))));
        assert_eq!(run.write(0, &drone(12.0)), (0, Some((10.0, 12.0))));
        assert_eq!(run.write(0, &drone(12.0)), (0, None));
        let other = [11.0, 2.0, 60.0, 90.0, 0.0];
        let both = [other, drone(13.0)].concat();
        assert_eq!(run.write(0, &both), (0, Some((11.0, 13.0))));
        // the first stands, and the drone is let go
        assert_eq!(run.write(1, &drone(14.0)), (1, Some((13.0, 14.0))));
        assert_eq!(run.flat(), [other, drone(14.0)].concat());
        // one that is not there any more changes where it was
        assert_eq!(run.write(1, &[]), (1, Some((0.0, 14.0))));
    }

    /// **What is played stands across a window composed again**, on the rows
    /// of its roll, until its pass is let go; and a piece of one that does not
    /// stand says nothing.
    #[test]
    fn what_is_played_is_kept_by_the_roll_composed_again() {
        let props = serde_json::json!({"growing": "1 2"});
        let made = || from_props(props.as_object().unwrap());
        let mut roll = made();
        let piece = |name: &str| {
            serde_json::json!([{"name": name, "at": 100, "first": 0,
                "notes": [0, 10, 60, 90, 1]}])
        };
        assert!(roll.set("grown", &piece("2")) && roll.set("grown", &piece("3")));
        assert_eq!(roll.growing.runs.len(), 1);
        assert_eq!(roll.growing.added, Some((100.0, 110.0)));
        assert!(roll.notes.is_empty(), "they are not the roll's to edit");
        let mut again = made();
        again.carry_view(&roll);
        let run = &again.growing.runs[0];
        assert_eq!((run.notes[0].pitch, run.notes[0].channel), (60.0, 1));
        again.set("growing", &Value::from("1"));
        assert!(again.growing.runs.is_empty());
    }
}
