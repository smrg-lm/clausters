//! The file the take is: the new-file, open and save-as dialogs, and a file not
//! written yet, which asks for its path the first time it is saved.

use super::*;
use crate::audio::dialogs::{self, Form};
use crate::forms::{self, Said};
use clausters_core::dsp::dither::Dither;
use clausters_document::Point;
use clausters_document::timebase::Second;

/// **The list of its open files**, derived from the one list of sound
/// files ([`crate::file_list`]): the mark and the name, one at a time.
const FILES: crate::file_list::List<'static> = crate::file_list::List {
    name: "files",
    title: "Files",
    columns: &[
        crate::file_list::Column::Mark,
        crate::file_list::Column::Name,
    ],
    multiple: true,
    carry: None,
    takes: crate::kinds::AUDIO,
    menus: Some(crate::chrome::App::Audio),
    deletes: false,
};

/// The verb that closes every open file with nothing to save.
pub(super) const CLOSE_UNCHANGED_VERB: &str = "close_unchanged_files";
/// Why it closes none.
pub(super) const NONE_UNCHANGED: &str =
    "every file open has changes that are not saved, or is playing";

impl AudioEditor {
    /// **The open files with nothing to save**, but the one playing, in the
    /// order of the list: the one in focus last, so that a close of all of
    /// them brings none forward on the way.
    pub(super) fn unchanged_files(&self) -> Vec<i64> {
        let playing = self.window_state.playing;
        let closes = |file: &&AudioFileState| !file.dirty && playing != Some(file.id.0);
        let mut files: Vec<i64> = self
            .files_open()
            .filter(closes)
            .map(|file| file.id.0)
            .collect();
        files.sort_by_key(|id| (*id == self.file.id.0, *id));
        files
    }

    /// **The files chosen in the list**, in its order: several when the hand
    /// chose several, the one in focus among them, and else the one in focus.
    pub(super) fn files_chosen(&self) -> Vec<i64> {
        let chosen = &self.window_state.files_chosen;
        let mut files: Vec<i64> = (self.open_files.rows.iter())
            .filter_map(|row| row["id"].as_i64())
            .filter(|id| chosen.contains(id))
            .collect();
        if !files.contains(&self.file.id.0) {
            files = vec![self.file.id.0];
        }
        files
    }

    /// **The rows a hand chose in the list.** One comes into focus; with
    /// several the one in focus stays when it is among them, so files are
    /// gathered with the take in view where it was.
    pub(super) fn choose_files(&mut self, rows: &[Value], out: &mut Outcome) -> Vec<Correction> {
        let files: Vec<i64> = (rows.iter().filter_map(Value::as_u64))
            .filter_map(|i| self.open_files.rows.get(i as usize)?["id"].as_i64())
            .collect();
        let Some(first) = files.first().copied() else {
            // a list with a file shown always has one chosen
            return self.files_corrections();
        };
        let stays = files.len() > 1 && files.contains(&self.file.id.0);
        self.window_state.files_chosen = files.into_iter().collect();
        if !stays {
            out.file_action = Some(FileAction {
                verb: FileVerb::FocusFile,
                file: first,
            });
        }
        Vec::new()
    }

    /// **Close file, over the files chosen in the list**: those with nothing
    /// to save at once, and each with changes brought into view and asked
    /// about in turn, where the window asks. A Cancel keeps the ones not
    /// answered yet.
    pub(super) fn close_chosen(&mut self, out: &mut Outcome) -> (Option<String>, Vec<Correction>) {
        use crate::closing::{FileChange, change_file};
        let chosen = self.files_chosen();
        if chosen.len() < 2 {
            return change_file(self, FileChange::Close, out);
        }
        let asks = self.window_state.asks;
        let changed: Vec<i64> = (self.files_open())
            .filter(|file| asks && file.dirty && chosen.contains(&file.id.0))
            .map(|file| file.id.0)
            .collect();
        // the one in focus last, so that none is brought forward on the way
        let mut clean: Vec<i64> = chosen;
        clean.retain(|id| !changed.contains(id));
        clean.sort_by_key(|id| *id == self.file.id.0);
        self.window_state.to_close = changed.into();
        let (reason, shown) = self.close_next(out);
        if reason.is_none() {
            out.close_files = clean;
        }
        (reason, shown)
    }

    /// The next of the files to close that has changes, brought into view and
    /// asked about; nothing with none left.
    fn close_next(&mut self, out: &mut Outcome) -> (Option<String>, Vec<Correction>) {
        use crate::closing::{FileChange, Leaving};
        let Some(file) = self.window_state.to_close.pop_front() else {
            return (None, Vec::new());
        };
        let left = std::mem::take(&mut self.window_state.to_close);
        let asked = crate::turn::Converse::ask_before(self, Leaving::File(FileChange::Close), out);
        if asked.0.is_none() {
            self.window_state.to_close = left;
            if file != self.file.id.0 {
                out.file_action = Some(FileAction {
                    verb: FileVerb::FocusFile,
                    file,
                });
            }
        }
        asked
    }

    /// **Nothing goes**: what a close waited for is forgotten, and what the
    /// hand said to let go of on the way.
    pub(super) fn stays(&mut self) {
        self.window_state.leaving = None;
        self.window_state.let_go.clear();
        self.window_state.to_close.clear();
    }

    /// **Whether a file is open**: an editor may hold none, before its first
    /// file is added and after its last one is closed.
    pub fn has_file(&self) -> bool {
        self.open_files.open
    }

    /// **Every file it holds, let go of**: their identities, for the
    /// histories to close; from here on it roots none of them, so what only
    /// it named can be released.
    pub(crate) fn let_go_files(&mut self) -> Vec<i64> {
        if !self.open_files.open {
            return Vec::new();
        }
        self.open_files.open = false;
        std::iter::once(self.file.id.0)
            .chain(self.open_files.parked.keys().map(|id| id.0))
            .collect()
    }

    /// The files open in it, in focus and parked.
    fn files_open(&self) -> impl Iterator<Item = &AudioFileState> {
        self.open_files
            .open
            .then(|| std::iter::once(&self.file).chain(self.open_files.parked.values()))
            .into_iter()
            .flatten()
    }

    /// **The files its open takes read**: what their lists name now, and what
    /// their histories can walk back to. `but` is a file of it left out.
    pub(crate) fn files_read(
        &self,
        but: Option<i64>,
    ) -> impl Iterator<Item = (SourceId, &super::sources::FileSource)> {
        self.files_open()
            .filter(move |file| Some(file.id.0) != but)
            .flat_map(|file| file.sources.iter().map(|(id, source)| (*id, source)))
    }

    /// **The files on disk it has open**, the ones its saves write over and
    /// the compressed ones it decoded; `but` is a file of it left out.
    pub(crate) fn paths_open(&self, but: Option<i64>) -> impl Iterator<Item = &str> {
        self.files_open()
            .filter(move |file| Some(file.id.0) != but)
            .flat_map(|file| [Some(file.target.as_str()), file.decoded_from.as_deref()])
            .flatten()
            .filter(|path| !path.is_empty())
    }

    /// **A render whose maker is gone is this editor's to delete**, when one
    /// of its takes reads it. Answers whether one does.
    pub(crate) fn adopt_render(&mut self, path: &str) -> bool {
        if !self.open_files.open {
            return false;
        }
        std::iter::once(&mut self.file)
            .chain(self.open_files.parked.values_mut())
            .flat_map(|file| file.sources.values_mut())
            .find(|source| source.path == path)
            .map(|source| source.render = true)
            .is_some()
    }

