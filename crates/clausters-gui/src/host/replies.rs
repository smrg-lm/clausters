//! **What the audio server answers about buffers**, read once for both fronts.
//!
//! A take reaches a picture over the wire in five replies -- its shape
//! (`/buffer_query.reply`), a run of its samples (`/buffer_getRange.reply`), a
//! span another peer wrote (`/buffer_touched`), the overview of a recording
//! (`/buffer_stream.reply`) and the overview of a take standing still
//! (`/buffer_summary.reply`) -- and what each one does to the widget trees is the
//! same in a window and in a page. It was written twice, once per front, and
//! the two copies had already drifted apart: a rate one of them could not read,
//! a summary one of them put into a slot the element had not claimed.
//!
//! What a front differs in is small, and it is the [`Front`] trait: where a
//! widget's GPU slot lives and how it lets go of its samples, how a window is
//! asked to draw again, and how a message leaves for the server. The one
//! front answers it for both shells ([`crate::host::front::leg`]), and a
//! test answers it with no window at all. Everything else is the provided
//! methods here, so a fix to one reply is a fix in both builds.
//!
//! What a placement says is `info`, which a release build keeps: which route a
//! take took -- downloaded, drawn from its summary, a span read back -- is what
//! a page's own tests read to know the picture came the right way.

use std::sync::Arc;

use clausters_core::wire::osc::{OscMessage, OscType};

use super::activity::Count;
use super::fetch::{
    BufferFetches, FetchStep, PeaksDone, PeaksFor, SpanUse, WaveWant, align_span, summary_level,
};
use super::frame::{self, Owed};
use super::instance::Leg;
use super::widget::element::{Bulk, Loaded, OwedSummary, SlotKey, SlotKind};
use super::{Host, diag};
use crate::spectrogram::tiles::{Batch, Grid};
use crate::waveform::WaveformData;

/// **Whether the source `bufnum` answers `owed`**: tiles are asked of a
/// list, which analyzes its files over the span, and a run to analyze only
/// of a server buffer, which has no columns to give. A file in a page is a
/// list by its key even where its segments are not mapped, so its texture is
/// never analyzed from the samples its trace read back.
pub(crate) fn answers(bufnum: i32, owed: &Owed) -> bool {
    let list = crate::host::disk::is_list_key(bufnum);
    match owed {
        Owed::Tiles(_) => list,
        Owed::Run { .. } => !list,
        Owed::Samples { .. } | Owed::Summary { .. } => true,
    }
}

