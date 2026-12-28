//! **A sound file heard on its own**, before any document holds it: what a
//! file dialog plays of the file selected in it
//! ([`clausters_apps::takes::Listen`]).
//!
//! It is the audio editor's playback over the audio editor's reader of a
//! take ([`AudioEditorPlayback`], [`Readers`]), on a transport of its own and
//! at a level of its own: nothing an application plays moves or stops with
//! it, and no history hears of it. The file sounds at its own speed and
//! pitch, read at the engine's rate; it follows no tempo, since a file says
//! none and one guessed would change what is heard.

use std::sync::{Arc, Mutex};

use clausters_apps::editing::MemberId;
use clausters_apps::editing::held::HeldEngine;
use clausters_apps::takes::{Header, Heard, HeldTake, Listen};
use clausters_core::wire::ids::IdSpaces;
use clausters_editing::apply::Medium;
use clausters_editing::audio_playback::{AudioEditorPlayback, FADE_SECS};
use clausters_editing::pass::Pass;

use crate::AppEngine;
use crate::held::Readers;

/// The member its readers are kept under: they are its own [`Readers`], so
/// no application's member is meant by it.
const OWN: MemberId = 0;

/// **What a sound file at `path` is**: its header, through the decoder it
/// is read with.
pub fn header(path: &str) -> Result<Header, String> {
    let info = clausters::server::nrt::probe_audio(path)?;
    Ok(Header {
        frames: info.frames,
        channels: info.channels as u32,
        rate: info.sample_rate,
        codec: info.codec,
        sample_format: info.sample_format,
        tags: info.tags,
        time_reference: info.time_reference,
    })
}

/// **What plays a file on its own**, over the applications' engine.
pub struct Listening {
    engine: Arc<Mutex<AppEngine>>,
    readers: Readers,
    playback: AudioEditorPlayback<Box<dyn Medium + Send>>,
    /// The file it has made nodes for: its path, its frames, and the number
    /// its reader goes by.
    file: Option<(String, u64, u64)>,
    /// The number the next file's reader takes.
    next: u64,
    /// Let go of once the engine's clock is here: when its stop has faded.
    closing: Option<u64>,
}

impl Listening {
    /// Over `engine`, playing nothing.
    pub fn new(engine: Arc<Mutex<AppEngine>>) -> Listening {
        let mut readers = Readers::new(Arc::clone(&engine));
        let playback = AudioEditorPlayback::in_medium(readers.medium());
        Listening {
            engine,
            readers,
            playback,
            file: None,
            next: 1,
            closing: None,
        }
    }

    /// **One ask carried out**, and what there is to say of it.
    pub fn listen(&mut self, ask: Listen, ids: &mut IdSpaces) -> Option<Heard> {
        match ask {
            Listen::About(path) => {
                let header = header(&path);
                Some(Heard::About { path, header })
            }
            Listen::Play { path, level } => {
                self.closing = None;
                self.playback.set_level(level);
                Some(match self.play(&path, ids) {
                    Ok(()) => Heard::Playing(path),
                    Err(why) => Heard::Stopped(Some(why)),
                })
            }
            Listen::Stop => {
                self.playback.stop(0);
                Some(Heard::Stopped(None))
            }
            Listen::Level(level) => {
                self.playback.set_level(level);
                None
            }
            Listen::Close => {
                self.playback.stop(0);
                self.closing = self.file.is_some().then(|| self.faded());
                Some(Heard::Stopped(None))
            }
        }
    }

    /// The file at `path` from its start, its nodes made unless it is the one
    /// they were made for.
    fn play(&mut self, path: &str, ids: &mut IdSpaces) -> Result<(), String> {
        // somebody freed them, a panic's free of everything
        if self.playback.lost() {
            self.playback.recover(ids).map_err(|e| e.to_string())?;
            if let Some((_, _, reader)) = self.file.take() {
                self.readers.close(OWN, reader, ids);
            }
        }
        let (reader, frames) = match &self.file {
            Some((held, frames, reader)) if held == path => (*reader, *frames),
            _ => self.read(path, ids)?,
        };
        let end = Pass::Until {
            end: Some(frames),
            back: 0,
        };
        self.playback.play(reader, 0, end);
        Ok(())
    }

    /// **The file at `path` read**, in the place of the one that was: its
    /// reader's number and its frames.
    fn read(&mut self, path: &str, ids: &mut IdSpaces) -> Result<(u64, u64), String> {
        let header = header(path)?;
        let rate = self.readers.rate();
        let reader = self.next;
        self.next += 1;
        let take = HeldTake::of_file(reader, path, &header, rate);
        let buffers = self.readers.take(OWN, &take, ids)?;
        let synced =
            self.playback
                .sync_streams(reader, buffers, header.frames, header.rate, rate, ids);
        if let Err(why) = synced {
            self.readers.close(OWN, reader, ids);
            return Err(why.to_string());
        }
        let was = self.file.replace((path.to_string(), header.frames, reader));
        if let Some((_, _, was)) = was {
            self.playback
                .close_file(was, ids)
                .map_err(|e| e.to_string())?;
            self.readers.close(OWN, was, ids);
        }
        Ok((reader, header.frames))
    }

    /// The engine's sample clock.
    fn now(&self) -> u64 {
        let engine = self.engine.lock().unwrap_or_else(|e| e.into_inner());
        engine.reading().current_samples()
    }

    /// Where the engine's clock is when a stop made now has faded, the stop
    /// taken by the engine a block later or two.
    fn faded(&self) -> u64 {
        self.now() + (4.0 * FADE_SECS * self.readers.rate()) as u64
    }

    /// Whether the engine rolls its transport.
    fn rolls(&self) -> bool {
        self.playback
            .transport()
            .is_some_and(|transport| self.readers.rolling(transport))
    }

    /// **Its turn**: a file that came to its end is said stopped, once, and
    /// what was asked to close is freed once its stop has faded.
    pub fn turn(&mut self, ids: &mut IdSpaces) -> Option<Heard> {
        if self.closing.is_some_and(|at| self.now() >= at) {
            self.closing = None;
            if let Err(e) = self.playback.close(ids) {
                tracing::warn!("a file heard on its own was not let go: {e}");
            }
            if let Some((_, _, reader)) = self.file.take() {
                self.readers.close(OWN, reader, ids);
            }
        }
        if self.playback.rolling() && !self.rolls() {
            self.playback.set_rolling(false);
            return Some(Heard::Stopped(None));
        }
        None
    }

    /// **Lets go of the engine**, before it is booted again: what it was
    /// playing stops, which is what there is to say of it.
    pub fn let_go(&mut self, ids: &mut IdSpaces) -> Option<Heard> {
        let playing = self.playback.rolling();
        self.closing = None;
        if let Err(e) = self.playback.recover(ids) {
            tracing::warn!("a file heard on its own was not let go: {e}");
        }
        if let Some((_, _, reader)) = self.file.take() {
            self.readers.close(OWN, reader, ids);
        }
        playing.then_some(Heard::Stopped(None))
    }

    /// How many nodes it holds.
    pub fn node_count(&self) -> usize {
        self.playback.node_count()
    }
}