    /// **An editor with no file**, holding nothing.
    pub(crate) fn empty() -> AudioEditor {
        new_json(r#"{"empty": true}"#).expect("an empty editor")
    }

    /// The title its window was opened with.
    pub fn title(&self) -> &str {
        &self.window_state.title
    }

    /// The focused open file's identity.
    pub fn focused_file(&self) -> i64 {
        self.file.id.0
    }

    /// **The open file that is the file at `path`**, in focus or parked: the
    /// one a save writes over, or the compressed file it was decoded from. A
    /// file is open once in a host, so an open of it focuses this one.
    pub fn file_holding(&self, path: &str) -> Option<i64> {
        if !self.open_files.open {
            return None;
        }
        std::iter::once(&self.file)
            .chain(self.open_files.parked.values())
            .find(|file| {
                [Some(file.target.as_str()), file.decoded_from.as_deref()]
                    .into_iter()
                    .flatten()
                    .any(|held| !held.is_empty() && crate::on_disk::same_file(held, path))
            })
            .map(|file| file.id.0)
    }

    /// **The open file whose file on disk is at `path`**
    /// ([`crate::on_disk`]), in focus or parked.
    pub(super) fn file_on_disk(&self, path: &str) -> Option<&AudioFileState> {
        if !self.open_files.open {
            return None;
        }
        std::iter::once(&self.file)
            .chain(self.open_files.parked.values())
            .find(|file| file.disk.as_ref().is_some_and(|d| d.path() == path))
    }

    /// Apply object work without changing focus, bindings or conversation state.
    pub(crate) fn over_file<T>(
        &mut self,
        id: i64,
        apply: impl FnOnce(&mut Self) -> T,
    ) -> Option<T> {
        if !self.open_files.open {
            return None;
        }
        crate::application::objects::over(self, FileId(id), apply)
    }

    /// **Each open file's take, as an engine the application holds reads
    /// it**: its parts at `rate`, the engine's, and the revision they are of
    /// -- of the files `wanted` names by id and revision, so a file the
    /// engine reads as it is now costs nothing to look at.
    pub(crate) fn held_takes(
        &self,
        rate: f64,
        wanted: impl Fn(u64, u64) -> bool,
    ) -> Vec<crate::takes::HeldTake> {
        if !self.open_files.open {
            return Vec::new();
        }
        let speed = self.window_state.listening.speed;
        std::iter::once(&self.file)
            .chain(self.open_files.parked.values())
            .map(|file| (file, self.heard_gain(file), self.heard_alone(file)))
            .filter(|(file, gain, alone)| {
                wanted(
                    file.id.0 as u64,
                    file.heard_revision(gain.is_some(), *alone, speed),
                )
            })
            .map(|(file, gain, alone)| file.held_take(rate, gain, alone, speed))
            .collect()
    }

    /// The open file `file`, focused or parked.
    pub(super) fn open_file_state(&self, file: u64) -> Option<&AudioFileState> {
        if !self.open_files.open {
            return None;
        }
        let id = FileId(i64::try_from(file).ok()?);
        if self.file.id == id {
            return Some(&self.file);
        }
        self.open_files.parked.get(&id)
    }

    /// How many frames the open file `file` comes to, at its own rate.
    pub(crate) fn file_length(&self, file: u64) -> Option<u64> {
        self.open_file_state(file).map(AudioFileState::length)
    }

    /// How many channels the open file `file` is.
    pub(crate) fn file_channels(&self, file: u64) -> Option<u32> {
        self.open_file_state(file).map(|f| f.channels)
    }

    /// The channels an edit of the open file `file` acts on, when they are
    /// not all of them.
    pub(crate) fn file_chosen(&self, file: u64) -> Option<Vec<u32>> {
        self.open_file_state(file).and_then(AudioFileState::chosen)
    }

    /// The rate of the open file `file`.
    pub(crate) fn file_rate(&self, file: u64) -> Option<f64> {
        self.open_file_state(file).map(|f| f.rate)
    }

    /// The file in focus as its playback sounds it; `None` with no file
    /// open, which has nothing to sound.
    pub(crate) fn playback_file(&self) -> Option<PlaybackFile> {
        self.open_files.open.then(|| PlaybackFile {
            id: self.file.id.0,
            channels: self.file.channels,
            frames: self.length(),
            rate: self.file.rate,
            active: self.window_state.active,
        })
    }

    /// The file in focus as a client binds it, or `null` with no file open.
    pub(super) fn binding(&self) -> Value {
        if !self.open_files.open {
            return Value::Null;
        }
        let (start, end) = self.file.presentation.selection.unwrap_or((0, 0));
        json!({"id": self.file.id, "generation": self.window_state.binding_generation,
            "take": self.file.opened, "channels": self.file.channels,
            "rate": self.file.rate, "frames": self.length(), "cursor": self.file.presentation.cursor,
            "span": if end > start { json!([start as f64 / self.file.rate, end as f64 / self.file.rate]) } else { Value::Null },
            "file": self.file(), "layers": self.layers(), "looping": self.file.presentation.looping, "dirty": self.file.dirty})
    }

    pub(crate) fn file_at(&self, index: usize) -> Option<i64> {
        self.open_files.rows.get(index)?.get("id")?.as_i64()
    }

    pub(super) fn refresh_files(&mut self) {
        if !self.open_files.open {
            return;
        }
        if self.open_files.rows.is_empty() {
            self.open_files.rows.push(self.file.description());
        }
        for row in &mut self.open_files.rows {
            if row["id"].as_i64() == Some(self.file.id.0) {
                *row = self.file.description();
            } else if let Some(file) = row["id"]
                .as_i64()
                .and_then(|id| self.open_files.parked.get(&FileId(id)))
            {
                *row = file.description();
            }
        }
    }

    pub(super) fn add_file(&mut self, file: AudioEditor) {
        self.refresh_files();
        self.add_file_state(file.file, true);
    }

    pub(super) fn add_file_state(&mut self, mut next: AudioFileState, focus: bool) {
        self.refresh_files();
        next.id = FileId(self.open_files.next_id);
        self.open_files.next_id += 1;
        if !focus && self.open_files.open {
            self.open_files.rows.push(next.description());
            self.open_files.parked.insert(next.id, next);
            self.refresh_files();
            return;
        }
        let was = std::mem::replace(&mut self.file, next);
        if self.open_files.open {
            self.open_files.parked.insert(was.id, was);
        }
        self.open_files.open = true;
        self.open_files.rows.push(self.file.description());
        self.window_state.binding_generation += 1;
        self.refresh_files();
    }

    pub(super) fn focus_file(&mut self, id: i64) -> Result<(), String> {
        if self.open_files.open && id == self.file.id.0 {
            return Ok(());
        }
        let Some(next) = self.open_files.parked.remove(&FileId(id)) else {
            return Err("the file is not open in this editor".into());
        };
        let was = std::mem::replace(&mut self.file, next);
        self.open_files.parked.insert(was.id, was);
        self.window_state.binding_generation += 1;
        if !self.window_state.files_chosen.contains(&id) {
            self.window_state.files_chosen.clear();
        }
        self.refresh_files();
        Ok(())
    }

    pub(super) fn close_file(&mut self, id: i64) -> Result<Closed, String> {
        self.refresh_files();
        if !self
            .open_files
            .rows
            .iter()
            .any(|f| f["id"].as_i64() == Some(id))
        {
            return Err("the file is not open in this editor".into());
        }
        if id == self.file.id.0 {
            if let Some(next) = self
                .open_files
                .rows
                .iter()
                .filter_map(|f| f["id"].as_i64())
                .find(|&i| i != id)
            {
                self.focus_file(next)?;
            } else {
                self.open_files.rows.clear();
                self.open_files.open = false;
                self.window_state.binding_generation += 1;
                return Ok(self.file.closed(&self.window_state.analyses));
            }
        }
        let file = self.open_files.parked.remove(&FileId(id)).unwrap();
        self.open_files
            .rows
            .retain(|f| f["id"].as_i64() != Some(id));
        Ok(file.closed(&self.window_state.analyses))
    }

    /// **What the window is corrected with when this file comes into
    /// focus**: its cursor, its selection and its loop switch on every view
    /// of the take. They are the host's screen state, which a definition does
    /// not overwrite, so they travel as an answer, which also hands the
    /// host the version the switch moved to.
    pub(super) fn focus_corrections(&self) -> Vec<Correction> {
        let mut corrections = self.band_corrections();
        for correction in &mut corrections {
            correction.props["looping"] = json!(self.file.presentation.looping);
            let (start, len) = self.file.presentation.viewport.unwrap_or((0.0, 0.0));
            correction.props["view_start"] = json!(start);
            correction.props["view_len"] = json!(len);
            let (start, len) = self
                .file
                .presentation
                .vertical
                .get(self.vertical_measure(correction.widget))
                .copied()
                .unwrap_or((0.0, 1.0));
            correction.props["y_start"] = json!(start);
            correction.props["y_len"] = json!(len);
        }
        corrections.extend(self.inspector_corrections());
        corrections
    }

    /// **What the inspector shows of the file in focus**: the file it was
    /// opened from -- the compressed one a take was decoded from -- as its
    /// header says, called as the list calls it. `None` with no file open.
    /// **What the window's status bar says of the file shown**: its sample
    /// rate, its bit depth and its format, from what the editor holds of it
    /// (nothing is read from the disk for it). A file not made yet says its
    /// rate alone, and a window with none open says nothing.
    pub fn status_items(&self) -> Value {
        if !self.open_files.open {
            return Value::Array(Vec::new());
        }
        let mut items = vec![crate::chrome::rate_fact(self.file.rate)];
        items.extend(self.written_as().and_then(crate::chrome::depth_fact));
        let container = self.file.codec.clone().or_else(|| {
            std::path::Path::new(&self.file.target)
                .extension()
                .map(|e| e.to_string_lossy().into_owned())
        });
        if let Some(container) = container.filter(|c| !c.is_empty()) {
            items.push(crate::chrome::fact(
                "file_format",
                "File format",
                &crate::inspector::container_name(&container),
            ));
        }
        // the region selected, once it was rendered alone
        items.extend(self.region_fact());
        Value::Array(items)
    }

    /// The sample format the file is written in, where it is known: the one
    /// its next save writes, once an edit took it to another.
    fn written_as(&self) -> Option<&str> {
        (self.file.depth.as_deref())
            .or(self.file.written_format.as_deref())
            .or(self.file.sample_format.as_deref())
    }

    /// **The bits its samples are counted in** on the value ruler: a whole
    /// format's own, and none for one in floating point.
    pub(super) fn bit_depth(&self) -> Option<u32> {
        self.written_as()?.strip_prefix("int")?.parse().ok()
    }

    /// The file the one in focus is: the one a save writes over, or the one
    /// it was decoded from. `None` with no file open, whatever was last.
    pub(crate) fn read_from(&self) -> Option<&str> {
        if !self.open_files.open {
            return None;
        }
        let target = Some(self.file.target.as_str()).filter(|path| !path.is_empty());
        self.file.decoded_from.as_deref().or(target)
    }

    pub(crate) fn inspected(&self) -> Option<crate::inspector::Inspected> {
        if !self.open_files.open {
            return None;
        }
        let path = self.read_from();
        let shape = crate::file_list::Shape {
            rate: self.file.rate,
            format: self
                .file
                .written_format
                .clone()
                .or(self.file.sample_format.clone()),
            channels: self.file.channels,
            // **the file's own length**, whatever was cut from the take since
            frames: (self.file.opened)
                .and_then(|id| self.file.sources.get(&id))
                .filter(|_| self.file.decoded_from.is_some())
                .map_or_else(|| self.length(), |file| file.frames),
        };
        let name = crate::samples::label(self.file.take_name().as_deref());
        Some(crate::inspector::Inspected::read(
            path,
            &name,
            shape,
            Some(&self.file.said),
        ))
    }

    /// **The statistics of the take as it is**, when a measure ran over
    /// this revision of it. `None` with no file open.
    pub(crate) fn statistics(&self) -> Option<&clausters_core::analysis::statistics::Report> {
        self.file
            .statistics
            .as_ref()
            .filter(|(revision, _)| self.open_files.open && *revision == self.file.revision)
            .map(|(_, report)| report)
    }

    /// The inspector under the list, when the list is shown and the window
    /// numbered its widgets.
    fn inspector_panel(&self) -> Option<Value> {
        let file = self.inspected();
        crate::inspector::panel(
            &self.window_state.dialogs.ids,
            crate::inspector::Shown {
                file: file.as_ref(),
                report: self.statistics(),
            },
        )
    }

    /// **What the inspector is corrected with**: the file in focus and its
    /// statistics, when the list it stands under is shown.
    pub(super) fn inspector_corrections(&self) -> Vec<Correction> {
        if !self.window_state.files_visible || self.window_state.files_widget.is_none() {
            return Vec::new();
        }
        let file = self.inspected();
        crate::inspector::corrections(
            &self.window_state.dialogs.ids,
            crate::inspector::Shown {
                file: file.as_ref(),
                report: self.statistics(),
            },
        )
    }

    pub(super) fn vertical_measure(&self, widget: i64) -> &'static str {
        if self.window_state.envelope_widget.map(i64::from) == Some(widget) {
            "gain"
        } else if self.window_state.lane.map(i64::from) == Some(widget)
            || self.file.presentation.views == Views::Spectrogram
        {
            "frequency"
        } else {
            "amplitude"
        }
    }

