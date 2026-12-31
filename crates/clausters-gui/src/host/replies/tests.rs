//! The replies read through a front with no window behind it: what is asked of
//! the server, and what each view holds after the answers.

use crate::host::columns::TileRun;
use crate::spectrogram::tiles::{Batch, COLUMNS, Grid, Index, Shown, Tile};
use std::cell::RefCell;

use clausters_core::wire::osc::{OscMessage, OscPacket, OscType};

use super::Front;
use crate::host::Host;
use crate::host::fetch::BufferFetches;
use crate::host::frame::Owed;
use crate::host::instance::Leg;
use crate::host::protocol::{ClientId, GUI_DEF, GUI_SET};
use crate::host::widget::element::{Loaded, SlotKey};

/// A front that keeps what it was told to send, and a window that is open.
#[derive(Default)]
struct Probe {
    host: Host,
    fetches: BufferFetches,
    sent: RefCell<Vec<OscMessage>>,
    /// The tiles placed in a texture slot, by widget, in order.
    textures: Vec<(i32, Batch)>,
    /// Which picture of its widget each of [`Probe::textures`] went to.
    pictures: Vec<SlotKey>,
}

impl Front for Probe {
    fn host(&self) -> &Host {
        &self.host
    }
    fn host_mut(&mut self) -> &mut Host {
        &mut self.host
    }
    fn fetches(&mut self) -> &mut BufferFetches {
        &mut self.fetches
    }
    fn to_server(&self, msg: OscMessage) {
        // As both fronts do: a list's questions are the host's own.
        if crate::host::disk::list_key_of(&msg).is_some() {
            return self.host.ask_disk(msg);
        }
        self.sent.borrow_mut().push(msg);
    }
    fn redraw_window(&self, _def_id: i32) {}
    fn redraw_window_live(&self, _def_id: i32) {}
    fn window_open(&self, _def_id: i32) -> bool {
        true
    }
    fn place_slot(
        &mut self,
        _def_id: i32,
        (widget_id, key): (i32, SlotKey),
        data: Loaded,
    ) -> Option<usize> {
        if let Loaded::Tiles(batch) = data {
            self.textures.push((widget_id, batch));
            self.pictures.push(key);
        }
        None
    }
    fn release_slot(&mut self, _def_id: i32, _widget_id: i32, _key: SlotKey) {}
    fn take_owed(&self, _def_id: i32) -> Vec<(i32, SlotKey, Owed)> {
        Vec::new()
    }
    fn stale_tiles(&self, _def_id: i32, _at: (i32, SlotKey), _frames: usize) -> bool {
        false
    }
    fn column_progress(&self, _def_id: i32, _at: (i32, SlotKey), _got: (f32, bool)) -> bool {
        false
    }
    fn picture_frames(&self, _def_id: i32, _widget_id: i32) -> Option<usize> {
        None
    }
}

fn from() -> ClientId {
    ClientId::Udp(std::net::SocketAddr::from((
        std::net::Ipv4Addr::LOCALHOST,
        9000,
    )))
}

/// Two seconds of mono: a server buffer is read back whole.
const TAKE: usize = 2 * 48_000;

impl Probe {
    /// A window drawing take 7 as a trace.
    fn open() -> Self {
        let mut probe = Probe::default();
        probe.host.handle_packet(
            OscPacket::Message(OscMessage {
                addr: GUI_DEF.into(),
                args: vec![
                    OscType::Int(1),
                    OscType::String(
                        r#"{"type":"window","title":"w","children":[
                             {"id":40,"type":"signal","view":"trace","buffer":7}]}"#
                            .into(),
                    ),
                ],
            }),
            from(),
        );
        probe
    }

    /// What was sent since the last look, by address.
    fn sent(&self) -> Vec<OscMessage> {
        std::mem::take(&mut *self.sent.borrow_mut())
    }

    /// The bulk walk a front makes, then the server's answer to its query.
    fn told(&mut self, frames: usize) {
        self.fetches.want(1, 40, 7);
        self.on_server_reply(
            Leg::Server,
            &OscMessage {
                addr: "/buffer_query.reply".into(),
                args: vec![
                    OscType::Int(7),
                    OscType::Int(frames as i32),
                    OscType::Int(1),
                    OscType::Float(48_000.0),
                ],
            },
        );
    }

    /// A draw of the window at `width` physical pixels, and what it owes.
    fn drawn(&mut self, width: f32) {
        if let Some(w) = self.host.window_def(1).and_then(|t| t.find(40)) {
            w.kind.as_element().unwrap().note_width(width);
        }
        self.ask_owed_spans(&[1]);
    }

    /// The server answering every `/buffer_getRange` until none is left,
    /// every sample `value`; how many it answered.
    fn answer_all(&mut self, value: f32, take: usize) -> usize {
        let mut asks = 0;
        loop {
            let pending: Vec<_> = self
                .sent()
                .into_iter()
                .filter(|m| m.addr == "/buffer_getRange")
                .collect();
            if pending.is_empty() {
                return asks;
            }
            for ask in pending {
                asks += 1;
                let [OscType::Int(bufnum), start, count] = ask.args.as_slice() else {
                    panic!("a range ask: {ask:?}");
                };
                let index = |a: &OscType| match a {
                    OscType::Int(v) => *v as usize,
                    OscType::Long(v) => *v as usize,
                    _ => 0,
                };
                let (start, count) = (index(start), index(count));
                let n = count.min(take.saturating_sub(start));
                let blob = clausters_core::wire::osc::sample_blob(&vec![value; n]);
                self.on_server_reply(
                    Leg::Server,
                    &OscMessage {
                        addr: "/buffer_getRange.reply".into(),
                        args: vec![
                            OscType::Int(*bufnum),
                            OscType::Int(start as i32),
                            OscType::Blob(blob),
                        ],
                    },
                );
            }
        }
    }

    /// The take's length and its peak, as the view holds it.
    fn picture(&self) -> Option<(usize, f32)> {
        let el = self.host.window_def(1)?.find(40)?.kind.signal()?;
        let crate::host::elements::signal::Source::Data(d) = &el.source else {
            return None;
        };
        let body = d.body.as_ref()?;
        Some((body.total_samples(), body.column(0, 1.0e9, 0.0, 1.0e9).1))
    }
}

