//! **The audio editor driven through its application, heard**: an editing
//! context and the application that holds its engine, as the GUI host runs
//! them, with every render carried out on the application's own threads and
//! every file it writes read back.
//!
//! The take is a file of a mono ramp, so every edit leaves samples that say
//! which frames are where: a cut, a paste, a mix, their undo and redo, a save
//! read back from the WAV it wrote, a write the disk refuses, and strokes
//! whose renders go when no entry names them. What is heard is read from the
//! files the list names, as the engine's reader reads them.

#![cfg(feature = "synth")]

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use clausters_app_engine::AppEngine;
use clausters_app_engine::app::{App, Ran};
use clausters_apps::editing::{Editing, MemberId};
use serde_json::{Value, json};

const SR: f64 = 48_000.0;
const FRAMES: usize = 100;
/// The window's picture, as the editor's `window` verb is told.
const PICTURE: i64 = 10;
const WINDOW: i64 = 900;

/// Sample `i` of the take: a ramp, so a frame says where it came from.
fn ramp(i: usize) -> f32 {
    i as f32 / FRAMES as f32
}

/// **The application and its context**, as the GUI host's application
/// thread holds them, with what the host would keep: the clipboard's
/// document.
struct Client {
    app: App,
    editing: Editing,
    /// The file the take is opened from, and the editor's working folder.
    take: String,
    work: std::path::PathBuf,
    member: MemberId,
    /// How long the take is.
    frames: usize,
    /// The clipboard document the host would hold.
    clipboard: Option<String>,
    /// What the window was told, as JSON.
    said: Vec<String>,
    next_token: u64,
    /// The ends that landed before they were waited for, by token.
    ended: std::collections::HashMap<u64, Result<Value, String>>,
}

impl Client {
    fn new(directory: &std::path::Path) -> Client {
        Client::over(directory, &(0..FRAMES).map(ramp).collect::<Vec<_>>())
    }

    /// The same, over a take of `samples`.
    fn over(directory: &std::path::Path, samples: &[f32]) -> Client {
        let take = directory.join("ramp.wav").to_string_lossy().into_owned();
        write(&take, samples);
        let work = directory.join("work");
        std::fs::create_dir(&work).unwrap();
        let (engine, _processed) = AppEngine::detached(SR as f32, 2);
        let app = App::new(Arc::new(Mutex::new(engine)));
        let mut editing = Editing::new();
        app.hold(&mut editing);
        Client {
            app,
            editing,
            take,
            work,
            member: 0,
            frames: samples.len(),
            clipboard: None,
            said: Vec::new(),
            next_token: 1,
            ended: Default::default(),
        }
    }

    fn call(&mut self, request: Value) -> Value {
        self.app.call(&mut self.editing, &request)
    }

    fn member(&mut self, call: Value) -> Value {
        let member = self.member;
        self.call(json!({"verb": "member", "member": member, "call": call}))
    }

    /// Open the take as a window would.
    fn open(&mut self) {
        self.open_wide(1);
    }

    /// The same, a take of `channels`.
    fn open_wide(&mut self, channels: u32) {
        let (take, work) = (self.take.clone(), self.work.to_str().unwrap().to_string());
        let opened = self.call(json!({"verb": "openAudio", "key": take, "path": take,
            "workspace": work, "frames": self.frames, "channels": channels, "rate": SR}));
        self.member = opened["member"].as_u64().expect("opened") as MemberId;
        self.member(json!({"verb": "sync", "window": WINDOW}));
        self.member(json!({"verb": "attach_view"}));
        self.member(json!({"verb": "window", "widget": PICTURE}));
        let opened = self.run(
            json!({"verb": "open", "empty": false, "window": true}),
            None,
        );
        assert!(opened.is_ok(), "{opened:?}");
    }

    /// **Starts an action** and answers its token: what it said so far is
    /// taken in, and it may still be waiting on a render.
    fn start(&mut self, action: Value, lease: Option<u64>) -> (u64, Ran) {
        let token = self.next_token;
        self.next_token += 1;
        let member = self.member;
        let ran = self
            .app
            .act(&mut self.editing, member, action, token, lease);
        self.take_in(&ran);
        (token, ran)
    }

