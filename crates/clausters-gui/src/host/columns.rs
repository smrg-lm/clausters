//! **A spectrogram's columns over the span a view shows**, asked of a list.
//!
//! A take that is a list of segments over files is never read whole, so its
//! spectrogram is never analyzed whole either: a view asks for the columns of
//! the span it shows, one analysis window every `hop` frames at about a
//! column of the view, and asks again when it moves past what it holds or
//! zooms to another hop. Zoomed out a column is one window over seconds of
//! the take, a preview; zoomed in the hop is fine enough that the windows
//! overlap. What it costs is the view's columns times the window, whatever
//! the take's length.
//!
//! The conversation is the summary walks' (`super::fetch`): one request out
//! at a time per view, each from where the last answer ended, and the columns
//! collected until the span is covered, so a view is handed them whole and
//! keeps the picture it had until then. A view that moved on while its
//! columns were on their way is handed what it asked for, and asks again for
//! where it is: answers land at the pace they come, never cancelled by a
//! scroll that would leave nothing landing at all.
//!
//! **An analysis changed is the exception.** Columns of another window, hop
//! or shape are no picture of what the view now shows, so an ask of them is
//! let go at its next answer instead of being carried to its end: a setting
//! dragged through a dozen values used to analyze the whole take at each of
//! them, one after the other, long after the hand had stopped.

use clausters_core::wire::osc::{OscMessage, OscType};

use crate::host::widget::element::SlotKey;
use crate::spectrogram::Stft;

/// One view's columns on their way.
struct ColumnsAsk {
    key: i32,
    def_id: i32,
    widget_id: i32,
    picture: SlotKey,
    start: usize,
    hop: usize,
    columns: usize,
    window: usize,
    /// The view's own hop, which a column wider than it is the largest of
    /// the windows on.
    analysis: usize,
    /// The window's shape, as an `FFT`'s `wintype`.
    wintype: i32,
    /// Whether the files' summary of the analysis is to be made.
    keep: bool,
    sample_rate: f32,
    /// The take's length, which the transform of a span carries for the
    /// axis that has to know how long the take is.
    total: usize,
    /// What came back, column-major and channel-minor, a byte a magnitude.
    got: Vec<u8>,
    channels: usize,
    /// Columns answered so far.
    answered: usize,
    /// Ticks since the request went with no answer.
    stalled: usize,
    /// The view asked for another analysis since: the answer on its way is
    /// dropped and nothing more is asked.
    abandoned: bool,
    /// The list it was asked of is another now, under the same key: its
    /// answer is on its way and is nobody's.
    left: bool,
    /// **How far it has got**, `0..1`: the columns answered, or, while
    /// what it reads is being summarized, how far the summary is.
    progress: f32,
}

impl ColumnsAsk {
    fn request(&self) -> OscMessage {
        OscMessage {
            addr: "/buffer_spectrum".into(),
            args: vec![
                OscType::Int(self.key),
                OscType::Long((self.start + self.answered * self.hop) as i64),
                OscType::Int(self.hop as i32),
                OscType::Int((self.columns - self.answered) as i32),
                OscType::Int(self.window as i32),
                OscType::Int(self.analysis as i32),
                OscType::Int(self.wintype),
                OscType::Int(i32::from(self.keep)),
            ],
        }
    }
}

/// **The columns of one view, whole**: a transform of the span per channel.
pub(crate) struct ColumnsDone {
    pub def_id: i32,
    pub widget_id: i32,
    /// Which of the widget's pictures asked.
    pub picture: SlotKey,
    pub key: i32,
    pub stfts: Vec<Stft>,
}

/// The column conversations, one per view.
#[derive(Default)]
pub(crate) struct ColumnAsks {
    asks: Vec<ColumnsAsk>,
}

/// What a view asks columns for: the span, the hop and the window, the rate
/// and the take's length.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ColumnSpan {
    pub start: usize,
    pub hop: usize,
    pub columns: usize,
    pub window: usize,
    /// The view's own hop (`0`: half the window) and the window's shape,
    /// set by whoever knows the element's analysis.
    pub analysis: usize,
    pub wintype: i32,
    /// Whether the files' summary of the analysis is to be made
    /// (`keep_analysis`), set with the analysis.
    pub keep: bool,
    pub sample_rate: f32,
    pub total: usize,
}