    /// The cursor and the selection, as every view of the take is corrected
    /// with them.
    pub(crate) fn band_corrections(&self) -> Vec<Correction> {
        let (start, end) = self.file.presentation.selection.unwrap_or((0, 0));
        let cursor = self.file.presentation.cursor;
        [
            self.window_state.widget,
            self.window_state.pane,
            self.window_state
                .lane
                .filter(|_| self.file.presentation.views == Views::Stacked),
        ]
        .into_iter()
        .flatten()
        .map(|id| {
            let mut props = json!({
                "cursor": cursor,
                "sel_start": if end > start { start } else { cursor },
                "sel_len": end.saturating_sub(start),
            });
            // the band is the spectrogram's alone
            if let Some(props) = props.as_object_mut()
                && self.spectrogram_picture() == Some(id)
            {
                props.extend(self.region_props(id));
            }
            Correction {
                widget: i64::from(id),
                props,
            }
        })
        .collect()
    }

    /// **An edit landed at frame `at`**: nothing is selected, the position
    /// cursor stands there and the playback is cued to it. Answers the
    /// corrections that tell the window.
    /// **What the hand placed stays on the take**: an undo that shortens the
    /// take under the position cursor or a selection puts them at its end,
    /// where a paste at a cursor left past it used to land at the end while
    /// the view it opened was measured from past it.
    ///
    /// **And the view stays the one that is drawn**, of a take that was `was`
    /// frames long: what is sent with the next answer is the window's own, as
    /// long as it was and never past the take, where the whole take, which a
    /// view nobody moved is, would be another view after an edit.
    pub(super) fn keep_on_take(&mut self, was: u64) {
        let length = self.length();
        let drawn = self.window_state.widget.is_some() && was > 0;
        let presentation = &mut self.file.presentation;
        if drawn && was != length {
            let (start, len) = presentation.viewport.unwrap_or((0.0, was as f64));
            let len = len.min(length as f64);
            let start = start.min(length as f64 - len);
            presentation.viewport = (len > 0.0).then_some((start, len));
        }
        presentation.cursor = presentation.cursor.min(length);
        presentation.selection = presentation
            .selection
            .map(|(a, b)| (a.min(length), b.min(length)))
            .filter(|(a, b)| b > a);
    }

    /// The band props of take widget `widget`, if it is one a band is set
    /// on: its cursor and its selection as the editor holds them.
    pub(super) fn band_of(&self, widget: i32) -> Option<serde_json::Map<String, Value>> {
        self.band_corrections()
            .into_iter()
            .find(|c| c.widget == i64::from(widget))
            .and_then(|c| match c.props {
                Value::Object(props) => Some(props),
                _ => None,
            })
    }