/// **What a front supplies** so the replies can be read once: the host, the
/// fetch machine, its windows' GPU slots, its redraw and its way out.
pub(crate) trait Front {
    /// The host whose trees the replies land in.
    fn host(&self) -> &Host;
    /// [`Front::host`], mutably.
    fn host_mut(&mut self) -> &mut Host;
    /// The fetch machine the downloads walk through.
    fn fetches(&mut self) -> &mut BufferFetches;
    /// Sends one message to the server that holds the samples.
    fn to_server(&self, msg: OscMessage);
    /// Asks window `def_id` for another frame.
    fn redraw_window(&self, def_id: i32);
    /// Asks window `def_id` for a frame of what moves over the picture it
    /// keeps.
    fn redraw_window_live(&self, def_id: i32);
    /// Whether window `def_id` is open in this front -- a reply for one that
    /// closed while it was in flight is dropped.
    fn window_open(&self, def_id: i32) -> bool;
    /// Puts `data` into the GPU slot widget `widget_id` of window `def_id`
    /// claimed, answering the extent it loaded ([`frame::place_in_slot`]).
    fn place_slot(&mut self, def_id: i32, at: (i32, SlotKey), data: Loaded) -> Option<usize>;
    /// Lets go of the samples geometry slot `key` of widget `widget_id`
    /// holds, so the element is their sole owner and rewrites them in place rather
    /// than copying the whole take first.
    fn release_slot(&mut self, def_id: i32, widget_id: i32, key: SlotKey);
    /// The spans the last frame of window `def_id` could not draw, by widget
    /// and by which of its pictures, taken so each is asked for once.
    fn take_owed(&self, def_id: i32) -> Vec<(i32, SlotKey, Owed)>;
    /// **Marks the tiles widget `widget_id` of window `def_id` holds as of a
    /// list since redefined**, `frames` long now, answering whether it holds
    /// a list's: a view that does keeps drawing them and owes the new list's,
    /// over the take as long as it is now.
    fn stale_tiles(&self, def_id: i32, at: (i32, SlotKey), frames: usize) -> bool;
    /// **Notes how far the tiles widget `widget_id` of window `def_id`
    /// asked for have got**, answering whether its picture draws the bar
    /// ([`frame::SpectrogramSlot::progress`]).
    fn column_progress(&self, def_id: i32, at: (i32, SlotKey), got: (f32, bool)) -> bool;
    /// How many frames the picture widget `widget_id` of window `def_id`
    /// draws, or `None` while it draws none.
    fn picture_frames(&self, def_id: i32, widget_id: i32) -> Option<usize>;
    /// **Reads one reply from the server**: the ids and the multitrack's
    /// waiting steps hear it first, a join whose samples are there is asked
    /// for again, and a reply about a buffer lands in the trees. Answers
    /// whether it was one of the buffer replies, so a front reads the rest.
    fn on_server_reply(&mut self, from: Leg, msg: &OscMessage) -> bool {
        // A bound widget's value, read back: the answer is the binding's own
        // message, so it is the bindings that read it.
        if let Some(roots) = self.host_mut().read_back(msg) {
            for def_id in roots {
                self.redraw_window(def_id);
            }
            return true;
        }
        // A `nodetree`'s group, read back ([`node_trees`](super::node_trees)).
        if let Some(showing) = self.host_mut().read_tree(msg) {
            for def_id in showing {
                if self.window_open(def_id) {
                    self.redraw_window(def_id);
                }
            }
            return true;
        }
        // **how the server is**, which a status bar says
        let attached = super::status::Player::Attached;
        if msg.addr == "/server_status.reply" {
            for (def_id, whole) in self.host_mut().heard_server(attached, &msg.args) {
                if !self.window_open(def_id) {
                    continue;
                }
                if whole {
                    self.redraw_window(def_id);
                } else {
                    self.redraw_window_live(def_id);
                }
            }
        }
        if self.host_mut().on_copied(msg) {
            return true;
        }
        self.host_mut().on_server_reply(from, msg);
        // **What a download brought**, counted on the windows waiting on it
        // (`/gui_activity`).
        if matches!(
            msg.addr.as_str(),
            "/buffer_getRange.reply" | "/buffer_summary.reply"
        ) && let Some(OscType::Int(bufnum)) = msg.args.first()
        {
            let bytes: usize = msg
                .args
                .iter()
                .map(|a| match a {
                    OscType::Blob(b) => b.len(),
                    OscType::Float(_) | OscType::Int(_) => 4,
                    _ => 0,
                })
                .sum();
            for def_id in self.fetches().waiters_of(*bufnum) {
                self.host_mut().count(def_id, Count::Fetch(bytes));
            }
        }
        match msg.addr.as_str() {
            "/buffer_query.reply" => {
                // (bufnum, frames, channels, sampleRate) per buffer.
                for group in msg.args.chunks(4) {
                    if let [OscType::Int(bufnum), frames, OscType::Int(channels), rate] = group
                        && let Some(frames) = match frames {
                            OscType::Int(n) => Some(i64::from(*n)),
                            // A length past what an `int32` counts rides as a
                            // long: a list of hours of stereo reaches it.
                            OscType::Long(n) => Some(*n),
                            _ => None,
                        }
                    {
                        // **-1 is absence, not emptiness**: the buffer is not
                        // there yet, and is asked for again rather than drawn
                        // as a take of no frames (`BufferFetches::on_absent`).
                        if frames < 0 {
                            self.fetches().on_absent(*bufnum);
                            continue;
                        }
                        let step = self.fetches().on_info(
                            *bufnum,
                            frames as usize,
                            (*channels).max(0) as usize,
                            number(rate),
                        );
                        self.apply_fetch_step(step);
                    }
                }
            }
            "/buffer_getRange.reply" => {
                let step = self.fetches().on_data(&msg.args);
                self.apply_fetch_step(step);
            }
            // **Somebody else wrote these samples.** A peer editing a shared
            // buffer stores into the cells and announces the span; the server
            // broadcasts it to everyone but the writer. A picture reading the
            // mapping is already the new one and only its summary is stale; one
            // holding its own copy -- a remote server, a page -- reads the span
            // back.
            "/buffer_touched" => {
                if let [
                    OscType::Int(bufnum),
                    OscType::Int(channel),
                    OscType::Int(start),
                    OscType::Int(frames),
                ] = msg.args.as_slice()
                    && self.resummarize(*bufnum, *channel, *start, *frames) == 0
                {
                    self.read_span_back(*bufnum, *start, *frames);
                }
            }
            // **A recording this host cannot read, reported by the server.**
            // The overview of the frames that appeared, for a view holding its
            // own copy of the samples -- the wire's answer to the frontier a
            // mapping reads for free.
            "/buffer_stream.reply" => {
                if let Some((bufnum, start, bucket, stats)) = super::stream_report(&msg.args) {
                    self.on_stream_report(bufnum, start, bucket, &stats);
                }
            }
            // **The overview of a take that is standing still**, asked for
            // rather than pushed: the take's summary at the level its views
            // draw, or the finer grid one view's zoom wants. The conversation
            // collects the replies and hands the grid over whole, so a view
            // never draws half of one over the picture it had.
            "/buffer_summary.reply" => {
                if let Some((bufnum, start, bucket, stats)) = super::stream_report(&msg.args) {
                    let (done, next) = self.fetches().on_peaks(bufnum, start, bucket, &stats);
                    for msg in next {
                        self.to_server(msg);
                    }
                    match done {
                        Some(
                            done @ PeaksDone {
                                purpose: PeaksFor::Summary,
                                ..
                            },
                        ) => self.place_level(done),
                        Some(PeaksDone {
                            purpose:
                                PeaksFor::Detail {
                                    def_id,
                                    widget_id,
                                    key,
                                },
                            bufnum,
                            start,
                            bucket,
                            stats,
                            ..
                        }) => self.place_detail(
                            bufnum,
                            (def_id, widget_id, key),
                            start as u64,
                            bucket,
                            &stats,
                        ),
                        None => {}
                    }
                }
            }
            // **The columns of the tiles one view of a list is owed**,
            // placed as each tile is whole.
            "/buffer_spectrum.reply" => {
                self.let_go_relisted();
                let (next, done) = self.fetches().columns.on_reply(&msg.args);
                if let Some(next) = next {
                    self.to_server(next);
                }
                if let Some(done) = done {
                    self.place_tiles(done);
                }
                self.show_column_progress();
            }
            // **An ask that waits for a summary being made**, told how far it
            // is: still under way, and shown getting on.
            "/buffer_spectrum.wait" => {
                if self.fetches().columns.on_wait(&msg.args) {
                    self.show_column_progress();
                }
            }
            _ => return false,
        }
        true
    }

    /// **How far each view's columns have got, on its picture**: a view
    /// with nothing of its analysis to draw, or whose picture is behind what
    /// it shows while a summary is made, shows a bar filling
    /// ([`frame::draw`]).
    fn show_column_progress(&mut self) {
        for (def_id, at, fraction, waits) in self.fetches().columns.progress() {
            if self.column_progress(def_id, at, (fraction, waits)) {
                self.redraw_window(def_id);
            }
        }
    }

    /// **A view's tiles**, put with the ones it has. None is an ask let go:
    /// the view is drawn again, which asks for what it shows now.
    fn place_tiles(&mut self, done: crate::host::columns::TilesDone) {
        if !self.window_open(done.def_id) {
            return;
        }
        if !done.batch.tiles.is_empty() {
            diag::info!(
                "buffer {}: {} spectrogram tile(s) every {} frames placed",
                done.key,
                done.batch.tiles.len(),
                done.batch.grid.hop_at(done.batch.tiles[0].0.level)
            );
            self.place_slot(
                done.def_id,
                (done.widget_id, done.picture),
                Loaded::Tiles(done.batch),
            );
        }
        self.redraw_window(done.def_id);
    }

