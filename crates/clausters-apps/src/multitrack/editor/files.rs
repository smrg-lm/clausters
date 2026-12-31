//! **The window's files**: its Save and Save as, its Open, its imports, and
//! the forms each asks in.
//!
//! Nothing here reads or writes a file: what a form came to is named in the
//! [`Outcome`], which the holder carries out.

use super::*;

impl MultitrackEditor {
    /// **A save from the window**: where the multitrack saves, or -- for one
    /// with no file yet, in a window with dialogs -- the Save as form, which
    /// asks where.
    pub(super) fn save_from_window(
        &mut self,
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        if !self.saves {
            return (Some("this window writes no file".into()), Vec::new());
        }
        if self.untitled && self.dialogs.numbered(dialogs::forms()) {
            return self.open_save_as();
        }
        if let Some(why) = self.stake() {
            return self.ask_over(why);
        }
        let file = self.file();
        let to = file.save_to.clone().unwrap_or_else(|| file.path.clone());
        if let Some(to) = to {
            crate::on_disk::make_room(file.disk.as_ref(), &to);
        }
        out.save = true;
        (None, Vec::new())
    }

    /// **What a save where the multitrack saves would lose**
    /// ([`crate::on_disk`]), or `None`.
    pub(crate) fn stake(&self) -> Option<String> {
        let file = self.file();
        let path = match &file.save_to {
            Some(to) => to.as_ref()?,
            None => file.path.as_ref()?,
        };
        file.disk.as_ref()?.at_stake(path, None)
    }

    /// **The question over a file that would lose something**, saying `says`.
    pub(super) fn ask_over(&mut self, says: String) -> (Option<String>, Vec<Correction>) {
        if !self.dialogs.numbered(dialogs::forms()) {
            return (Some(crate::on_disk::refused(&says)), Vec::new());
        }
        let values = [(crate::forms::SAYS.to_string(), says)].into();
        let shown = self.dialogs.open(dialogs::Form::Over, values);
        (None, crate::forms::corrections(shown))
    }

    /// **What the close form was up for goes**, once the save it waits for
    /// is asked.
    fn go_on(&mut self, out: &mut Outcome) {
        match self.leaving.take() {
            Some(Leaving::Window) => out.close = true,
            Some(Leaving::File(change)) => out.file = Some(change),
            None => {}
        }
    }

    /// **The Save as form, up**, on the file the multitrack is saved to, or
    /// holding nothing where it has none.
    pub(super) fn open_save_as(&mut self) -> (Option<String>, Vec<Correction>) {
        if !self.saves {
            return (Some("this window writes no file".into()), Vec::new());
        }
        if !self.dialogs.numbered(dialogs::forms()) {
            return (Some("this window has no dialogs".into()), Vec::new());
        }
        let path = self.saved_at();
        let values = path.map(|path| (crate::forms::PATH.to_string(), path));
        let values = values.into_iter().collect();
        let shown = self.dialogs.open(dialogs::Form::SaveAs, values);
        (None, crate::forms::corrections(shown))
    }

    /// **Whether `event` is said by one of the window's forms**: its
    /// dialogs or its close form, which answer with no multitrack open.
    pub(crate) fn holds_form(&self, event: &Event) -> bool {
        let Some(widget) = event.args.first().and_then(Value::as_i64) else {
            return false;
        };
        self.close_form.is_some_and(|ids| ids.contains(widget))
            || self.dialogs.name(widget).is_some()
    }

    /// **The close form, up for `leaving`**, or why it cannot be: a window
    /// with no form to ask in stays as it is.
    pub(super) fn ask_with_form(&mut self, leaving: Leaving) -> (Option<String>, Vec<Correction>) {
        let Some(ids) = self.close_form else {
            return (
                Some(
                    "this window has changes that are not saved, and no form to ask about them"
                        .into(),
                ),
                Vec::new(),
            );
        };
        self.leaving = Some(leaving);
        (None, crate::closing::shown(&ids, true))
    }

    /// **The Open form, up**: the host's file dialog, where the hand last
    /// left it.
    pub(super) fn open_file_form(&mut self) -> (Option<String>, Vec<Correction>) {
        if !self.dialogs.numbered(dialogs::forms()) {
            return (Some("this window has no dialogs".into()), Vec::new());
        }
        let shown = self.dialogs.open(dialogs::Form::Open, Default::default());
        (None, crate::forms::corrections(shown))
    }

