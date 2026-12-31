//! **What a signal element hands its claimed GPU slot** -- the filling half of
//! the slot seam, whose declaring half is [`SignalElement::slot_kind`].
//!
//! A slot is claimed by the element and owned by the frame: the element cannot
//! touch a device, and the frame cannot know what a picture is built from. So
//! the element says *which* slot it wants ([`Bulk`](crate::host::widget::element::Bulk)'s
//! neighbour, `Needs::slot`) and then, whenever its picture moves, hands over
//! the content -- a pyramid at its own bucket, an analysis at its own window and
//! hop, or the columns its rolling transform just produced.
//!
//! Both fronts used to *derive* this from outside, twice each. The inline-data
//! path matched on the presentation to decide whether the element's own samples
//! became a pyramid or a set of analyses (`collect_timelines` natively,
//! `build_inline_timelines` in the page), and the waterfall pass reached into
//! `el.live.roll` to find the columns of the tick. Neither knows anything now:
//! one walk asks every widget [`SignalElement::fill`] and uploads what comes
//! back.
//!
//! **A load is not a fill.** What a loader resolved (a mapped file, a fetch, a
//! server buffer) is routed into the slot by the loader itself, on the declared
//! `SlotKind` -- that is the bulk seam, and it is why an element whose data is
//! still out there hands back `None` here rather than an empty picture.

use super::SignalElement;
use crate::host::widget::element::SlotFill;

impl SignalElement {
    /// **What this element's slots draw from**, or an empty list when it has
    /// nothing new for them: it claimed none, its picture has not moved since
    /// the last fill, or the data it draws from has not arrived yet.
    ///
    /// A stack may need **two** of them -- a peak pyramid for its traces and an
    /// analysis for its texture -- and they are two fills rather than one
    /// because they are two pictures with two shapes; they share a key, since
    /// the frame holds each kind in a map of its own.
    ///
    /// The rolling case comes first and is the only one that repeats: a
    /// retained waterfall produces columns for as long as its bus runs, where a
    /// stored view fills once and then only when something it is built from
    /// changed.
    pub fn fill(&mut self) -> Vec<SlotFill> {
        if let Some(roll) = self.live.roll.as_mut() {
            if !roll.is_dirty() {
                return Vec::new();
            }
            let (window_size, hop, sample_rate) = roll.geometry();
            let capacity = roll.capacity();
            return vec![SlotFill::Columns {
                columns: roll.take_pending(),
                window_size,
                hop,
                sample_rate,
                capacity,
            }];
        }
        if !self.slot_dirty || self.slot_kind().is_none() {
            return Vec::new();
        }
        let Some(data) = self.source.data() else {
            return Vec::new();
        };
        // samples too many to hold are drawn from their file, once it is there
        if data.path.is_none() && self.reads_spans() && data.long().is_some() {
            return Vec::new();
        }
        let mut fills = Vec::new();
        if self.draws_traces() {
            // A **resolved pyramid is the element's data too**: a loader routed
            // it into the slot when it landed, and the element kept the same
            // `Arc`, so the slot of a window opened later (or of a new device)
            // is refilled from here rather than from a resource nobody asks for
            // twice.
            if let Some(body) = &data.body {
                fills.push(SlotFill::Geometry(body.clone()));
            } else if !data.samples.is_empty() {
                // Otherwise the element's *own* samples, which is the only
                // other data it holds: a resource it named is the loader's, and
                // filling from nothing here would show an empty picture until
                // that load lands and replaces it.
                fills.push(SlotFill::Geometry(std::sync::Arc::new(
                    crate::waveform::WaveformData::from_interleaved(
                        &data.samples,
                        data.channels,
                        data.base_bucket,
                    ),
                )));
            }
        }
        // **The texture is analyzed from whatever samples are here** -- the
        // inline run, or the ones a mapped pyramid is a summary *of*. A source
        // that arrived as peaks alone (a cache, a streamed overview) has none,
        // and then the texture layer draws nothing rather than a picture of
        // something else.
        if self.is_texture_view()
            && let Some((samples, channels)) = self.analyzable()
        {
            let stfts = crate::host::frame::stft_channels(
                crate::host::frame::deinterleave(&samples, channels),
                (
                    self.spectral.fft_size,
                    self.spectral.hop,
                    self.spectral.wintype,
                ),
                self.editor.sample_rate,
            );
            // a run read back around the view is a span of the take, drawn
            // where it is
            let placed = self
                .source
                .data()
                .and_then(|d| d.body.as_ref())
                .and_then(|body| {
                    body.window()
                        .map(|(start, _)| (start, body.total_samples()))
                });
            fills.push(SlotFill::Texture(match placed {
                Some((origin, total)) => stfts
                    .into_iter()
                    .map(|stft| stft.placed_at(origin, total))
                    .collect(),
                None => stfts,
            }));
        }
        if !fills.is_empty() {
            self.slot_dirty = false;
        }
        fills
    }

