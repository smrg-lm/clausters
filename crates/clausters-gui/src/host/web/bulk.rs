//! Where a browser element's **bulk data** comes from: the page's storage,
//! or a URL.
//!
//! The native front resolves a `path`/`cache` by reading the file. A page has a filesystem too, the
//! origin private file system its file commands already read and write
//! (`files.rs`), so the same two props name a file there first; one the
//! storage does not hold, or one written as a URL (`http:`, `https:`,
//! `blob:`, `data:`), is fetched against the page origin instead, which is
//! how a page reaches a file it serves. A server `buffer` is pulled over the
//! audio-server leg. This module is that resolution: what a tree asks for
//! ([`collect_bulk`]), the read itself, what its bytes become being the
//! same natively ([`crate::host::frame::decoded`]), and where the answer lands -- a GPU
//! slot for a navigable heavy view, the tree for a take drawn into the mesh.
//!
//! The rule the whole path serves is the crate's: bulk moves as bulk. A
//! minutes-long take reaches a clip as a peak pyramid over one fetch, never as
//! JSON over OSC.

use std::path::PathBuf;

use super::*;
use crate::host::disk::long::{At, Found, LONG_BYTES, Long, SAMPLES};
use crate::host::frame::decoded;
use crate::host::front::leg::ServerLeg;
use crate::host::widget::element::{Bulk, SlotKey};

/// Every element's **declared** bulk resource, as fetches to start -- and the
/// server buffers to pull over the client leg, which are the one resource a
/// page cannot fetch for itself.
///
/// Nothing here derives what a view wants from what it is: the element says
/// which resource and in which form (`Needs::bulk`), and this walk turns a
/// local reference into the URL a page reads it from. That is the whole of the
/// browser's half.
fn collect_bulk(
    widget: &mut Widget,
    owner: Option<i32>,
    again: bool,
    buffer_refs: &mut Vec<(i32, i32, bool)>,
    requests: &mut Vec<(i32, Bulk)>,
    long: &mut Vec<(i32, Long)>,
) {
    let id = widget.id.or(owner);
    // Two questions, one walk. `again` asks only the widgets that were **told**
    // their resource moved (`Element::wants_reload`, which clears the ask);
    // otherwise it is every widget that wants anything, which is what a def
    // being opened asks.
    let want = if again {
        widget.kind.wants_reload()
    } else {
        widget.kind.needs().bulk
    };
    // **The plural asker**, exactly as the native walk collects it: an element
    // drawing several server buffers names them all, and the fetch machine's
    // buffer key means one download serves every view waiting on it. A redraw
    // asks only for the takes not asked for yet, since asking for a take that
    // finished downloading starts the download again.
    if let Some(id) = id {
        let takes = widget
            .kind
            .as_samples_mut()
            .map(|el| el.ask_takes(!again))
            .unwrap_or_default();
        for bufnum in takes {
            buffer_refs.push((id, bufnum, false));
        }
    }
    if let (Some(id), Some(want)) = (id, want) {
        match want {
            Bulk::Buffer(bufnum) => buffer_refs.push((id, bufnum, false)),
            // A take being recorded into: its shape, and the overview fills it.
            Bulk::Recording { buffer, .. } => buffer_refs.push((id, buffer, true)),
            Bulk::Long(samples) => long.push((id, samples)),
            want => requests.push((id, want)),
        }
    }
    for child in &mut widget.children {
        // A clip's body carries no id of its own: the fetch is keyed by the
        // container's, which is what the reply resolves back through.
        collect_bulk(child, id, again, buffer_refs, requests, long);
    }
}

/// **Looks at the file of samples there may be too many of to hold**, and
/// tells the host what it found: one the storage has where it is, one only
/// the page's origin has brought into a folder of the page's own when it is
/// long, by the browser, so its bytes never come into this memory whole.
async fn look(host: HostId, def_id: i32, widget_id: i32, long: Long, named: PathBuf) {
    let found = async {
        let path = named.to_string_lossy();
        if !has_scheme(&path)
            && let Ok(stat) = super::disk::stat(&path).await
        {
            return Ok(Some(Found {
                path: named.clone(),
                stat,
                folder: None,
            }));
        }
        let blob = body(&path, "blob").await?;
        let len = super::files::field(&blob, "size").as_f64().unwrap_or(0.0) as u64;
        if len < LONG_BYTES {
            return Ok(None);
        }
        super::work::ready().await?;
        let folder = super::work::plot_folder();
        let path = folder.file(SAMPLES);
        super::files::write_blob(&path, blob).await?;
        Ok::<_, String>(Some(Found {
            path: PathBuf::from(&*path),
            stat: super::disk::stat(&path).await?,
            folder: Some(folder),
        }))
    };
    // what could not be looked at is said as it is read
    let found = found.await.ok().flatten();
    super::tell(
        host,
        WebEvent::Found {
            def_id,
            widget_id,
            long,
            found,
        },
    );
}

