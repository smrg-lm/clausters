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
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use js_sys::{Array, Function, Object, Promise, Reflect};
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;

use super::{HostEvent, HostId, WebEvent, web_proxy};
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
    /// What lets go of each lock held, by its folder: the lock is held until
    /// the promise its request was answered with settles.
    static RELEASES: RefCell<HashMap<String, Function>> = RefCell::new(HashMap::new());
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

/// The browser's lock manager, where it has one.
fn locks() -> Option<JsValue> {
    let navigator = Reflect::get(&js_sys::global(), &"navigator".into()).ok()?;
    let locks = Reflect::get(&navigator, &"locks".into()).ok()?;
    (!locks.is_undefined() && !locks.is_null()).then_some(locks)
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
        let held = folder.is_some_and(|f| RELEASES.with(|r| r.borrow().contains_key(&f)));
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
        if RELEASES.with(|r| r.borrow().contains_key(folder)) {
            return Answer::Held;
        }
        let Some(locks) = locks() else {
            return Answer::Held;
        };
        let opened = channel(self.host, &self.said);
        let (host, said, name) = (self.host, self.said.clone(), folder.to_string());
        let answer = Closure::once_into_js(move |lock: JsValue| -> JsValue {
            if lock.is_null() {
                if let Some(opened) = &opened
                    && let Ok(post) = Reflect::get(opened, &"postMessage".into())
                    && let Ok(post) = post.dyn_into::<Function>()
                {
                    let _ = post.call1(opened, &name.clone().into());
                }
                let why = elsewhere(&name, "another tab");
                let mut said = said.lock().unwrap_or_else(|e| e.into_inner());
                said.answered.push((name, Answer::Elsewhere(why)));
                drop(said);
                wake(host);
                return JsValue::UNDEFINED;
            }
            // held until this settles, which letting go of it does
            let kept = Promise::new(&mut |resolve, _reject| {
                RELEASES.with(|r| r.borrow_mut().insert(name.clone(), resolve));
            });
            let mut said = said.lock().unwrap_or_else(|e| e.into_inner());
            said.answered.push((name, Answer::Held));
            drop(said);
            wake(host);
            kept.into()
        });
        let options = Object::new();
        let _ = Reflect::set(&options, &"ifAvailable".into(), &true.into());
        let request = Reflect::get(&locks, &"request".into())
            .ok()
            .and_then(|r| r.dyn_into::<Function>().ok());
        let name: JsValue = format!("clausters-project:{folder}").into();
        match request.map(|r| r.call3(&locks, &name, &options, &answer)) {
            Some(Ok(_)) => Answer::Waiting,
            _ => Answer::Held,
        }
    }

    fn release(&mut self, folder: &str) {
        if let Some(resolve) = RELEASES.with(|r| r.borrow_mut().remove(folder)) {
            let _ = resolve.call0(&JsValue::UNDEFINED);
        }
    }

    fn answered(&mut self) -> Vec<(String, Answer)> {
        std::mem::take(&mut self.said.lock().unwrap_or_else(|e| e.into_inner()).answered)
    }

    fn asked_forward(&mut self) -> bool {
        std::mem::take(&mut self.said.lock().unwrap_or_else(|e| e.into_inner()).asked)
    }
}
