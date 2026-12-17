//! **A frame of parts**: the rects of the widgets that changed drawn again
//! over the picture the window kept, and the live layers over that.
//!
//! What changed is what the host's doors marked ([`super::super::damage`])
//! and what reads the host's state that changed since the picture was drawn
//! ([`Seen`]): the widgets the focus left and reached, the focused one when
//! its caret blinked, and the members of a group whose view, cursor or
//! selection moved. Each is drawn again where it is placed, clipped and
//! padded for the focus ring and the antialiasing's fringe, by every widget
//! that reaches the rect ([`super::rects`]), so the picture that comes of it
//! is the whole frame's.
//!
//! **A whole frame instead**, with nothing changed on the card, where the
//! marks say all of the window, a placement moved since the picture was
//! drawn, a dialog is up, what else the picture was drawn from changed (a
//! grab, a list open, the bar), the rects cover most of the window, or one
//! meets a band or a menu drawn over the picture.

use std::collections::HashMap;

use clausters_gui_draw::paint::Mesh;
use clausters_gui_draw::rect::Rect;
use clausters_gui_draw::theme::Theme;

use super::underlay::{self, PxBox};
use super::{
    Batches, FrameInputs, Grab, Renderers, SlotAt, SpectrogramSlot, WaveformSlot, clear_color,
    lay_out, layout, live_over_kept, rects, scroll,
};
use crate::canvas::CanvasView;
use crate::gpu::Gpu;
use crate::host::timeline::{GroupKey, GroupTime, group_key};
use crate::host::widget::Widget;

/// **What a picture was drawn from of the host's state, beside the tree**:
/// what a frame of parts compares with the picture it keeps.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Seen {
    focused: Option<i32>,
    ring: Option<i32>,
    caret: bool,
    /// Each group's view, cursor and selection: what its members draw in
    /// their pictures (the playhead is the live layer's).
    groups: HashMap<GroupKey, Looked>,
    /// What no one widget reads: a change of it is a whole frame.
    rest: Rest,
}

/// What a group's members draw of it in their pictures.
#[derive(Clone, Debug, PartialEq)]
struct Looked(GroupTime);

