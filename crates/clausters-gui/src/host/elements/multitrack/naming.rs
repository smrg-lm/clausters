//! **A track's name, typed over its header.**
//!
//! A double click on a header opens its name typed in place
//! ([`InPlace`]), over the name, selected whole so what is typed replaces it.
//! Given, it asks the owner for it (`"rename_track" <track> <name>`); given
//! up, the track is called what it was. A name left empty asks for the
//! track's default (`Track N`, `Group N`, `Folder N`), which is the owner's
//! to mint. The keys, the verbs and the pointer on it are the host's
//! (`gestures::in_place`), as every name typed in place is.

use super::*;
use crate::host::elements::in_place::InPlace;

/// **A name being typed**, and the track it is for.
#[derive(Debug, Clone)]
pub(super) struct Naming {
    /// The track, by its name on the wire.
    pub track: String,
    pub field: InPlace,
}

impl Multitrack {
    /// **Opens track `i`'s name**, selected whole.
    pub(super) fn start_naming(&mut self, i: usize) {
        let Some(row) = self.tracks.get(i) else {
            return;
        };
        self.naming = Some(Naming {
            track: row.name.clone(),
            field: InPlace::whole(row.shown(), crate::host::widget::TextSize::default()),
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

    /// **The name given**: asked of the owner, unless it is what the track
    /// was called, and drawn at once (the owner's answer settles it).
    pub(super) fn finish_naming(&mut self) -> Events {
        let Some(naming) = self.naming.take() else {
            return Events::none();
        };
        let typed = naming.field.typed().to_string();
        if naming.field.untouched() || typed == naming.field.initial().trim() {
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

    /// **Draws the field** over the name.
    pub(super) fn paint_naming(&self, d: &mut Draw, ctx: &Ctx) {
        let (Some(naming), Some(at)) = (
            &self.naming,
            self.naming_rect(ctx.rect, ctx.indent, ctx.metrics),
        ) else {
            return;
        };
        naming.field.draw(d, at, Some(ctx.rect), ctx.scale);
    }
}