    /// **A spectrogram of a list, before its tiles are asked**: a view that
    /// holds some of the list keeps them and owes the new list's, and one that
    /// holds none begins with none, which its first draw asks for. The axis
    /// knows the take's length from here on.
    fn begin_tiles(&mut self, want: WaveWant, frames: usize, channels: usize, sample_rate: f64) {
        let at = (want.widget_id, SlotKey::SELF);
        let Some(Some(SlotKind::Texture {
            window_size,
            hop,
            wintype,
            sample_rate: declared,
            ..
        })) = self
            .host()
            .window_def(want.def_id)
            .and_then(|t| t.find(want.widget_id))
            .map(|w| w.bulk_target().kind.needs().slot)
        else {
            return;
        };
        // the tiles of another file, and the envelope of it an overview draws
        let another = self.another_take(want.def_id, want.widget_id);
        if another {
            self.let_go_of_picture(want.def_id, want.widget_id);
        }
        // noted either way, so tiles that come take the place of the ones held
        let keeps = self.stale_tiles(want.def_id, at, frames);
        if another || !keeps {
            let rate = if declared > 0.0 {
                declared as f32
            } else {
                sample_rate as f32
            };
            let begun = Batch {
                grid: Grid::of_take((window_size, hop, wintype), rate, frames),
                channels,
                tiles: Vec::new(),
            };
            self.place_slot(want.def_id, at, Loaded::Tiles(begun));
        }
        self.redraw_window(want.def_id);
        self.finish_placement(want, frames, sample_rate);
    }

    /// Carries out one fetch-machine step: send the next request, or place
    /// what arrived into every view that was waiting on it.
    fn apply_fetch_step(&mut self, step: FetchStep) {
        match step {
            FetchStep::Request(msg) => self.to_server(msg),
            FetchStep::Requests(msgs) => {
                for msg in msgs {
                    self.to_server(msg);
                }
            }
            FetchStep::Done {
                bufnum,
                samples,
                channels,
                sample_rate,
                wants,
            } => self.place_samples(bufnum, samples, channels, sample_rate, wants),
            FetchStep::Empty {
                bufnum,
                frames,
                channels,
                sample_rate,
                ask_summary,
                wants,
            } => self.place_summary(bufnum, frames, channels, sample_rate, ask_summary, wants),
            FetchStep::Window {
                bufnum,
                want,
                key,
                start_frame,
                channels,
                samples,
            } => self.place_window(bufnum, want, key, start_frame, channels, &samples),
            FetchStep::Patch {
                bufnum,
                start_frame,
                channels,
                samples,
            } => self.place_patch(bufnum, start_frame, channels, &samples),
            FetchStep::None => {}
        }
    }

    /// **A whole take downloaded**, placed in every view that asked for it.
    ///
    /// The fetch was keyed by a widget id, and for a clip that is the
    /// *clip's* -- a body carries none -- so the reply resolves to the element
    /// that wanted the samples rather than to the container. What is read out
    /// is the **declaration**, never the widget: a slot says where the data
    /// goes, and its parameters say what has to be made of the samples before
    /// a pipeline can take them.
    fn place_samples(
        &mut self,
        bufnum: i32,
        samples: Arc<[f32]>,
        channels: usize,
        sample_rate: f64,
        wants: Vec<WaveWant>,
    ) {
        let channels = channels.max(1);
        diag::info!(
            "buffer {bufnum}: {} frames x {channels} channel(s) loaded into {} view(s)",
            samples.len() / channels,
            wants.len()
        );
        for want in wants {
            if !self.window_open(want.def_id) {
                continue;
            }
            let Some(slot) = self.wanted_slot(want, bufnum) else {
                continue;
            };
            match slot {
                Some(SlotKind::Geometry { base_bucket }) => {
                    let data = Arc::new(WaveformData::from_interleaved(
                        &samples,
                        channels,
                        base_bucket,
                    ));
                    // ...and the element keeps the same pyramid, so a copy over
                    // a fetched buffer reads the samples it is drawing.
                    self.keep(want, &Loaded::Peaks(data.clone()));
                    self.place_slot(
                        want.def_id,
                        (want.widget_id, SlotKey::SELF),
                        Loaded::Peaks(data),
                    );
                }
                Some(SlotKind::Texture {
                    window_size,
                    hop,
                    wintype,
                    sample_rate: declared,
                    ..
                }) => {
                    let rate = if declared > 0.0 {
                        declared
                    } else {
                        sample_rate
                    };
                    let stfts = frame::stft_channels(
                        frame::deinterleave(&samples, channels),
                        (window_size, hop, wintype),
                        rate,
                    );
                    self.place_slot(
                        want.def_id,
                        (want.widget_id, SlotKey::SELF),
                        Loaded::Stfts(stfts),
                    );
                }
                // Mesh-drawn (a clip's take, a plot): the samples go home to
                // the element, which makes of them whatever it draws from. A
                // clip addressed the fetch for its body, so the door looks one
                // level in for itself -- and the buffer number goes with it,
                // for the element that asked for several and has to put each
                // where it belongs. No navigation group and no ruler rate: a
                // lane owns those.
                _ => {
                    if let Some(w) = self
                        .host_mut()
                        .window_def_mut(want.def_id)
                        .and_then(|t| t.find_mut(want.widget_id))
                    {
                        let raw = || Loaded::Raw {
                            samples: samples.to_vec(),
                            channels,
                        };
                        w.take_bulk_of(bufnum, raw);
                    }
                    self.host_mut().sync_buffer_streams();
                    self.redraw_window(want.def_id);
                    continue;
                }
            }
            self.finish_placement(want, samples.len() / channels, sample_rate);
            self.redraw_window(want.def_id);
        }
    }

