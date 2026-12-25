//! **The grid's lines down a view**: a line where each bar of its axis starts
//! and a fainter one at each step a hand's edits land on.
//!
//! What a time ruler counts across its strip, a view with a grid rules down
//! its body, and both come of the axis' own bars and tempo map, so a line
//! stands under the bar the ruler numbers and a snapped edge lands on it
//! ([`BeatGrid`]). An axis whose `grid_lines` is off draws none.

use clausters_core::timing::counting::BeatGrid;
use clausters_gui_draw::draw::Draw;
use clausters_gui_draw::rect::Rect;

use crate::host::values::Ruler;
use crate::host::widget::EditorProps;
use crate::viewport::View;

/// **Draws the lines of `editor`'s grid over `body`**, on the axis `nav` shows
/// at `rate` units a second: as many as the part of it that is drawn holds,
/// none nearer another than a ruler's ticks.
pub(crate) fn draw(d: &mut Draw, body: Rect, nav: &View, rate: f64, editor: &EditorProps) {
    let counted = !editor.bars.is_empty() || editor.ruler == Ruler::Beats || editor.grid > 0.0;
    if !(editor.grid_lines && counted) || rate <= 0.0 || nav.len <= 0.0 {
        return;
    }
    let (mesh, m, theme) = d.parts();
    let seen = mesh.clip().map_or(body, |clip| clip.intersect(body));
    if seen.w <= 0.0 || seen.h <= 0.0 {
        return;
    }
    let map = editor.tempo_map.as_deref();
    let units = |beat: f64| match map {
        Some(map) => map.secs_at(beat) * rate,
        None => (beat - editor.beat_at) / editor.tempo.max(1e-9) * rate,
    };
    let beat = |units: f64| match map {
        Some(map) => map.beats_at(units / rate),
        None => editor.beat_at + units / rate * editor.tempo,
    };
    let scale = f64::from(body.w) / nav.len;
    let x_of = |b: f64| f64::from(body.x) + (units(b) - nav.start) * scale;
    // a line is as wide as a divider: one that starts just before is seen
    let unit_at = |x: f32| nav.start + f64::from(x - body.x) / scale;
    let over = (
        beat(unit_at(seen.x - m.divider_w)),
        beat(unit_at(seen.x + seen.w)),
    );
    let grid = BeatGrid {
        step: editor.grid,
        quant: editor.quant,
        runs: &editor.bars,
    };
    let width = |a: f64, b: f64| (units(b) - units(a)) * scale;
    for (at, bar) in grid.lines(over, width, f64::from(m.tick_gap)) {
        let x = x_of(at) as f32;
        if x >= body.x && x <= body.x + body.w {
            let ink = if bar { theme.frame } else { theme.grid_line };
            mesh.rect(Rect::new(x, seen.y, m.divider_w, seen.h), ink);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::values::RulerY;
    use clausters_gui_draw::metrics::Metrics;
    use clausters_gui_draw::paint::Mesh;
    use clausters_gui_draw::theme::Theme;

    /// How many lines of `editor` a body a thousand pixels wide draws of
    /// `len` units, with no more of it than `clip`.
    fn lines(editor: &EditorProps, len: f64, clip: Option<Rect>) -> usize {
        let (theme, metrics, mut mesh) = (Theme::default(), Metrics::default(), Mesh::new());
        mesh.set_clip(clip);
        let nav = View { start: 0.0, len };
        let body = Rect::new(0.0, 0.0, 1000.0, 100.0);
        draw(
            &mut Draw::new(&mut mesh, &metrics, &theme),
            body,
            &nav,
            100.0,
            editor,
        );
        mesh.vertex_count() as usize / 6
    }

    /// **The lines are as many as fit**, never as many as the axis holds, a
    /// strip of the body draws those in it, and the switch draws none.
    #[test]
    fn the_lines_are_bounded_by_what_is_seen() {
        let said = serde_json::json!({"bars": [0, 4, 1], "tempo": 1, "quant": 4, "grid": 0.25});
        let mut editor = EditorProps::parse(said.as_object().unwrap(), RulerY::Off);
        let four_bars = lines(&editor, 1600.0, None);
        assert!(
            (64..=65).contains(&four_bars),
            "a sixteenth each: {four_bars}"
        );
        let most = 1000 / Metrics::default().tick_gap as usize + 1;
        for zoom in [1e4, 1e6, 1e9] {
            let drawn = lines(&editor, zoom, None);
            assert!((1..=most).contains(&drawn), "{drawn} at {zoom}");
        }
        let strip = Rect::new(500.0, 0.0, 100.0, 100.0);
        let in_strip = lines(&editor, 1600.0, Some(strip));
        assert!((6..=8).contains(&in_strip), "{in_strip}");
        editor.grid_lines = false;
        assert_eq!(lines(&editor, 1600.0, None), 0);
    }
}