/// Reads one bulk resource (the page's storage, else a fetch) and decodes it
/// off the event loop, then hands the result back through the proxy as
/// [`WebEvent::BulkReady`].
pub(super) async fn fetch_bulk(host: HostId, def_id: i32, widget_id: i32, request: Bulk) {
    // A declared resource is a file natively and here a file of the page's
    // storage or a URL: which of the two is the one platform difference in the
    // whole bulk path.
    let Some(url) = request.resource().map(|p| p.to_string_lossy().into_owned()) else {
        return; // a server buffer: the client leg's, not a fetch
    };
    let data = async {
        let bytes = read_bytes(&url).await.map_err(|e| format!("{url}: {e}"))?;
        decoded(&url, &bytes, request)
    };
    let data = data.await;
    if let Some(proxy) = web_proxy() {
        let _ = proxy.send_event(HostEvent::To(
            host,
            WebEvent::BulkReady {
                def_id,
                widget_id,
                data,
            },
        ));
    }
}

/// The bytes a `path`/`cache` names: the file of that path in the page's
/// storage, and failing that the URL, so a page reaches both the files it
/// wrote and the ones it serves. A URL with a scheme is only ever fetched.
async fn read_bytes(resource: &str) -> Result<Vec<u8>, String> {
    if !has_scheme(resource)
        && let Ok(bytes) = super::files::read_opfs(resource).await
    {
        return Ok(bytes);
    }
    let bytes = body(resource, "arrayBuffer").await?;
    super::files::bytes_of(&js_sys::Uint8Array::new(&bytes))
}

/// Whether `resource` is a URL that says how it is fetched.
fn has_scheme(resource: &str) -> bool {
    const SCHEMES: [&str; 4] = ["http:", "https:", "blob:", "data:"];
    SCHEMES.iter().any(|s| resource.starts_with(s))
}

/// **One `fetch` of `url`, its body as `form`** (`arrayBuffer` or `blob`),
/// erroring on a non-2xx status so a missing resource is visible instead of
/// decoding garbage.
async fn body(url: &str, form: &str) -> Result<JsValue, String> {
    use wasm_bindgen_futures::JsFuture;
    let window = web_sys::window().ok_or("no window")?;
    let response = JsFuture::from(window.fetch_with_str(url))
        .await
        .map_err(|e| format!("{e:?}"))?;
    let status: &web_sys::Response = response.dyn_ref().ok_or("not a Response")?;
    if !status.ok() {
        return Err(format!("HTTP {}", status.status()));
    }
    super::files::call(&response, form, &[]).await
}

impl WebApp {
    /// Starts the bulk loads of a freshly opened def: server-buffer fetches
    /// over the WS leg, and `fetch`es of every waveform/plot `path`/`cache`
    /// (the page's storage first in the browser, then the page origin).
    pub(super) fn start_bulk(&mut self, def: i32) -> Vec<(i32, i32, bool)> {
        self.bulk_pass(def, false)
    }

    /// **Serves whatever this def's elements were told to read again** -- a take
    /// whose owner answered an edit with `reload`, which is what an undo over a
    /// server buffer is. The page's half of the pass the `reload` prop always
    /// promised; it runs before every draw and costs a walk on a tree where
    /// nothing asked.
    pub(super) fn reload_bulk(&mut self, def: i32) {
        self.bulk_pass(def, true);
    }

