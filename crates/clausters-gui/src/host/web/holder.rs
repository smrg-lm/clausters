//! **Projects held by a page**: the [`Holders`] of the browser front.
//!
//! A project is held by a lock of the browser's (the Web Locks API), named
//! after its folder, which the tab keeps for as long as it is in the project
//! and the browser lets go of when the tab closes, however it closes. The
//! browser answers later, so a hold here is [`Answer::Waiting`] and its answer
//! reaches the host through the event loop. A tab refused asks the tab that
//! holds the project to the front over a channel every tab of the origin
//! hears (`BroadcastChannel`); that tab brings its window forward, and the
//! browser decides whether the tab itself is shown, which no page can do.
//! A browser without the API holds nothing and refuses nothing.

use std::cell::RefCell;
use std::sync::{Arc, Mutex};

use js_sys::{Array, Function, Reflect};
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;

use super::{HostEvent, HostId, WebEvent, locks, web_proxy};
use crate::host::holder::{Answer, Holders, elsewhere};

/// The name every tab's channel is opened under.
const CHANNEL: &str = "clausters-projects";

/// What the browser said, waiting for the host's loop.
#[derive(Default)]
struct Said {
    answered: Vec<(String, Answer)>,
    asked: bool,
}

thread_local! {
    /// The tab's channel, opened with its first hold.
    static OPENED: RefCell<Option<JsValue>> = const { RefCell::new(None) };
}

/// **The page's holds**, for the host `host`.
pub struct PageHolders {
    host: HostId,
    said: Arc<Mutex<Said>>,
}

impl PageHolders {
    /// The holds of host `host`.
    pub(super) fn new(host: HostId) -> Self {
        Self {
            host,
            said: Arc::default(),
        }
    }
}

/// The lock the project of `folder` is held by.
fn lock_of(folder: &str) -> String {
    format!("clausters-project:{folder}")
}

/// **Wakes host `host`'s loop**, which takes what was said.
fn wake(host: HostId) {
    if let Some(proxy) = web_proxy() {
        let _ = proxy.send_event(HostEvent::To(host, WebEvent::HostEffects));
    }
}

/// **The tab's channel**, opened the first time: a folder said on it by
/// another tab is one it would open, and the host holding it comes forward.
fn channel(host: HostId, said: &Arc<Mutex<Said>>) -> Option<JsValue> {
    if let Some(opened) = OPENED.with(|o| o.borrow().clone()) {
        return Some(opened);
    }
    let make = Reflect::get(&js_sys::global(), &"BroadcastChannel".into()).ok()?;
    let make: Function = make.dyn_into().ok()?;
    let opened = Reflect::construct(&make, &Array::of1(&CHANNEL.into())).ok()?;
    let said = said.clone();
    let heard = Closure::<dyn FnMut(JsValue)>::new(move |event: JsValue| {
        let folder = Reflect::get(&event, &"data".into())
            .ok()
            .and_then(|d| d.as_string());
        let held = folder.is_some_and(|f| locks::holds(&lock_of(&f)));
        if held {
            said.lock().unwrap_or_else(|e| e.into_inner()).asked = true;
            wake(host);
        }
    });
    let _ = Reflect::set(&opened, &"onmessage".into(), heard.as_ref());
    // the channel hears for as long as the tab lives
    heard.forget();
    OPENED.with(|o| *o.borrow_mut() = Some(opened.clone()));
    Some(opened)
}

impl Holders for PageHolders {
    fn hold(&mut self, folder: &str) -> Answer {
        if locks::holds(&lock_of(folder)) {
            return Answer::Held;
        }
        let opened = channel(self.host, &self.said);
        let (host, said, name) = (self.host, self.said.clone(), folder.to_string());
        let asked = locks::take(&lock_of(folder), move |held| {
            let answer = if held {
                Answer::Held
            } else {
                if let Some(opened) = &opened
                    && let Ok(post) = Reflect::get(opened, &"postMessage".into())
                    && let Ok(post) = post.dyn_into::<Function>()
                {
                    let _ = post.call1(opened, &name.clone().into());
                }
                Answer::Elsewhere(elsewhere(&name, "another tab"))
            };
            let mut said = said.lock().unwrap_or_else(|e| e.into_inner());
            said.answered.push((name, answer));
            drop(said);
            wake(host);
        });
        if asked { Answer::Waiting } else { Answer::Held }
    }

    fn release(&mut self, folder: &str) {
        locks::release(&lock_of(folder));
    }

    fn answered(&mut self) -> Vec<(String, Answer)> {
        std::mem::take(&mut self.said.lock().unwrap_or_else(|e| e.into_inner()).answered)
    }

    fn asked_forward(&mut self) -> bool {
        std::mem::take(&mut self.said.lock().unwrap_or_else(|e| e.into_inner()).asked)
    }
}