    /// A buffer answered with its **shape**: every waiting view gets an empty
    /// summary of that length, and the summary is filled rather than the
    /// samples downloaded.
    ///
    /// The picture is the whole of the box the take fills -- so the axis does
    /// not move while it fills -- and what fills it comes from one of two
    /// places, which is what `ask_summary` says: a take being **written** has
    /// its overview pushed as it appears (`/buffer_stream`), and a list
    /// standing still is asked for it (`/buffer_summary`, answered by the
    /// host's own answerer). Either way the samples stay
    /// where they are, and the run under the eye is read back when a zoom goes
    /// past what the summary can answer.
    fn place_summary(
        &mut self,
        bufnum: i32,
        frames: usize,
        channels: usize,
        sample_rate: f64,
        ask_summary: bool,
        wants: Vec<WaveWant>,
    ) {
        let channels = channels.max(1);
        diag::info!(
            "buffer {bufnum}: drawn from its summary ({frames} frames x {channels} channel(s)); \
             {} view(s), {}",
            wants.len(),
            if ask_summary { "asked for" } else { "streamed" }
        );
        if ask_summary {
            return self.owe_summary(bufnum, frames, channels, sample_rate, wants);
        }
        for want in wants {
            if self
                .host()
                .window_def(want.def_id)
                .and_then(|t| t.find(want.widget_id))
                .and_then(|w| w.bulk_target().signal())
                .is_some_and(|signal| signal.source_buffer() != Some(bufnum))
            {
                continue;
            }
            let Some(base_bucket) = self.summary_bucket_of(want.def_id, want.widget_id) else {
                continue;
            };
            let data = Arc::new(WaveformData::with_multi_pyramid(
                clausters_core::analysis::peaks::MultiPyramid::empty(frames, channels, base_bucket),
            ));
            let plural = self
                .host()
                .window_def(want.def_id)
                .and_then(|t| t.find(want.widget_id))
                .is_some_and(|w| w.bulk_target().kind.needs().takes.contains(&bufnum));
            if plural {
                if let Some(w) = self
                    .host_mut()
                    .window_def_mut(want.def_id)
                    .and_then(|t| t.find_mut(want.widget_id))
                {
                    w.take_bulk_of(bufnum, || Loaded::Peaks(data.clone()));
                }
                self.redraw_window(want.def_id);
                continue;
            }
            // Only a view that claimed a geometry slot draws the summary from
            // one; every other keeps it on the element.
            let geometry = matches!(
                self.host()
                    .window_def(want.def_id)
                    .and_then(|t| t.find(want.widget_id))
                    .and_then(|w| w.bulk_target().kind.needs().slot),
                Some(SlotKind::Geometry { .. })
            );
            if self.window_open(want.def_id) {
                if geometry {
                    self.place_slot(
                        want.def_id,
                        (want.widget_id, SlotKey::SELF),
                        Loaded::Peaks(data.clone()),
                    );
                }
                self.redraw_window(want.def_id);
            }
            self.keep(want, &Loaded::Peaks(data));
            self.finish_placement(want, frames, sample_rate);
        }
    }

    /// **A take standing still that its views are owed the summary of.** Each
    /// view keeps the picture it holds -- the take before an edit -- and notes
    /// the shape; the summary is asked once the view has been drawn and its
    /// width says the level (`ask_owed_spans`), and handed over whole when it
    /// has come ([`Self::place_level`]). A plural asker -- a multitrack's
    /// clips -- is owed it in the fetch machine, at the
    /// widest picture the asker draws.
    fn owe_summary(
        &mut self,
        bufnum: i32,
        frames: usize,
        channels: usize,
        sample_rate: f64,
        wants: Vec<WaveWant>,
    ) {
        let owed = OwedSummary {
            frames,
            channels,
            sample_rate,
            asked: None,
        };
        for want in wants {
            // A list's spectrogram is analyzed where it is looked at, never
            // from a summary of it.
            let texture = self
                .host()
                .window_def(want.def_id)
                .and_then(|t| t.find(want.widget_id))
                .is_some_and(|w| {
                    matches!(
                        w.bulk_target().kind.needs().slot,
                        Some(SlotKind::Texture { .. })
                    )
                });
            if texture && crate::host::disk::is_list_key(bufnum) {
                self.begin_tiles(want, frames, channels, sample_rate);
                // its overview draws the envelope, which is the summary's
                if !self.host().has_overview(want.def_id, want.widget_id) {
                    continue;
                }
            }
            let Some(w) = self
                .host_mut()
                .window_def_mut(want.def_id)
                .and_then(|t| t.find_mut(want.widget_id))
            else {
                continue;
            };
            if w.bulk_target().kind.needs().takes.contains(&bufnum) {
                self.fetches()
                    .owe(want.def_id, want.widget_id, bufnum, owed);
                self.redraw_window(want.def_id);
                continue;
            }
            let owes =
                w.bulk_target_mut().kind.as_samples_mut().is_some_and(|el| {
                    el.source_buffer() == Some(bufnum) && el.owe_summary(Some(owed))
                });
            if owes {
                self.redraw_window(want.def_id);
            }
        }
    }

    /// **A take's summary at one level, come whole**: every view of it waiting
    /// at that level takes it in place of the picture it held, and a
    /// multitrack's clips of it take it as their body.
    fn place_level(&mut self, done: PeaksDone) {
        let PeaksDone {
            bufnum,
            bucket,
            end: frames,
            channels,
            sample_rate,
            stats,
            ..
        } = done;
        let mut multi =
            clausters_core::analysis::peaks::MultiPyramid::empty(frames, channels, bucket);
        if !multi.write_buckets(0, bucket, &stats) {
            return diag::info!("buffer {bufnum}: a summary that does not fit its take, dropped");
        }
        let data = WaveformData::with_multi_pyramid(multi);
        diag::info!(
            "buffer {bufnum}: summary of {} bucket(s) of {bucket} placed",
            stats.len() / (channels * 3)
        );
        let mut views = Vec::new();
        let mut plural = Vec::new();
        for def_id in self.host().window_def_ids() {
            let Some(tree) = self.host().window_def(def_id) else {
                continue;
            };
            for w in tree.descendants() {
                let Some(widget_id) = w.id else {
                    continue;
                };
                if w.bulk_target().kind.needs().takes.contains(&bufnum) {
                    plural.push((def_id, widget_id));
                } else if w.bulk_target().kind.as_samples().is_some_and(|el| {
                    el.source_buffer() == Some(bufnum)
                        && el.owed_summary().is_some_and(|o| o.asked == Some(bucket))
                }) {
                    views.push((def_id, widget_id));
                }
            }
        }
        for (def_id, widget_id) in plural {
            if let Some(w) = self
                .host_mut()
                .window_def_mut(def_id)
                .and_then(|t| t.find_mut(widget_id))
            {
                let body = Arc::new(data.clone());
                w.take_bulk_of(bufnum, || Loaded::Peaks(body.clone()));
            }
            self.redraw_window(def_id);
        }
        for (def_id, widget_id) in views {
            let want = WaveWant {
                def_id,
                widget_id,
                shape_only: false,
            };
            if let Some(el) = self
                .host_mut()
                .window_def_mut(def_id)
                .and_then(|t| t.find_mut(widget_id))
                .and_then(|w| w.bulk_target_mut().kind.as_samples_mut())
            {
                el.owe_summary(None);
            }
            let body = Arc::new(data.clone());
            let geometry = matches!(
                self.host()
                    .window_def(def_id)
                    .and_then(|t| t.find(widget_id))
                    .and_then(|w| w.bulk_target().kind.needs().slot),
                Some(SlotKind::Geometry { .. })
            );
            self.release_slot(def_id, widget_id, SlotKey::SELF);
            if self.window_open(def_id) && geometry {
                self.place_slot(
                    def_id,
                    (widget_id, SlotKey::SELF),
                    Loaded::Peaks(body.clone()),
                );
            }
            self.keep(want, &Loaded::Peaks(body));
            self.finish_placement(want, frames, sample_rate);
            self.redraw_window(def_id);
        }
    }