    pub(super) fn land_at(&mut self, at: u64, out: &mut Outcome) -> Vec<Correction> {
        let at = at.min(self.length());
        self.file.presentation.selection = None;
        self.file.presentation.cursor = at;
        let secs = self.secs_at(at as f64);
        out.selection = Some(json!({ "start": secs, "len": 0.0 }));
        out.locate = Some(secs);
        out.cue = Some(at);
        out.follow = self.follow(false);
        self.band_corrections()
    }

    /// **The list's rows and the rows chosen**, the one in focus among them: each open file's name, the
    /// one a pass is playing marked with the transport's play sign, and one that
    /// holds unsaved work named as a window's title is.
    pub(crate) fn file_rows(&self) -> (Vec<crate::file_list::Row>, Vec<usize>) {
        let chosen = self.files_chosen();
        let selected = (self.open_files.rows.iter().enumerate())
            .filter(|(_, f)| f["id"].as_i64().is_some_and(|id| chosen.contains(&id)))
            .map(|(i, _)| i)
            .collect();
        let unsaved: Vec<i64> = self.unsaved_files().into_iter().map(|(id, _)| id).collect();
        let asks = crate::turn::Converse::asks_to_close(self);
        let rows = self
            .open_files
            .rows
            .iter()
            .map(|f| {
                let name = f["label"].as_str().unwrap_or_default();
                let holds = f["id"].as_i64().is_some_and(|id| unsaved.contains(&id));
                let mark = if f["id"].as_i64().is_some()
                    && f["id"].as_i64() == self.window_state.playing
                {
                    crate::chrome::PLAY
                } else {
                    ""
                };
                crate::file_list::Row {
                    key: f["id"].clone(),
                    mark: mark.into(),
                    name: crate::closing::shown_title(name, asks, holds),
                    used: None,
                    shape: None,
                    item: Value::Null,
                }
            })
            .collect();
        (rows, selected)
    }

    /// What the list is corrected with when the file a pass plays changes.
    pub(super) fn files_corrections(&mut self) -> Vec<Correction> {
        self.refresh_files();
        let (Some(widget), true) = (
            self.window_state.files_widget,
            self.window_state.files_visible,
        ) else {
            return Vec::new();
        };
        let (rows, selected) = self.file_rows();
        vec![Correction {
            widget: i64::from(widget),
            props: FILES.props(&rows, &selected),
        }]
    }

    /// **What the file list's panel shows**: the list and the inspector
    /// under it, when it is shown and the window numbered the list.
    pub(super) fn files_contents(&self) -> Option<Vec<Value>> {
        let widget = self.window_state.files_widget?;
        if !self.window_state.files_visible {
            return None;
        }
        let (rows, selected) = self.file_rows();
        Some(vec![crate::inspector::under(
            FILES.table(widget, &rows, &selected),
            self.inspector_panel(),
        )])
    }

    /// **Whether the take is a file not written yet**: a save has nowhere to
    /// go until a path is given.
    pub fn untitled(&self) -> bool {
        self.file.untitled()
    }

    /// The name of the dialog widget `widget` is, when it is one.
    pub(super) fn dialog_name(&self, widget: i64) -> Option<String> {
        self.window_state.dialogs.name(widget).map(str::to_string)
    }

    /// Whether the window numbered the widgets of its dialogs.
    pub(super) fn has_dialogs(&self) -> bool {
        self.window_state.dialogs.numbered(dialogs::forms())
    }

    /// **Opens `form` over the window**, its fields holding what the editor
    /// has: the shape of the file in the window, or its path. The host's
    /// file dialog opens where the hand last left it.
    pub(super) fn open_form(&mut self, form: Form) -> (Option<String>, Vec<Correction>) {
        if !self.has_dialogs() {
            return (Some("this window has no dialogs".into()), Vec::new());
        }
        let values = match form {
            Form::New => {
                dialogs::new_of(self.file.channels, self.file.rate, &self.file.save_format())
            }
            // it starts at the file the take is written to
            // -- or decoded from, named as the kind it writes
            Form::SaveAs => {
                let own = match &self.file.decoded_from {
                    Some(from) => crate::kinds::renamed(from, crate::audio::dialogs::WRITES),
                    None => self.file.target.clone(),
                };
                [(forms::PATH.to_string(), own)].into()
            }
            Form::Gain | Form::Normalize => [(dialogs::DB.to_string(), "0".to_string())].into(),
            Form::Matrix => match dialogs::matrix_of(self.file.channels) {
                Some(shape) => dialogs::as_it_is(shape),
                None => return (Some(super::channels::TOO_WIDE.into()), Vec::new()),
            },
            Form::Resample => [("rate".to_string(), self.file.rate.to_string())].into(),
            Form::Convert => dialogs::depth_of(&self.file.save_format(), Dither::None),
            Form::Depth | Form::Open | Form::Close | Form::Over | Form::Changed | Form::Gone => {
                BTreeMap::new()
            }
        };
        (
            None,
            forms::corrections(self.window_state.dialogs.open(form, values)),
        )
    }

    /// Whether the window is asking where to save its file.
    pub(crate) fn asks_where(&self) -> bool {
        (self.window_state.dialogs.up()).is_some_and(|open| open.form == Form::SaveAs)
    }

    pub(crate) fn saves_from(&self, widget: i64, tag: &str, values: &[Value]) -> bool {
        // a save that would lose something asks first
        let asks = || (self.untitled() && self.has_dialogs()) || self.stake().is_some();
        if tag == "save" {
            return !asks();
        }
        // the close form's Save of a file not written yet asks where first,
        // a Save as writes once its depth is chosen, and Overwrite writes
        let writes = |open: &&forms::Open<Form>| match open.form {
            Form::Depth => true,
            Form::Close => !asks(),
            Form::Over => true,
            _ => false,
        };
        let Some(open) = self.window_state.dialogs.up().filter(writes) else {
            return false;
        };
        self.dialog_name(widget)
            .is_some_and(|name| forms::read(open.form, &name, tag, values) == Some(Said::Accept))
    }

    /// **A save from the window**: over what the take was opened from, or --
    /// for a file not written yet, in a window with dialogs -- the save-as
    /// form, which asks where.
    pub(super) fn save_from_window(
        &mut self,
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        if self.untitled() && self.has_dialogs() {
            return self.open_form(Form::SaveAs);
        }
        if let Some(why) = self.stake() {
            if !self.has_dialogs() {
                return (Some(crate::on_disk::refused(&why)), Vec::new());
            }
            let says = [(forms::SAYS.to_string(), why)].into();
            return (
                None,
                forms::corrections(self.window_state.dialogs.open(Form::Over, says)),
            );
        }
        self.save_over(out)
    }

    /// **What a save over the take's file would lose**, said as the question
    /// asks it ([`crate::on_disk`]): `None` for one that loses nothing.
    pub(crate) fn stake(&self) -> Option<String> {
        let target = self.save_target(None, &self.file.save_format()).ok()?;
        self.file.disk.as_ref()?.at_stake(&target, None)
    }

    /// **The files gone from the disk, saved again where they were**: one
    /// with nothing unsaved as it was, byte for byte, and one with changes as
    /// its take is now. One a Save would ask about first (a file decoded, or
    /// holding what the take does not) is put back as it was, and keeps its
    /// changes unsaved.
    fn save_gone(&mut self, out: &mut Outcome) {
        out.file_action = Some(FileAction {
            verb: FileVerb::FocusFile,
            file: self.file.id.0,
        });
        let files = std::iter::once(&self.file).chain(self.open_files.parked.values());
        for file in files {
            let Some(disk) = &file.disk else { continue };
            if disk.look() != crate::on_disk::Found::Gone {
                continue;
            }
            if file.dirty && !file.untitled() && !disk.holds_more() {
                crate::on_disk::make_room(Some(disk), disk.path());
                out.save_files.push((file.id.0, file.save_as()));
            } else if let Some(kept) = disk.kept() {
                out.planned_steps.push(Step::PutBack {
                    path: disk.path().to_string(),
                    kept: kept.clone(),
                });
            }
        }
    }

