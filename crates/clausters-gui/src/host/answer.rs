//! **A gesture answered**: the `/gui_event` a gesture makes, delivered to a
//! client or -- when this host owns what it draws -- answered here by the
//! application that holds the window, its corrections drawn and the stamp
//! settled. The same order a client's editor answers one in.

use super::gestures::GestureEffect;
use super::status::Line;
use super::*;

impl Host {
    /// Retires everything an acknowledgement covers and lets go of what it was
    /// drawing -- the two halves of *drop every pending at or below the stamp,
    /// and adopt what arrived*.
    ///
    /// It is a method rather than the body of `/gui_ack` because a host that
    /// **is** its own owner answers itself, and the two paths must retire an
    /// edit the same way or a standalone editor would keep drawing edits it had
    /// already applied.
    ///
    /// **An answer is read before what it states**: it takes every value
    /// reported up to its stamp, and the owner's own value, where that is
    /// another, is set after (`host::parameters`).
    ///
    /// Returns whether anything was retired.
    pub fn settle(
        &mut self,
        owner: ack::Owner,
        acked: ack::Acked,
        effects: &mut Vec<HostEffect>,
    ) -> bool {
        self.owner_answered();
        let reason = acked.reason.clone();
        let seq = acked.seq;
        let settled = self.outbox.borrow_mut().ack(owner, acked);
        if settled.is_empty() {
            return false;
        }
        // **The one reader the reason has ever had.** The mechanism does not
        // need it -- applied, transformed and refused are one message -- but a
        // person does: an edit that springs back with nothing said teaches that
        // it sometimes does not work. It lands on the window of the newest edit
        // the answer covers, which is the one the hand just made.
        if let Some(reason) = reason.filter(|r| !r.is_empty())
            && let Some(last) = settled.last()
        {
            // the answer to a window that came back says what it found, and
            // refuses nothing
            let line = match last.news {
                true => status::Line::of_owner(&reason),
                false => status::Line::of_reason(Some(last.widget_id), &reason),
            };
            self.say_late(last.def_id, line, effects);
        }
        diag::debug!("retired {} pending edit(s)", settled.len());
        for p in &settled {
            // a newer edit of it is in flight yet: what it left stands. A
            // report that is no edit left nothing
            if !self.outbox.borrow().is_pending(p.def_id, p.widget_id) {
                self.hand_answered(p.def_id, p.widget_id);
            }
        }
        let mut widgets: Vec<(i32, i32)> =
            settled.iter().map(|p| (p.def_id, p.widget_id)).collect();
        widgets.sort_unstable();
        widgets.dedup();
        self.parameters_answered(&widgets, seq, effects);
        true
    }

    /// **What a hand left on widget `widget_id` is the owner's from here on**:
    /// its last report is answered, or nobody answers it.
    ///
    /// What the owner pushed is already in the samples, so letting go is what
    /// makes the picture the document's again rather than the hand's. Only a
    /// widget that holds samples draws again: an answer that retires what a
    /// widget no longer holds draws nothing.
    pub(super) fn hand_answered(&mut self, def_id: i32, widget_id: i32) {
        let redraws = self
            .window_def(def_id)
            .and_then(|tree| tree.find(widget_id))
            .is_some_and(|w| w.kind.pending_edit().is_some());
        let widget = if redraws {
            self.widget_mut(def_id, widget_id)
        } else {
            self.tree_unmarked(def_id)
                .and_then(|tree| tree.find_mut(widget_id))
        };
        let Some(widget) = widget else {
            return;
        };
        if let Some(element) = widget.kind.as_element_mut() {
            element.answered();
        }
        if let Some(editor) = widget.kind.editor_mut() {
            editor.answered();
        }
    }

    /// Answers a gesture **itself**, when this host owns what it draws.
    ///
    /// Returns whether it did: `false` is every host driven by a script, and
    /// every payload that is not an edit, both of which go out on the wire as
    /// they always have. There is deliberately no third outcome -- a host that
    /// owned the document but could not read the payload emits it, so a script
    /// attached alongside still sees what it always saw.
    ///
    /// The window id is not for the binding -- a widget id is unique across the
    /// registry -- but for **adopting the answer**: what an edit leaves has to
    /// be written back onto the picture, and a widget is reached through the
    /// tree it is in.
    pub fn answer_own(&mut self, def_id: i32, widget_id: i32, seq: i32, args: &[OscType]) -> bool {
        let message = self.event_message(widget_id, seq, args.to_vec());
        self.deliver(def_id, &message)
    }