/// **A window's picture is awaited until nothing more is owed**: what a
/// capture of a window the compositor does not draw waits on. Told its take,
/// a view of a server buffer reads it back; read whole, nothing is owed.
#[test]
fn a_picture_is_awaited_until_its_samples_are_whole() {
    let mut probe = Probe::open();
    probe.told(TAKE);
    assert!(probe.awaits_picture(1), "a view told its take reads it");
    probe.answer_all(0.5, TAKE);
    assert_eq!(probe.picture(), Some((TAKE, 0.5)));
    assert!(!probe.awaits_picture(1), "whole, nothing more is owed");
}

/// **A summary owed and not asked yet waits on a draw, not on a read**: a
/// plural asker (the multitrack, for its boxes) is asked its summaries at
/// the width it was drawn, so a capture of a window nobody draws draws it
/// rather than waiting for a read nothing asked -- which is how a
/// multitrack's capture never answered. One the draw had no room for is not
/// in the picture, and no capture waits on it either.
#[test]
fn a_summary_owed_before_a_draw_does_not_hold_a_capture() {
    use crate::host::widget::element::OwedSummary;

    let mut probe = Probe::open();
    let shape = OwedSummary {
        frames: TAKE,
        channels: 1,
        sample_rate: 48_000.0,
        asked: None,
    };
    probe.fetches().owe(1, 40, -3, shape);
    assert!(!probe.awaits_reads(1), "nothing has been asked of a read");
    // a panel over the whole window: the draw gave it no width
    probe.ask_owed_spans(&[1]);
    assert_eq!(probe.fetches().owed_widgets(1), [40], "still owed");
    assert!(!probe.awaits_picture(1), "and no part of this picture");
    // shown, the picture waits for it
    let shown = probe.host.window_def(1).and_then(|t| t.find(40)).unwrap();
    shown.kind.as_element().unwrap().note_width(800.0);
    assert!(probe.awaits_picture(1), "the picture owes the summary");
}

/// **A server buffer is read back and summarized here**: the server keeps
/// no summary, so nothing asks it for one, and the picture is placed once
/// every chunk has come.
#[test]
fn a_server_buffer_is_read_back_and_placed_whole() {
    let mut probe = Probe::open();
    probe.told(TAKE);
    let asked = probe.sent();
    assert!(asked.iter().all(|m| m.addr != "/buffer_summary"));
    assert!(asked.iter().any(|m| m.addr == "/buffer_getRange"));
    assert_eq!(probe.picture(), None);
    for msg in asked {
        probe.sent.borrow_mut().push(msg);
    }
    probe.answer_all(0.5, TAKE);
    assert_eq!(probe.picture(), Some((TAKE, 0.5)));
    probe.drawn(760.0);
    assert!(probe.sent().is_empty(), "a still window asks for nothing");
}

