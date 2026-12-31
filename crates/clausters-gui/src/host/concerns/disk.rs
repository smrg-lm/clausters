//! The host's methods over the disk's listings ([`crate::host::disk`]).

use crate::host::Host;
#[cfg(not(target_arch = "wasm32"))]
use crate::host::disk::long::At;
use crate::host::disk::long::{Found, Long, raw_list};
use crate::host::disk::*;
use clausters_core::wire::osc::{OscMessage, OscType};
use std::sync::Arc;

/// Frames of a list read at a time for the clipboard.
const COPY_FRAMES: usize = 1 << 16;

/// **A span of a list being read for the clipboard**, under a take key of
/// its own, so its answers are no view's and an edit made meanwhile changes
/// nothing of it.
#[derive(Debug)]
pub(crate) struct SpanCopy {
    key: i32,
    /// The value it is read to and ends at, interleaved.
    next: usize,
    end: usize,
    samples: Vec<f32>,
    channels: usize,
    sample_rate: f64,
}

impl SpanCopy {
    fn ask(&self) -> OscMessage {
        let values = (self.end - self.next).min(COPY_FRAMES * self.channels);
        OscMessage {
            addr: "/buffer_getRange".into(),
            args: vec![
                OscType::Int(self.key),
                crate::host::fetch::index_arg(self.next),
                OscType::Int(values as i32),
            ],
        }
    }
}

impl Host {
    /// **Reads `frames` of `list` from `start` onto the clipboard**, the last
    /// asked in place of one still being read, or says why it is not.
    pub(crate) fn copy_from_list(
        &mut self,
        list: &Arc<List>,
        (start, frames): (u64, u64),
        sample_rate: f64,
    ) -> Result<(), String> {
        let channels = list.channels.max(1);
        let start = (start as usize).min(list.frames);
        let end = start.saturating_add(frames as usize).min(list.frames);
        let Some(disk) = self.disk.as_ref().filter(|_| end > start) else {
            return Err("this source has no samples the host can read".into());
        };
        let samples = clausters_core::platform::memory::vec_for((end - start) * channels)?;
        let copy = SpanCopy {
            key: self.next_list_key,
            next: start * channels,
            end: end * channels,
            samples,
            channels,
            sample_rate,
        };
        self.next_list_key -= 1;
        disk.define(copy.key, Arc::clone(list));
        disk.ask(copy.ask());
        if let Some(was) = self.copying.replace(copy) {
            disk.forget(was.key);
        }
        Ok(())
    }

    /// **An answer to a span being copied**: the next is asked, or the whole
    /// of it is on the clipboard. Whether `msg` was one.
    pub(crate) fn on_copied(&mut self, msg: &OscMessage) -> bool {
        let Some(copy) = &mut self.copying else {
            return false;
        };
        if msg.addr != "/buffer_getRange.reply" || msg.args.first() != Some(&OscType::Int(copy.key))
        {
            return false;
        }
        let before = copy.samples.len();
        if let Some(OscType::Blob(bytes)) = msg.args.get(2) {
            (copy.samples).extend(clausters_core::wire::osc::blob_samples(bytes));
        }
        let got = copy.samples.len() - before;
        copy.next += got;
        if got > 0 && copy.next < copy.end {
            if let Some(disk) = &self.disk {
                disk.ask(copy.ask());
            }
            return true;
        }
        if let Some(copy) = self.copying.take() {
            if let Some(disk) = &self.disk {
                disk.forget(copy.key);
            }
            let channels = copy.channels as u32;
            (self.clipboard).put_samples(copy.samples.into(), channels, copy.sample_rate);
        }
        true
    }

    /// **Gives the host its way to the answerer**, and tells it every list
    /// the windows already name.
    pub fn set_disk_link(&mut self, link: Box<dyn DiskLink>) {
        for (key, list) in &self.lists {
            link.define(*key, Arc::clone(list));
        }
        self.disk = Some(link);
    }

    /// **The take keys whose list changed or was freed** since the last call: a front
    /// drops what it asked about them before (`BufferFetches::forget`), since
    /// the answer is the new list's from wherever it had reached -- a summary
    /// walked on to the old length, the rest of the take drawn as silence.
    pub(crate) fn take_relisted(&mut self) -> Vec<i32> {
        std::mem::take(&mut self.relisted)
    }

    /// **Sends a fetch-machine message about a list to the answerer**, which
    /// answers it the way a server answers about a buffer.
    pub fn ask_disk(&self, msg: OscMessage) {
        match &self.disk {
            Some(disk) => disk.ask(msg),
            None => crate::host::diag::warn!(
                "{}: a list of segments is drawn here and this front reads no files",
                msg.addr
            ),
        }
    }