impl ColumnAsks {
    /// **Asks for a view's columns**, or `None` while that view already has
    /// an ask on its way: what is wanted is asked again once it lands. An ask
    /// of another analysis than `span`'s is let go at its next answer.
    pub(crate) fn want(
        &mut self,
        key: i32,
        def_id: i32,
        (widget_id, picture): (i32, SlotKey),
        span: ColumnSpan,
    ) -> Option<OscMessage> {
        if span.columns == 0 {
            return None;
        }
        if let Some(on_way) = self.asks.iter_mut().find(|a| {
            !a.left && a.def_id == def_id && a.widget_id == widget_id && a.picture == picture
        }) {
            on_way.abandoned |= (on_way.window, on_way.analysis, on_way.wintype)
                != (span.window, span.analysis, span.wintype);
            return None;
        }
        let ask = ColumnsAsk {
            key,
            def_id,
            widget_id,
            picture,
            start: span.start,
            hop: span.hop.max(1),
            columns: span.columns,
            window: span.window,
            analysis: span.analysis,
            wintype: span.wintype,
            keep: span.keep,
            sample_rate: span.sample_rate,
            total: span.total,
            got: Vec::new(),
            channels: 0,
            answered: 0,
            stalled: 0,
            abandoned: false,
            left: false,
            progress: 0.0,
        };
        let msg = ask.request();
        self.asks.push(ask);
        Some(msg)
    }

    /// `/buffer_spectrum.reply key start hop window channels blob`: the next
    /// request of the view it answers, and its columns once they are all
    /// there. A reply nobody is waiting for is dropped; one to an ask let go
    /// is handed over with no transform, for its view to be drawn and ask
    /// for what it shows now.
    pub(crate) fn on_reply(
        &mut self,
        args: &[OscType],
    ) -> (Option<OscMessage>, Option<ColumnsDone>) {
        let int = |i: usize| match args.get(i) {
            Some(OscType::Int(n)) => *n as i64,
            Some(OscType::Long(n)) => *n,
            _ => -1,
        };
        let (key, start, hop, window, channels) = (int(0), int(1), int(2), int(3), int(4));
        let Some(OscType::Blob(blob)) = args.get(5) else {
            return (None, None);
        };
        let Some(i) = self.asks.iter().position(|a| {
            i64::from(a.key) == key
                && (a.start + a.answered * a.hop) as i64 == start
                && a.hop as i64 == hop
                && a.window as i64 == window
        }) else {
            return (None, None);
        };
        if self.asks[i].left {
            self.asks.remove(i);
            return (None, None);
        }
        if self.asks[i].abandoned {
            let ask = self.asks.remove(i);
            return (
                None,
                Some(ColumnsDone {
                    def_id: ask.def_id,
                    widget_id: ask.widget_id,
                    picture: ask.picture,
                    key: ask.key,
                    stfts: Vec::new(),
                }),
            );
        }
        let ask = &mut self.asks[i];
        let channels = channels.max(1) as usize;
        let per_column = channels * (ask.window / 2);
        let came = blob.len() / per_column.max(1);
        if came == 0 {
            // Nothing came: the span is past the take, or the file is gone.
            // What came before stands; the view asks again if it still wants.
            self.asks.remove(i);
            return (None, None);
        }
        ask.channels = channels;
        ask.got.extend_from_slice(&blob[..came * per_column]);
        ask.answered += came;
        ask.stalled = 0;
        ask.progress = ask.answered as f32 / ask.columns.max(1) as f32;
        if ask.answered < ask.columns {
            return (Some(ask.request()), None);
        }
        let ask = self.asks.remove(i);
        let bins = ask.window / 2;
        let stfts = (0..ask.channels)
            .filter_map(|ch| {
                let mut columns = Vec::with_capacity(ask.got.len() / ask.channels);
                for column in ask.got.chunks_exact(per_column) {
                    columns.extend_from_slice(&column[ch * bins..(ch + 1) * bins]);
                }
                Stft::of_span(
                    columns,
                    bins,
                    ask.start,
                    ask.hop,
                    ask.window,
                    ask.sample_rate,
                    ask.total,
                )
                .map(|stft| {
                    let analysis = match ask.analysis {
                        0 => ask.window / 2,
                        h => h,
                    };
                    stft.with_analysis(analysis, ask.wintype)
                })
            })
            .collect();
        (
            None,
            Some(ColumnsDone {
                def_id: ask.def_id,
                widget_id: ask.widget_id,
                picture: ask.picture,
                key: ask.key,
                stfts,
            }),
        )
    }