    /// The take written over its file, asking nothing.
    fn save_over(&mut self, out: &mut Outcome) -> (Option<String>, Vec<Correction>) {
        match self.save_target(None, &self.file.save_format()) {
            Ok(target) => {
                crate::on_disk::make_room(self.file.disk.as_ref(), &target);
                out.save_requested = true;
                (None, Vec::new())
            }
            Err(why) => (Some(why), Vec::new()),
        }
    }

    /// **Every file that holds unsaved work**, the one in view first, each
    /// with the name its list shows: what a quit asks about.
    pub fn unsaved_files(&self) -> Vec<(i64, String)> {
        if !self.open_files.open {
            return Vec::new();
        }
        std::iter::once(&self.file)
            .chain(self.open_files.parked.values())
            .filter(|file| file.dirty)
            .map(|file| {
                let name = crate::samples::label(file.take_name().as_deref());
                (file.id.0, name.to_string())
            })
            .collect()
    }

    /// **The next file a close would lose work in**: the one in view first,
    /// then the others, leaving out those the hand said to let go of.
    pub(super) fn next_unsaved(&self) -> Option<i64> {
        if !self.open_files.open {
            return None;
        }
        std::iter::once(&self.file)
            .chain(self.open_files.parked.values())
            .filter(|file| file.dirty && !self.window_state.let_go.contains(&file.id.0))
            .map(|file| file.id.0)
            .next()
    }

    /// **The close form answered**: Don't save (`discard`) lets the file in
    /// view go; Save writes it, or asks where for one not written yet, and
    /// what the form was up for waits for the write ([`Self::after_save`]).
    fn close_answered(
        &mut self,
        discard: bool,
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        if !discard {
            let (reason, shown) = self.save_from_window(out);
            if reason.is_some() || !shown.is_empty() {
                return (reason, shown);
            }
            return (None, forms::corrections(self.window_state.dialogs.hide()));
        }
        let hidden = forms::corrections(self.window_state.dialogs.hide());
        let (reason, shown) = self.leave_next(out);
        let mut corrections = hidden;
        corrections.extend(shown);
        (reason, corrections)
    }

    /// **The file in view is dealt with: what the form was up for goes on.**
    /// Close file closes it, and asks about the next of several. A close marks it dealt with and asks about the
    /// next with changes, and with none left the window closes.
    fn leave_next(&mut self, out: &mut Outcome) -> (Option<String>, Vec<Correction>) {
        use crate::closing::Leaving;
        match self.window_state.leaving.take() {
            Some(Leaving::File(_)) => {
                out.close_files = vec![self.file.id.0];
                self.close_next(out)
            }
            Some(Leaving::Window) => {
                self.window_state.let_go.insert(self.file.id.0);
                if self.next_unsaved().is_some() {
                    return crate::turn::Converse::ask_before(self, Leaving::Window, out);
                }
                self.window_state.let_go.clear();
                out.close = true;
                (None, Vec::new())
            }
            None => (None, Vec::new()),
        }
    }

    /// **A save landed**: what waited for it is done only over what it wrote.
    /// An edit made while it was written is work the save does not hold, and
    /// the window keeps it. Answers the corrections to carry.
    pub(super) fn after_save(&mut self, out: &mut Outcome) -> (Option<String>, Vec<Correction>) {
        if self.window_state.leaving.is_none() {
            return (None, Vec::new());
        }
        if self.file.dirty {
            self.stays();
            return (
                Some("the file changed while it was saved: it stays open".into()),
                Vec::new(),
            );
        }
        self.leave_next(out)
    }

    /// **A save refused**: what waited for it does not go, and the window stays
    /// as it is. A close form is down already, since its answer took it down.
    pub(super) fn save_refused(&mut self) {
        self.stays();
    }

    /// **The form a save under way was asked in** (the depth a Save As ends in,
    /// or the close form's Save): down, as the other applications' goes at the
    /// answer. What a close form was up for waits for the write, and the window can be worked in meanwhile ([`Self::after_save`]).
    pub(crate) fn save_form_answered(&mut self) -> Vec<Correction> {
        let up = self
            .window_state
            .dialogs
            .up()
            .is_some_and(|open| matches!(open.form, Form::Close | Form::Over | Form::Depth));
        if up {
            forms::corrections(self.window_state.dialogs.hide())
        } else {
            Vec::new()
        }
    }

    /// **What a widget of the dialogs said**: a field typed into, a form
    /// cancelled, or `OK` -- a new file's shape or the files the host's
    /// dialog chose to open, which the outcome names for the client to
    /// open, or the path the take is saved under from now on, and then the
    /// depth it is written in.
    pub(super) fn form_event(
        &mut self,
        name: &str,
        tag: &str,
        values: &[Value],
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        let Some(said) = self.window_state.dialogs.read(name, tag, values) else {
            return (None, Vec::new());
        };
        let Some(open) = self.window_state.dialogs.up().cloned() else {
            return (None, Vec::new());
        };
        // **The close form's answer**: Cancel keeps everything, Don't save
        // lets the file in view go, and Save writes it and then does what the
        // form was up for
        if open.form == Form::Close && matches!(said, Said::Apart | Said::Accept) {
            return self.close_answered(said == Said::Apart, out);
        }
        // **The file another program changed read again** over the work in
        // it, or the work saved under another name, which keeps both
        if open.form == Form::Changed {
            match said {
                Said::Accept => {
                    if let Some(path) = self.file.disk.as_ref().map(|d| d.path().to_string()) {
                        crate::turn::Converse::read_changed(self, &path, out);
                    }
                    return (None, forms::corrections(self.window_state.dialogs.hide()));
                }
                Said::Apart => return self.open_form(Form::SaveAs),
                _ => {}
            }
        }
        // **The files gone from the disk saved again**, where they were, or
        // what they held kept where the takes are worked on
        if open.form == Form::Gone && matches!(said, Said::Accept | Said::Cancel) {
            match said {
                Said::Accept => self.save_gone(out),
                _ => self.set_aside(out),
            }
            return (None, forms::corrections(self.window_state.dialogs.hide()));
        }
        // **Overwrite**, or another name, which keeps both
        if open.form == Form::Over {
            match said {
                Said::Accept => {
                    let (reason, _) = self.save_over(out);
                    if reason.is_some() {
                        self.stays();
                    }
                    return (reason, forms::corrections(self.window_state.dialogs.hide()));
                }
                Said::Apart => return self.open_form(Form::SaveAs),
                _ => {}
            }
        }
        let reason = match said {
            Said::Field(name, _) => {
                let follow = self.window_state.dialogs.follow(&name);
                return (None, forms::corrections(follow));
            }
            Said::Cancel | Said::Apart => {
                self.stays();
                return (None, forms::corrections(self.window_state.dialogs.hide()));
            }
            Said::Accept => match open.form {
                Form::New => match dialogs::new_shape(&open) {
                    // a new file has no samples
                    Ok((channels, rate, format)) => {
                        out.new_file = Some(Shape {
                            channels,
                            frames: 0,
                            rate,
                            format,
                        });
                        None
                    }
                    Err(why) => Some(why),
                },
                Form::Open => open_paths(open.paths(), out),
                // the edit goes on once the form is down
                Form::Gain | Form::Normalize => {
                    let typed = open.value(dialogs::DB).trim().replace(',', ".");
                    match super::level::decibels(typed.parse().ok()) {
                        Ok(db) => {
                            out.continued =
                                Some(self.goes_on(forms::Spec::prefix(open.form), vec![json!(db)]));
                            None
                        }
                        Err(why) => Some(why),
                    }
                }
                Form::Matrix => {
                    let shape = dialogs::matrix_of(self.file.channels).unwrap_or_default();
                    match dialogs::ticked(&open, shape) {
                        Ok(rows) => {
                            let matrix = vec![json!(rows)];
                            out.continued = Some(self.goes_on("channel_matrix", matrix));
                            None
                        }
                        Err(why) => Some(why),
                    }
                }
                Form::Resample => match dialogs::typed_rate(&open) {
                    Ok(rate) => {
                        out.continued = Some(self.goes_on("resample", vec![json!(rate)]));
                        None
                    }
                    Err(why) => Some(why),
                },
                Form::Convert => match dialogs::chosen_format(&open) {
                    Ok(format) => {
                        let dither = dialogs::chosen_dither(&open).name();
                        let chosen = vec![json!(format), json!(dither)];
                        out.continued = Some(self.goes_on("convert_bit_depth", chosen));
                        None
                    }
                    Err(why) => Some(why),
                },
                // answered above
                Form::Close | Form::Over | Form::Changed | Form::Gone => None,
                // **where, then the depth**: the path chosen is kept by the
                // depth form, which opens on the depth the file is saved in
                Form::SaveAs => {
                    let Some(path) = open.path() else {
                        let hidden = self.window_state.dialogs.hide();
                        return (
                            Some("a file is saved under a path".into()),
                            forms::corrections(hidden),
                        );
                    };
                    // a file open somewhere is not saved over, whatever the
                    // depth: said before it is asked for
                    if let Some(why) = self.window_state.shared.elsewhere().refuses(&path) {
                        self.stays();
                        let hidden = self.window_state.dialogs.hide();
                        return (Some(why), forms::corrections(hidden));
                    }
                    let mut depth = dialogs::depth_of(&self.file.save_format(), self.file.dither);
                    depth.insert("rate".to_string(), self.file.save_rate().to_string());
                    depth.insert(forms::PATH.to_string(), path);
                    let shown = self.window_state.dialogs.open(Form::Depth, depth);
                    return (None, forms::corrections(shown));
                }
                Form::Depth => match dialogs::chosen(&open) {
                    Err(why) => Some(why),
                    Ok((format, rate, dither)) => {
                        let path = open.value(forms::PATH).to_string();
                        match self.save_target(Some(path), format) {
                            Ok(target) => {
                                // the operation the request becomes writes
                                // here, in the depth chosen
                                self.file.target = target;
                                self.file.saved_as(super::format::Written {
                                    format: format.into(),
                                    rate,
                                    dither,
                                });
                                out.save_requested = true;
                                None
                            }
                            Err(why) => Some(why),
                        }
                    }
                },
            },
        };
        // a refused form stays up, holding what was typed
        if reason.is_some() {
            return (
                reason,
                forms::corrections(self.window_state.dialogs.refused()),
            );
        }
        (None, forms::corrections(self.window_state.dialogs.hide()))
    }