    /// The bulk walk of def `def`, returning the server buffers its views
    /// read, which the canvas also keeps (`CanvasSlot::reads`).
    fn bulk_pass(&mut self, def: i32, again: bool) -> Vec<(i32, i32, bool)> {
        let Some(tree) = self.host.window_def_mut(def) else {
            return Vec::new();
        };
        let mut buffer_refs = Vec::new();
        let (mut requests, mut long) = (Vec::new(), Vec::new());
        collect_bulk(
            tree,
            None,
            again,
            &mut buffer_refs,
            &mut requests,
            &mut long,
        );
        let mut settled = false;
        for (widget, samples) in long {
            match samples.at.clone() {
                At::File(path) => {
                    wasm_bindgen_futures::spawn_local(look(self.id, def, widget, samples, path));
                }
                // what a message carried is here to be settled at once
                At::Held(_) => {
                    self.host.settle_long(def, widget, &samples, None);
                    settled = true;
                }
            }
        }
        if settled && let Some(tree) = self.host.window_def_mut(def) {
            collect_bulk(
                tree,
                None,
                true,
                &mut buffer_refs,
                &mut requests,
                &mut Vec::new(),
            );
        }
        if buffer_refs.is_empty() && requests.is_empty() {
            return buffer_refs;
        }
        if let Some(slot) = self.canvases.get_mut(&def) {
            slot.reads.extend(frame::reads_of(&buffer_refs));
            if let (true, Some(render)) = (again, slot.render.as_ref()) {
                frame::reread_spectrograms(&render.spectrograms, &buffer_refs);
            }
        }
        // **A page drawing a server buffer registers for notifications.**
        // `/buffer_touched` is how it hears that another peer edited the
        // samples under it, and the server broadcasts that only to the
        // clients that asked -- the same registration the native front makes
        // when a window draws a buffer.
        if !buffer_refs.is_empty() && !self.notified && self.host.server().is_some() {
            self.notified = true;
            self.send_to_server(OscMessage {
                addr: "/server_notify".into(),
                args: vec![OscType::Int(1)],
            });
        }
        for &(widget_id, bufnum, shape_only) in &buffer_refs {
            let query = if shape_only {
                self.fetches.want_shape(def, widget_id, bufnum)
            } else {
                self.fetches.want(def, widget_id, bufnum)
            };
            if let Some(query) = query {
                self.send_to_server(query);
            }
        }
        for (widget_id, request) in requests {
            wasm_bindgen_futures::spawn_local(fetch_bulk(self.id, def, widget_id, request));
        }
        buffer_refs
    }

    /// Places a decoded GPU-bound resource (waveform or spectrogram) on its
    /// def's canvas: a slot right away when that device is up, else stashed and
    /// replayed on `GpuReady`.
    pub(super) fn place_bulk(&mut self, def_id: i32, widget_id: i32, data: Loaded) {
        self.place_bulk_at(def_id, (widget_id, SlotKey::SELF), data);
    }

    /// [`Self::place_bulk`] into picture `key` of widget `widget_id`: a
    /// multitrack's box is a picture of its own, whose take is not the
    /// widget's navigation.
    pub(super) fn place_bulk_at(
        &mut self,
        def_id: i32,
        (widget_id, key): (i32, SlotKey),
        data: Loaded,
    ) {
        let Some(slot) = self.canvases.get_mut(&def_id) else {
            return; // the canvas was detached while the fetch was in flight
        };
        let Some(render) = slot.render.as_mut() else {
            slot.pending_bulk.push(((widget_id, key), data));
            return;
        };
        // The shared placement: a pyramid fills a geometry slot, analyses fill a
        // texture slot, and the desktop puts a mapped file in exactly the same
        // place (`frame::place_in_slot`).
        let total = render.place((widget_id, key), data);
        // The loaded extent joins the widget's navigation group.
        if key == SlotKey::SELF
            && let Some(total) = total
        {
            self.host.set_take_total(widget_id, total);
        }
    }

    /// A fetched bulk resource arrived: an element that claimed a **GPU slot**
    /// is fed through it, and every other one takes the data home itself.
    ///
    /// The fork is the *declaration*, not the presentation -- the loader knows
    /// nothing about what a signal is, exactly as the native one does not.
    pub(super) fn on_bulk_ready(&mut self, def: i32, widget_id: i32, data: Loaded) {
        let wants_slot = self
            .host
            .window_def(def)
            .and_then(|t| t.find(widget_id))
            .is_some_and(|w| slot_target(w).is_some());
        if wants_slot {
            // The picture goes to the slot, and whatever of it is *samples*
            // stays with the element that named it (`frame::keep_data`).
            if let Some(widget) = self
                .host
                .window_def_mut(def)
                .and_then(|t| t.find_mut(widget_id))
            {
                frame::keep_data(widget, &data);
            }
            self.place_bulk(def, widget_id, data);
        } else if let Some(widget) = self
            .host
            .window_def_mut(def)
            .and_then(|t| t.find_mut(widget_id))
        {
            take_bulk(widget, data);
        }
        self.request_redraw(def);
    }
}

/// The widget a slot is keyed by, when this one (or a body of it) claimed one --
/// a clip's body carries no id, so the slot is the container's.
fn slot_target(widget: &Widget) -> Option<&Widget> {
    if widget.kind.needs().slot.is_some() {
        return Some(widget);
    }
    widget
        .children
        .iter()
        .find(|c| c.kind.needs().slot.is_some())
}

/// Hands a loaded resource to the widget that wanted it, reaching a body when
/// the id named its container.
fn take_bulk(widget: &mut Widget, data: Loaded) -> bool {
    widget.kind.take_bulk(data)
}