    /// **Settles how each of `long`, by widget, is read**, by the size of its
    /// file on the disk: whether there was any.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn settle_from_disk(&mut self, def: i32, long: Vec<(i32, Long)>) -> bool {
        let any = !long.is_empty();
        for (widget, long) in long {
            // a file that is not there is said as it is read
            let found = match &long.at {
                At::Held(_) => None,
                At::File(path) => native::stat(path).ok().map(|stat| Found {
                    path: path.clone(),
                    stat,
                    folder: None,
                }),
            };
            self.settle_long(def, widget, &long, found);
        }
        any
    }

    /// **Settles how widget `widget` of window `def` reads its long samples**:
    /// a span at a time, as a list over their file, or whole where there are
    /// too few, no file was found or nothing can be written. The view is told
    /// and asks again, for the list or for the whole, which the front's next
    /// pass over what was told to read again serves.
    pub(crate) fn settle_long(&mut self, def: i32, widget: i32, long: &Long, found: Option<Found>) {
        self.long.retain(|list| list.strong_count() > 0);
        let known = self.long.iter().filter_map(std::sync::Weak::upgrade);
        let folder = || match &self.disk {
            Some(disk) => disk.folder(),
            None => Err("this front reads no files".into()),
        };
        let list = raw_list(long, found, known, folder).unwrap_or_else(|_e| {
            crate::host::diag::warn!("widget {widget}: its samples are read whole: {_e}");
            None
        });
        if let Some(list) = &list
            && !(self.long.iter()).any(|known| known.as_ptr() == Arc::as_ptr(list))
        {
            self.long.push(Arc::downgrade(list));
        }
        let view = self.window_def_mut(def).and_then(|t| t.find_mut(widget));
        if let Some(el) = view.and_then(|w| w.bulk_target_mut().kind.as_samples_mut()) {
            el.settle_long(list);
        }
        self.sync_lists();
    }

    /// **Brings the lists the windows name in step with the answerer**: a
    /// list with no take key yet is given one, a key whose list changed is
    /// told the new one, and a key nothing names any more is forgotten. Run
    /// wherever a tree or a list can have changed -- a def, a free, a set of
    /// `segments` -- before the front asks about any of them.
    pub(crate) fn sync_lists(&mut self) {
        let mut named: std::collections::HashMap<i32, Arc<List>> = std::collections::HashMap::new();
        let mut next = self.next_list_key;
        for (_, tree) in self.window_defs.iter_mut() {
            crate::host::takes::samples_views(tree, &mut |el| {
                let Some(list) = el.segments() else {
                    return false;
                };
                let key = match el.source_buffer() {
                    Some(key) if is_list_key(key) && !named.contains_key(&key) => key,
                    _ => {
                        let key = next;
                        next -= 1;
                        el.name_list(key);
                        key
                    }
                };
                named.insert(key, list);
                true
            });
        }
        self.next_list_key = next;
        for (key, list) in &named {
            if self.lists.get(key).is_some_and(|was| **was != **list) {
                self.relisted.push(*key);
            }
        }
        // A summary of a freed list can never finish. Retire its fetch too,
        // or it keeps a summary slot occupied when another window opens.
        self.relisted.extend(
            self.lists
                .keys()
                .filter(|key| !named.contains_key(key))
                .copied(),
        );
        if let Some(disk) = &self.disk {
            for (key, list) in &named {
                if self.lists.get(key).is_none_or(|was| **was != **list) {
                    disk.define(*key, Arc::clone(list));
                }
            }
            for key in self.lists.keys().filter(|k| !named.contains_key(k)) {
                disk.forget(*key);
            }
        }
        self.lists = named;
        // **A list's length is known as it is named**, before its picture is
        // read: its axis spans it from the start, and a view set in the same
        // answer (a paste shown whole) stands against the take it is about.
        fn lengths(w: &crate::host::widget::Widget, out: &mut Vec<(i32, usize)>) {
            if let (Some(id), Some(list)) = (w.id, w.kind.as_samples().and_then(|s| s.segments())) {
                out.push((id, list.frames));
            }
            for c in &w.children {
                lengths(c, out);
            }
        }
        for def_id in self.window_def_ids() {
            let mut found = Vec::new();
            if let Some(tree) = self.window_def(def_id) {
                lengths(tree, &mut found);
            }
            for (id, frames) in found {
                self.set_take_total(id, frames);
                // a view with an overview keeps the envelope the overview
                // draws through an edit, whatever it draws itself
                let on = self.has_overview(def_id, id);
                let view = self.window_def_mut(def_id).and_then(|t| t.find_mut(id));
                if let Some(el) = view.and_then(|w| w.bulk_target_mut().kind.as_samples_mut()) {
                    el.set_overviewed(on);
                }
            }
        }
    }
}