    /// **The file the take is**, as a client reads it: its path (`null` for
    /// one not written yet, or a take saved into a buffer), its shape and its
    /// rate.
    pub fn file(&self) -> Value {
        if !self.open_files.open {
            return Value::Null;
        }
        self.file.file()
    }
}

/// **What closing a file lets go of**: the steps that free the join it
/// played through, that buffer, and the renders to delete.
pub(crate) struct Closed {
    pub files: Vec<String>,
}

/// **The application's decision over chosen paths**: they are files for the
/// client to open, as it opens a new one -- reading them is the client's,
/// through `SoundFile` -- or, with none chosen, the reason the form stays up.
pub(super) fn open_paths(paths: &[String], out: &mut Outcome) -> Option<String> {
    if paths.is_empty() {
        return Some("select one or more files to open".into());
    }
    out.open_file = Some(OpenFiles {
        paths: paths.to_vec(),
    });
    None
}

impl crate::application::objects::Owner for AudioEditor {
    type Id = FileId;
    type State = AudioFileState;

    fn current(&self) -> Option<FileId> {
        self.open_files.open.then_some(self.file.id)
    }
    fn take(&mut self, id: FileId) -> Option<AudioFileState> {
        self.open_files.parked.remove(&id)
    }
    fn replace(&mut self, state: AudioFileState) -> AudioFileState {
        std::mem::replace(&mut self.file, state)
    }
    fn park(&mut self, state: AudioFileState) {
        self.open_files.parked.insert(state.id, state);
        self.refresh_files();
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    #[test]
    fn the_file_list_is_an_independent_hideable_widget_on_the_left() {
        let mut editor =
            super::super::new_json(r#"{"path":"/in/take1.wav","workspace":"/work","frames":1000}"#)
                .unwrap();
        editor.window_state.bare = true;
        editor.window_state.files_widget = Some(20);
        let tree = editor.window(10, None);
        let dock = &tree["children"][0];
        assert_eq!(dock["type"], "dock");
        assert_eq!(dock["children"][0]["id"], 10, "the take is the work");
        let files = crate::panels::panel_in(&tree, "files").unwrap();
        assert_eq!(
            (&files["side"], &files["shown"]),
            (&json!("left"), &json!(true))
        );
        assert_eq!(files["children"][0]["id"], 20);
        assert_eq!(files["children"][0]["type"], "table");
        editor.window_state.files_visible = false;
        let tree = editor.window(10, None);
        let files = crate::panels::panel_in(&tree, "files").unwrap();
        assert_eq!(files["shown"], false, "hidden, where it stood");
        assert_eq!(files["children"], json!([]));
    }

    /// **The inspector stands under the list** when the window numbered its
    /// widgets: what the file in focus is, and the button that measures it.
    #[test]
    fn the_inspector_stands_under_the_list() {
        let mut editor = super::super::new_json(
            r#"{"path":"/in/take1.mp3","workspace":"/work","frames":48000,"rate":48000,
                "channels":2,"codec":"mp3","tags":[["Track title","Song"]]}"#,
        )
        .unwrap();
        editor.window_state.bare = true;
        editor.window_state.files_widget = Some(20);
        for (i, name) in crate::inspector::names().into_iter().enumerate() {
            editor.window_state.dialogs.ids.insert(name, 30 + i as i32);
        }
        let tree = editor.window(10, None);
        let left = &crate::panels::panel_in(&tree, "files").unwrap()["children"][0];
        assert_eq!(left["flow"], "col");
        assert_eq!(left["children"][0]["id"], 20, "the list first");
        let parts = crate::panels::parts_of(left["children"][1]["children"].as_array().unwrap());
        // the Analyze button heads the panel, then the File table
        assert_eq!(parts[0].1[0]["name"], crate::inspector::ANALYZE);
        let file = parts[1].1[0]["rows"].as_array().unwrap().clone();
        assert!(
            file.contains(&serde_json::json!(["Format", "MP3"])),
            "{file:?}"
        );
        assert!(file.contains(&serde_json::json!(["Track title", "Song"])));
        assert!(file.contains(&serde_json::json!(["Duration", "0:01.000"])));
    }

    /// **The list marks the file a pass plays**, which need not be the one in
    /// focus, and keeps the row in focus selected.
    #[test]
    fn the_list_marks_the_file_that_plays() {
        let mut editor =
            super::super::new_json(r#"{"path":"/in/take1.wav","workspace":"/work","frames":1000}"#)
                .unwrap();
        editor.window_state.files_widget = Some(20);
        let answer: serde_json::Value = serde_json::from_str(&super::super::call_json(
            &mut editor,
            r#"{"verb":"playing","file":1}"#,
        ))
        .unwrap();
        let props = &answer["corrections"][0]["props"];
        assert_eq!(answer["corrections"][0]["widget"], 20);
        assert_eq!(props["rows"][0][0], crate::chrome::PLAY);
        assert_eq!(props["selected"], serde_json::json!([0]));
        let stopped: serde_json::Value = serde_json::from_str(&super::super::call_json(
            &mut editor,
            r#"{"verb":"playing","file":null}"#,
        ))
        .unwrap();
        assert_eq!(stopped["corrections"][0]["props"]["rows"][0][0], "");
    }

    /// **Sound files let go over the take or the list are opened**, each one
    /// more open file; a drop anywhere else in the window is no open.
    #[test]
    fn sound_files_dropped_on_the_take_or_the_list_are_opened() {
        use serde_json::json;
        let mut editor =
            super::super::new_json(r#"{"path":"/in/take1.wav","workspace":"/work","frames":1000}"#)
                .unwrap();
        editor.window_state.bare = true;
        editor.window_state.files_widget = Some(20);
        let tree = editor.window(10, None);
        let list = &crate::panels::panel_in(&tree, "files").unwrap()["children"][0];
        let take = &tree["children"][0]["children"][0];
        assert_eq!(list["takes"]["kind"], "files", "the list takes them");
        assert_eq!(take["takes"], list["takes"], "and so does the take");
        let paths = json!(["/in/a.wav", "/in/b.flac"]).to_string();
        let drop = |widget: i64| super::Event {
            addr: "/gui_event".into(),
            args: vec![
                json!(widget),
                json!(1),
                json!(0),
                json!("dropped"),
                json!("files"),
                json!(paths),
                json!("null"),
            ],
        };
        for widget in [10, 20] {
            let out = editor.event(&drop(widget), 1);
            let opened = out.open_file.map(|o| o.paths);
            assert_eq!(
                opened.as_deref(),
                Some(&["/in/a.wav".to_string(), "/in/b.flac".to_string()][..]),
                "over widget {widget}"
            );
        }
        assert!(editor.event(&drop(99), 1).open_file.is_none());
    }
}

impl AudioFileState {
    /// **What closing this file lets go of**: the renders its list was made
    /// of, to delete -- the history that could walk back to them goes with
    /// the file.
    fn closed(&self, analyses: &[clausters_core::analysis::spectra::Analysis]) -> Closed {
        // its renders, and the peaks the editor measured of a file it opened
        // with the spectral summary beside them
        let files = self
            .sources
            .values()
            .flat_map(|s| {
                let measured = s.peaks != sources::peaks_beside(&s.path);
                let path = s.render.then(|| s.path.clone());
                let peaks = (s.render || measured).then(|| {
                    std::iter::once(s.peaks.clone())
                        .chain(sources::spectra_beside(&s.peaks, analyses))
                });
                path.into_iter().chain(peaks.into_iter().flatten())
            })
            .collect();
        Closed { files }
    }
    pub(super) fn take_name(&self) -> Option<String> {
        if let Some(name) = self.name.as_ref().filter(|n| !n.is_empty()) {
            return Some(name.clone());
        }
        if self.target.is_empty() {
            return Some("untitled".into());
        }
        std::path::Path::new(&self.target)
            .file_name()
            .and_then(|n| n.to_str())
            .map(str::to_string)
    }
    pub fn file(&self) -> Value {
        let path = if self.target.is_empty() {
            Value::Null
        } else {
            json!(self.target)
        };
        json!({
            "path": path,
            "frames": self.length(),
            "channels": self.channels,
            "rate": self.rate,
            "format": self.written_format,
            "codec": match self.written_format {
                Some(_) => Some(clausters_core::formats::pcm::Container::for_path(&self.target).name()),
                None => self.codec.as_deref(),
            },
            "sample_format": self.written_format.as_ref().or(self.sample_format.as_ref()),
            "untitled": self.untitled(),
        })
    }
    pub fn untitled(&self) -> bool {
        self.target.is_empty()
    }
    /// **The sample format a save writes**: the one an edit took the take to,
    /// else the one the file was last written in, else the one it was made or opened in
    /// ([`dialogs::saved_format`]) -- a file keeps its bit depth whatever
    /// the take is processed in.
    pub(super) fn save_format(&self) -> String {
        (self.depth.clone())
            .or_else(|| self.written_format.clone())
            .unwrap_or_else(|| dialogs::saved_format(self.sample_format.as_deref()).into())
    }
    /// **What the engine holds this take as**: another number wherever what
    /// it would read differs -- the list, the gain curve over it and the
    /// channels that is heard on, the region heard `alone` in its place, or
    /// the `speed` it is heard at. The last three move with the window's switches and change nothing the
    /// file holds.
    fn heard_revision(
        &self,
        through_gain: bool,
        alone: Option<&super::alone::Alone>,
        speed: f64,
    ) -> u64 {
        use std::hash::{Hash, Hasher};
        if !through_gain && alone.is_none() && speed == 1.0 {
            return self.revision * 2;
        }
        let mut heard = std::hash::DefaultHasher::new();
        (through_gain.then_some(&self.presentation.edited)).hash(&mut heard);
        (alone.map(super::alone::Alone::source)).hash(&mut heard);
        speed.to_bits().hash(&mut heard);
        (heard.finish() ^ (self.revision << 1)) | 1
    }

    /// The channels an edit acts on, in order, or `None` for every one.
    pub(super) fn chosen(&self) -> Option<Vec<u32>> {
        let edited = &self.presentation.edited;
        (!edited.is_empty()).then(|| edited.iter().copied().collect())
    }
    fn held_take(
        &self,
        rate: f64,
        gain: Option<&[Point<Second>]>,
        alone: Option<&super::alone::Alone>,
        speed: f64,
    ) -> crate::takes::HeldTake {
        let rate = if rate > 0.0 { rate } else { self.rate };
        let region = alone.map(|alone| alone.list(self));
        let parts = region.as_ref().unwrap_or(&self.contents.parts);
        let list = sources::file_list(parts, &self.sources, self.channels, self.rate);
        crate::takes::HeldTake {
            reader: self.id.0 as u64,
            revision: self.heard_revision(gain.is_some(), alone, speed),
            list: crate::takes::HeldList::Parts(list),
            channels: self.channels,
            rate,
            speed,
            lands_on: None,
            gain: gain.map(|points| crate::takes::HeardGain {
                points: points.into(),
                channels: self.chosen().map(Into::into),
            }),
        }
    }
    fn length(&self) -> u64 {
        self.contents.parts.frames()
    }
    fn description(&self) -> Value {
        json!({"id": self.id, "label": crate::samples::label(self.take_name().as_deref()), "file": self.file()})
    }
    /// The files this one cannot let go of: the one it was opened from, every
    /// file its list reads now, and the region rendered alone.
    pub(super) fn rooted(&self) -> Vec<SourceId> {
        let mut roots = self.contents.parts.sources().to_vec();
        if let Some(opened) = self.opened
            && !roots.contains(&opened)
        {
            roots.push(opened);
        }
        roots.extend(self.alone.as_ref().and_then(super::alone::Alone::source));
        roots
    }
}

#[cfg(test)]
mod ownership_tests {
    use super::*;

    fn call(editor: &mut AudioEditor, request: Value) -> Value {
        serde_json::from_str(&call_json(editor, &request.to_string())).unwrap()
    }

    #[test]
    fn file_navigation_restores_the_observed_viewport_and_selection() {
        let mut editor =
            new_json(r#"{"path":"/in/take3.wav","workspace":"/work","frames":10000}"#).unwrap();
        editor.window(10, None);
        for (tag, values) in [
            ("view", vec![json!(1200), json!(2000)]),
            ("view_y", vec![json!(0.25), json!(0.5)]),
            ("locate", vec![json!(100)]),
            ("selection", vec![json!(300), json!(50)]),
        ] {
            let mut args = vec![json!(10), json!(1), json!(0), json!(tag)];
            args.extend(values);
            editor.event(
                &Event {
                    addr: "/gui_event".into(),
                    args,
                },
                0,
            );
        }
        editor.add_file(
            new_json(r#"{"path":"/in/take50.wav","workspace":"/work","frames":20000}"#).unwrap(),
        );
        let fresh = editor.focus_corrections();
        assert_eq!(
            fresh[0].props["view_len"], 0.0,
            "a new file fits its own extent"
        );
        assert_eq!(fresh[0].props["sel_len"], 0);
        assert_eq!(fresh[0].props["y_start"], 0.0);
        assert_eq!(fresh[0].props["y_len"], 1.0);
        editor.focus_file(1).unwrap();
        let restored = editor.focus_corrections();
        assert_eq!(restored[0].props["view_start"], 1200.0);
        assert_eq!(restored[0].props["view_len"], 2000.0);
        assert_eq!(restored[0].props["y_start"], 0.25);
        assert_eq!(restored[0].props["y_len"], 0.5);
        assert_eq!(restored[0].props["cursor"], 100);
        assert_eq!(restored[0].props["sel_start"], 300);
        assert_eq!(restored[0].props["sel_len"], 50);
    }

    #[test]
    fn focus_rebinds_file_state_without_copying_the_window_or_its_conversation() {
        let mut editor =
            new_json(r#"{"path":"/in/take3.wav","workspace":"/work","frames":100}"#).unwrap();
        editor.window_state.files_widget = Some(40);
        editor.window_state.pane = Some(11);
        editor.window_state.lane = Some(13);
        editor.window_state.conversation = Conversation::new(17);
        editor.window_state.workspace = Some("/work".into());
        call(
            &mut editor,
            json!({"verb":"window", "widget":10, "pane":11, "lane":13, "meter":12, "filesWidget":40}),
        );
        editor.file.presentation.cursor = 31;
        editor.file.presentation.selection = Some((10, 40));
        editor.file.presentation.folded.insert(0);
        editor.file.presentation.views = Views::Stacked;
        let contents = editor.file.contents.clone();
        let first = editor.focused_file();
        editor.add_file(
            new_json(r#"{"path":"/in/take50.wav","workspace":"/work","frames":200,"channels":6}"#)
                .unwrap(),
        );
        let second = editor.focused_file();
        assert_ne!(first, second);
        assert_eq!(editor.window_state.conversation.applied, 17);
        assert_eq!(editor.window_state.files_widget, Some(40));
        assert_eq!(editor.window_state.workspace.as_deref(), Some("/work"));
        assert_eq!(editor.window_state.binding_generation, 1);
        editor.focus_file(first).unwrap();
        assert_eq!(editor.file.contents, contents);
        assert_eq!(editor.file.presentation.cursor, 31);
        assert_eq!(editor.file.presentation.selection, Some((10, 40)));
        assert!(editor.file.presentation.folded.contains(&0));
        assert_eq!(editor.file.presentation.views, Views::Stacked);
        assert_eq!(editor.window_state.binding_generation, 2);
        editor.window(10, Some(12));
        assert_eq!(
            editor.window_state.binding_generation, 2,
            "redraw retains the binding"
        );
        editor.focus_file(second).unwrap();
        let third_generation = editor.window_state.binding_generation;
        editor.close_file(first).unwrap();
        assert_eq!(editor.window_state.binding_generation, third_generation);
        assert!(editor.focus_file(first).is_err());
    }

    #[test]
    fn redraw_keeps_the_playhead_bound_to_the_playing_file() {
        fn anchor(tree: &Value, widget: i64) -> Option<f64> {
            if tree["id"] == widget {
                return tree["axes"]["x"]["playhead_at"].as_f64();
            }
            tree["children"]
                .as_array()?
                .iter()
                .find_map(|child| anchor(child, widget))
        }
        let mut editor =
            new_json(r#"{"path":"/in/take3.wav","workspace":"/work","frames":100}"#).unwrap();
        call(
            &mut editor,
            json!({"verb":"window", "widget":10, "pane":11, "lane":13}),
        );
        let first = editor.focused_file();
        editor.add_file(
            new_json(r#"{"path":"/in/take50.wav","workspace":"/work","frames":200}"#).unwrap(),
        );
        let second = editor.focused_file();
        call(&mut editor, json!({"verb":"playing", "file":first}));
        for (file, expected) in [(second, -1.0), (first, 0.0), (second, -1.0)] {
            editor.focus_file(file).unwrap();
            for views in [Views::Waveform, Views::Stacked] {
                editor.file.presentation.views = views;
                let tree = editor.window(10, None);
                assert_eq!(anchor(&tree, 11), Some(expected));
                // Repeated structural redraws must preserve the same association.
                let tree = editor.window(10, None);
                assert_eq!(anchor(&tree, 11), Some(expected));
            }
        }
        call(&mut editor, json!({"verb":"playing", "file":null}));
        let tree = editor.window(10, None);
        assert_eq!(anchor(&tree, 11), Some(0.0));
    }

    #[test]
    fn transport_projects_only_its_file_and_resizes_the_existing_meter() {
        let mut editor =
            new_json(r#"{"path":"/in/take3.wav","workspace":"/work","frames":100}"#).unwrap();
        call(
            &mut editor,
            json!({"verb":"sync", "meters":{"bus":-1,"channels":1}}),
        );
        call(
            &mut editor,
            json!({"verb":"window", "widget":10, "pane":11, "lane":13, "meter":12, "filesWidget":40}),
        );
        editor.file.presentation.views = Views::Stacked;
        let first = editor.focused_file();
        editor.add_file(
            new_json(r#"{"path":"/in/take50.wav","workspace":"/work","frames":200}"#).unwrap(),
        );
        editor.file.presentation.views = Views::Stacked;
        let out = call(
            &mut editor,
            json!({"verb":"playing", "file":first, "meters":{"bus":-1,"channels":1}}),
        );
        for widget in [10, 11, 13] {
            let correction = out["corrections"]
                .as_array()
                .unwrap()
                .iter()
                .find(|c| c["widget"] == widget)
                .unwrap();
            assert_eq!(correction["props"]["playhead_at"], -1.0);
        }
        let meter = out["corrections"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["widget"] == 12)
            .unwrap();
        assert_eq!(
            meter["props"],
            json!({"bus":-1,"channels":1,"source":editor.focused_file().to_string()}),
            "the file shown, whose lamps the stop leaves lit"
        );
        let stopped = call(
            &mut editor,
            json!({"verb":"playing", "file":null, "meters":{"bus":-1,"channels":1}}),
        );
        let meter = stopped["corrections"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["widget"] == 12)
            .unwrap();
        assert_eq!(
            meter["props"],
            json!({"bus":-1,"channels":1,"source":editor.focused_file().to_string()}),
            "the file shown, whose lamps the stop leaves lit"
        );
    }

    /// **The meter is drawn before the playback says where it writes**: the
    /// window holds it from the start, reading no bus, and the answer that
    /// says where points it there. A window with no file draws no meter, and
    /// nothing corrects one.
    #[test]
    fn a_meter_is_drawn_before_the_playback_says_where_it_writes() {
        let mut editor =
            new_json(r#"{"path":"/in/take3.wav","workspace":"/work","frames":100}"#).unwrap();
        let tree = call(
            &mut editor,
            json!({"verb":"window", "widget":10, "meter":12}),
        );
        assert!(
            tree.to_string()
                .contains(r#""bus":-1,"channels":1,"frame":true,"id":12,"rate":"control""#),
            "{tree}"
        );
        let out = call(
            &mut editor,
            json!({"verb":"sync", "meters":{"bus":7,"channels":1}}),
        );
        assert_eq!(
            out["corrections"],
            json!([{"widget":12, "props":{"bus":7,"channels":1,
                "source":editor.focused_file().to_string()}}])
        );
        let mut empty = new_json(r#"{"empty": true}"#).unwrap();
        let tree = call(
            &mut empty,
            json!({"verb":"window", "widget":10, "meter":12}),
        );
        assert!(!tree.to_string().contains(r#""type":"meter""#), "{tree}");
        let out = call(
            &mut empty,
            json!({"verb":"playing", "file":null, "meters":{"bus":7,"channels":1}}),
        );
        assert!(
            out["corrections"]
                .as_array()
                .unwrap()
                .iter()
                .all(|c| c["widget"] != 12),
            "{out}"
        );
    }
}
