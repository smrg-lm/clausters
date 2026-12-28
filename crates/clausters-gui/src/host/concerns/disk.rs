//! The host's methods over the disk's listings ([`crate::host::disk`]).

use crate::host::Host;
use crate::host::disk::*;
use clausters_core::wire::osc::OscMessage;
use std::sync::Arc;

impl Host {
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