    /// **A `/gui_event` as a client receives it**: the widget, the stamp, the
    /// version this host is drawing -- what the edit was made against -- and
    /// the payload.
    ///
    /// Both fronts build every event here, whether it then crosses a socket or
    /// is delivered in memory ([`Host::deliver`]), so the two are one message.
    /// The version is read now rather than carried in the gesture because it
    /// is the conversation's state: what the edit was made against is what the
    /// host had been told when it went out.
    pub fn event_message(&self, widget_id: i32, seq: i32, args: Vec<OscType>) -> OscMessage {
        let mut msg_args = vec![
            OscType::Int(widget_id),
            OscType::Int(seq),
            OscType::Long(self.version_of(widget_id)),
        ];
        msg_args.extend(args);
        OscMessage {
            addr: GUI_EVENT.into(),
            args: msg_args,
        }
    }

    /// **Delivers an event to what this host owns**, the one message a client
    /// would have received ([`Host::event_message`]); answers whether it was
    /// taken, which is what tells a front not to send it on.
    ///
    /// A gesture on a window of an application this host holds is that
    /// application's turn, read out of the same message a client would get;
    /// anything else is a client's.
    pub fn deliver(&mut self, def_id: i32, message: &OscMessage) -> bool {
        diag::debug!("deliver: window={def_id} args={:?}", message.args);
        if self.question_event(def_id, message)
            || self.file_dialog_event(message)
            || self.preferences_event(message)
            || self.ruler_card_event(message)
        {
            return true;
        }
        self.deliver_to_owner(def_id, message)
    }

    /// **Reports `args` as an event of widget `id` of window `def_id`** from
    /// the host itself rather than from a gesture -- what one of its own
    /// dialogs answered for the widget it was opened over: said on the window's
    /// status bar as a gesture's is, delivered to what this host owns, or sent to the client whose window it is.
    pub(super) fn report(
        &mut self,
        def_id: i32,
        id: i32,
        args: Vec<OscType>,
        effects: &mut Vec<HostEffect>,
    ) {
        let line = Line::of_event(id, "", &serde_json::Map::new(), &args, None);
        self.say_report(def_id, line, &args);
        let seq = self.stamp(def_id, id);
        self.send_to_owner(def_id, id, seq, args, effects);
    }

    /// [`Host::report`] with no line on the status bar and of no edit: what a
    /// set left of a widget that its owner follows, where no gesture says it.
    pub(super) fn tell_owner(
        &mut self,
        def_id: i32,
        id: i32,
        args: Vec<OscType>,
        effects: &mut Vec<HostEffect>,
    ) {
        let seq = self.stamp_report(def_id, id);
        self.send_to_owner(def_id, id, seq, args, effects);
    }

    /// An event stamped `seq`, to whoever owns the window.
    fn send_to_owner(
        &mut self,
        def_id: i32,
        id: i32,
        seq: i32,
        args: Vec<OscType>,
        effects: &mut Vec<HostEffect>,
    ) {
        let message = self.event_message(id, seq, args);
        if !self.deliver_to_owner(def_id, &message) {
            effects.push(HostEffect::Emit { def_id, message });
        }
    }

    /// **[`Host::deliver`] past the host's own dialogs**: what one of them
    /// reports as an event of its element, which is its caller's to hear
    /// and never the dialog's own again -- a file dialog's card answers to
    /// the element's id, and its report comes from that id too.
    pub(super) fn deliver_to_owner(&mut self, def_id: i32, message: &OscMessage) -> bool {
        #[cfg(any(not(target_arch = "wasm32"), feature = "apps"))]
        if self.owns_audio(def_id) {
            return self.answer_audio(def_id, message);
        }
        // Without the applications nothing here takes an event, and the
        // trace above compiles out of a release: the two are read by nothing.
        #[cfg(all(target_arch = "wasm32", not(feature = "apps")))]
        let _ = (def_id, message);
        false
    }