    /// **The span a view had zoomed past its summary into**, landed: the
    /// samples go under that view's overview as a window, and it draws them.
    ///
    /// The slot lets the samples go first, as every other write here does --
    /// the element is then the sole owner and the window costs the run rather
    /// than a copy of the summary.
    fn place_window(
        &mut self,
        bufnum: i32,
        want: WaveWant,
        key: SlotKey,
        start_frame: usize,
        channels: usize,
        samples: &[f32],
    ) {
        diag::info!(
            "buffer {bufnum}: {} frame(s) at {start_frame} read back for widget {}",
            samples.len() / channels.max(1),
            want.widget_id
        );
        self.release_slot(want.def_id, want.widget_id, key);
        let took = self
            .host_mut()
            .window_def_mut(want.def_id)
            .and_then(|t| t.find_mut(want.widget_id))
            .is_some_and(|w| {
                w.bulk_target_mut()
                    .kind
                    .as_picture_mut(key)
                    .is_some_and(|s| s.set_window(start_frame as u64, channels, samples))
            });
        if took {
            self.redraw_window(want.def_id);
        }
    }

    /// **A span another peer wrote**, read back, put into every view of that
    /// buffer -- not only into whoever asked: the samples are the buffer's
    /// own, so any picture of it is entitled to them. Then whatever else was
    /// announced while this was in flight is asked for.
    fn place_patch(&mut self, bufnum: i32, start_frame: usize, channels: usize, samples: &[f32]) {
        diag::info!(
            "buffer {bufnum}: {} frame(s) at {start_frame} read back after an edit",
            samples.len() / channels.max(1),
        );
        let mut redraw = Vec::new();
        for def_id in self.host().window_def_ids() {
            // A pyramid a slot is holding cannot be written in place, so the
            // samples go first -- the same order a streamed report takes, and
            // for the same reason. **Only the slots drawing this buffer**: a
            // slot released and not refilled draws nothing, so releasing every
            // one of them blanks every other take in the window.
            for widget_id in self.widgets_drawing(def_id, bufnum) {
                self.release_slot(def_id, widget_id, SlotKey::SELF);
            }
            let Some(tree) = self.host_mut().window_def_mut(def_id) else {
                continue;
            };
            if super::buffer_views(tree, bufnum, &mut |el| {
                el.patch_span(start_frame as u64, channels, samples)
            }) > 0
            {
                redraw.push(def_id);
            }
        }
        for def_id in redraw {
            self.redraw_window(def_id);
        }
        if let Some(msg) = self.fetches().queued_span(bufnum) {
            self.to_server(msg);
        }
    }

    /// **Puts a finer grid under one view**, the summary counterpart of
    /// [`Front::place_window`]: the same `/buffer_summary` blob every other
    /// overview arrives in, folded beside the view's own summary rather than
    /// into it, because it is measured at a different bucket.
    fn place_detail(
        &mut self,
        bufnum: i32,
        (def_id, widget_id, key): (i32, i32, SlotKey),
        start: u64,
        bucket: usize,
        stats: &[f32],
    ) {
        diag::info!(
            "buffer {bufnum}: detail of {} bucket(s) of {bucket} at {start} for widget {widget_id}",
            stats.len() / 3
        );
        self.release_slot(def_id, widget_id, key);
        let took = self
            .host_mut()
            .window_def_mut(def_id)
            .and_then(|t| t.find_mut(widget_id))
            .is_some_and(|w| {
                w.bulk_target_mut()
                    .kind
                    .as_picture_mut(key)
                    .is_some_and(|s| s.set_detail(start, bucket, stats))
            });
        if took {
            self.redraw_window(def_id);
        }
    }

    /// Folds one `/buffer_stream.reply` into every view of that buffer and
    /// redraws the windows that took it.
    ///
    /// The slots let the samples go first, for the reason the mapped path
    /// gives: a pyramid a slot is holding cannot be written in place, so the
    /// element would copy the whole take before patching the buckets that
    /// arrived. Released, the element is the sole owner and the write costs
    /// the report.
    fn on_stream_report(&mut self, bufnum: i32, start: u64, bucket: usize, stats: &[f32]) {
        let mut redraw = Vec::new();
        for def_id in self.host().window_def_ids() {
            for widget_id in self.widgets_drawing(def_id, bufnum) {
                self.release_slot(def_id, widget_id, SlotKey::SELF);
            }
            let Some(tree) = self.host_mut().window_def_mut(def_id) else {
                continue;
            };
            // **How far it is written travels with the report**, as it does with
            // a frontier: the element decides what to do with it (drawing only
            // that far is the `fills` prop's answer, not this walk's).
            let took = super::buffer_views(tree, bufnum, &mut |el| {
                let wrote = el.write_buckets(start, bucket, stats);
                let channels = el.sample_shape().map_or(1, |(ch, _)| ch.max(1));
                let frames = (stats.len() / (channels * 3)) as u64 * bucket as u64;
                el.set_written(start + frames) || wrote
            });
            if took > 0 {
                redraw.push(def_id);
            }
        }
        for def_id in redraw {
            self.redraw_window(def_id);
        }
    }

    /// Re-summarizes the span another writer announced, in every view of that
    /// buffer, and redraws the windows that hold one. Answers how many did.
    ///
    /// **Only a view that reads the samples can follow this**, and that is
    /// the honest half: its samples are the ones that changed, so the summary
    /// is all that is stale. A view holding its own copy (a fetched buffer, a
    /// page) has to read the span back ([`Front::read_span_back`]).
    fn resummarize(&mut self, bufnum: i32, channel: i32, start: i32, frames: i32) -> usize {
        // A channel of -1 is every channel of the span: what a write that
        // arrived as samples announces, since it was resolved to frames before
        // it landed. A peer that mapped the buffer names the channel it stored
        // into, and that one is refreshed alone.
        let channel = usize::try_from(channel).ok();
        let (Ok(start), Ok(frames)) = (u64::try_from(start), usize::try_from(frames)) else {
            return 0;
        };
        let mut touched = Vec::new();
        for def_id in self.host().window_def_ids() {
            let Some(tree) = self.host_mut().window_def_mut(def_id) else {
                continue;
            };
            if super::buffer_views(tree, bufnum, &mut |el| {
                el.resummarize(channel, start, frames)
            }) > 0
            {
                touched.push(def_id);
            }
        }
        for def_id in &touched {
            self.redraw_window(*def_id);
        }
        touched.len()
    }