    /// **What a widget of the dialogs said**: the file dialog cancelled, or
    /// what it chose -- the path the multitrack is saved under, which the
    /// outcome names for the holder to write, or the multitrack to open, which
    /// is opened as File > Open opens it.
    pub(super) fn form_event(
        &mut self,
        name: &str,
        tag: &str,
        values: &[Value],
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        use crate::forms::Said;
        let Some(said) = self.dialogs.read(name, tag, values) else {
            return (None, Vec::new());
        };
        let Some(open) = self.dialogs.up().cloned() else {
            return (None, Vec::new());
        };
        match said {
            Said::Field(name, _) => {
                let follow = crate::forms::corrections(self.dialogs.follow(&name));
                (None, follow)
            }
            // another name, which keeps both files
            Said::Apart if matches!(open.form, dialogs::Form::Over | dialogs::Form::Changed) => {
                self.open_save_as()
            }
            Said::Accept | Said::Apart
                if matches!(
                    open.form,
                    dialogs::Form::RemoveSources | dialogs::Form::RemoveUnused
                ) =>
            {
                let used = open.form == dialogs::Form::RemoveSources;
                self.removal_answered(used, said == Said::Apart, out)
            }
            // the files stay, and the folder is chosen again
            Said::Apart if open.form == dialogs::Form::RenderOver => {
                let mut corrections = crate::forms::corrections(self.dialogs.hide());
                corrections.extend(crate::forms::corrections(
                    self.dialogs
                        .open(dialogs::Form::RenderFolder, Default::default()),
                ));
                (None, corrections)
            }
            // the file another program changed, read again over this
            // window's work
            Said::Accept if open.form == dialogs::Form::Changed => {
                if let Some(path) = self.file().path.clone() {
                    Converse::read_changed(self, &path, out);
                }
                (None, crate::forms::corrections(self.dialogs.hide()))
            }
            // the file gone from the disk, written again
            Said::Accept if open.form == dialogs::Form::Gone => {
                let mut corrections = crate::forms::corrections(self.dialogs.hide());
                let (reason, shown) = self.save_from_window(out);
                corrections.extend(shown);
                (reason, corrections)
            }
            Said::Accept if open.form == dialogs::Form::Over => {
                out.save = true;
                self.go_on(out);
                (None, crate::forms::corrections(self.dialogs.hide()))
            }
            Said::Cancel | Said::Apart => {
                self.importing = None;
                self.removing.clear();
                self.finding = None;
                self.rendering = None;
                self.leaving = None;
                (None, crate::forms::corrections(self.dialogs.hide()))
            }
            Said::Accept if open.form == dialogs::Form::Open => self.open_chosen(open.paths(), out),
            Said::Accept
                if matches!(
                    open.form,
                    dialogs::Form::FindAudio | dialogs::Form::FindNotes
                ) =>
            {
                self.found_answered(open.path(), out)
            }
            // a verb over the boxes held, its numbers answered
            Said::Accept if matches!(open.form, dialogs::Form::Repeat | dialogs::Form::Strip) => {
                let hidden = crate::forms::corrections(self.dialogs.hide());
                let (tag, args) = region_verbs::answered(&open);
                let widget = self.window.map_or(-1, i64::from);
                let (reason, mut corrections) = self
                    .region_verb(widget, tag, &args, out)
                    .unwrap_or_default();
                corrections.splice(0..0, hidden);
                (reason, corrections)
            }
            Said::Accept
                if matches!(
                    open.form,
                    dialogs::Form::RecordInputs
                        | dialogs::Form::SaveTemplate
                        | dialogs::Form::OpenTemplate
                ) =>
            {
                self.timeline_answered(&open, out)
            }
            Said::Accept
                if matches!(
                    open.form,
                    dialogs::Form::Render
                        | dialogs::Form::RenderFile
                        | dialogs::Form::RenderFolder
                        | dialogs::Form::RenderOver
                ) =>
            {
                self.render_answered(&open, out)
            }
            Said::Accept
                if matches!(
                    open.form,
                    dialogs::Form::ImportAudio
                        | dialogs::Form::ImportMidi
                        | dialogs::Form::AudioOptions
                        | dialogs::Form::MidiOptions
                ) =>
            {
                self.import_answered(&open, out)
            }
            Said::Accept => {
                let path = open.path();
                let hidden = crate::forms::corrections(self.dialogs.hide());
                let Some(path) = path else {
                    return (Some("a multitrack is saved under a path".into()), hidden);
                };
                out.save_as = Some(path);
                self.go_on(out);
                (None, hidden)
            }
        }
    }

    /// **The multitrack chosen in the Open form, opened**: the form goes down
    /// and the window's multitrack changes, asking first when it has unsaved
    /// work. With none chosen the form stays up and says so.
    pub(super) fn open_chosen(
        &mut self,
        paths: &[String],
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        let Some(path) = paths.first().cloned() else {
            return (Some("select a multitrack to open".into()), Vec::new());
        };
        let mut corrections = crate::forms::corrections(self.dialogs.hide());
        let (reason, asked) = crate::closing::change_file(self, FileChange::Open(path), out);
        corrections.extend(asked);
        (reason, corrections)
    }

