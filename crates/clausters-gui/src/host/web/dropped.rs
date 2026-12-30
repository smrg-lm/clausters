//! **Files dragged onto a page's canvas** from the desktop: the browser's
//! drag of files, made the front's carry from outside
//! ([`crate::host::front::outside`]), as a window on a desktop makes winit's.
//!
//! What a browser lets a page read of a drag differs before and after it
//! is let go. While it moves, only each file's media type is known: the
//! carry is offered as files named by their type (`dropped/1.wav`), which
//! is what a target judges a file by, and as not yet known where a type is
//! missing -- taken, then, until the names say otherwise. Let go, the names
//! are known: the files are offered again under the names they are to have
//! in the page's storage, and only where they are taken are they copied
//! there and dropped. A path in a page is its storage (`docs/decisions.md`,
//! "A path in a page is its own storage"), so what lands is files of it.
//!
//! **Where they go: `/dropped`**, at the storage's root, each under its own
//! name or the name a copy is given beside one already there
//! ([`copy_name`]), so nothing there is replaced; one that is there already
//! is not copied again ([`name_in`]). A file dragged in from
//! the desktop is outside the folder of whatever takes it, on a desktop as
//! in a page, and a target that keeps its files in a folder of its own
//! copies or moves them there as it would any other.

use std::cell::Cell;
use std::rc::Rc;

use wasm_bindgen::prelude::Closure;
use wasm_bindgen::{JsCast, JsValue};

use super::files::{field, holds_opfs, list_opfs, write_blob};
use super::{HostEvent, HostId, SurfaceOf, WebApp, WebEvent, web_proxy};
use crate::host::files::{copy_name, join};
use crate::host::front::dock::Docked;
use crate::host::front::outside::{self, Outsider};

/// The folder of the page's storage files dragged in are copied into, whole
/// as every path of it: a document saved in another folder names a file by it.
pub(super) const DROPPED: &str = "/dropped";

/// The browser's events of a drag over an element.
const EVENTS: [&str; 4] = ["dragenter", "dragover", "dragleave", "drop"];

/// **What the browser said of a drag of files over a canvas.**
pub(super) enum Drag {
    /// Over the canvas at `at` (in its device pixels), carrying files known
    /// by their media types (`None` where one has none).
    Over {
        at: (f64, f64),
        types: Option<Vec<String>>,
    },
    /// It left the canvas.
    Left,
    /// Let go at `at`: the files, each its name and the browser's `File`.
    Dropped {
        at: (f64, f64),
        files: Vec<(String, JsValue)>,
    },
}

/// **A file let go, named in the page's storage**: its path there, and the
/// browser's `File` to copy to it, none where the storage holds it already.
pub(super) struct Named {
    path: String,
    copy: Option<JsValue>,
}

/// The listeners on a canvas, removed when it goes.
pub(super) struct Dropper {
    canvas: web_sys::EventTarget,
    listener: Closure<dyn FnMut(web_sys::Event)>,
}

impl Drop for Dropper {
    fn drop(&mut self) {
        for name in EVENTS {
            let _ = self
                .canvas
                .remove_event_listener_with_callback(name, self.listener.as_ref().unchecked_ref());
        }
    }
}

/// Whether a drag carries files, as its `types` say.
fn carries_files(data: &JsValue) -> bool {
    js_sys::Array::from(&field(data, "types"))
        .iter()
        .any(|t| t.as_string().as_deref() == Some("Files"))
}

/// The media type of each file a drag carries; `None` where one has none.
fn types(data: &JsValue) -> Option<Vec<String>> {
    let items = js_sys::Array::from(&field(data, "items"));
    let mut out = Vec::new();
    for item in items.iter() {
        if field(&item, "kind").as_string().as_deref() != Some("file") {
            continue;
        }
        match field(&item, "type").as_string() {
            Some(t) if !t.is_empty() => out.push(t),
            _ => return None,
        }
    }
    Some(out)
}

/// The files a drop carries: each its name and the browser's `File`.
fn files(data: &JsValue) -> Vec<(String, JsValue)> {
    js_sys::Array::from(&field(data, "files"))
        .iter()
        .filter_map(|f| Some((field(&f, "name").as_string()?, f)))
        .collect()
}

/// **A name a file of media type `mime` could have**, for a target to judge
/// it by while only its type is known: the type's own word, as the
/// extensions of the kinds the host reads spell it.
pub(super) fn named_by_type(n: usize, mime: &str) -> String {
    let word = mime.rsplit('/').next().unwrap_or("");
    let word = word.strip_prefix("x-").unwrap_or(word);
    // most types are named by an extension of their kind already
    // (`audio/wav`, `audio/x-aiff`, `audio/flac`, `audio/midi`)
    let extension = match word {
        "vnd.wave" => "wav",
        "mpeg" | "mpeg3" => "mp3",
        "vorbis" => "ogg",
        other => other,
    };
    join(DROPPED, &format!("{n}.{extension}"))
}