    /// **The end of the action started under `token`**, the renders it
    /// handed to the application's threads waited for.
    fn end(&mut self, token: u64) -> Result<Value, String> {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            if let Some(end) = self.ended.remove(&token) {
                return end;
            }
            for ran in self.app.landed(&mut self.editing) {
                self.take_in(&ran);
                if let Some(end) = ran.end {
                    self.ended
                        .insert(ran.token, end.map_err(|raised| raised.message));
                }
            }
            assert!(Instant::now() < deadline, "the action never ended");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// **One action, carried out to its end.**
    fn run(&mut self, action: Value, lease: Option<u64>) -> Result<Value, String> {
        let (token, ran) = self.start(action, lease);
        match ran.end {
            Some(end) => end.map_err(|raised| raised.message),
            None => self.end(token),
        }
    }

    /// What a run said that the host keeps: the clipboard's document.
    fn take_in(&mut self, ran: &Ran) {
        for effect in &ran.effects {
            self.said.push(effect.to_string());
            if effect["kind"] == "clipboard" {
                self.clipboard = effect["document"].as_str().map(str::to_string);
            }
        }
    }

    /// The take as the edits left it: the list the window draws, read from
    /// the files it names.
    fn heard(&mut self) -> Vec<f32> {
        let list = self.member(json!({"verb": "segments"}));
        let mut heard = Vec::new();
        for part in list["parts"].as_array().unwrap() {
            let all = read(part["path"].as_str().unwrap());
            let start = part["start"].as_u64().unwrap() as usize;
            let frames = part["frames"].as_u64().unwrap() as usize;
            heard.extend_from_slice(&all[start..start + frames]);
        }
        heard
    }

    /// The same, interleaved, of a take that is `channels` wide: each part's
    /// channels of its file taken as its map says.
    fn heard_wide(&mut self, channels: usize) -> Vec<f32> {
        assert_eq!(self.binding()["channels"], channels, "as wide as it says");
        let list = self.member(json!({"verb": "segments"}));
        let mut heard = Vec::new();
        for part in list["parts"].as_array().unwrap() {
            let path = part["path"].as_str().unwrap();
            let all = read(path);
            let width = clausters_core::formats::pcm::Layout::open(path)
                .unwrap()
                .channels;
            let map: Vec<i64> = match part["channels"].as_array() {
                Some(map) => map.iter().map(|c| c.as_i64().unwrap()).collect(),
                None => (0..channels as i64).collect(),
            };
            assert_eq!(map.len(), channels, "a channel of the file for each");
            let start = part["start"].as_u64().unwrap() as usize;
            let frames = part["frames"].as_u64().unwrap() as usize;
            for frame in start..start + frames {
                heard.extend(map.iter().map(|&c| match usize::try_from(c) {
                    Ok(c) if c < width => all[frame * width + c],
                    _ => 0.0,
                }));
            }
        }
        heard
    }

    /// Whether the window was drawn again since `said` was cleared.
    fn published(&self) -> bool {
        self.said.iter().any(|e| e.contains("\"kind\":\"publish\""))
    }

    fn binding(&mut self) -> Value {
        self.member(json!({"verb": "binding"}))
    }

    /// A gesture on the window's picture.
    fn gesture(&mut self, seq: i64, tag: &str, values: &[Value]) -> Result<Value, String> {
        let mut args = vec![
            json!(PICTURE),
            json!(seq),
            json!(self.editing.version()),
            json!(tag),
        ];
        args.extend(values.iter().cloned());
        self.deliver(args)
    }

    /// A message from the window, by its verb.
    fn verb(&mut self, seq: i64, verb: &str) -> Result<Value, String> {
        let args = vec![
            json!(WINDOW),
            json!(seq),
            json!(self.editing.version()),
            json!(verb),
        ];
        self.deliver(args)
    }

    /// A press of the button `widget`.
    fn press(&mut self, seq: i64, widget: i64) -> Result<Value, String> {
        let version = json!(self.editing.version());
        self.deliver(vec![json!(widget), json!(seq), version, json!("click")])
    }

    /// The window comes back to the front.
    fn came_back(&mut self, seq: i64) {
        let version = json!(self.editing.version());
        let args = vec![
            json!(WINDOW),
            json!(seq),
            version,
            json!("activated"),
            json!(1),
        ];
        self.deliver(args).unwrap();
    }

    /// The path of the file in view.
    fn shown(&mut self) -> String {
        let path = self.binding()["file"]["path"].clone();
        path.as_str().unwrap_or_default().to_string()
    }

    /// **The action of one `/gui_event`**, its clipboard lease taken first,
    /// as the host's application thread does.
    fn event(&mut self, args: Vec<Value>) -> (Value, Option<u64>) {
        let (args, lease) = self.editing.exchange_event(args, Default::default());
        let action = json!({"verb": "event", "addr": "/gui_event",
            "args": args, "window": true});
        (action, lease)
    }

    fn deliver(&mut self, args: Vec<Value>) -> Result<Value, String> {
        let (action, lease) = self.event(args);
        self.run(action, lease)
    }

    fn paste(&mut self, seq: i64, tag: &str, at: f64) -> Result<Value, String> {
        let document = self.clipboard.clone().expect("something was copied");
        self.gesture(seq, tag, &[json!(at), json!("segments"), json!(document)])
    }

    fn save(&mut self, path: &str) -> Result<Value, String> {
        self.run(
            json!({"verb": "save", "request": {"path": path, "format": "float"}}),
            None,
        )
    }

    /// The window closed and its member let go of, as the host does.
    fn close(&mut self) {
        self.run(json!({"verb": "closed"}), None).unwrap();
        self.app.forget(&mut self.editing, self.member);
    }

    fn pending_cleanup(&mut self) -> usize {
        self.editing.resources().pending_releases().len()
    }

    /// How many renders of `what` the working folder holds.
    fn renders(&self, what: &str) -> usize {
        std::fs::read_dir(&self.work)
            .unwrap()
            .filter(|e| {
                e.as_ref()
                    .unwrap()
                    .file_name()
                    .to_string_lossy()
                    .ends_with(&format!("{what}.w64"))
            })
            .count()
    }
}

/// A mono float WAV of `samples`.
fn write(path: &str, samples: &[f32]) {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: SR as u32,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut w = hound::WavWriter::create(path, spec).unwrap();
    for &s in samples {
        w.write_sample(s).unwrap();
    }
    w.finalize().unwrap();
}

/// Every sample of the file at `path`, interleaved, whatever its container.
fn read(path: &str) -> Vec<f32> {
    let layout = clausters_core::formats::pcm::Layout::open(path).unwrap();
    let mut file = std::fs::File::open(path).unwrap();
    let (mut bytes, mut out) = (Vec::new(), Vec::new());
    clausters_core::formats::pcm::read_frames(
        &mut file,
        &layout,
        0,
        layout.frames as usize,
        &mut bytes,
        &mut out,
    )
    .unwrap();
    out
}

fn assert_close(heard: &[f32], expected: &[f32], what: &str) {
    assert_eq!(heard.len(), expected.len(), "{what}: length");
    for (i, (a, b)) in heard.iter().zip(expected).enumerate() {
        assert!((a - b).abs() < 1e-6, "{what}: frame {i} is {a}, not {b}");
    }
}

fn scratch(name: &str) -> std::path::PathBuf {
    let directory = std::env::temp_dir().join(format!(
        "clausters-app-{name}-{}-{}",
        std::process::id(),
        clausters_core::math::rng::entropy_seed()
    ));
    std::fs::create_dir(&directory).unwrap();
    directory
}

/// The take with frames `start..start + len` taken out.
fn without(start: usize, len: usize) -> Vec<f32> {
    (0..FRAMES)
        .filter(|i| !(start..start + len).contains(i))
        .map(ramp)
        .collect()
}

/// A stroke of one sample, `value`, at frame 10.
fn stroke(client: &mut Client, seq: i64, value: f64) {
    let drawn = client.gesture(
        seq,
        "draw",
        &[json!(0), json!(10), json!([value]), json!([0])],
    );
    assert!(drawn.is_ok(), "{drawn:?}");
}

/// **Cut, paste, mix, undo and redo, heard**: each edit's samples, the
/// history walking them back and forward, and a save read back from the
/// file it wrote.
#[test]
fn edited_samples_undo_redo_and_save_through_the_application() {
    let directory = scratch("coordinator");
    let mut client = Client::new(&directory);
    client.open();
    let original: Vec<f32> = (0..FRAMES).map(ramp).collect();
    assert_close(&client.heard(), &original, "opened");

    // cut 20 frames from 10: the clipboard holds them, the take loses them
    let cut = client.gesture(1, "copy_cut", &[json!(10.0), json!(20.0)]);
    assert!(cut.is_ok(), "{cut:?}");
    let after_cut = without(10, 20);
    assert_close(&client.heard(), &after_cut, "cut");
    assert_eq!(client.binding()["dirty"], true);

    // paste them back at frame 50 of what is left
    client.paste(2, "paste", 50.0).unwrap();
    let mut pasted = after_cut.clone();
    let block: Vec<f32> = (10..30).map(ramp).collect();
    pasted.splice(50..50, block.iter().copied());
    assert_close(&client.heard(), &pasted, "paste");

    // mix them over frames 0..20
    client.paste(3, "mix", 0.0).unwrap();
    let mut mixed = pasted.clone();
    for (i, v) in block.iter().enumerate() {
        mixed[i] += v;
    }
    assert_close(&client.heard(), &mixed, "mix");

    // undo walks the three back, redo forward again
    for expected in [&pasted, &after_cut, &original] {
        let undo = client.verb(4, "undo");
        assert!(undo.is_ok(), "{undo:?}");
        assert_close(&client.heard(), expected, "undo");
    }
    assert_eq!(client.binding()["dirty"], false, "back at what was opened");
    for expected in [&after_cut, &pasted, &mixed] {
        let redo = client.verb(5, "redo");
        assert!(redo.is_ok(), "{redo:?}");
        assert_close(&client.heard(), expected, "redo");
    }

    // a save writes what is heard, and the file holds it
    let path = directory.join("saved.wav");
    let saved = client.save(path.to_str().unwrap());
    assert!(saved.is_ok(), "{saved:?}");
    assert_eq!(client.binding()["dirty"], false);
    assert_close(&read(path.to_str().unwrap()), &mixed, "the saved file");
    let take = client.take.clone();
    assert_close(
        &read(&take),
        &original,
        "the file it was opened from is never written",
    );
    assert_eq!(
        client.pending_cleanup(),
        0,
        "every release was acknowledged"
    );
    std::fs::remove_dir_all(directory).unwrap();
}

/// **A write the disk refuses** keeps the file dirty and where it was; the
/// samples are untouched, the next save writes them, and an edit after the
/// save leaves it dirty until its undo brings back the written revision.
#[test]
fn a_refused_save_keeps_the_file_dirty_and_a_retry_writes_it() {
    let directory = scratch("refused");
    let mut client = Client::new(&directory);
    client.open();
    client
        .gesture(1, "delete", &[json!(10.0), json!(20.0)])
        .unwrap();
    // a folder that is not there refuses the write
    let folder = directory.join("not-yet");
    let path = folder.join("full.wav").to_str().unwrap().to_string();
    assert!(client.save(&path).is_err(), "the refusal is raised");
    let binding = client.binding();
    assert_eq!(binding["dirty"], true);
    assert_eq!(
        binding["file"]["path"],
        client.take.as_str(),
        "the target did not move"
    );
    assert!(!std::path::Path::new(&path).exists());
    assert_close(&client.heard(), &without(10, 20), "nothing was lost");

    std::fs::create_dir(&folder).unwrap();
    let saved = client.save(&path);
    assert!(saved.is_ok(), "{saved:?}");
    assert_eq!(client.binding()["dirty"], false);
    assert_eq!(client.binding()["file"]["path"], path.as_str());

    client
        .gesture(2, "delete", &[json!(0.0), json!(10.0)])
        .unwrap();
    assert_eq!(client.binding()["dirty"], true);
    client.verb(3, "undo").unwrap();
    assert_eq!(client.binding()["dirty"], false, "the written revision");
    assert_close(&client.heard(), &without(10, 20), "undo to the saved take");
    std::fs::remove_dir_all(directory).unwrap();
}

/// **A stroke is a render, and it goes when no entry names it**: three
/// strokes are three files of the working folder, an undo and a redo name
/// them again, and an edit after an undo lets the stroke it replaced go.
#[test]
fn strokes_are_renders_and_one_no_entry_names_is_deleted() {
    let directory = scratch("strokes");
    let mut client = Client::new(&directory);
    client.open();
    stroke(&mut client, 1, 0.5);
    stroke(&mut client, 2, 0.25);
    stroke(&mut client, 3, 0.75);
    assert_eq!(client.renders("stroke"), 3, "a file each");
    let at = |client: &mut Client| client.heard()[10];
    assert_eq!(at(&mut client), 0.75);
    client.verb(4, "undo").unwrap();
    assert_eq!(at(&mut client), 0.25);
    client.verb(5, "undo").unwrap();
    assert_eq!(at(&mut client), 0.5);
    client.verb(6, "redo").unwrap();
    assert_eq!(at(&mut client), 0.25, "the render, named again");
    stroke(&mut client, 7, 0.125);
    assert_eq!(at(&mut client), 0.125);
    assert_eq!(
        client.renders("stroke"),
        3,
        "the redo's stroke went, this one came"
    );
    for seq in 8..11 {
        client.verb(seq, "undo").unwrap();
    }
    assert_close(
        &client.heard(),
        &(0..FRAMES).map(ramp).collect::<Vec<_>>(),
        "the take",
    );
    assert_eq!(client.pending_cleanup(), 0);
    std::fs::remove_dir_all(directory).unwrap();
}

/// **A copy keeps the render it names**: a span of a stroke copied, the
/// stroke undone and replaced, and its render is still there for the paste,
/// which hears it.
#[test]
fn a_render_the_clipboard_names_outlives_the_entry_that_made_it() {
    let directory = scratch("clipboard");
    let mut client = Client::new(&directory);
    client.open();
    stroke(&mut client, 1, 0.5);
    let copied = client.gesture(2, "copy", &[json!(10.0), json!(1.0)]);
    assert!(copied.is_ok(), "{copied:?}");
    assert!(client.clipboard.is_some(), "a copy");
    client.verb(3, "undo").unwrap();
    let other = client.gesture(4, "draw", &[json!(0), json!(20), json!([0.25]), json!([0])]);
    assert!(other.is_ok(), "{other:?}");
    assert_eq!(
        client.renders("stroke"),
        2,
        "the undone stroke is kept for the clipboard"
    );
    client.paste(5, "paste", 0.0).unwrap();
    assert_eq!(client.heard()[0], 0.5, "the copy, heard");
    std::fs::remove_dir_all(directory).unwrap();
}

/// **Two renders over two files at once, landing in either order**: a
/// stroke in each of two editors hands its render to a thread of its own,
/// both run together, and each file hears its own stroke.
#[test]
fn two_renders_over_two_files_land_in_either_order() {
    let directory = scratch("two-renders");
    let mut client = Client::new(&directory);
    client.open();
    let first = client.member;
    // a second editor, over a file of its own
    let other = directory.join("other.wav").to_string_lossy().into_owned();
    std::fs::copy(&client.take, &other).unwrap();
    let work = directory.join("other-work");
    std::fs::create_dir(&work).unwrap();
    client.take = other;
    client.work = work;
    client.open();
    let second = client.member;
    assert_ne!(first, second);

    // each stroke handed to its render, neither waited for yet
    let mut held = Vec::new();
    for (seq, (member, value)) in [(first, 0.5), (second, 0.25)].into_iter().enumerate() {
        client.member = member;
        let version = client.editing.version();
        let (action, lease) = client.event(vec![
            json!(PICTURE),
            json!(seq + 1),
            json!(version),
            json!("draw"),
            json!(0),
            json!(10),
            json!([value]),
            json!([0]),
        ]);
        let (token, ran) = client.start(action, lease);
        assert!(ran.end.is_none(), "the stroke waits on its render");
        held.push((member, token));
    }
    for (member, token) in held {
        client.member = member;
        let ended = client.end(token);
        assert!(ended.is_ok(), "{ended:?}");
    }
    for (member, value) in [(first, 0.5), (second, 0.25)] {
        client.member = member;
        let heard = client.heard();
        assert_eq!(heard[10], value, "each file hears its own stroke");
        assert_eq!(heard[9], ramp(9));
        assert_eq!(client.binding()["dirty"], true);
    }
    assert_eq!(client.pending_cleanup(), 0);
    std::fs::remove_dir_all(directory).unwrap();
}

/// A second editor, over a file of its own whose samples are the take's
/// negated, in a working folder of its own; answers both members.
fn beside(client: &mut Client, directory: &std::path::Path) -> (MemberId, MemberId) {
    let first = client.member;
    let other = directory.join("other.wav").to_string_lossy().into_owned();
    write(&other, &(0..FRAMES).map(|i| -ramp(i)).collect::<Vec<_>>());
    client.take = other;
    client.work = directory.join("other-work");
    std::fs::create_dir(&client.work).unwrap();
    client.open();
    (first, client.member)
}

/// **A take goes on reading what was pasted into it** when the file it was
/// copied from is saved over: the paste names the samples that were copied,
/// not whatever is at that path next.
#[test]
fn a_paste_keeps_its_samples_when_the_file_it_came_from_is_saved_over() {
    let directory = scratch("paste-save");
    let mut client = Client::new(&directory);
    client.open();
    let take = client.take.clone();
    let (first, second) = beside(&mut client, &directory);
    client.member = first;
    client
        .gesture(1, "copy", &[json!(50.0), json!(20.0)])
        .unwrap();
    client.member = second;
    client.paste(2, "paste", 0.0).unwrap();
    let pasted: Vec<f32> = (50..70)
        .map(ramp)
        .chain((0..FRAMES).map(|i| -ramp(i)))
        .collect();
    assert_close(&client.heard(), &pasted, "the paste");
    // the first file loses its start and is saved where it was
    client.member = first;
    client
        .gesture(3, "delete", &[json!(0.0), json!(60.0)])
        .unwrap();
    client.save(&take).unwrap();
    assert_close(&read(&take), &without(0, 60), "the file saved over");
    client.member = second;
    assert_close(&client.heard(), &pasted, "the paste after the save");
    // a copy made after the save reads what the take holds now
    client.member = first;
    client
        .gesture(4, "copy", &[json!(0.0), json!(10.0)])
        .unwrap();
    client.member = second;
    client.paste(5, "paste", 0.0).unwrap();
    let pasted: Vec<f32> = (60..70).map(ramp).chain(pasted).collect();
    assert_close(&client.heard(), &pasted, "a paste after the save");
    // the other take's own file is not one to save over
    client.member = first;
    let held = directory.join("./other.wav");
    let refused = client.save(held.to_str().unwrap()).unwrap_err();
    assert!(refused.contains("open in another window"), "{refused}");
    client.member = second;
    let out = directory.join("out.wav").to_string_lossy().into_owned();
    client.save(&out).unwrap();
    assert_close(&read(&out), &pasted, "the take saved");
    std::fs::remove_dir_all(directory).unwrap();
}

/// **A render another take reads stays when the file that made it closes**,
/// and goes when the last take that reads it does.
#[test]
fn a_render_pasted_into_another_take_outlives_the_file_that_made_it() {
    let directory = scratch("paste-close");
    let mut client = Client::new(&directory);
    client.open();
    let made = client.work.clone();
    let (first, second) = beside(&mut client, &directory);
    client.member = first;
    stroke(&mut client, 1, 0.5);
    client
        .gesture(2, "copy", &[json!(10.0), json!(1.0)])
        .unwrap();
    client.member = second;
    client.paste(3, "paste", 0.0).unwrap();
    client.member = first;
    client.close();
    client.member = second;
    assert_eq!(client.heard()[0], 0.5, "the render is there still");
    assert!(client.editing.reads_under(&made));
    // the clipboard names the render too: another copy takes its place
    client
        .gesture(4, "copy", &[json!(5.0), json!(1.0)])
        .unwrap();
    client.close();
    assert!(!client.editing.reads_under(&made));
    std::fs::remove_dir_all(directory).unwrap();
}

/// The same between two files of one window: the render goes when the last of
/// them that reads it closes.
#[test]
fn a_render_goes_with_the_last_file_of_the_window_that_reads_it() {
    let directory = scratch("paste-rows");
    let mut client = Client::new(&directory);
    client.open();
    stroke(&mut client, 1, 0.5);
    client
        .gesture(2, "copy", &[json!(10.0), json!(1.0)])
        .unwrap();
    let other = directory.join("other.wav").to_string_lossy().into_owned();
    write(&other, &[0.0; FRAMES]);
    let call = |client: &mut Client, call: Value| {
        client
            .run(json!({"verb": "verb", "call": call, "window": true}), None)
            .unwrap()
    };
    client
        .run(json!({"verb": "openFile", "paths": [other]}), None)
        .unwrap();
    client.paste(3, "paste", 0.0).unwrap();
    assert_eq!(client.heard().len(), FRAMES + 1);
    // the file that made the render closes, another copy on the clipboard
    client
        .gesture(4, "copy", &[json!(5.0), json!(1.0)])
        .unwrap();
    call(&mut client, json!({"verb": "close_file", "index": 0}));
    assert_eq!(client.renders("stroke"), 1);
    assert_eq!(client.heard()[0], 0.5, "the render is there still");
    call(&mut client, json!({"verb": "close_file", "index": 0}));
    assert_eq!(client.renders("stroke"), 0, "and goes with it");
    std::fs::remove_dir_all(directory).unwrap();
}

/// **A stereo copy pasted into a mono take is mixed**, rendered by the
/// application's threads: each frame of what is put in is the average of
/// the two channels it was copied from.
#[test]
fn a_stereo_copy_pasted_into_a_mono_take_is_its_average() {
    use clausters_document::clipboard::{Clipboard, SegmentPart};
    let directory = scratch("fitted");
    let mut client = Client::new(&directory);
    client.open();
    let stereo = directory.join("stereo.wav").to_string_lossy().into_owned();
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: SR as u32,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut w = hound::WavWriter::create(&stereo, spec).unwrap();
    for i in 0..FRAMES {
        w.write_sample(ramp(i)).unwrap();
        w.write_sample(0.5f32).unwrap();
    }
    w.finalize().unwrap();
    let part = SegmentPart {
        path: stereo,
        start: 0,
        frames: 10,
        fade_in: 0,
        fade_out: 0,
        fade_in_shape: Default::default(),
        fade_out_shape: Default::default(),
        channels: None,
        source_channels: 2,
        source_frames: FRAMES as u64,
        source_rate: SR,
    };
    client.clipboard = Some(Clipboard::segments(2, SR, vec![part]).to_json());
    client.paste(1, "paste", 50.0).unwrap();
    let mut expected: Vec<f32> = (0..50).map(ramp).collect();
    expected.extend((0..10).map(|i| (ramp(i) + 0.5) / 2.0));
    expected.extend((50..FRAMES).map(ramp));
    assert_close(&client.heard(), &expected, "mixed in");
    let _ = std::fs::remove_dir_all(&directory);
}

/// A mono 16-bit AIFF of `samples`: a container a part does not read in
/// place, decoded the way a compressed file is.
fn write_aiff(path: &str, samples: &[f32]) {
    let data: Vec<u8> = samples
        .iter()
        .flat_map(|&x| ((x * 32767.0).round() as i16).to_be_bytes())
        .collect();
    let mut comm = Vec::new();
    comm.extend_from_slice(&1u16.to_be_bytes());
    comm.extend_from_slice(&(samples.len() as u32).to_be_bytes());
    comm.extend_from_slice(&16u16.to_be_bytes());
    // 48000 as an 80-bit extended float
    comm.extend_from_slice(&[0x40, 0x0E, 0xBB, 0x80, 0, 0, 0, 0, 0, 0]);
    let mut body = b"AIFF".to_vec();
    body.extend_from_slice(b"COMM");
    body.extend_from_slice(&(comm.len() as u32).to_be_bytes());
    body.extend_from_slice(&comm);
    body.extend_from_slice(b"SSND");
    body.extend_from_slice(&(data.len() as u32 + 8).to_be_bytes());
    body.extend_from_slice(&[0; 8]);
    body.extend_from_slice(&data);
    let mut file = b"FORM".to_vec();
    file.extend_from_slice(&(body.len() as u32).to_be_bytes());
    file.extend_from_slice(&body);
    std::fs::write(path, file).unwrap();
}

/// **A file a part cannot read in place is decoded when it opens**, by the
/// application's threads into its working folder, and the take is heard
/// from the decoded copy; the file opened is left as it was.
#[test]
fn a_file_not_read_in_place_is_decoded_and_heard() {
    let directory = scratch("decoded");
    let mut client = Client::new(&directory);
    let aiff = directory.join("ramp.aiff").to_string_lossy().into_owned();
    write_aiff(&aiff, &(0..FRAMES).map(ramp).collect::<Vec<_>>());
    let before = std::fs::read(&aiff).unwrap();
    let info = clausters_app_engine::probe_audio(&aiff).unwrap();
    assert_eq!((info.frames, info.channels), (FRAMES as u64, 1));
    let work = client.work.to_str().unwrap().to_string();
    let opened = client.call(json!({"verb": "openAudio", "key": aiff, "path": aiff,
        "workspace": work, "frames": info.frames, "channels": info.channels,
        "rate": info.sample_rate, "codec": info.codec}));
    client.member = opened["member"].as_u64().expect("opened") as MemberId;
    client.member(json!({"verb": "sync", "window": WINDOW}));
    client.member(json!({"verb": "attach_view"}));
    client.member(json!({"verb": "window", "widget": PICTURE}));
    let ran = client.run(
        json!({"verb": "open", "empty": false, "window": true}),
        None,
    );
    assert!(ran.is_ok(), "{ran:?}");
    let heard = client.heard();
    assert_eq!(heard.len(), FRAMES);
    for (i, h) in heard.iter().enumerate() {
        assert!(
            (h - ramp(i)).abs() < 1e-4,
            "frame {i} is {h}, not {}",
            ramp(i)
        );
    }
    assert_eq!(
        client.renders("decoded"),
        1,
        "the decoded copy is the working folder's"
    );
    assert_eq!(
        std::fs::read(&aiff).unwrap(),
        before,
        "the file opened is untouched"
    );
    let _ = std::fs::remove_dir_all(&directory);
}

/// **A save is called off like any render**: the window's call-off while
/// the take is being written stops the render, the file is as it was and
/// still dirty in the window, and nothing of the render is left behind.
#[test]
fn a_save_called_off_leaves_the_file_as_it_was() {
    let directory = scratch("calledoff");
    let mut client = Client::new(&directory);
    client.open();
    client
        .gesture(1, "delete", &[json!(10.0), json!(20.0)])
        .unwrap();
    let before = std::fs::read(&client.take).unwrap();
    let (token, ran) = client.start(
        json!({"verb": "save", "request": {"path": null, "format": "float"}}),
        None,
    );
    assert!(ran.end.is_none(), "the save is a render on its way");
    client.verb(2, "call_off").unwrap();
    assert_eq!(client.end(token), Err("called off".into()));
    assert_eq!(
        std::fs::read(&client.take).unwrap(),
        before,
        "the file as it was"
    );
    assert_eq!(client.binding()["dirty"], true);
    let partial = std::fs::read_dir(&client.work)
        .unwrap()
        .filter_map(Result::ok)
        .any(|e| e.file_name().to_string_lossy().ends_with(".saving"));
    assert!(!partial, "nothing of the render left");
    std::fs::remove_dir_all(directory).unwrap();
}

/// **Analyze measures the take as it is**: its statistics come back with
/// the action and stay with the file while the take is that revision, the
/// document left as it was; an edit makes them the statistics of what the
/// take was, which the file's info no longer shows.
#[test]
fn analyze_measures_the_take_as_it_is() {
    let directory = scratch("analyze");
    let mut client = Client::new(&directory);
    client.open();
    let version = client.editing.version();
    let analyzed = client.run(json!({"verb": "analyze"}), None).unwrap();
    let statistics = &analyzed["destination"]["statistics"];
    assert_eq!(statistics["frames"], FRAMES as u64);
    let peak = (0..FRAMES).map(ramp).fold(0.0f32, |m, x| m.max(x.abs()));
    let read = statistics["channels"][0]["peak"].as_f64().unwrap();
    assert!(
        (read - f64::from(peak)).abs() < 1e-6,
        "{read} against {peak}"
    );
    assert_eq!(client.editing.version(), version, "a measure is no edit");
    let info = client.member(json!({"verb": "file_info"}));
    assert_eq!(info["container"], "WAV");
    assert_eq!(info["frames"], FRAMES as u64);
    assert_eq!(info["statistics"]["frames"], FRAMES as u64);
    stroke(&mut client, 1, 0.5);
    let info = client.member(json!({"verb": "file_info"}));
    assert!(info["statistics"].is_null(), "of what the take was: {info}");
}

/// **A region of the spectrum is a sound of its own**: measured it is the
/// tone it holds, cut it leaves the other and no time goes with it, and its
/// copy mixed back where it was leaves the take as it was. Its file goes when
/// another region is rendered over it, unless a copy names it.
#[test]
fn a_region_of_a_spectrum_is_measured_cut_and_mixed_back() {
    let directory = scratch("region");
    let tone = |i: usize, hz: f64| (std::f64::consts::TAU * hz * i as f64 / SR).sin();
    let take: Vec<f32> = (0..48_000)
        .map(|i| (0.5 * tone(i, 1_000.0) + 0.25 * tone(i, 5_000.0)) as f32)
        .collect();
    let mut client = Client::over(&directory, &take);
    client.open();
    let version = client.editing.version();
    let select = |client: &mut Client, from: f64, to: f64| {
        let call = json!({"verb": "select_region", "start": from, "end": to,
            "low": 4_000.0, "high": 6_000.0});
        client
            .run(json!({"verb": "verb", "call": call}), None)
            .unwrap();
    };
    let alone = |client: &Client| {
        let files = std::fs::read_dir(&client.work).unwrap();
        let names = files.map(|f| f.unwrap().file_name().to_string_lossy().into_owned());
        let (mut alone, mut left) = (0, 0);
        for name in names {
            alone += usize::from(name.contains("-alone-") && name.ends_with(".w64"));
            left += usize::from(name.contains("-context-") || name.ends_with(".json"));
        }
        assert_eq!(left, 0, "what only the render reads goes with it");
        alone
    };
    let measure = |client: &mut Client| {
        let measured = client.run(json!({"verb": "measureRegion"}), None);
        measured.map(|m| m["destination"]["statistics"]["channels"][0].clone())
    };
    assert!(
        measure(&mut client).is_err(),
        "there is no region to measure"
    );

    select(&mut client, 0.3, 0.7);
    let read = measure(&mut client).unwrap();
    let decibels = |value: &Value, of: f64| 20.0 * (value.as_f64().unwrap() / of).log10();
    let level = decibels(&read["rms"], 0.25 / 2f64.sqrt());
    assert!(level.abs() < 0.3, "the tone is {level} dB from its level");
    let energy = decibels(&read["energy"], 0.25 * 0.25 / 2.0 * 0.4) / 2.0;
    assert!(energy.abs() < 0.3, "and {energy} dB from its energy");
    assert_eq!(client.editing.version(), version, "a measure is no edit");
    let said = client.member(json!({"verb": "region"}));
    assert_eq!(said["region"]["statistics"]["channels"][0], read);
    // another region has none until it is measured, and takes the file's place
    select(&mut client, 0.4, 0.6);
    let said = client.member(json!({"verb": "region"}));
    assert!(said["region"]["statistics"].is_null(), "{said}");
    measure(&mut client).unwrap();
    assert_eq!(alone(&client), 1);

    let (from, frames) = (json!(19_200.0), json!(9_600.0));
    client.gesture(1, "copy_cut", &[from, frames]).unwrap();
    let cut = client.heard();
    assert_eq!(cut.len(), take.len(), "no time goes with it");
    let middle = 20_000..28_000;
    let left = middle.clone().map(|i| {
        let off = f64::from(cut[i]) - 0.5 * tone(i, 1_000.0);
        off.abs()
    });
    let left = left.fold(0.0, f64::max);
    assert!(left < 0.002, "the other tone is left alone: {left}");
    client.paste(2, "mix", 19_200.0).unwrap();
    let whole = client.heard();
    let off = whole.iter().zip(&take).map(|(a, b)| (a - b).abs());
    let off = off.fold(0.0, f32::max);
    assert!(off < 1e-4, "the two add up to the take: {off}");
    client.verb(3, "undo").unwrap();
    client.verb(4, "undo").unwrap();
    assert_close(&client.heard(), &take, "undone");
    select(&mut client, 0.1, 0.2);
    measure(&mut client).unwrap();
    assert_eq!(alone(&client), 2, "the copy's file is still named");
    std::fs::remove_dir_all(directory).unwrap();
}

/// **A region heard alone is rendered as it is selected**, by the run that
/// selects it or edits it; turned off, the next one selected is not
/// rendered.
#[test]
fn a_region_heard_alone_is_rendered_as_it_is_selected() {
    let directory = scratch("hear");
    let take: Vec<f32> = (0..24_000).map(|i| ((i * 7) % 97) as f32 / 970.0).collect();
    let mut client = Client::over(&directory, &take);
    client.open();
    let run = |client: &mut Client, call: Value| {
        let ran = client.run(json!({"verb": "verb", "call": call}), None);
        ran.unwrap()["reason"].clone()
    };
    let rendered = |client: &mut Client| {
        let said = client.member(json!({"verb": "region"}));
        !said["region"]["statistics"].is_null()
    };
    let hear = |on: bool| json!({"verb": "hear_region", "on": on});
    assert!(run(&mut client, hear(true)).is_string(), "no region");
    let select = |from: f64| {
        json!({"verb": "select_region", "start": from, "end": from + 0.1,
        "low": 1_000.0, "high": 3_000.0})
    };
    run(&mut client, select(0.1));
    assert!(!rendered(&mut client));
    assert!(run(&mut client, hear(true)).is_null());
    assert!(rendered(&mut client));
    run(&mut client, select(0.2));
    assert!(rendered(&mut client));
    // an edit under it is another sound
    client
        .run(
            json!({"verb": "act", "call": {"verb": "spectral_attenuate", "db": 6}}),
            None,
        )
        .unwrap();
    assert!(rendered(&mut client));
    // an undo puts back the region the edit was made over, rendered again
    client.verb(1, "undo").unwrap();
    assert!(!client.member(json!({"verb": "region"}))["region"].is_null());
    assert!(rendered(&mut client));
    run(&mut client, hear(false));
    run(&mut client, select(0.3));
    assert!(!rendered(&mut client));
    std::fs::remove_dir_all(directory).unwrap();
}

/// **Files moved while they are open**, the window told as it comes back: it
/// asks about them together. Ignored, each is looked at and closed like any
/// other, the next one in view gone too or not.
#[test]
fn files_moved_on_the_disk_are_ignored_and_closed() {
    let directory = scratch("moved");
    let (mut client, ids) = with_files_moved(&directory);
    let asked = client.said.concat();
    assert!(
        asked.contains("ramp.wav") && asked.contains("c.wav"),
        "{asked}"
    );
    client.press(8, ids["gone:cancel"]).unwrap();
    // it goes on being edited, from what it held
    assert!(client.shown().ends_with("c.wav"));
    client
        .gesture(20, "reverse", &[json!(0.0), json!(10.0)])
        .unwrap();
    assert_close(&client.heard(), &[0.25; FRAMES], "a take of one value");
    client.verb(21, "undo").unwrap();
    let verb = |client: &mut Client, call: Value| {
        client.run(json!({"verb": "verb", "call": call, "window": true}), None)
    };
    verb(&mut client, json!({"verb": "focus_file", "index": 1})).unwrap();
    assert!(client.shown().ends_with("b.wav"));
    // the one in view, by the menu, with changes in none
    client.said.clear();
    client.verb(9, "close_file").unwrap();
    assert!(client.shown().ends_with("ramp.wav"));
    assert!(
        client.said.concat().contains("publish"),
        "the window is drawn"
    );
    verb(&mut client, json!({"verb": "close_file", "index": 1})).unwrap();
    client.verb(10, "close_file").unwrap();
    assert_eq!(client.binding()["empty"], true);
    std::fs::remove_dir_all(directory).unwrap();
}

/// **Files moved while they are open, saved again**: one with nothing
/// unsaved as it was, byte for byte, and one with changes as its take is now,
/// whose undo still has what it was opened from.
#[test]
fn files_moved_on_the_disk_are_saved_again_where_they_were() {
    let directory = scratch("moved-saved");
    let (mut client, ids) = with_files_moved(&directory);
    let held = std::fs::read(directory.join("away/b.wav")).unwrap();
    client.press(8, ids["gone:ok"]).unwrap();
    assert_eq!(std::fs::read(directory.join("in/b.wav")).unwrap(), held);
    assert_eq!(std::fs::read(directory.join("in/c.wav")).unwrap(), held);
    assert_close(
        &read(directory.join("in/ramp.wav").to_str().unwrap()),
        &without(0, 10),
        "the take with its cut",
    );
    assert!(client.shown().ends_with("c.wav"), "what was in view");
    let verb = |client: &mut Client, call: Value| {
        client.run(json!({"verb": "verb", "call": call, "window": true}), None)
    };
    verb(&mut client, json!({"verb": "focus_file", "index": 0})).unwrap();
    assert_eq!(client.binding()["dirty"], false);
    client.verb(9, "undo").unwrap();
    assert_close(
        &client.heard(),
        &(0..FRAMES).map(ramp).collect::<Vec<_>>(),
        "undone",
    );
    // nothing left to say of any
    client.said.clear();
    client.came_back(10);
    assert!(
        !client.said.concat().contains("no longer"),
        "{:?}",
        client.said
    );
    std::fs::remove_dir_all(directory).unwrap();
}

/// Three files open in a window with its dialogs, the first with a cut, their
/// folder moved, and the window told it came back: it asks.
fn with_files_moved(
    directory: &std::path::Path,
) -> (Client, std::collections::BTreeMap<String, i64>) {
    let folder = directory.join("in");
    std::fs::create_dir(&folder).unwrap();
    let mut client = Client::new(directory);
    let first = folder.join("ramp.wav");
    std::fs::rename(&client.take, &first).unwrap();
    client.take = first.to_string_lossy().into_owned();
    client.open();
    let ids: std::collections::BTreeMap<String, i64> = clausters_apps::audio::dialogs::names()
        .into_iter()
        .zip(400..)
        .collect();
    client.member(json!({"verb": "window", "widget": PICTURE, "dialogs": ids, "filesWidget": 14}));
    client
        .gesture(1, "delete", &[json!(0.0), json!(10.0)])
        .unwrap();
    for name in ["b.wav", "c.wav"] {
        let other = folder.join(name).to_string_lossy().into_owned();
        write(&other, &[0.25; FRAMES]);
        client
            .run(json!({"verb": "openFile", "paths": [other]}), None)
            .unwrap();
    }
    std::fs::rename(&folder, directory.join("away")).unwrap();
    client.said.clear();
    client.came_back(7);
    (client, ids)
}

/// **A take given other channels is heard as its matrix says**: swapped with
/// nothing rendered, averaged into one, spread over three, each one step that
/// an undo takes back with the width there was, and saved as wide as it is.
#[test]
fn a_takes_channels_are_swapped_averaged_and_spread() {
    let directory = scratch("channels");
    let mut client = Client::new(&directory);
    let take = client.take.clone();
    let mut w = hound::WavWriter::create(
        &take,
        hound::WavSpec {
            channels: 2,
            sample_rate: SR as u32,
            bits_per_sample: 32,
            sample_format: hound::SampleFormat::Float,
        },
    )
    .unwrap();
    for i in 0..FRAMES {
        w.write_sample(ramp(i)).unwrap();
        w.write_sample(0.5f32).unwrap();
    }
    w.finalize().unwrap();
    client.open_wide(2);
    let wide = |rows: &[&dyn Fn(usize) -> f32]| -> Vec<f32> {
        (0..FRAMES)
            .flat_map(|i| rows.iter().map(move |row| row(i)))
            .collect()
    };
    let half = |_: usize| 0.5f32;
    let mean = |i: usize| (ramp(i) + 0.5) / 2.0;
    let stereo = wide(&[&ramp, &half]);
    let swapped = wide(&[&half, &ramp]);
    let mono = wide(&[&mean]);

    client.said.clear();
    client.verb(1, "swap_channels").unwrap();
    assert_close(&client.heard_wide(2), &swapped, "swapped");
    assert_eq!(client.renders("remixed-0"), 0, "nothing is rendered");
    assert!(client.published(), "the rows are drawn again");

    client.said.clear();
    client.verb(2, "to_mono").unwrap();
    assert_close(&client.heard_wide(1), &mono, "one channel");
    assert!(client.published(), "one row");
    assert!(client.verb(3, "to_mono").is_ok(), "refused in its answer");
    assert_close(&client.heard_wide(1), &mono, "mono already");

    client.said.clear();
    client.verb(4, "undo").unwrap();
    assert_close(&client.heard_wide(2), &swapped, "two again");
    assert!(client.published(), "two rows again");
    client.verb(5, "undo").unwrap();
    assert_close(&client.heard_wide(2), &stereo, "as it was opened");
    assert_eq!(client.binding()["dirty"], false);

    // a script's matrix: a channel for each one of the result, or its gains
    let act = |matrix: Value| json!({"verb": "act", "call": {"verb": "channel_matrix", "matrix": matrix}});
    client.run(act(json!([1, -1, 0])), None).unwrap();
    let silence = |_: usize| 0.0f32;
    assert_close(
        &client.heard_wide(3),
        &wide(&[&half, &silence, &ramp]),
        "three, one silent",
    );
    client
        .run(act(json!([[0.0, 0.0, 0.5], [1.0]])), None)
        .unwrap();
    let quieter = |i: usize| ramp(i) * 0.5;
    let spread = wide(&[&quieter, &half]);
    assert_close(&client.heard_wide(2), &spread, "gains");
    // an edit after it is of the channels there are
    client.gesture(6, "cut", &[json!(0), json!(10)]).unwrap();
    assert_close(&client.heard_wide(2), &spread[20..], "cut");

    let path = directory.join("saved.wav").to_string_lossy().into_owned();
    client.verb(7, "to_mono").unwrap();
    let one = client.heard_wide(1);
    client.save(&path).unwrap();
    let layout = clausters_core::formats::pcm::Layout::open(&path).unwrap();
    assert_eq!(layout.channels, 1, "saved as wide as it is");
    assert_close(&read(&path), &one, "the file saved");
    assert_close(&client.heard_wide(1), &one, "after the save");
    client.verb(8, "undo").unwrap();
    assert_close(&client.heard_wide(2), &spread[20..], "undone past a save");
    let _ = std::fs::remove_dir_all(&directory);
}

/// A sine of `hz` at `rate`, `amplitude` loud.
fn tone(hz: f64, rate: f64, frames: usize, amplitude: f64) -> Vec<f32> {
    (0..frames)
        .map(|i| (amplitude * (std::f64::consts::TAU * hz * i as f64 / rate).sin()) as f32)
        .collect()
}

/// The largest difference of two signals, but for `edge` frames at each end.
fn differ(heard: &[f32], expected: &[f32], edge: usize) -> f32 {
    assert_eq!(heard.len(), expected.len(), "as long");
    (edge..heard.len() - edge)
        .map(|i| (heard[i] - expected[i]).abs())
        .fold(0.0, f32::max)
}

/// The rate, the depth and the frames of the file at `path`.
fn shape(path: &str) -> (u32, String, u64) {
    let layout = clausters_core::formats::pcm::Layout::open(path).unwrap();
    let depth = layout.encoding.name().to_string();
    (layout.sample_rate as u32, depth, layout.frames)
}

/// **A take resampled is the same sound at another rate**, one step that an
/// undo takes back: what is placed in it stays at its instant, and a save
/// writes the rate it is at.
#[test]
fn a_take_is_resampled_heard_undone_and_saved() {
    const LONG: usize = 24_000;
    let directory = scratch("resample");
    let mut client = Client::new(&directory);
    let take = client.take.clone();
    let opened = tone(1_000.0, SR, LONG, 0.4);
    write(&take, &opened);
    client.frames = LONG;
    client.open_wide(1);
    let act = |call: Value| json!({"verb": "act", "call": call, "window": true});
    let markers = json!({"verb": "setmarkers", "markers": [[0.25, "half", null]]});
    client.run(act(markers), None).unwrap();
    client
        .gesture(1, "selection", &[json!(12_000), json!(6_000), json!(true)])
        .unwrap();
    let shown = client.binding();
    assert_eq!(shown["span"], json!([0.25, 0.375]));

    client.said.clear();
    client
        .run(act(json!({"verb": "resample", "rate": 44_100})), None)
        .unwrap();
    assert!(client.published(), "the ruler and the status bar are new");
    let made = tone(1_000.0, 44_100.0, 22_050, 0.4);
    assert!(differ(&client.heard_wide(1), &made, 500) < 2e-6);
    let after = client.binding();
    assert_eq!(after["rate"], 44_100.0);
    assert_eq!(after["frames"], 22_050);
    for i in 0..2 {
        let at = |of: &Value| of["span"][i].as_f64().unwrap();
        let moved = (at(&after) - at(&shown)).abs() * 44_100.0;
        assert!(moved <= 0.501, "selected at the same instants: {moved}");
    }

    // an edit after it counts at the new rate, over what the last one left
    client.gesture(2, "cut", &[json!(0), json!(2_205)]).unwrap();
    assert!(differ(&client.heard_wide(1), &made[2_205..], 500) < 2e-6);
    client.verb(3, "undo").unwrap();
    client.said.clear();
    client.verb(4, "undo").unwrap();
    assert!(client.published(), "the ruler of the rate there was");
    let told = client
        .said
        .iter()
        .filter(|e| e.contains("view_len"))
        .count();
    assert_eq!(told, 1, "where the view is, in the frames there were");
    assert_close(&client.heard_wide(1), &opened, "as it was opened");
    assert_eq!(client.binding()["rate"], SR);
    client.verb(5, "redo").unwrap();
    assert!(differ(&client.heard_wide(1), &made, 500) < 2e-6);

    let path = directory.join("saved.wav").to_string_lossy().into_owned();
    client.save(&path).unwrap();
    assert_eq!(shape(&path), (44_100, "float".into(), 22_050));
    let points = clausters_core::formats::pcm::cue_points(&path);
    assert_eq!(points, [(11_025, "half".to_string())]);
    let _ = std::fs::remove_dir_all(&directory);
}

/// **A save writes the rate, the depth and the dither it is asked for**, and
/// the take stays as it is; a dither of a depth that takes none is refused,
/// and writes nothing.
#[test]
fn a_save_converts_the_file_and_leaves_the_take() {
    const LONG: usize = 24_000;
    let directory = scratch("save-as");
    let mut client = Client::new(&directory);
    let take = client.take.clone();
    let opened = tone(1_000.0, SR, LONG, 0.4);
    write(&take, &opened);
    client.frames = LONG;
    client.open_wide(1);
    let markers = json!({"verb": "setmarkers", "markers": [[0.25, "half", null]]});
    client
        .run(json!({"verb": "act", "call": markers}), None)
        .unwrap();
    let path = directory.join("cd.wav").to_string_lossy().into_owned();
    let request = |format: &str, dither: &str| {
        json!({"verb": "save", "request": {"path": path, "format": format,
            "sample_rate": 44_100, "dither": dither}})
    };
    for wide in ["int24", "int32", "float", "double"] {
        let refused = client.run(request(wide, "shaped"), None).unwrap_err();
        assert!(refused.contains("16 and 8 bits"), "{refused}");
    }
    assert!(!std::path::Path::new(&path).exists(), "nothing was written");
    client.run(request("int16", "shaped"), None).unwrap();
    assert_eq!(shape(&path), (44_100, "int16".into(), 22_050));
    let made = tone(1_000.0, 44_100.0, 22_050, 0.4);
    let off = differ(&read(&path), &made, 500) * 32_768.0;
    assert!((1.0..12.0).contains(&off), "dithered, by {off} steps");
    let points = clausters_core::formats::pcm::cue_points(&path);
    assert_eq!(points, [(11_025, "half".to_string())]);
    assert_close(&client.heard_wide(1), &opened, "the take");
    let after = client.binding();
    assert_eq!(
        (&after["rate"], &after["dirty"]),
        (&json!(SR), &json!(false))
    );
    let _ = std::fs::remove_dir_all(&directory);
}

/// **A take converted to fewer bits is heard in them**, one step that an undo
/// takes back, and is what its next save writes, sample for sample.
#[test]
fn a_take_converted_to_fewer_bits_is_heard_in_them() {
    let directory = scratch("depth");
    let mut client = Client::new(&directory);
    client.open_wide(1);
    let opened = client.heard_wide(1);
    let act = |format: &str, dither: Value| {
        json!({"verb": "act", "call": {"verb": "convert_bit_depth",
            "format": format, "dither": dither}})
    };
    client.run(act("int8", Value::Null), None).unwrap();
    let steps =
        |of: &[f32]| -> Vec<f32> { of.iter().map(|s| (s * 128.0).round() / 128.0).collect() };
    let eight = client.heard_wide(1);
    assert_close(&eight, &steps(&opened), "in 8 bits");
    client.verb(1, "undo").unwrap();
    assert_close(&client.heard_wide(1), &opened, "whole again");

    client.run(act("int8", json!("triangular")), None).unwrap();
    let dithered = client.heard_wide(1);
    assert_close(&dithered, &steps(&dithered), "still steps of 8 bits");
    assert_ne!(dithered, eight, "with its noise");
    // the depth it is in is what a save writes where it names none
    let path = directory.join("eight.wav").to_string_lossy().into_owned();
    client
        .run(json!({"verb": "save", "request": {"path": path}}), None)
        .unwrap();
    assert_eq!(shape(&path).1, "int8");
    assert_eq!(read(&path), dithered);
    // and one that keeps every bit renders nothing
    let renders = client.renders("depth-0");
    client.run(act("int24", Value::Null), None).unwrap();
    assert_eq!(client.renders("depth-0"), renders);
    let _ = std::fs::remove_dir_all(&directory);
}