/// **An edit keeps the picture until the new one has come whole**: the
/// owner's `reload` asks again, the view goes on drawing the take it had,
/// and the take after the edit replaces it at once -- never a picture filling
/// in from the left.
#[test]
fn an_edit_keeps_the_picture_until_the_new_one_is_whole() {
    let mut probe = Probe::open();
    probe.told(TAKE);
    probe.answer_all(0.5, TAKE);
    assert_eq!(probe.picture(), Some((TAKE, 0.5)));

    // A paste: the owner wrote the take again, a second longer, and says so.
    probe.host.handle_packet(
        OscPacket::Message(OscMessage {
            addr: GUI_SET.into(),
            args: vec![
                OscType::Int(40),
                OscType::String("reload".into()),
                OscType::Int(1),
            ],
        }),
        from(),
    );
    let asks_again = probe
        .host
        .window_def_mut(1)
        .and_then(|t| t.find_mut(40))
        .and_then(|w| w.kind.as_samples_mut())
        .and_then(|s| s.wants_reload());
    assert!(asks_again.is_some(), "the reload is a read");
    assert_eq!(probe.picture(), Some((TAKE, 0.5)), "drawn meanwhile");

    let longer = TAKE + 48_000;
    probe.told(longer);
    assert_eq!(
        probe.picture(),
        Some((TAKE, 0.5)),
        "the take before the edit, still whole, while the new one comes"
    );
    probe.answer_all(0.75, longer);
    assert_eq!(
        probe.picture(),
        Some((longer, 0.75)),
        "the new take, at once"
    );
}

/// **An answerer in the same process**, answering at once: what a front's
/// disk thread does, without the thread.
#[derive(Clone, Default)]
struct Local(std::rc::Rc<RefCell<LocalDisk>>);

#[derive(Default)]
struct LocalDisk {
    answerer: crate::host::disk::answer::Answerer,
    io: crate::host::disk::native::Disk,
    replies: Vec<OscMessage>,
    defined: Vec<i32>,
    /// The folders made in it, and whether nothing can be written.
    folders: Vec<std::path::PathBuf>,
    full: bool,
}

impl crate::host::disk::DiskLink for Local {
    fn define(&self, key: i32, list: std::sync::Arc<crate::host::disk::List>) {
        let mut d = self.0.borrow_mut();
        d.defined.push(key);
        d.answerer.define(key, list);
        for order in d.answerer.take_measures() {
            let made = !d.full && crate::host::disk::native::measure(&order).is_ok();
            d.answerer.measured(&order, made);
        }
    }
    fn folder(&self) -> Result<std::sync::Arc<crate::host::disk::long::Folder>, String> {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let name = format!("clausters-gui-folder-{}-{n}", std::process::id());
        let path = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&path).unwrap();
        self.0.borrow_mut().folders.push(path.clone());
        Ok(crate::host::disk::long::Folder::new(path, |path| {
            let _ = std::fs::remove_dir_all(path);
        }))
    }
    fn forget(&self, key: i32) {
        self.0.borrow_mut().answerer.forget(key);
    }
    fn ask(&self, msg: OscMessage) {
        let mut d = self.0.borrow_mut();
        let LocalDisk { answerer, io, .. } = &mut *d;
        if let Some(reply) = crate::host::disk::native::answer(answerer, io, &msg) {
            d.replies.push(reply);
        }
    }
}

impl Probe {
    /// Hands every answer the local disk has back to the front, until it
    /// has none.
    fn pump(&mut self, local: &Local) -> usize {
        let mut n = 0;
        loop {
            let replies = std::mem::take(&mut local.0.borrow_mut().replies);
            if replies.is_empty() {
                return n;
            }
            for reply in replies {
                n += 1;
                self.on_server_reply(Leg::Server, &reply);
            }
        }
    }

    /// The list key the view at widget 40 was given.
    fn list_key(&self) -> i32 {
        self.host
            .window_def(1)
            .and_then(|t| t.find(40))
            .and_then(|w| w.kind.as_element())
            .and_then(|el| el.samples())
            .and_then(|s| s.source_buffer())
            .expect("a key")
    }
}

impl Probe {
    /// The view at widget 40 told another list.
    fn set_segments(&mut self, segments: String) {
        self.host.handle_packet(
            OscPacket::Message(OscMessage {
                addr: GUI_SET.into(),
                args: vec![
                    OscType::Int(40),
                    OscType::String("segments".into()),
                    OscType::String(segments),
                ],
            }),
            from(),
        );
    }
}

/// A float W64 of `frames` mono samples rising from -0.5 to 0.5, with its
/// peaks; answers the paths.
fn ramp_file(dir: &std::path::Path, name: &str, frames: usize) -> (String, String) {
    let samples: Vec<f32> = (0..frames)
        .map(|i| i as f32 / frames as f32 - 0.5)
        .collect();
    let path = dir
        .join(format!("{name}.w64"))
        .to_string_lossy()
        .into_owned();
    let mut w = clausters_core::formats::pcm::Writer::create(&path, 1, 48_000.0, "float").unwrap();
    w.write(&samples).unwrap();
    w.finalize().unwrap();
    let peaks = dir
        .join(format!("{name}.peaks"))
        .to_string_lossy()
        .into_owned();
    clausters_core::analysis::peaks::MultiPyramid::build_interleaved(&samples, 1, 256)
        .write_cache(&peaks)
        .unwrap();
    (path, peaks)
}