impl Dropper {
    /// The listeners on `canvas`, telling host `host` of drags over `to`;
    /// `taken` says whether the place under the pointer takes what is
    /// carried, as the loop last found, which is what the browser is shown.
    pub(super) fn attach(
        host: HostId,
        to: SurfaceOf,
        canvas: web_sys::EventTarget,
        taken: Rc<Cell<bool>>,
    ) -> Option<Self> {
        let send = move |drag: Drag| {
            if let Some(proxy) = web_proxy() {
                let _ = proxy.send_event(HostEvent::To(host, WebEvent::Dragged { to, drag }));
            }
        };
        let listener = Closure::<dyn FnMut(web_sys::Event)>::new(move |event: web_sys::Event| {
            let data = field(&event, "dataTransfer");
            if data.is_undefined() || data.is_null() || !carries_files(&data) {
                return;
            }
            let at = event
                .dyn_ref::<web_sys::MouseEvent>()
                .map_or((0.0, 0.0), |m| {
                    let ratio = web_sys::window().map_or(1.0, |w| w.device_pixel_ratio());
                    (
                        f64::from(m.offset_x()) * ratio,
                        f64::from(m.offset_y()) * ratio,
                    )
                });
            match event.type_().as_str() {
                "dragenter" | "dragover" => {
                    // what lets it be dropped here at all, shown as a copy
                    // where it is taken and as nothing where it is not
                    event.prevent_default();
                    let effect = if taken.get() { "copy" } else { "none" };
                    let _ = js_sys::Reflect::set(
                        &data,
                        &JsValue::from_str("dropEffect"),
                        &JsValue::from_str(effect),
                    );
                    send(Drag::Over {
                        at,
                        types: types(&data),
                    });
                }
                "dragleave" => send(Drag::Left),
                "drop" => {
                    event.prevent_default();
                    send(Drag::Dropped {
                        at,
                        files: files(&data),
                    });
                }
                _ => {}
            }
        });
        for name in EVENTS {
            canvas
                .add_event_listener_with_callback(name, listener.as_ref().unchecked_ref())
                .ok()?;
        }
        Some(Dropper { canvas, listener })
    }
}

impl WebApp {
    /// **The window or pane under `at` of canvas `to`**, and the point in
    /// its pixels.
    fn dragged_over(
        &self,
        to: SurfaceOf,
        (x, y): (f64, f64),
    ) -> Option<(i32, (f64, f64), Option<usize>)> {
        match to {
            SurfaceOf::Window(def) => Some((def, (x, y), None)),
            SurfaceOf::Shell(which) => self.shell_carried_at(which, (x, y)),
        }
    }

    /// **What the browser said of a drag of files over canvas `to`.**
    pub(super) fn on_dragged(&mut self, to: SurfaceOf, drag: Drag) {
        match drag {
            Drag::Over { at, types } => {
                if !self.dragging_in {
                    self.dragging_in = true;
                    self.outside_entered();
                    if let Some(types) = types {
                        let names = types
                            .iter()
                            .enumerate()
                            .map(|(n, t)| named_by_type(n + 1, t))
                            .collect();
                        self.outside_items(outside::files(names));
                    }
                }
                let over = self.dragged_over(to, at);
                let taken = self.outside_at(over);
                self.drag_taken.set(taken || !self.outside.knows());
            }
            // over a canvas of none of the host's windows: nothing there
            // takes it. The drag may come back, or have ended here (a browser
            // ends a refused one with this and no drop), so the next one over
            // is read anew
            Drag::Left => {
                self.dragging_in = false;
                self.outside_at(None);
                self.drag_taken.set(!self.outside.knows());
            }
            Drag::Dropped { at, files } => {
                self.dragging_in = false;
                let over = self.dragged_over(to, at);
                self.outside_at(over);
                let host = self.id;
                wasm_bindgen_futures::spawn_local(async move {
                    let named = name_in(files).await;
                    if let Some(proxy) = web_proxy() {
                        let _ = proxy.send_event(HostEvent::To(host, WebEvent::DropNamed(named)));
                    }
                });
            }
        }
    }

    /// **The names the files let go are to have** in the page's storage:
    /// offered under them, and copied there and dropped where they are
    /// taken.
    pub(super) fn on_drop_named(&mut self, named: Vec<Named>) {
        let paths: Vec<String> = named.iter().map(|n| n.path.clone()).collect();
        if paths.is_empty() {
            self.outside_left();
            return;
        }
        if !self.outside_items(outside::files(paths)) {
            self.outside_left();
            return;
        }
        let host = self.id;
        wasm_bindgen_futures::spawn_local(async move {
            let mut copied = true;
            for Named { path, copy } in named {
                let Some(file) = copy else {
                    continue;
                };
                if let Err(e) = write_blob(&path, file).await {
                    super::log(&format!("{path}: not copied into the page's storage: {e}"));
                    copied = false;
                    break;
                }
            }
            if let Some(proxy) = web_proxy() {
                let _ = proxy.send_event(HostEvent::To(host, WebEvent::DropCopied(copied)));
            }
        });
    }

    /// **The files let go are in the page's storage**, or could not all be
    /// copied there: dropped, or let go of.
    pub(super) fn on_drop_copied(&mut self, copied: bool) {
        if copied {
            self.outside_dropped();
        } else {
            self.outside_left();
        }
    }
}

/// **Each file's place in [`DROPPED`]**, and whether it is to be copied
/// there: its own name, or the name a copy is given beside what is there and
/// beside the others let go with it. A file that is there already, byte for
/// byte, under its name or one of its copies', is that one: dragged in twice
/// it is one file, as it is on a desktop, where both drags name its path.
async fn name_in(files: Vec<(String, JsValue)>) -> Vec<Named> {
    let there: Vec<String> = list_opfs(DROPPED)
        .await
        .map(|l| l.entries.into_iter().map(|e| e.name).collect())
        .unwrap_or_default();
    let mut out: Vec<Named> = Vec::new();
    for (name, file) in files {
        // the names that hold something else
        let mut others: Vec<String> = Vec::new();
        let (path, copy) = loop {
            let name = copy_name(&name, |n| others.iter().any(|t| t == n));
            let path = join(DROPPED, &name);
            if there.contains(&name) {
                if holds_opfs(&path, &file).await.unwrap_or(false) {
                    break (path, None);
                }
            } else if !out.iter().any(|n| n.path == path) {
                break (path, Some(file));
            }
            others.push(name);
        };
        out.push(Named { path, copy });
    }
    out
}