    /// **File > Import, asked**: the host's chooser up for the files, the
    /// track the first lands on kept until they are chosen.
    pub(super) fn ask_import(
        &mut self,
        kind: crate::multitrack::import::Kind,
        track: Option<u64>,
    ) -> (Option<String>, Vec<Correction>) {
        if !self.has_document() {
            return (Some("no file is open".into()), Vec::new());
        }
        if !self.dialogs.numbered(dialogs::forms()) {
            return (Some("this window has no dialogs".into()), Vec::new());
        }
        self.importing = Some((kind, track, Vec::new()));
        let form = match kind {
            crate::multitrack::import::Kind::Audio => dialogs::Form::ImportAudio,
            crate::multitrack::import::Kind::Midi => dialogs::Form::ImportMidi,
            // made from nothing: it asks for none
            crate::multitrack::import::Kind::Notes => return (None, Vec::new()),
        };
        let shown = self.dialogs.open(form, Default::default());
        (None, crate::forms::corrections(shown))
    }

    /// **An import's form answered**: the files chosen, and then what to do
    /// with them asked -- of sound files only where the multitrack has a
    /// folder to copy into -- or, with that answered too, the import handed
    /// to the holder.
    fn import_answered(
        &mut self,
        open: &crate::forms::Open<dialogs::Form>,
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        use crate::multitrack::import::{Kind, Request};
        let Some((kind, track, mut paths)) = self.importing.take() else {
            return (None, crate::forms::corrections(self.dialogs.hide()));
        };
        let options = match open.form {
            dialogs::Form::ImportAudio | dialogs::Form::ImportMidi => {
                if open.paths().is_empty() {
                    self.importing = Some((kind, track, paths));
                    return (Some("select the files to import".into()), Vec::new());
                }
                paths = open.paths().to_vec();
                match kind {
                    Kind::Audio if !self.untitled => Some((
                        dialogs::Form::AudioOptions,
                        [
                            (dialogs::FILES, dialogs::REFERENCED),
                            (dialogs::PLACE, dialogs::ON_TRACKS),
                        ]
                        .as_slice(),
                    )),
                    Kind::Audio | Kind::Notes => None,
                    Kind::Midi => Some((dialogs::Form::MidiOptions, [].as_slice())),
                }
            }
            _ => None,
        };
        if let Some((form, values)) = options {
            let mut values: std::collections::BTreeMap<String, String> = values
                .iter()
                .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
                .collect();
            if form == dialogs::Form::MidiOptions {
                // the file's map where the multitrack has nothing to keep
                let empty = self.multitrack().regions().next().is_none();
                values.insert(dialogs::TRACKS.into(), dialogs::SPLIT.into());
                let tempo = if empty {
                    dialogs::FILE_TEMPO
                } else {
                    dialogs::KEEP_TEMPO
                };
                values.insert(dialogs::TEMPO.into(), tempo.into());
            }
            self.importing = Some((kind, track, paths));
            let shown = self.dialogs.open(form, values);
            return (None, crate::forms::corrections(shown));
        }
        let hidden = crate::forms::corrections(self.dialogs.hide());
        out.import = Some(Request {
            kind,
            paths,
            at: Some(self.cursor()),
            end: None,
            track,
            copy: open.form == dialogs::Form::AudioOptions
                && open.value(dialogs::FILES) == dialogs::COPIED,
            split: open.form != dialogs::Form::MidiOptions
                || open.value(dialogs::TRACKS) != dialogs::WHOLE,
            tempo: (open.form == dialogs::Form::MidiOptions)
                .then(|| open.value(dialogs::TEMPO) == dialogs::FILE_TEMPO),
            place: open.form != dialogs::Form::AudioOptions
                || open.value(dialogs::PLACE) != dialogs::SOURCES_ONLY,
        });
        (None, hidden)
    }

    /// Whether an import's forms are asking.
    pub fn importing(&self) -> bool {
        self.importing.is_some()
    }

    /// **The window's working folder**, where the peaks of what an
    /// untitled multitrack reads are kept; none for a window opened without
    /// one.
    pub fn workspace(&self) -> Option<&str> {
        self.workspace.as_deref()
    }

    /// **The project its host is in**, which is where a multitrack with no
    /// file yet keeps what it makes; none outside one.
    pub fn project(&self) -> Option<&str> {
        self.project.as_deref()
    }

    /// The file the multitrack is saved to, where it has one.
    pub(super) fn saved_at(&self) -> Option<String> {
        let file = self.file();
        match (&file.save_to, &file.path) {
            (Some(Some(path)), _) | (None, Some(path)) => Some(path.clone()),
            _ => None,
        }
    }

    /// **Where what the window makes goes**: the folder of the file it is
    /// saved to (or will be), or for one with no file yet the project its
    /// host is in; none outside either. Where an import copies its files and
    /// a render writes its sources.
    pub(crate) fn made_place(&self) -> Option<crate::multitrack::sources::Place> {
        match self.saved_at() {
            Some(path) => Some(crate::multitrack::sources::Place::of(&path)),
            None => crate::multitrack::sources::Place::untitled(self.project()),
        }
    }
}