fn segments(parts: &[(&str, &str, usize, usize, usize)]) -> String {
    let parts: Vec<String> = parts
        .iter()
        .map(|(path, peaks, start, frames, of)| {
            format!(
                r#"{{"path":"{path}","peaks":"{peaks}","start":{start},"frames":{frames},
                    "source_channels":1,"source_frames":{of},"source_rate":48000}}"#
            )
        })
        .collect();
    format!(
        r#"{{"channels":1,"sample_rate":48000,"parts":[{}]}}"#,
        parts.join(",")
    )
}

/// **A take shown as a spectrogram alone gives its overview an envelope**:
/// the view asks its summary beside its columns where the window has an
/// overview of it, by its own id or its pane's, and nowhere else.
#[test]
fn a_spectrogram_with_an_overview_holds_its_summary() {
    let dir = std::env::temp_dir().join(format!("clausters-gui-whole-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let frames = 1 << 18;
    let (path, peaks) = ramp_file(&dir, "a", frames);
    for (overviews, held) in [(None, false), (Some(40), true), (Some(39), true)] {
        let mut probe = Probe::default();
        let local = Local::default();
        probe.host.set_disk_link(Box::new(local.clone()));
        let strip = overviews.map_or(String::new(), |view| {
            format!(r#"{{"id":50,"type":"field","axes":{{"x":{{"overviews":{view}}}}}}},"#)
        });
        let def = format!(
            r#"{{"type":"window","title":"w","children":[{strip}
                 {{"id":39,"type":"pane","children":[
                   {{"id":40,"type":"signal","view":"spectrogram","segments":{}}}]}}]}}"#,
            segments(&[(&path, &peaks, 0, frames, frames)])
        );
        probe.host.handle_packet(
            OscPacket::Message(OscMessage {
                addr: GUI_DEF.into(),
                args: vec![OscType::Int(1), OscType::String(def)],
            }),
            from(),
        );
        let query = probe
            .fetches
            .want(1, 40, probe.list_key())
            .expect("a query");
        probe.to_server(query);
        probe.pump(&local);
        probe.drawn(760.0);
        probe.pump(&local);
        assert_eq!(probe.textures.len(), 1, "its tiles either way");
        assert_eq!(probe.picture().is_some(), held, "overview of {overviews:?}");
        // an edit keeps the envelope until the new one comes, as it keeps
        // the picture of a view that draws it
        let edited = segments(&[(&path, &peaks, 0, frames / 2, frames)]);
        probe.set_segments(edited);
        assert_eq!(probe.picture().map(|p| p.0), held.then_some(frames));
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// **Another file brought into a view is not drawn with the picture of the
/// one before**: a window drawn before the new one came keeps the picture of
/// the take before an edit, and lets go of another take's.
#[test]
fn the_picture_of_another_take_is_let_go_of() {
    let dir = std::env::temp_dir().join(format!("clausters-gui-other-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let frames = 1 << 18;
    let (a, a_peaks) = ramp_file(&dir, "a", frames);
    let (b, b_peaks) = ramp_file(&dir, "b", frames);
    let of = |take: i64, parts: &[(&str, &str, usize, usize, usize)]| {
        segments(parts).replacen('{', &format!(r#"{{"take":{take},"#), 1)
    };
    let mut probe = Probe::default();
    let local = Local::default();
    probe.host.set_disk_link(Box::new(local.clone()));
    let def = format!(
        r#"{{"type":"window","title":"w","children":[
             {{"id":40,"type":"signal","view":"trace","segments":{}}}]}}"#,
        of(0, &[(&a, &a_peaks, 0, frames, frames)])
    );
    probe.host.handle_packet(
        OscPacket::Message(OscMessage {
            addr: GUI_DEF.into(),
            args: vec![OscType::Int(1), OscType::String(def)],
        }),
        from(),
    );
    let landed = |probe: &mut Probe| {
        let query = probe.fetches.want(1, 40, probe.list_key());
        probe.to_server(query.expect("a query"));
        probe.pump(&local);
        probe.drawn(760.0);
        probe.pump(&local);
    };
    landed(&mut probe);
    assert!(probe.picture().is_some());
    probe.set_segments(of(0, &[(&b, &b_peaks, 0, frames, frames)]));
    probe.let_go_of_other_takes(1);
    assert!(probe.picture().is_some(), "an edit written whole");
    landed(&mut probe);
    probe.set_segments(of(1, &[(&a, &a_peaks, 0, frames, frames)]));
    assert!(probe.another_take(1, 40), "as long, and another");
    probe.let_go_of_other_takes(1);
    assert!(probe.picture().is_none(), "another file");
    landed(&mut probe);
    assert!(probe.picture().is_some() && !probe.another_take(1, 40));
    let _ = std::fs::remove_dir_all(&dir);
}

/// **A list of segments over files is drawn the way a buffer is, with no
/// server**: its key's questions go to the host's own answerer, the view asks
/// its summary at the level it is drawn at and gets it whole, and an edit's
/// new list keeps the picture until the new one has come.
#[test]
fn a_list_of_segments_is_drawn_from_its_files_with_no_server() {
    let dir = std::env::temp_dir().join(format!("clausters-gui-list-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let frames = 1 << 20;
    let (path, peaks) = ramp_file(&dir, "a", frames);

    let mut probe = Probe::default();
    let local = Local::default();
    probe.host.set_disk_link(Box::new(local.clone()));
    let def = format!(
        r#"{{"type":"window","title":"w","children":[
             {{"id":40,"type":"signal","view":"trace","segments":{}}}]}}"#,
        segments(&[(&path, &peaks, 0, frames, frames)])
    );
    probe.host.handle_packet(
        OscPacket::Message(OscMessage {
            addr: GUI_DEF.into(),
            args: vec![OscType::Int(1), OscType::String(def.clone())],
        }),
        from(),
    );
    let key = probe.list_key();
    assert!(crate::host::disk::is_list_key(key));
    assert_eq!(local.0.borrow().defined, vec![key], "told the answerer");

    // The bulk walk a front makes: the query is the host's to answer.
    let query = probe.fetches.want(1, 40, key).expect("a query");
    probe.to_server(query);
    probe.pump(&local);
    probe.drawn(760.0);
    let replies = probe.pump(&local);
    assert!(replies > 0 && replies < 8, "{replies} replies");
    assert_eq!(probe.sent(), Vec::new(), "nothing went to a server");
    let (len, peak) = probe.picture().expect("drawn");
    assert_eq!(len, frames);
    assert!((peak - 0.5).abs() < 1e-3, "{peak}");

    // **A redefine names the same list**: the key and the picture carry,
    // and the answerer is told nothing new.
    probe.host.handle_packet(
        OscPacket::Message(OscMessage {
            addr: GUI_DEF.into(),
            args: vec![OscType::Int(1), OscType::String(def)],
        }),
        from(),
    );
    assert_eq!(probe.list_key(), key);
    assert_eq!(local.0.borrow().defined, vec![key]);
    assert!(probe.picture().is_some(), "carried");

    // **An edit: a cut** -- the first half again, then the whole. The view
    // keeps its picture until the new one has come whole.
    let edited = segments(&[
        (&path, &peaks, 0, frames / 2, frames),
        (&path, &peaks, 0, frames, frames),
    ]);
    probe.set_segments(edited);
    assert_eq!(probe.list_key(), key, "the same take");
    assert_eq!(
        local.0.borrow().defined,
        vec![key, key],
        "told the new list"
    );
    let reload = probe
        .host
        .window_def_mut(1)
        .and_then(|t| t.find_mut(40))
        .and_then(|w| w.kind.as_samples_mut())
        .and_then(|s| s.wants_reload());
    assert!(reload.is_some(), "the view is owed the new list");
    let query = probe.fetches.want(1, 40, key).expect("asked again");
    probe.to_server(query);
    probe.pump(&local);
    assert_eq!(
        probe.picture().map(|p| p.0),
        Some(frames),
        "the old picture stays"
    );
    probe.drawn(760.0);
    probe.pump(&local);
    assert_eq!(
        probe.picture().map(|p| p.0),
        Some(frames + frames / 2),
        "the new one, whole"
    );
    assert_eq!(probe.sent(), Vec::new());
    let _ = std::fs::remove_dir_all(&dir);
}

/// A float W64 of `frames` mono samples of a sine at `hz`, with its peaks;
/// answers the paths and the samples.
fn sine_file(
    dir: &std::path::Path,
    name: &str,
    frames: usize,
    hz: f32,
) -> (String, String, Vec<f32>) {
    let samples: Vec<f32> = (0..frames)
        .map(|i| 0.5 * (std::f32::consts::TAU * hz * i as f32 / 48_000.0).sin())
        .collect();
    let path = dir
        .join(format!("{name}.w64"))
        .to_string_lossy()
        .into_owned();
    let mut w = clausters_core::formats::pcm::Writer::create(&path, 1, 48_000.0, "float").unwrap();
    w.write(&samples).unwrap();
    w.finalize().unwrap();
    let peaks = dir
        .join(format!("{name}.peaks"))
        .to_string_lossy()
        .into_owned();
    clausters_core::analysis::peaks::MultiPyramid::build_interleaved(&samples, 1, 256)
        .write_cache(&peaks)
        .unwrap();
    (path, peaks, samples)
}

/// **A list's spectrogram is analyzed where it is looked at**: the view is
/// begun with no tile over the whole take, its first draw owes those of what
/// it shows, and they come from the files through the list's parts -- what is
/// analyzed is what plays, a fade included -- with nothing asked of a server.
/// A redefine owes the new list's.
#[test]
fn a_lists_spectrogram_is_analyzed_from_its_files_over_the_span_shown() {
    let dir = std::env::temp_dir().join(format!("clausters-gui-columns-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let frames = 1 << 16;
    let (a, a_peaks, a_samples) = sine_file(&dir, "low", frames, 1_000.0);
    let (b, b_peaks, b_samples) = sine_file(&dir, "high", frames, 6_000.0);
    let fade = 4_000;
    let list = format!(
        r#"{{"channels":1,"sample_rate":48000,"parts":[
             {{"path":"{a}","peaks":"{a_peaks}","start":0,"frames":{frames},"fade_out":{fade},
               "source_channels":1,"source_frames":{frames},"source_rate":48000}},
             {{"path":"{b}","peaks":"{b_peaks}","start":0,"frames":{frames},"fade_in":{fade},
               "source_channels":1,"source_frames":{frames},"source_rate":48000}}]}}"#
    );

    let parsed =
        crate::host::disk::List::parse(&serde_json::from_str(&list).unwrap()).expect("a list");
    let mut probe = Probe::default();
    let local = Local::default();
    probe.host.set_disk_link(Box::new(local.clone()));
    let def = format!(
        r#"{{"type":"window","title":"w","children":[
             {{"id":40,"type":"signal","view":"spectrogram","window_size":512,
               "segments":{list}}}]}}"#
    );
    probe.host.handle_packet(
        OscPacket::Message(OscMessage {
            addr: GUI_DEF.into(),
            args: vec![OscType::Int(1), OscType::String(def)],
        }),
        from(),
    );
    let key = probe.list_key();
    let query = probe.fetches.want(1, 40, key).expect("a query");
    probe.to_server(query);
    probe.pump(&local);
    let (widget, begun) = probe.textures.pop().expect("a picture begun");
    assert_eq!(widget, 40);
    let grid = Grid::of_take((512, 256, 0), 48_000.0, 2 * frames);
    assert!(begun.tiles.is_empty() && begun.grid == grid, "no tile yet");

    // **The first draw owes the tiles of what it shows**: the whole take, 200
    // pixels wide.
    let shown = |start: usize, len: usize| Shown {
        start: start as f64,
        len: len as f64,
        width: 200.0,
        bins: 0..256,
    };
    let owed = |grid: &Grid, held: Option<&Index>, edited: bool, shown: &Shown| {
        let reach = crate::host::frame::Reach::Around;
        let owed =
            crate::host::frame::tiles_owed_of(grid, held, (edited, false), false, shown, reach);
        owed.map(|owed| match owed {
            Owed::Tiles(run) => run,
            _ => panic!("{owed:?}"),
        })
    };
    let mut index = Index::default();
    let all = shown(0, 2 * frames);
    let first = owed(&grid, Some(&index), false, &all).expect("the tiles are owed");
    // About a column to the pixel, at the level under it.
    let (level, per_px) = (first.run.level, (2 * frames) / 200);
    let hop = grid.hop_at(level);
    assert!(hop <= per_px && hop * 2 > per_px);
    assert_eq!(first.run.tiles, (0, grid.tiles(level)));
    let ask = probe
        .fetches
        .columns
        .want(key, 1, (40, SlotKey::SELF), first)
        .expect("asked");
    probe.to_server(ask);
    let replies = probe.pump(&local);
    assert!(replies >= 1, "{replies}");
    assert_eq!(probe.sent(), Vec::new(), "nothing went to a server");
    let mut came = std::collections::HashMap::new();
    for (_, batch) in probe.textures.drain(..) {
        assert_eq!((batch.grid, batch.channels), (grid, 1));
        for (tile, bytes) in batch.tiles {
            index.place(&grid, tile, &bytes);
            came.insert(tile, bytes);
        }
    }
    assert_eq!(came.len(), first.run.each().count(), "each once");
    // And held, they owe nothing more.
    assert_eq!(owed(&grid, Some(&index), false, &all), None);

    // **Each column is the analysis of what plays there**, each bin its
    // mean power over the windows every half window inside it: a window
    // over a seam or a fade is the list's samples through its parts and
    // fades, analyzed as a whole signal is; one inside a part is that part's
    // file at the nearest point of a grid of the half window laid over the
    // file, which is how an edit's or a zoom's columns are found again
    // (`disk::answer`).
    let step = 256;
    let source_of = |p: &crate::host::disk::ListPart| {
        if p.path.as_ref() == a {
            &a_samples
        } else {
            &b_samples
        }
    };
    let inside = |first: usize| {
        parsed.part_at(first).filter(|p| {
            let s = &p.span;
            !s.resampled()
                && first >= s.start() + s.fade_in
                && first + 512 <= s.end().saturating_sub(s.fade_out)
                && (s.src_start + first - s.start() + step / 2) / step * step + 512
                    <= s.src_frames()
        })
    };
    let played = |f: usize| {
        let part = parsed.part_at(f);
        part.map_or(0.0, |p| {
            let src = if p.path.as_ref() == a {
                &a_samples
            } else {
                &b_samples
            };
            p.span.read_with(f - p.span.start(), 0, |f, _| {
                src.get(f).copied().unwrap_or(0.0)
            })
        })
    };
    let column_of = |c: usize| -> Vec<u8> {
        (0..256)
            .map(|bin| {
                let tile = Tile {
                    level,
                    column: c / COLUMNS,
                    band: bin / grid.rows(),
                };
                came[&tile][bin % grid.rows() * COLUMNS + c % COLUMNS]
            })
            .collect()
    };
    let (hann, gain) = clausters_core::analysis::stft::analysis_window(512);
    let (mut w, mut sp, mut col) = (vec![0.0; 512], vec![0.0; 256], vec![0.0; 256]);
    for c in 0..grid.columns(level) {
        let mut mean = clausters_core::analysis::stft::PowerMean::new(256);
        let end = ((c + 1) * hop).min(2 * frames).max(c * hop + 1);
        for first in (c * hop..end).step_by(step) {
            let frame: Vec<f32> = match inside(first) {
                Some(p) => {
                    let s = &p.span;
                    let at = (s.src_start + first - s.start() + step / 2) / step * step;
                    source_of(&p)[at..at + 512].to_vec()
                }
                None => (first..first + 512)
                    .map(|f| if f < 2 * frames { played(f) } else { 0.0 })
                    .collect(),
            };
            clausters_core::analysis::stft::column_into(
                &frame, &hann, gain, &mut w, &mut sp, &mut col,
            );
            let bytes: Vec<u8> = col
                .iter()
                .map(|m| clausters_core::analysis::stft::quantize(*m))
                .collect();
            mean.add_bytes(&bytes, 1.0, 1.0);
        }
        let want = mean.bytes();
        assert_eq!(column_of(c), want, "column {c}");
    }
    // The low part is loudest near 1 kHz, the high one near 6 kHz.
    let loudest = |c: usize| {
        let col = column_of(c);
        (0..col.len()).max_by_key(|&i| col[i]).unwrap() as f32 * 48_000.0 / 512.0
    };
    assert!((loudest(10) - 1_000.0).abs() < 200.0, "{}", loudest(10));
    assert!((loudest(grid.columns(level) - 20) - 6_000.0).abs() < 200.0);

    // **A redefine owes the whole of the new list's**, as long as it is now,
    // to be drawn together in place of what is drawn: a paste that made it
    // longer was asked for over the length it had, and the part it gained
    // stayed one column stretched to the end.
    for now in [frames, 2 * frames, 3 * frames] {
        let grid = Grid::of_take((512, 256, 0), 48_000.0, now);
        let again = owed(&grid, None, true, &all).expect("the new list's");
        let level = again.run.level;
        assert_eq!(again.run.tiles, (0, grid.tiles(level)));
        assert!(grid.columns(level) * grid.hop_at(level) >= now && again.together);
    }
    // **Zoomed in, the view is owed alone and then half a view past either
    // edge**, at the analysis's own hop and no finer however few frames it
    // shows.
    let near = shown(frames, 2 * frames / 10);
    let view = owed(&grid, Some(&index), false, &near).expect("the view");
    assert_eq!((view.run, view.run.level), (grid.seen(&near), 0));
    let tiny = owed(&grid, Some(&index), false, &shown(frames, 4)).expect("its window");
    assert_eq!((tiny.run.level, tiny.run.bands), (0, (0, 4)));
    // **Another analysis owes what is shown again**, in place of the one
    // drawn: a window, a hop or a shape the held tiles are not of. That is
    // the view and not the whole take, which would read and analyze every
    // frame of it before the view saw anything.
    for analysis in [(2048, 1024, 0), (512, 128, 0), (512, 256, 4)] {
        let grid = Grid::of_take(analysis, 48_000.0, 2 * frames);
        let again = owed(&grid, None, false, &near).expect("of the analysis asked for");
        assert_eq!((again.grid.analysis(), again.together), (analysis, true));
        assert_eq!(again.run, grid.seen(&near));
    }

    // **Columns that come after their view was given another list are let
    // go**: they are another take's sound, though the key is the same.
    let ask = probe
        .fetches
        .columns
        .want(key, 1, (40, SlotKey::SELF), first)
        .expect("asked again");
    let other = format!(
        r#"{{"type":"window","title":"w","children":[
             {{"id":40,"type":"signal","view":"spectrogram","window_size":512,
               "segments":{{"channels":1,"sample_rate":48000,"parts":[
                 {{"path":"{b}","peaks":"{b_peaks}","start":0,"frames":{frames},
                   "source_channels":1,"source_frames":{frames},"source_rate":48000}}]}}}}]}}"#
    );
    probe.host.handle_packet(
        OscPacket::Message(OscMessage {
            addr: GUI_DEF.into(),
            args: vec![OscType::Int(1), OscType::String(other)],
        }),
        from(),
    );
    assert_eq!(probe.list_key(), key);
    probe.textures.clear();
    probe.to_server(ask);
    assert!(probe.pump(&local) >= 1);
    assert!(probe.textures.is_empty(), "drawn over the other take");
    let _ = std::fs::remove_dir_all(&dir);
}