    /// **A view's ask waits for a summary being made**
    /// (`/buffer_spectrum.wait key start done total`): it is still under
    /// way, and has got as far as the summary has. Answers whether it was
    /// one of these asks.
    pub(crate) fn on_wait(&mut self, args: &[OscType]) -> bool {
        let int = |i: usize| match args.get(i) {
            Some(OscType::Int(n)) => *n as i64,
            Some(OscType::Long(n)) => *n,
            _ => -1,
        };
        let (key, start, done, total) = (int(0), int(1), int(2), int(3));
        let Some(ask) = self
            .asks
            .iter_mut()
            .find(|a| i64::from(a.key) == key && (a.start + a.answered * a.hop) as i64 == start)
        else {
            return false;
        };
        ask.stalled = 0;
        ask.progress = (done.max(0) as f32 / total.max(1) as f32).clamp(0.0, 1.0);
        true
    }

    /// **How far each view's ask has got**: its window, its widget and
    /// picture, and the fraction.
    pub(crate) fn progress(&self) -> Vec<(i32, (i32, SlotKey), f32)> {
        self.asks
            .iter()
            .filter(|a| !a.left)
            .map(|a| (a.def_id, (a.widget_id, a.picture), a.progress))
            .collect()
    }

    /// One tick of the frame clock: an ask that stopped answering is dropped,
    /// and its view asks again for what it shows by then.
    pub(crate) fn tick(&mut self, stalled_asks: usize) {
        for ask in &mut self.asks {
            ask.stalled += 1;
        }
        self.asks.retain(|a| a.stalled < stalled_asks);
    }

    /// **Lets go of the asks over take `key`, whose list changed.** The key
    /// is the new list's from here on, and an answer names no more than its
    /// key and its span, so the one still on its way is waited for and
    /// dropped: taken for the new list's, it drew the old take over it.
    pub(crate) fn forget(&mut self, key: i32) {
        for ask in self.asks.iter_mut().filter(|a| a.key == key) {
            ask.left = true;
        }
    }

    /// Forgets the asks of a closed window.
    pub(crate) fn drop_def(&mut self, def_id: i32) {
        self.asks.retain(|a| a.def_id != def_id);
    }