impl Looked {
    fn of(time: &GroupTime) -> Self {
        Self(GroupTime {
            playhead_at: None,
            playhead: None,
            ..*time
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Rest {
    grab: Grab,
    popups: bool,
    selected: Option<bool>,
    header: Option<crate::host::header::Place>,
    float: Option<Rect>,
    status_progress: Option<(f32, String)>,
    status_reading: Option<String>,
    status_away: bool,
    entrance: bool,
    scale: f32,
}

impl Seen {
    pub(super) fn of(inputs: &FrameInputs) -> Self {
        Self {
            focused: inputs.focused,
            ring: inputs.ring,
            caret: inputs.caret,
            groups: inputs
                .world
                .timelines
                .states
                .iter()
                .map(|(key, time)| (*key, Looked::of(time)))
                .collect(),
            rest: Rest {
                grab: inputs.grab,
                popups: inputs.popups.is_some(),
                selected: inputs.selected,
                header: inputs.header,
                float: inputs.float,
                status_progress: inputs.status_progress.clone(),
                status_reading: inputs.status_reading.clone(),
                status_away: inputs.status_away,
                entrance: inputs.entrance.is_some(),
                scale: inputs.metrics.ui_scale,
            },
        }
    }

    /// **The widgets of `placed` that read what changed since `before`**:
    /// the focus's and the ring's, before and now, the focused one when its
    /// caret blinked, and the members of a group that moved.
    fn readers(&self, before: &Self, placed: &[layout::Placed]) -> Vec<i32> {
        let mut out = Vec::new();
        if self.focused != before.focused || self.ring != before.ring {
            out.extend(
                [self.focused, before.focused, self.ring, before.ring]
                    .into_iter()
                    .flatten(),
            );
        }
        if self.caret != before.caret {
            out.extend(self.focused);
        }
        let moved = |key: &GroupKey| self.groups.get(key) != before.groups.get(key);
        for p in placed {
            if let (Some(id), Some(editor)) = (p.widget.id, p.widget.kind.editor())
                && moved(&group_key(id, editor.link))
            {
                out.push(id);
            }
        }
        out
    }
}

/// **A frame of parts**, the live layers to draw over the picture it drew
/// into, or `None`, having changed nothing, where it has to be a whole one.
#[allow(clippy::too_many_arguments)] // the per-window resource set, both fronts
pub(super) fn parts(
    gpu: &mut Gpu,
    renderers: &mut Renderers,
    batches: &mut Batches,
    waveforms: &mut HashMap<SlotAt, WaveformSlot>,
    spectrograms: &mut HashMap<SlotAt, SpectrogramSlot>,
    canvases: &mut HashMap<i32, CanvasView>,
    tree: &Widget,
    inputs: &FrameInputs,
    theme: &Theme,
) -> Option<Mesh> {
    let kept = &batches.kept;
    if kept.inside.is_some() || kept.dialog.is_some() {
        return None;
    }
    if inputs.damage.is_some_and(|d| d.is_whole()) {
        return None;
    }
    let seen = Seen::of(inputs);
    let before = kept.seen.as_ref()?;
    if seen.rest != before.rest {
        return None;
    }
    let fb = (gpu.config.width.max(1), gpu.config.height.max(1));
    let started = web_time::Instant::now();
    let laid = lay_out(tree, inputs, fb);
    let layout = laid.layout;
    // a widget placed elsewhere since the picture was drawn moved what is
    // around it too: a whole frame's
    if laid.placements() != kept.layout {
        return None;
    }
    let mut ids: Vec<i32> = inputs
        .damage
        .map(|d| d.widgets().to_vec())
        .unwrap_or_default();
    ids.extend(seen.readers(before, &laid.placed));
    let pad = inputs.metrics.focus_ring + PAD;
    let rects = rects_of(&laid.placed, &ids, pad, fb);
    let area: u64 = rects
        .iter()
        .map(|b| u64::from(b[2]) * u64::from(b[3]))
        .sum();
    if area * 2 > u64::from(fb.0) * u64::from(fb.1) || rects.len() > rects::MAX_RECTS {
        return None;
    }
    // the bands and the menus are in the picture, over what changed
    if rects.iter().any(|b| scroll::meets_over(b, &kept.over)) {
        return None;
    }
    let limit = gpu.device.limits().max_texture_dimension_2d;
    let prepared = if rects.is_empty() {
        None
    } else {
        Some(rects::prepare(
            &laid,
            tree,
            inputs,
            theme,
            waveforms,
            spectrograms,
            &rects,
            limit,
        )?)
    };
    let live = live_over_kept(
        batches,
        &batches.kept.places,
        waveforms,
        spectrograms,
        tree,
        inputs,
        theme,
    )?;
    // the frame after this one draws the live layers in boxes over the
    // picture, never the batches, which are behind it
    underlay::plan(&live, &batches.kept.over, fb)?;
    batches.cost.layout = layout;
    batches.cost.build = started.elapsed().saturating_sub(layout);
    let uploading = web_time::Instant::now();
    if let Some(prepared) = &prepared {
        let clear = batches.kept.clear.unwrap_or_else(|| clear_color(theme));
        let encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("gui parts"),
            });
        let uploaded = rects::draw(
            gpu,
            renderers,
            &mut batches.underlay,
            &batches.base,
            spectrograms,
            canvases,
            inputs,
            prepared,
            clear,
            rects::Into::Held,
            encoder,
        );
        batches.cost.uploaded = uploaded as u64;
        // a target that showed the picture before is out of date in the rects
        batches.underlay.drew_picture();
    }
    batches.cost.upload = uploading.elapsed();
    batches.kept.behind = true;
    batches.kept.seen = Some(seen);
    Some(live)
}

/// Device pixels a widget's rect is drawn again past, for its antialiased
/// fringe, beside its focus ring.
const PAD: f32 = 2.0;

/// **Where the widgets `ids` are drawn**, each where it is placed, cut by
/// its clip and padded by `pad`, joined and in whole pixels.
fn rects_of(placed: &[layout::Placed], ids: &[i32], pad: f32, fb: (u32, u32)) -> Vec<PxBox> {
    let rects = placed
        .iter()
        .filter(|p| p.widget.id.is_some_and(|id| ids.contains(&id)))
        .filter_map(|p| {
            let r = p.clip.map_or(p.rect, |c| c.intersect(p.rect));
            (r.w > 0.0 && r.h > 0.0).then_some([
                r.x - pad,
                r.y - pad,
                r.x + r.w + pad,
                r.y + r.h + pad,
            ])
        })
        .collect();
    scroll::pixel_boxes(rects, fb)
}