    /// **Reads an announced span back off the wire**, for a host whose views
    /// hold their own copy of the samples.
    ///
    /// The other half of [`Front::resummarize`], and the one a mapped host
    /// never reaches: with no segment to open -- a remote server, a page --
    /// the samples this host draws are a download, so an edit somebody else
    /// made is not in them and no summary over them can find it. What the
    /// announcement gives is where to look, and this asks for exactly that
    /// span, widened to the summary's buckets so what comes back can replace
    /// what the summary says over it.
    fn read_span_back(&mut self, bufnum: i32, start: i32, frames: i32) {
        let (Ok(start), Ok(frames)) = (usize::try_from(start), usize::try_from(frames)) else {
            return;
        };
        let host = self.host();
        let Some((channels, bucket)) = host.window_def_ids().into_iter().find_map(|def_id| {
            host.window_def(def_id)
                .and_then(|tree| super::span_to_read_back(tree, bufnum))
        }) else {
            // **The announcement is the second ask.** Nothing here has a
            // picture of this buffer with a shape to put a span into -- a take
            // whose first ask answered with no frames at all, and a take
            // remembered as asked is never asked again. The write the server
            // has just announced is what says the samples are there now.
            let asked = self.host_mut().forget_take(bufnum);
            if asked.is_empty() {
                return diag::info!(
                    "buffer {bufnum} was edited by another peer; nothing here draws it"
                );
            }
            diag::info!("buffer {bufnum} was written by another peer; the views of it ask again");
            for def_id in asked {
                self.redraw_window(def_id);
            }
            return;
        };
        let (start, frames) = align_span(start, frames, bucket);
        if let Some(msg) = self
            .fetches()
            .want_span(bufnum, start, frames, channels, SpanUse::Patch)
        {
            diag::debug!(
                "buffer {bufnum}: reading {frames} frame(s) at {start} back after an edit"
            );
            self.to_server(msg);
        }
    }

    /// **Asks for the spans the last frame could not draw** in windows
    /// `defs`. A view zoomed finer than its summary leaves the span it was
    /// asked for on its slot; this is where that note becomes a
    /// `/buffer_getRange` (or a finer `/buffer_summary`).
    ///
    /// Called after drawing, once per pass: the note is this frame's, and a
    /// span already in flight is not asked for again (the fetch machine keeps
    /// one download per buffer, which is what bounds this). The summary walks
    /// are ticked here too, for the same reason and against the same clock: a
    /// summary that never came back is asked for again rather than leaving a
    /// hole in the picture.
    /// **Whether window `def_id` waits on a read already asked for**: a
    /// view's summary asked at a level, or a download in flight. What is
    /// owed and not asked yet waits on a draw instead, since the draw notes
    /// the width it is asked at -- a box of the multitrack is owed its
    /// take's summary once the multitrack has been drawn -- so a capture
    /// draws its window unless this holds.
    fn awaits_reads(&mut self, def_id: i32) -> bool {
        let mut asked = false;
        if let Some(tree) = self.host_mut().window_def_mut(def_id) {
            crate::host::takes::samples_views(tree, &mut |el| {
                asked |= el.owed_summary().is_some_and(|o| o.asked.is_some());
                false
            });
        }
        asked || self.fetches().pending()
    }

    /// **Whether window `def_id` still waits on a read for its picture**: a
    /// view owed its take's summary, a plural asker owed one, or a download
    /// in flight. What a capture waits on before it is written, since a
    /// window nobody looks at is drawn only by a capture: the first draw is
    /// what asks, and the picture is whole once nothing more is owed.
    ///
    /// **Asked after a draw, it counts what the draw had room for.** A view
    /// a panel covers whole is drawn at no width, so its summary is not
    /// asked and nothing of it is in the picture: it stays owed for the draw
    /// that shows it, and no capture waits on it.
    fn awaits_picture(&mut self, def_id: i32) -> bool {
        let mut owed = false;
        if let Some(tree) = self.host_mut().window_def_mut(def_id) {
            crate::host::takes::samples_views(tree, &mut |el| {
                owed |= el
                    .owed_summary()
                    .is_some_and(|o| o.asked.is_some() || el.drawn_px() >= 1.0);
                false
            });
        }
        let askers = self.fetches().owed_widgets(def_id);
        owed || askers
            .into_iter()
            .any(|id| self.asker_width(def_id, id) >= 1.0)
            || self.fetches().pending()
    }

    /// How wide plural asker `widget_id` of window `def_id` was last drawn,
    /// `0` for one never drawn.
    fn asker_width(&self, def_id: i32, widget_id: i32) -> f32 {
        self.host()
            .window_def(def_id)
            .and_then(|t| t.find(widget_id))
            .and_then(|w| w.bulk_target().kind.as_element())
            .map_or(0.0, |e| e.drawn_width())
    }

    /// **Whether window `def_id` draws a picture of a take it no longer
    /// shows**: a view whose picture is of another length than the take its
    /// axis spans. The axis spans a list's new take as soon as the list is
    /// named, and the picture is the old take's until the new summary lands,
    /// so a whole frame drawn between the two draws the old picture over the
    /// new axis -- a paste blinked the picture squeezed for a frame or two.
    fn draws_stale_picture(&mut self, def_id: i32) -> bool {
        fn views(w: &crate::host::widget::Widget, out: &mut Vec<i32>) {
            if let Some(id) = w.id.filter(|_| w.kind.as_samples().is_some()) {
                out.push(id);
            }
            for child in &w.children {
                views(child, out);
            }
        }
        let mut found = Vec::new();
        if let Some(tree) = self.host().window_def(def_id) {
            views(tree, &mut found);
        }
        found.into_iter().any(|id| {
            let total = self.host().timelines().total_of(id);
            let another = self.another_take(def_id, id);
            self.picture_frames(def_id, id)
                .is_some_and(|held| total > 0 && (another || held != total))
        })
    }

    /// Whether the picture of view `id` is of another file than it shows.
    fn another_take(&self, def_id: i32, id: i32) -> bool {
        (self.host().window_def(def_id))
            .and_then(|tree| tree.find(id))
            .and_then(|w| w.bulk_target().kind.as_samples())
            .is_some_and(|el| el.another_take())
    }

