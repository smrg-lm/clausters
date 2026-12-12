//! **A track's name, typed over its header.**
//!
//! A double click on a header opens a field where its name is drawn, the
//! name selected whole so what is typed replaces it. Enter, or a press
//! anywhere else, gives the name and asks the owner for it
//! (`"rename_track" <track> <name>`); Escape gives it up. A name left empty
//! asks for the track's default (`Track N`, `Group N`, `Folder N`), which is
//! the owner's to mint. The field is the `text` element's, placed over the
//! name, as a file chooser places it over an entry it renames.

use super::*;
use crate::host::elements::text::Text;

/// **A name being typed**, and the track it is for.
#[derive(Debug, Clone)]
pub(super) struct Naming {
    /// The track, by its name on the wire.
    pub track: String,
    pub field: Text,
    /// What the field held before anything was typed.
    initial: String,
}

impl Multitrack {
    /// **Opens track `i`'s name**, selected whole.
    pub(super) fn start_naming(&mut self, i: usize) {
        let Some(row) = self.tracks.get(i) else {
            return;
        };
        let shown = row.shown().to_string();
        self.naming = Some(Naming {
            track: row.name.clone(),
            field: Text::line(
                &shown,
                shown.chars().count(),
                clausters_gui_draw::font::DEFAULT_SIZE,
            ),
            initial: shown,
        });
    }

    /// **Where the name is typed**: over the name on its header.
    pub(super) fn naming_rect(&self, rect: Rect, indent: f32, m: &Metrics) -> Option<Rect> {
        let naming = self.naming.as_ref()?;
        let i = self.tracks.iter().position(|t| t.name == naming.track)?;
        let row = self.track_rects(rect, m)[i];
        let band = crate::host::timeline::gutter_band(row, indent);
        let label = track::header_parts(band, &self.header(&self.tracks[i], indent), m).label;
        (label.w > 0.0 && label.h > 0.0).then_some(label)
    }

    /// `input`, placed on the field, when `at` is on it or `held` there.
    pub(super) fn on_naming<'a>(
        &self,
        at: (f64, f64),
        held: bool,
        input: &Input<'a>,
    ) -> Option<Input<'a>> {
        let rect = self.naming_rect(input.rect, input.indent, input.metrics)?;
        (held || rect.contains(at.0, at.1)).then_some(Input {
            rect,
            indent: 0.0,
            ..*input
        })
    }

    /// **The name given**: asked of the owner, unless it is what the track
    /// was called, and drawn at once (the owner's answer settles it).
    pub(super) fn finish_naming(&mut self) -> Events {
        let Some(naming) = self.naming.take() else {
            return Events::none();
        };
        let typed = naming.field.value.trim().to_string();
        if typed == naming.initial {
            return Events::none();
        }
        if let Some(row) = self.tracks.iter_mut().find(|t| t.name == naming.track)
            && !typed.is_empty()
        {
            row.label = typed.clone();
        }
        Events::message(vec![
            OscType::String("rename_track".into()),
            OscType::String(naming.track),
            OscType::String(typed),
        ])
    }

    /// The name given up, the track called what it was.
    pub(super) fn cancel_naming(&mut self) -> Events {
        self.naming = None;
        Events::none()
    }

    /// **Draws the field** over the name, on the ground of a field.
    pub(super) fn paint_naming(&self, d: &mut Draw, ctx: &Ctx) {
        let (Some(naming), Some(at)) = (
            &self.naming,
            self.naming_rect(ctx.rect, ctx.indent, ctx.metrics),
        ) else {
            return;
        };
        let ground = d.theme.background;
        d.mesh.rect(at, ground);
        naming.field.draw(
            d,
            &Ctx {
                rect: at,
                indent: 0.0,
                ..*ctx
            },
        );
    }
}