    /// Whether anything is on its way.
    pub(crate) fn pending(&self) -> bool {
        self.asks.iter().any(|a| !a.left)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn span(start: usize, columns: usize) -> ColumnSpan {
        ColumnSpan {
            start,
            hop: 100,
            columns,
            window: 8,
            analysis: 0,
            wintype: 0,
            keep: false,
            sample_rate: 48_000.0,
            total: 10_000,
        }
    }

    fn reply(start: i64, columns: usize, value: u8) -> Vec<OscType> {
        vec![
            OscType::Int(-2),
            OscType::Long(start),
            OscType::Int(100),
            OscType::Int(8),
            OscType::Int(2),
            OscType::Blob(vec![value; columns * 2 * 4]),
        ]
    }

    #[test]
    fn a_views_columns_are_handed_over_whole_after_as_many_replies_as_they_take() {
        let mut asks = ColumnAsks::default();
        assert!(asks.want(-2, 1, (7, SlotKey::SELF), span(500, 5)).is_some());
        // A second ask for the same view waits for the first to land.
        assert!(asks.want(-2, 1, (7, SlotKey::SELF), span(900, 5)).is_none());
        let (next, done) = asks.on_reply(&reply(500, 3, 255));
        let next = next.expect("the rest is asked for");
        assert_eq!(next.args[1], OscType::Long(800));
        assert_eq!(next.args[3], OscType::Int(2));
        assert!(done.is_none());
        let (next, done) = asks.on_reply(&reply(800, 2, 0));
        assert!(next.is_none());
        let done = done.expect("the columns, whole");
        assert_eq!((done.def_id, done.widget_id, done.stfts.len()), (1, 7, 2));
        let stft = &done.stfts[0];
        assert_eq!((stft.n_frames(), stft.n_bins(), stft.origin()), (5, 4, 500));
        assert_eq!(stft.total_samples(), 10_000);
        let mut column = [9u8; 4];
        stft.level_column(0, 0, &mut column);
        assert_eq!(column, [255; 4]);
        stft.level_column(0, 4, &mut column);
        assert_eq!(column, [0; 4]);
        // Landed, the view may ask again.
        assert!(asks.want(-2, 1, (7, SlotKey::SELF), span(900, 5)).is_some());
    }

    /// **An ask of an analysis the view no longer wants is let go** at its
    /// next answer, with nothing more asked: a setting dragged through many
    /// values used to analyze the take at each of them to the end. A view
    /// that only moved still gets what it asked for.
    #[test]
    fn an_ask_of_another_analysis_is_let_go_at_its_next_answer() {
        let mut asks = ColumnAsks::default();
        assert!(asks.want(-2, 1, (7, SlotKey::SELF), span(500, 5)).is_some());
        assert!(asks.want(-2, 1, (7, SlotKey::SELF), span(900, 5)).is_none());
        let (next, _) = asks.on_reply(&reply(500, 1, 9));
        assert!(next.is_some(), "a view that moved is answered on");
        let other = ColumnSpan {
            analysis: 2,
            ..span(500, 5)
        };
        assert!(
            asks.want(-2, 1, (7, SlotKey::SELF), other).is_none(),
            "one on its way"
        );
        let (next, done) = asks.on_reply(&reply(600, 1, 9));
        assert!(next.is_none(), "nothing more asked");
        let done = done.expect("handed over for a redraw");
        assert!(done.stfts.is_empty());
        assert!(!asks.pending());
        assert!(asks.want(-2, 1, (7, SlotKey::SELF), other).is_some());
    }

    /// **An ask that waits for a summary is kept under way and shows how
    /// far it is**: a wait for its column keeps it from being let go and
    /// sets its progress, a wait for another is no one's, and the columns
    /// answered then say how far they are.
    #[test]
    fn an_ask_that_waits_is_kept_and_shows_how_far_it_is() {
        let mut asks = ColumnAsks::default();
        assert!(asks.want(-2, 1, (7, SlotKey::SELF), span(500, 5)).is_some());
        let wait = |start: i64, done: i64| {
            vec![
                OscType::Int(-2),
                OscType::Long(start),
                OscType::Long(done),
                OscType::Long(400),
            ]
        };
        for _ in 0..5 {
            asks.tick(3);
            assert!(asks.on_wait(&wait(500, 100)), "its own column");
        }
        assert!(asks.pending(), "kept under way past the stall");
        assert_eq!(asks.progress(), vec![(1, (7, SlotKey::SELF), 0.25)]);
        assert!(!asks.on_wait(&wait(900, 300)), "another ask's");
        asks.on_reply(&reply(500, 2, 1));
        assert_eq!(asks.progress()[0].2, 0.4, "two of five columns");
    }

    /// **A key given another list answers for it alone**: the answer to what
    /// was asked of the list before is dropped, though it names the same key
    /// and span, and the next one is the new list's.
    #[test]
    fn a_late_answer_of_the_list_before_is_dropped() {
        let mut asks = ColumnAsks::default();
        assert!(asks.want(-2, 1, (7, SlotKey::SELF), span(0, 1)).is_some());
        asks.forget(-2);
        assert!(!asks.pending() && asks.progress().is_empty());
        assert!(asks.want(-2, 1, (7, SlotKey::SELF), span(0, 1)).is_some());
        let (next, done) = asks.on_reply(&reply(0, 1, 255));
        assert!(next.is_none() && done.is_none(), "the old list's");
        let done = asks.on_reply(&reply(0, 1, 0)).1.expect("the new list's");
        let mut column = [9u8; 4];
        done.stfts[0].level_column(0, 0, &mut column);
        assert_eq!(column, [0; 4]);
        // one that never comes is waited for no longer than any
        asks.want(-2, 1, (7, SlotKey::SELF), span(0, 1));
        asks.forget(-2);
        asks.tick(1);
        asks.want(-2, 1, (7, SlotKey::SELF), span(0, 1));
        assert!(asks.on_reply(&reply(0, 1, 0)).1.is_some());
    }

    #[test]
    fn a_reply_nobody_waits_for_and_an_ask_gone_quiet_are_let_go() {
        let mut asks = ColumnAsks::default();
        assert_eq!(asks.on_reply(&reply(0, 1, 1)).1.map(|d| d.key), None);
        asks.want(-2, 1, (7, SlotKey::SELF), span(0, 5));
        asks.tick(3);
        asks.tick(3);
        assert!(asks.pending());
        asks.tick(3);
        assert!(!asks.pending());
    }
}