    /// Lets go of the picture of view `id`, its element's and its slot's.
    fn let_go_of_picture(&mut self, def_id: i32, id: i32) {
        self.release_slot(def_id, id, SlotKey::SELF);
        let view = (self.host_mut().window_def_mut(def_id)).and_then(|tree| tree.find_mut(id));
        if let Some(el) = view.and_then(|w| w.bulk_target_mut().kind.as_samples_mut()) {
            el.let_go_of_picture();
        }
    }

    /// **A window drawn though its picture is late** draws none of another
    /// file's: the take before an edit stands for the one after it, and
    /// another file's, under this one's ruler, is read as this one.
    fn let_go_of_other_takes(&mut self, def_id: i32) {
        let ids: Vec<i32> = (self.host().window_def(def_id).into_iter())
            .flat_map(|tree| tree.descendants())
            .filter_map(|w| w.id)
            .collect();
        for id in ids {
            if self.another_take(def_id, id) {
                self.let_go_of_picture(def_id, id);
            }
        }
    }

    /// **What is on its way about a list that changed is let go of**, before
    /// an answer is read and before anything more is asked.
    fn let_go_relisted(&mut self) {
        for key in self.host_mut().take_relisted() {
            self.fetches().forget(key);
        }
    }

    fn ask_owed_spans(&mut self, defs: &[i32]) {
        self.let_go_relisted();
        for msg in self.fetches().tick() {
            self.to_server(msg);
        }
        // **The summaries owed**, at the level each view was just drawn at:
        // the first draw is what says how wide a view is, and a window
        // widened past its level asks again at the finer one.
        let mut summaries: Vec<(i32, usize, OwedSummary)> = Vec::new();
        // what is asked of the server changes nothing drawn
        for &def_id in defs {
            let Some(tree) = self.host_mut().tree_unmarked(def_id) else {
                continue;
            };
            crate::host::takes::samples_views(tree, &mut |el| {
                let (Some(owed), Some(bufnum)) = (el.owed_summary(), el.source_buffer()) else {
                    return false;
                };
                let base = el.summary_base();
                let Some(bucket) = summary_level(owed.frames, el.drawn_px(), base) else {
                    return false;
                };
                if owed.asked != Some(bucket) {
                    el.owe_summary(Some(OwedSummary {
                        asked: Some(bucket),
                        ..owed
                    }));
                    summaries.push((bufnum, bucket, owed));
                }
                false
            });
        }
        // ...and those of the plural askers, at the widest picture each draws.
        for &def_id in defs {
            let widths: Vec<(i32, f32)> = self
                .fetches()
                .owed_widgets(def_id)
                .into_iter()
                .map(|widget_id| (widget_id, self.asker_width(def_id, widget_id)))
                .collect();
            let width_of = |widget_id: i32| {
                widths
                    .iter()
                    .find(|(w, _)| *w == widget_id)
                    .map_or(0.0, |(_, px)| *px)
            };
            for (bufnum, width, owed) in self.fetches().take_owed_summaries(def_id, width_of) {
                let base = crate::host::elements::signal::DEFAULT_BASE_BUCKET;
                if let Some(bucket) = summary_level(owed.frames, width, base) {
                    summaries.push((bufnum, bucket, owed));
                }
            }
        }
        for (bufnum, bucket, owed) in summaries {
            if let Some(msg) = self.fetches().want_summary(
                bufnum,
                bucket,
                owed.channels,
                owed.frames,
                owed.sample_rate,
            ) {
                self.to_server(msg);
            }
        }
        let mut asked: Vec<(i32, i32, SlotKey, i32, usize, Owed)> = Vec::new();
        for &def_id in defs {
            for (widget_id, key, owed) in self.take_owed(def_id) {
                let Some(el) = self
                    .host()
                    .window_def(def_id)
                    .and_then(|t| t.find(widget_id))
                    .and_then(|w| w.bulk_target().kind.as_picture(key))
                else {
                    continue;
                };
                let Some(bufnum) = el.source_buffer() else {
                    continue;
                };
                if !answers(bufnum, &owed) {
                    continue;
                }
                // Tiles are asked of the list, which knows its own shape.
                let channels = match (owed, el.sample_shape()) {
                    (_, Some((channels, _))) => channels,
                    (Owed::Tiles(_), None) => 1,
                    _ => continue,
                };
                // A view waiting for its take's new summary is drawing the
                // take it had: a span asked for now would be read out of the
                // new samples into the old picture.
                if el.owed_summary().is_some() {
                    continue;
                }
                asked.push((def_id, widget_id, key, bufnum, channels, owed));
            }
        }
        for (def_id, widget_id, key, bufnum, channels, owed) in asked {
            // **A server keeps no summary to ask a finer grid of**: a server
            // buffer zoomed past its picture (a recording, drawn from the
            // overview it streamed) reads the samples of the span instead.
            let owed = match owed {
                Owed::Summary { a, b, .. } if !crate::host::disk::is_list_key(bufnum) => {
                    Owed::Samples { a, b }
                }
                owed => owed,
            };
            let msg = match owed {
                Owed::Summary { a, b, bucket, seen } => self.fetches().want_detail(
                    bufnum,
                    def_id,
                    widget_id,
                    key,
                    (a, b - a),
                    seen,
                    bucket,
                    channels,
                ),
                Owed::Samples { a, b } | Owed::Run { a, b } => self.fetches().want_span(
                    bufnum,
                    a,
                    b - a,
                    channels,
                    SpanUse::Window {
                        def_id,
                        widget_id,
                        key,
                    },
                ),
                Owed::Tiles(run) => {
                    self.fetches()
                        .columns
                        .want(bufnum, def_id, (widget_id, key), run)
                }
            };
            if let Some(msg) = msg {
                self.to_server(msg);
            }
        }
    }

    /// **What a view that asked for take `bufnum` wants of it**, once the take
    /// is here, whichever way it came: `None` when the view does not want it
    /// any more (its window or widget gone, or it draws another buffer now),
    /// `Some(None)` when the element takes the samples itself (one of the
    /// takes it asked for, a clip's), and otherwise the slot it declared --
    /// read off the declaration, never the widget's kind.
    fn wanted_slot(&self, want: WaveWant, bufnum: i32) -> Option<Option<SlotKind>> {
        let w = self.host().window_def(want.def_id)?.find(want.widget_id)?;
        let target = w.bulk_target();
        let n = target.kind.needs();
        if n.takes.contains(&bufnum) {
            return Some(None);
        }
        if target
            .signal()
            .is_some_and(|signal| signal.source_buffer() != Some(bufnum))
        {
            return None;
        }
        Some(n.slot)
    }