    /// **The samples an analysis can be run over**, interleaved.
    pub(super) fn analyzable(&self) -> Option<(Vec<f32>, usize)> {
        self.own_analyzable()
    }

    /// The samples of this element's own source: the inline run, else the
    /// ones a mapped pyramid holds. `None` for a source that is a summary and
    /// nothing else, and for a list, whose columns are asked of the list over
    /// the span shown whatever pyramid it keeps for its trace.
    fn own_analyzable(&self) -> Option<(Vec<f32>, usize)> {
        let data = self.source.data()?;
        // a list's take is known by its key where its segments are not
        // mapped (a page's): its columns are asked, never analyzed here
        if data.segments.is_some() || data.buffer.is_some_and(crate::host::disk::is_list_key) {
            return None;
        }
        if !data.samples.is_empty() {
            return Some((data.samples.to_vec(), data.channels.max(1)));
        }
        let body = data.body.as_ref()?;
        // a summary with a run read back under it has that run and nothing
        // else: the rest would be analyzed as silence
        let (start, frames) = body.window().unwrap_or((0, body.total_samples()));
        let samples = body.block(start, frames)?;
        Some((samples, body.num_channels().max(1)))
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;
    use crate::host::guidef::GuiNode;
    use crate::host::live::{tick_tree, update_retention};
    use crate::host::seams::BusSource;
    use crate::host::widget::Widget;
    use crate::host::widget::element::{Live, SlotFill, SlotKind};

    fn element(json: &str) -> SignalElement {
        let w = Widget::from_node(1, &GuiNode::parse(json.as_bytes()).unwrap(), &[]).unwrap();
        w.signal().expect("a signal element").clone()
    }

    /// The form follows the slot the element claimed, and the whole point of
    /// the seam is that nothing outside had to work that out: a navigable trace
    /// over inline samples fills a geometry slot with the pyramid, a
    /// spectrogram over the same samples fills a texture slot with analyses.
    #[test]
    fn inline_samples_fill_the_slot_the_element_claimed() {
        let mut trace = element(
            r#"{"id":1,"type":"signal","view":"trace","navigable":1,"data":[0.0,1.0,-1.0,0.5,0.0,-0.5,0.25,0.0]}"#,
        );
        assert!(matches!(trace.slot_kind(), Some(SlotKind::Geometry { .. })));
        let [SlotFill::Geometry(data)] = &trace.fill()[..] else {
            panic!("a navigable trace fills its geometry slot")
        };
        assert_eq!(data.total_samples(), 8);

        let ramp: Vec<String> = (0..1024)
            .map(|k| format!("{:.4}", (k as f32 * 0.01).sin()))
            .collect();
        let mut spectral = element(&format!(
            r#"{{"id":1,"type":"signal","view":"spectrogram","navigable":1,
                 "window_size":256,"hop":128,"data":[{}]}}"#,
            ramp.join(",")
        ));
        assert!(matches!(
            spectral.slot_kind(),
            Some(SlotKind::Texture { .. })
        ));
        let [SlotFill::Texture(stfts)] = &spectral.fill()[..] else {
            panic!("a spectrogram fills its texture slot")
        };
        assert_eq!(stfts.len(), 1);
        assert_eq!(stfts[0].window_size(), 256);
        assert!(stfts[0].n_frames() > 1, "one column per hop of the samples");
    }

    /// **A run read back under a summary is analyzed alone, where it is**:
    /// the texture is a span of the take from the run's first frame, not a
    /// transform of the whole take with silence around the run.
    #[test]
    fn a_run_under_a_summary_is_analyzed_where_it_lies() {
        let mut spectral = element(
            r#"{"id":1,"type":"signal","view":"spectrogram","navigable":1,
                "window_size":256,"hop":128,"buffer":3}"#,
        );
        let mut data = crate::waveform::WaveformData::with_multi_pyramid(
            clausters_core::analysis::peaks::MultiPyramid::empty(48_000, 1, 256),
        );
        let run: Vec<f32> = (0..4_096).map(|k| (k as f32 * 0.1).sin()).collect();
        assert!(data.set_window(20_000, 1, &run));
        let data = std::sync::Arc::new(data);
        assert!(spectral.take(crate::host::widget::element::Loaded::Peaks(data)));
        spectral.slot_dirty = true;
        let fills = spectral.fill();
        let Some(SlotFill::Texture(stfts)) =
            fills.iter().find(|f| matches!(f, SlotFill::Texture(_)))
        else {
            panic!("the texture is filled from the run: {}", fills.len())
        };
        assert_eq!(stfts[0].origin(), 20_000);
        assert_eq!(stfts[0].total_samples(), 48_000);
        assert!(stfts[0].n_frames() * 128 <= 4_096 + 256, "the run alone");
    }

    #[test]
    fn enabling_a_texture_after_a_trace_was_filled_runs_the_same_analysis() {
        use crate::host::widget::element::Element;
        let samples = vec![0.25; 1024];
        let mut trace = element(
            &serde_json::json!({
                "id":1, "type":"signal", "view":"trace", "navigable":1,
                "data":samples, "window_size":256, "hop":128
            })
            .to_string(),
        );
        assert!(!trace.fill().is_empty());
        assert!(trace.fill().is_empty());
        assert!(trace.set("layers", &serde_json::json!(["spectrogram"])));
        assert!(matches!(&trace.fill()[..], [SlotFill::Texture(_)]));
        assert!(trace.fill().is_empty());
        assert!(trace.set(
            "layers",
            &serde_json::json!([
                {"draw":"spectrogram", "alpha":0.5}
            ])
        ));
        assert!(
            trace.fill().is_empty(),
            "alpha never recomputes the analysis"
        );
    }

    #[test]
    fn enabling_a_different_bulk_picture_reuses_the_reload_door() {
        use crate::host::widget::element::Element;
        let mut trace =
            element(r#"{"id":1,"type":"signal","view":"trace","navigable":1,"buffer":3}"#);
        trace.reload_asked = false;
        assert!(trace.set("layers", &serde_json::json!(["spectrogram"])));
        assert!(trace.reload_asked, "the loader must resolve the new form");
    }

    /// A fill is a *taking*: the second ask costs nothing, which is what keeps
    /// a tick that changed no picture at zero uploads.
    #[test]
    fn a_filled_slot_asks_for_nothing_again() {
        let mut trace =
            element(r#"{"id":1,"type":"signal","view":"trace","navigable":1,"data":[0.0,1.0]}"#);
        assert!(!trace.fill().is_empty());
        assert!(trace.fill().is_empty());
        // ...until something it is built from moves.
        trace.slot_dirty = true;
        assert!(!trace.fill().is_empty());
    }

    /// An element with no slot never fills one, however much data it holds --
    /// a clip's take draws into the window's mesh.
    #[test]
    fn an_element_without_a_slot_fills_nothing() {
        let mut take = element(
            r#"{"id":1,"type":"signal","view":"trace","navigable":0,"data":[0.0,1.0,-1.0,0.5]}"#,
        );
        assert_eq!(take.slot_kind(), None);
        assert!(take.fill().is_empty());
    }

    /// The rolling case, driven the way a front drives it: retain, tick, then
    /// ask the tree what to upload. The columns come out through the same door
    /// a stored picture does -- which is the point, since the front used to
    /// reach into the transform to find them.
    #[test]
    fn a_retained_waterfall_hands_over_the_columns_of_the_tick() {
        struct Ramp;
        impl BusSource for Ramp {
            fn control(&self, _index: usize) -> f32 {
                0.0
            }
            fn read_bus(&self, _bus: i32, out: &mut [f32]) -> bool {
                for (k, s) in out.iter_mut().enumerate() {
                    *s = (k as f32 * 0.01).sin();
                }
                true
            }
        }
        let rate = 48_000.0;
        let mut tree = Widget::from_node(
            1,
            &GuiNode::parse(
                br#"{"id":1,"type":"signal","view":"spectrogram","bus":0,"rate":"audio",
                     "retention":0.05,"navigable":1,"window_size":256,"hop":128}"#,
            )
            .unwrap(),
            &[],
        )
        .unwrap();
        let mut histories = HashMap::new();
        update_retention(
            &tree,
            rate,
            2048,
            |_bus, out| {
                Ramp.read_bus(0, out);
                Some(2047)
            },
            &mut histories,
        );
        tick_tree(
            &mut tree,
            &Live {
                bus: Some(&Ramp),
                sample_rate: rate,
                dt: 1.0 / 60.0,
                histories: &histories,
            },
        );
        let [
            (
                _,
                SlotFill::Columns {
                    columns,
                    window_size,
                    hop,
                    capacity,
                    ..
                },
            ),
        ] = &tree.kind.fills()[..]
        else {
            panic!("a ticked waterfall hands its columns over")
        };
        let (window_size, hop, capacity) = (*window_size, *hop, *capacity);
        assert_eq!((window_size, hop), (256, 128));
        assert_eq!(capacity, (0.05 * rate / 128.0).ceil() as usize);
        assert!(!columns.is_empty());
        // And the next tick uploads nothing until another column lands.
        assert!(tree.kind.fills().is_empty());
    }

    /// A named resource is the loader's: the element hands back nothing rather
    /// than an empty picture that would be replaced the moment the load lands.
    #[test]
    fn a_pending_load_fills_nothing() {
        let mut pending = element(
            r#"{"id":1,"type":"signal","view":"trace","navigable":1,"path":"take.f32","bulk":true}"#,
        );
        assert!(pending.slot_kind().is_some());
        assert!(pending.fill().is_empty());
    }
    /// **The folded channels are the element's prop**, read as a list or as
    /// the JSON string a `/gui_set` carries, and they reach every geometry
    /// question through its lanes: a strip a control tall, a floor for the
    /// open rows, and a scroll only the reader sets.
    #[test]
    fn folded_channels_are_a_prop_and_lay_the_rows_out() {
        use crate::host::widget::element::Element;
        let m = clausters_gui_draw::metrics::Metrics::default();
        let mut take =
            element(r#"{"id":1,"type":"signal","view":"trace","buffer":7,"folded":[1, 3]}"#);
        let lanes = take.lanes(&m);
        assert!(lanes.is_folded(1) && lanes.is_folded(3) && !lanes.is_folded(0));
        assert_eq!(lanes.strip, m.control_h);
        assert!(take.set("folded", &serde_json::json!("[0]")));
        assert_eq!(take.lanes(&m).folded, 1);
        assert!(take.set("folded", &serde_json::json!([])));
        assert_eq!(take.lanes(&m).folded, 0);
        assert!(take.set_lane_scroll(40.0, &clausters_gui_draw::metrics::Metrics::default()));
        assert_eq!(take.lanes(&m).scroll, 40.0);
        assert!(
            !take.set_lane_scroll(40.2, &clausters_gui_draw::metrics::Metrics::default()),
            "under half a pixel is no move"
        );
        let overlaid = element(
            r#"{"id":1,"type":"signal","view":"trace","buffer":7,"overlay":1,"folded":[1]}"#,
        );
        assert_eq!(
            overlaid.lanes(&m),
            crate::host::bands::Lanes::default(),
            "overlaid traces share one row and fold nothing"
        );
    }
}