    /// **Frees window `def_id`, as its editor asked** -- a close, by the rule
    /// every editor closes by (`clausters_apps::closing`): this host is the
    /// window's client, so it frees what it defined, and a standalone host
    /// whose last window goes ends.
    #[cfg(any(not(target_arch = "wasm32"), feature = "apps"))]
    pub(super) fn free_own_window(&mut self, def_id: i32) {
        // how an application's panels stand, for its next window
        self.note_panels(def_id);
        // **The windows that depend on it go first**: a roll opened from the
        // multitrack is the multitrack's, and does not outlive it
        // ...and one an application holds is closed as its application
        // closes it, so the application forgets it and its opener hears it
        for dependent in self.take_dependents(def_id) {
            if self.owns_audio(dependent) {
                self.close_audio(dependent);
            } else {
                self.free_own_window(dependent);
            }
        }
        let mut effects = Vec::new();
        self.free_own(def_id, &mut effects);
        self.pending_effects.extend(effects);
    }

    /// **An answer the editor gave, carried out on this host**: the stamp
    /// settled and the corrections drawn -- what a client's `/gui_ack`, or its bundled
    /// push, does when it reaches a host, without the socket.
    #[cfg(any(not(target_arch = "wasm32"), feature = "apps"))]
    pub(super) fn tell(&mut self, answer: clausters_editing::conversation::Answer) {
        use clausters_editing::conversation::Answer;

        let (seq, doc_version, reason, corrections) = match answer {
            Answer::Silent => return,
            Answer::Ack {
                seq,
                doc_version,
                reason,
            } => (seq, doc_version, reason, Vec::new()),
            Answer::Push {
                seq,
                doc_version,
                reason,
                corrections,
            } => (seq, doc_version, reason, corrections),
        };
        let mut fx = Vec::new();
        self.settle(
            ack::Owner::Apps,
            ack::Acked {
                seq: seq as i32,
                doc_version,
                reason,
                ..Default::default()
            },
            &mut fx,
        );
        for correction in corrections {
            if let (Ok(id), Value::Object(props)) =
                (i32::try_from(correction.widget), correction.props)
            {
                // a file dialog's open and request are its presenter's, as a
                // client's `/gui_set` of them is
                let mut props: Vec<(String, Value)> = props.into_iter().collect();
                if self.file_dialogs.contains_key(&id) {
                    props = self.set_file_dialog(id, props, &mut fx);
                }
                if !props.is_empty() {
                    self.set_props(id, props, &mut fx);
                }
            }
        }
        // **What the corrections changed is drawn now**: the redraw a set
        // asks for goes out with them. Dropped, a correction that came alone
        // (a channel folded from the menu) waited for the next frame
        // something else asked for, seconds on a still window.
        self.pending_effects.extend(fx);
    }
}

impl Host {
    /// **Hands widget `widget` of window `def` the end of the change
    /// `ticket`**: what went wrong, or nothing. The element reports it to
    /// its owner (`"changed"`, with the reason or an empty one, and its
    /// selection where the change moved it) and lists its directory again;
    /// the answer is what the front carries out, none for an element that is
    /// gone or asked another since.
    pub fn deliver_changed(
        &mut self,
        def: i32,
        widget: i32,
        ask: &files::ChangeAsk,
        done: Result<(), String>,
    ) -> Vec<GestureEffect> {
        let said = self
            .window_def_mut(def)
            .and_then(|tree| tree.find_mut(widget))
            .and_then(|w| w.kind.as_element_mut())
            .and_then(|el| el.changed(ask, done.as_ref().copied().map_err(String::as_str)));
        // **what was used recently follows the storage**: a path removed
        // leaves the list, one renamed moves in it
        if done.is_ok()
            && let Ok(mut recent) = self.recent.lock()
        {
            match &ask.change {
                files::Change::Remove(path) => recent.removed(path),
                files::Change::Rename(from, to) => recent.renamed(from, to),
                _ => {}
            }
        }
        let Some(said) = said else {
            return Vec::new();
        };
        let why = done.err().unwrap_or_default();
        let changed = vec![
            clausters_core::wire::osc::OscType::String("changed".into()),
            clausters_core::wire::osc::OscType::String(why),
        ];
        let mut out: Vec<GestureEffect> = std::iter::once(changed)
            .chain(said)
            .map(|args| GestureEffect::Emit {
                def_id: def,
                widget_id: widget,
                seq: self.stamp(def, widget),
                args,
            })
            .collect();
        out.push(GestureEffect::Redraw(def));
        out
    }
}