    /// The widgets of `def_id` drawing server buffer `bufnum` -- whose GPU
    /// slots a write to that buffer has to release before the element rewrites
    /// the pyramid they share.
    fn widgets_drawing(&self, def_id: i32, bufnum: i32) -> Vec<i32> {
        self.host()
            .window_def(def_id)
            .map(|tree| {
                tree.descendants()
                    .filter(|w| {
                        w.kind
                            .as_samples()
                            .and_then(|s| s.source_buffer())
                            .is_some_and(|b| b == bufnum)
                    })
                    .filter_map(|w| w.id)
                    .collect()
            })
            .unwrap_or_default()
    }

    /// **The bucket a view's summary is built at**, which is what a request for
    /// one has to be phrased in. The element declares it with the resource it
    /// wants; a view that declared none takes the default every signal element
    /// summarizes at.
    fn summary_bucket_of(&self, def_id: i32, widget_id: i32) -> Option<usize> {
        let needs = self
            .host()
            .window_def(def_id)
            .and_then(|t| t.find(widget_id))
            .map(|w| w.bulk_target().kind.needs())?;
        Some(match needs.bulk {
            Some(Bulk::Recording { base_bucket, .. }) => base_bucket,
            _ => match needs.slot {
                Some(SlotKind::Geometry { base_bucket }) => base_bucket,
                _ => crate::host::elements::signal::DEFAULT_BASE_BUCKET,
            },
        })
    }

    /// Gives the element that wanted the samples the pyramid its slot draws,
    /// so a copy over a fetched buffer reads the samples it is drawing.
    fn keep(&mut self, want: WaveWant, data: &Loaded) {
        if let Some(w) = self
            .host_mut()
            .window_def_mut(want.def_id)
            .and_then(|t| t.find_mut(want.widget_id))
        {
            frame::keep_data(w, data);
        }
    }

    /// What a placed buffer leaves behind whichever way it arrived: its extent
    /// joins the widget's navigation group, and a widget that knew no sample
    /// rate takes the samples' so its ruler can label real time.
    fn finish_placement(&mut self, want: WaveWant, frames: usize, sample_rate: f64) {
        let host = self.host_mut();
        host.set_take_total(want.widget_id, frames);
        // The samples just arrived, so whether this view can follow its own
        // recording is only answerable now: a mapped body reads the frontier,
        // an owned one has to be told.
        host.sync_buffer_streams();
        if sample_rate > 0.0
            && let Some(w) = host
                .window_def_mut(want.def_id)
                .and_then(|t| t.find_mut(want.widget_id))
            && let Some(editor) = w.kind.editor_mut()
            && editor.sample_rate <= 0.0
        {
            editor.sample_rate = sample_rate;
        }
    }
}

/// A numeric OSC argument as `f64`, whichever width or kind the server wrote
/// it in (0.0 when it is not a number).
fn number(arg: &OscType) -> f64 {
    match arg {
        OscType::Float(x) => *x as f64,
        OscType::Double(x) => *x,
        OscType::Int(n) => *n as f64,
        OscType::Long(n) => *n as f64,
        _ => 0.0,
    }
}

#[cfg(test)]
mod tests;

/// **How long a window keeps its last frame on screen** while a picture it
/// draws is of a take it no longer shows ([`Front::draws_stale_picture`]).
/// The new picture is a reply or two away; past this, the window is drawn
/// as it is.
pub(crate) const PICTURE_HOLD_MS: f64 = 250.0;

/// **The windows keeping their last frame** until their picture is current,
/// and since when, on the clock of the front that draws them.
///
/// A paste names a new list, its axis spans the new take at once, and the
/// picture is the old take's until the new summary lands: a whole frame
/// drawn between the two drew the old picture squeezed onto the new axis,
/// which read as a blink. Keeping the frame on screen until the two agree
/// shows the edit in one step, as an editor's picture is expected to move.
#[derive(Debug, Default)]
pub(crate) struct PictureHold {
    /// Since when each window's picture is stale, and whether its hold ran
    /// out (it is then drawn as it is until its picture is current).
    since: std::collections::HashMap<i32, (f64, bool)>,
}

impl PictureHold {
    /// **Whether window `def_id` keeps its last frame** instead of drawing a
    /// whole one now: its picture is `stale`, and became so less than
    /// [`PICTURE_HOLD_MS`] before `now_ms`.
    pub(crate) fn keeps(&mut self, def_id: i32, stale: bool, now_ms: f64) -> bool {
        if !stale {
            self.since.remove(&def_id);
            return false;
        }
        let (since, out) = self.since.entry(def_id).or_insert((now_ms, false));
        if !*out && now_ms - *since >= PICTURE_HOLD_MS {
            *out = true;
        }
        !*out
    }

    /// **The windows keeping their frame now**, which a front draws again
    /// soon whether or not anything asks: the picture that ends a hold
    /// redraws the window, and a hold that runs out has to be found. A
    /// page asks its next animation frame as it keeps one, so only the
    /// native front's tick reads this.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn holding(&self) -> Vec<i32> {
        self.since
            .iter()
            .filter(|(_, (_, out))| !out)
            .map(|(&def, _)| def)
            .collect()
    }
}

#[cfg(test)]
mod hold_tests {
    use super::*;

    /// A stale picture keeps the frame until it is current or the hold
    /// runs out, and the next stale picture is held afresh.
    #[test]
    fn a_stale_picture_keeps_the_frame_until_it_is_current_or_late() {
        let mut hold = PictureHold::default();
        assert!(!hold.keeps(1, false, 0.0), "a current picture is drawn");
        assert!(hold.keeps(1, true, 10.0));
        assert!(hold.keeps(1, true, 200.0));
        assert_eq!(hold.holding(), vec![1]);
        assert!(!hold.keeps(1, true, 10.0 + PICTURE_HOLD_MS), "not for ever");
        assert!(!hold.keeps(1, true, 700.0), "and not again while stale");
        assert!(hold.holding().is_empty());
        assert!(hold.keeps(2, true, 300.0), "each window on its own");
        assert!(!hold.keeps(1, false, 400.0));
        assert!(hold.keeps(1, true, 500.0), "held afresh");
    }
}
