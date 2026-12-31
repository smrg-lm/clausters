//! **Long samples with no header, through a front with no window**: read a
//! span at a time from their file, whole where a view needs every one, and
//! nothing the host wrote left behind.

use super::*;
use crate::host::disk::long::LONG_BYTES;
use crate::host::widget::element::Bulk;

/// Values enough to be read a span at a time.
const LONG: usize = LONG_BYTES as usize / 4 + 1000;

fn dir(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("clausters-gui-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// `n` values rising from `-top` to `top`.
fn ramp(n: usize, top: f32) -> Vec<f32> {
    (0..n)
        .map(|i| (i as f32 / n as f32 * 2.0 - 1.0) * top)
        .collect()
}

fn write(path: &std::path::Path, samples: &[f32]) {
    std::fs::write(path, clausters_core::wire::osc::sample_blob(samples)).unwrap();
}

fn probe() -> (Probe, Local) {
    let mut probe = Probe::default();
    let local = Local::default();
    probe.host.set_disk_link(Box::new(local.clone()));
    (probe, local)
}

impl Probe {
    fn define(&mut self, props: &str, blobs: Vec<Vec<u8>>) {
        let def = format!(
            r#"{{"type":"window","title":"w","children":[{{"id":40,"type":"signal",{props}}}]}}"#
        );
        let mut args = vec![OscType::Int(1), OscType::String(def)];
        args.extend(blobs.into_iter().map(OscType::Blob));
        let addr = GUI_DEF.into();
        (self.host).handle_packet(OscPacket::Message(OscMessage { addr, args }), from());
    }

    fn set(&mut self, key: &str, value: OscType) {
        let addr = GUI_SET.into();
        let args = vec![OscType::Int(40), OscType::String(key.into()), value];
        (self.host).handle_packet(OscPacket::Message(OscMessage { addr, args }), from());
    }

    /// The bulk pass a front makes, `again` for what was told to read again:
    /// what it settled or asked, and what was left to load whole.
    fn load(&mut self, local: &Local, again: bool) -> Option<Bulk> {
        let mut again = again;
        loop {
            let tree = self.host.window_def_mut(1).unwrap();
            let view = tree.find_mut(40).unwrap();
            let want = match again {
                true => view.kind.wants_reload(),
                false => view.kind.needs().bulk,
            };
            match want? {
                Bulk::Long(long) => {
                    self.host.settle_from_disk(1, vec![(40, long)]);
                    again = true;
                }
                Bulk::Buffer(key) => {
                    let query = self.fetches.want(1, 40, key);
                    if let Some(query) = query {
                        self.to_server(query);
                    }
                    self.pump(local);
                    self.drawn(760.0);
                    self.pump(local);
                    return None;
                }
                whole => return Some(whole),
            }
        }
    }

    fn reads_list(&self) -> bool {
        let tree = self.host.window_def(1).unwrap();
        let el = tree.find(40).unwrap().kind.as_element().unwrap();
        el.samples().unwrap().segments().is_some()
    }
}

/// **A long file is read a span at a time and a short one whole**, the
/// client's file and its folder left as they were, and what was made of it
/// gone with the view.
#[test]
fn a_long_file_is_a_list_and_a_short_one_is_whole() {
    let dir = dir("long-file");
    let path = dir.join("a.f32");
    let named = format!(r#""view":"trace","path":{:?}"#, path.to_str().unwrap());
    write(&path, &ramp(1000, 3.0));
    let (mut p, local) = probe();
    p.define(&named, vec![]);
    let whole = p.load(&local, false);
    assert!(matches!(whole, Some(Bulk::Peaks { .. })), "{whole:?}");
    assert!(!p.reads_list() && local.0.borrow().folders.is_empty());

    // written in place, long now, and told to read it again
    write(&path, &ramp(LONG, 3.0));
    p.set("reload", OscType::Int(1));
    assert_eq!(p.load(&local, true), None);
    assert!(p.reads_list());
    let (len, peak) = p.picture().expect("drawn");
    assert_eq!(len, LONG);
    assert!((peak - 3.0).abs() < 1e-2, "past full scale: {peak}");
    assert_eq!(p.sent(), Vec::new(), "nothing went to a server");

    // a redefinition of the same file measures nothing again
    let made = local.0.borrow().folders.len();
    p.define(&named, vec![]);
    assert!(p.picture().is_some(), "carried");
    assert_eq!(p.load(&local, false), None);
    assert!(p.reads_list());
    assert_eq!(local.0.borrow().folders.len(), made);

    // written in place again: the picture stands until the new one comes
    write(&path, &ramp(2 * LONG, 0.5));
    p.set("reload", OscType::Int(1));
    assert_eq!(p.picture().map(|p| p.0), Some(LONG), "drawn meanwhile");
    assert_eq!(p.load(&local, true), None);
    let (len, peak) = p.picture().unwrap();
    assert_eq!(len, 2 * LONG);
    assert!((peak - 0.5).abs() < 1e-2, "{peak}");

    // and short again
    write(&path, &ramp(1000, 1.0));
    p.set("reload", OscType::Int(1));
    let whole = p.load(&local, true);
    assert!(matches!(whole, Some(Bulk::Peaks { .. })), "{whole:?}");
    assert!(!p.reads_list());

    let left: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().collect();
    assert_eq!(left.len(), 1, "nothing beside the client's file");
    drop(p);
    let folders = local.0.borrow().folders.clone();
    drop(local);
    assert!(folders.iter().all(|f| !f.exists()), "{folders:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// **Long samples a message carried are written to a file and let go of**,
/// others take their place, and a view that comes to need them all reads them
/// back.
#[test]
fn long_samples_in_a_message_are_read_from_a_file() {
    let (mut p, local) = probe();
    let blob = clausters_core::wire::osc::sample_blob(&ramp(LONG, 1.0));
    p.define(r#""view":"trace","blob":0,"sample_rate":48000"#, vec![blob]);
    assert_eq!(p.load(&local, false), None);
    assert_eq!(p.picture().map(|p| p.0), Some(LONG));
    let written = local.0.borrow().folders[0].join("samples.f32");
    assert_eq!(std::fs::metadata(&written).unwrap().len(), LONG as u64 * 4);

    // the loudness of a signal is measured over every sample
    p.set("layers", OscType::String(r#"["peak","momentary"]"#.into()));
    let whole = p.load(&local, true);
    assert!(
        matches!(&whole, Some(Bulk::Peaks { path, .. }) if *path == written),
        "{whole:?}"
    );
    assert!(written.exists(), "kept while the view may read it");

    p.set(
        "data",
        OscType::Blob(clausters_core::wire::osc::sample_blob(&[0.0, 0.5])),
    );
    assert_eq!(p.load(&local, true), None);
    assert!(!p.reads_list());
    assert!(!written.exists(), "other samples took its place");
}

/// **Values too many to hold are not what the widget says it stands at**, so
/// the ones it was built with are news when they come back.
#[test]
fn long_values_set_are_not_kept_beside_the_ones_before() {
    let (mut p, local) = probe();
    p.define(r#""view":"trace","data":[0.0,0.5]"#, vec![]);
    p.set(
        "data",
        OscType::Blob(clausters_core::wire::osc::sample_blob(&ramp(LONG, 1.0))),
    );
    assert_eq!(p.load(&local, true), None);
    assert!(p.reads_list());
    assert!(!p.host.registry.get(40).unwrap().props.contains_key("data"));
    p.set(
        "data",
        OscType::Blob(clausters_core::wire::osc::sample_blob(&[0.0, 0.5])),
    );
    assert_eq!(p.load(&local, true), None);
    assert!(!p.reads_list());
}

/// **Samples that cannot be written are drawn from memory**, and lost to
/// nobody.
#[test]
fn long_samples_that_cannot_be_written_are_drawn_from_memory() {
    let (mut p, local) = probe();
    local.0.borrow_mut().full = true;
    let blob = clausters_core::wire::osc::sample_blob(&ramp(LONG, 0.75));
    p.define(r#""view":"trace","blob":0"#, vec![blob]);
    assert_eq!(p.load(&local, false), None);
    let (len, peak) = p.picture().expect("drawn");
    assert_eq!(len, LONG);
    assert!((peak - 0.75).abs() < 1e-2, "{peak}");
}

/// **A copy of a span of a list reads it from its file**, the exact values.
#[test]
fn a_span_of_a_long_plot_is_copied() {
    let dir = dir("long-copy");
    let path = dir.join("a.f32");
    let samples = ramp(2 * LONG, 1.0);
    write(&path, &samples);
    let (mut p, local) = probe();
    p.define(
        &format!(
            r#""view":"trace","channels":2,"sample_rate":44100,"path":{:?}"#,
            path.to_str().unwrap()
        ),
        vec![],
    );
    p.load(&local, false);
    let list = p.host.window_def(1).and_then(|t| t.find(40)).unwrap();
    let list = list.kind.as_element().unwrap().samples().unwrap();
    let (list, rate) = list.list_to_copy(48_000.0).expect("a list");
    assert_eq!(rate, 44_100.0);
    p.host.copy_from_list(&list, (1000, 100_000), rate).unwrap();
    p.pump(&local);
    let clip = &p.host.clipboard;
    assert_eq!(clip.blobs().len(), 1, "copied");
    assert_eq!(&clip.blobs()[0][..], &samples[2000..202_000]);
    let _ = std::fs::remove_dir_all(&dir);
}

/// **The spectrogram of a long file comes in tiles**, as a take's.
#[test]
fn a_long_spectrogram_comes_in_tiles() {
    let dir = dir("long-tiles");
    let path = dir.join("a.f32");
    write(&path, &ramp(LONG, 1.0));
    let (mut p, local) = probe();
    p.define(
        &format!(
            r#""view":"spectrogram","sample_rate":48000,"path":{:?}"#,
            path.to_str().unwrap()
        ),
        vec![],
    );
    assert_eq!(p.load(&local, false), None);
    assert!(!p.textures.is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}