/// **A multitrack's spectral box is its view's spectrogram**, read as the
/// audio editor's view of a list is: the box's view begins its picture with
/// no tile, and the ones its draw asks for are asked of the take's list and
/// placed under that picture's key, never the widget's.
#[test]
fn a_spectral_boxs_tiles_are_asked_and_placed_under_its_key() {
    let dir =
        std::env::temp_dir().join(format!("clausters-gui-box-columns-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let frames = 1 << 14;
    let (a, a_peaks, _) = sine_file(&dir, "tone", frames, 1_000.0);
    let def = format!(
        r#"{{"type":"window","title":"w","children":[
             {{"id":40,"type":"multitrack","view":"spectrogram",
               "tracks":["one","",100,0,0,1,1, 0, 1],
               "clips":["a","one",0,{frames},0,"",1],
               "lists":{{"1":{{"channels":1,"sample_rate":48000,"parts":[
                 {{"path":"{a}","peaks":"{a_peaks}","start":0,"frames":{frames},
                   "source_channels":1,"source_frames":{frames},"source_rate":48000}}]}}}}}}]}}"#
    );
    let mut probe = Probe::default();
    let local = Local::default();
    probe.host.set_disk_link(Box::new(local.clone()));
    probe.host.handle_packet(
        OscPacket::Message(OscMessage {
            addr: GUI_DEF.into(),
            args: vec![OscType::Int(1), OscType::String(def)],
        }),
        from(),
    );
    let mt = |probe: &Probe| {
        probe
            .host
            .window_def(1)
            .and_then(|t| t.find(40))
            .map(|w| w.kind.clone())
            .expect("the multitrack")
    };
    let take = *mt(&probe)
        .needs()
        .takes
        .first()
        .expect("the take's list named");
    let box_key = *mt(&probe)
        .picture_keys()
        .iter()
        .find(|k| **k != SlotKey::SELF)
        .expect("the box's view");
    assert!(matches!(
        mt(&probe).picture_slot(box_key),
        Some(crate::host::widget::element::SlotKind::Texture { .. })
    ));
    let fills = probe
        .host
        .window_def_mut(1)
        .and_then(|t| t.find_mut(40))
        .and_then(|w| w.kind.as_element_mut())
        .and_then(|el| el.slotted_mut())
        .map(|s| s.fills())
        .expect("the multitrack fills");
    let [(key, crate::host::widget::element::SlotFill::Tiles { batch: begun, .. })] = &fills[..]
    else {
        panic!("one fill, the box's picture begun: {}", fills.len())
    };
    assert_eq!(*key, box_key, "under the box's key");
    let grid = begun.grid;
    assert!(begun.tiles.is_empty() && grid.total == frames);

    let owed = TileRun {
        grid,
        run: grid.seen(&Shown {
            start: 0.0,
            len: frames as f64,
            width: 200.0,
            bins: 0..grid.bins(),
        }),
        keep: false,
        together: false,
    };
    let ask = probe
        .fetches
        .columns
        .want(take, 1, (40, box_key), owed)
        .expect("asked");
    assert!(
        probe
            .fetches
            .columns
            .want(take, 1, (40, SlotKey(box_key.0 + 1)), owed)
            .is_some(),
        "another box's ask is its own"
    );
    probe.to_server(ask);
    probe.pump(&local);
    assert!(
        probe.pictures.contains(&box_key) && !probe.pictures.contains(&SlotKey::SELF),
        "placed in the box's picture: {:?}",
        probe.pictures
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// **A file's texture is its list's columns and a server buffer's is a run
/// it reads back**: a list key is asked columns and never a run to analyze,
/// whether or not its segments are mapped, and a server buffer the other
/// way round. A page's file once read its whole take back and drew that
/// instead of its columns, blank under a zoom and half a window dark at
/// its start.
#[test]
fn a_texture_is_asked_of_what_answers_it() {
    use crate::host::disk::FIRST_LIST_KEY;
    let grid = Grid::of_take((2048, 128, 0), 48_000.0, 96_000);
    let columns = Owed::Tiles(TileRun {
        grid,
        run: crate::spectrogram::tiles::Run {
            level: 0,
            tiles: (0, 3),
            bands: (0, 4),
        },
        keep: false,
        together: false,
    });
    let run = Owed::Run { a: 0, b: 96_000 };
    let trace = Owed::Samples { a: 0, b: 4_000 };
    assert!(super::answers(FIRST_LIST_KEY, &columns));
    assert!(!super::answers(FIRST_LIST_KEY, &run));
    assert!(super::answers(FIRST_LIST_KEY, &trace));
    assert!(!super::answers(7, &columns));
    assert!(super::answers(7, &run));
    assert!(super::answers(7, &trace));
}

#[path = "long_tests.rs"]
mod long_tests;
