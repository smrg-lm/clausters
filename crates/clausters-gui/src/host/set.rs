//! **A live widget's props changed** (`/gui_set`, a binding, a correction an
//! owner pushed): the registry, the typed tree the front draws, the navigation
//! group a timeline view shares, and the subscriptions a changed source moves.
//! `focus` is the one key that is not a prop, and is taken out here.

use super::*;

impl Host {
    /// Replaces an `axes` pair among `props` with the per-axis keys it names,
    /// leaving every other pair where it is. A `/gui_set` that names no axes --
    /// which is nearly all of them -- allocates nothing.
    pub(super) fn expand_axes(props: Vec<(String, Value)>) -> Vec<(String, Value)> {
        if !props.iter().any(|(k, _)| k == widget::AXES) {
            return props;
        }
        let mut out = Vec::with_capacity(props.len());
        for (key, value) in props {
            if key != widget::AXES {
                out.push((key, value));
                continue;
            }
            // The pair rides as an object or as its string carrier, the way
            // `theme` and `points` do -- OSC has no structural argument.
            let carried;
            let axes = match &value {
                Value::Object(map) => Some(map),
                Value::String(json) => {
                    carried = serde_json::from_str::<Value>(json).ok();
                    carried.as_ref().and_then(Value::as_object)
                }
                _ => None,
            };
            match axes {
                Some(axes) => {
                    let mut flat = serde_json::Map::new();
                    widget::flatten_axes(axes, &mut flat);
                    out.extend(flat);
                }
                None => diag::warn!("{GUI_SET}: {} is not a pair of axes", widget::AXES),
            }
        }
        out
    }

    /// Reads the samples a `data` carries as its string: OSC has no array, so
    /// inline samples ride as `points` and `notes` do. The def's own word for
    /// the samples a widget has, [`widget::parse::KEEP`], is no list and
    /// passes as it is.
    fn read_samples(mut props: Vec<(String, Value)>) -> Vec<(String, Value)> {
        for (key, value) in &mut props {
            if key == "data"
                && let Value::String(json) = value
                && let Ok(list @ Value::Array(_)) = serde_json::from_str(json)
            {
                *value = list;
            }
        }
        props
    }

    /// Splits a `focus` pair out of `props`, returning the rest and what it
    /// asked for. A `/gui_set` that does not name it -- which is nearly all of
    /// them -- keeps its vector.
    pub(super) fn take_focus(props: Vec<(String, Value)>) -> (Vec<(String, Value)>, Option<bool>) {
        Self::take_flag(props, "focus")
    }

    /// Takes the flag `name` out of a set, for a key that is the host's state
    /// rather than a widget's prop.
    pub(super) fn take_flag(
        props: Vec<(String, Value)>,
        name: &str,
    ) -> (Vec<(String, Value)>, Option<bool>) {
        if !props.iter().any(|(k, _)| k == name) {
            return (props, None);
        }
        let mut flag = None;
        let mut out = Vec::with_capacity(props.len());
        for (key, value) in props {
            if key != name {
                out.push((key, value));
                continue;
            }
            match widget::parse::truthy(&value) {
                Some(on) => flag = Some(on),
                None => diag::warn!("{GUI_SET}: {name} is not a flag"),
            }
        }
        (out, flag)
    }

    /// Points the keyboard at widget `id` (`focus 1`) or takes it away from it
    /// (`focus 0`) -- the script's half of what Tab and a press do.
    ///
    /// A widget that is not a stop on the ring is refused rather than focused
    /// silently: focus that nothing can read is a script waiting for keystrokes
    /// that will never arrive.
    pub(super) fn set_focused(&mut self, id: i32, on: bool, effects: &mut Vec<HostEffect>) {
        let Some(root) = self.registry.root_of(id) else {
            return;
        };
        if !on {
            if self.focused == Some((root, id))
                && let Some(old) = self.clear_focus()
            {
                effects.push(HostEffect::RedrawParts(old));
            }
            return;
        }
        let accepts = self
            .window_defs
            .get(&root)
            .and_then(|tree| tree.find(id))
            .is_some_and(|w| w.kind.accepts_focus());
        if !accepts {
            return diag::warn!("{GUI_SET} {id}: this widget does not take the keyboard focus");
        }
        if let Some(other) = self.focus(root, id) {
            effects.push(HostEffect::RedrawParts(other));
        }
        effects.push(HostEffect::RedrawParts(root));
    }

    /// The mutation a `/gui_set` performs, without its wire form: apply `props`
    /// to widget `id` in the generic registry and, when it is inside an open
    /// window, in the typed render tree. Returns whether the widget exists.
    ///
    /// It is a method of its own because a prop that **reads a parameter** is
    /// set by exactly this and nothing else -- one apply, never another
    /// delivery -- so the two paths cannot drift and nothing cascades
    /// ([`Host::spread`]).
    pub fn set_props(
        &mut self,
        id: i32,
        props: Vec<(String, Value)>,
        effects: &mut Vec<HostEffect>,
    ) -> bool {
        if self.parameters.declared(id).is_some() {
            self.set_param(id, props, effects);
            return true;
        }
        // the parameters a window declares are not its tree's
        let (props, listed): (Vec<_>, Vec<_>) = props.into_iter().partition(|(key, _)| {
            key != super::concerns::parameters::PARAMS || !self.window_defs.contains_key(&id)
        });
        for (key, listed) in listed {
            let mut listed = widget::parse::as_array_props(&key, &listed);
            if let Some(Value::Array(listed)) = listed.remove(&key) {
                self.set_params(id, listed, effects);
            }
            if props.is_empty() {
                return true;
            }
        }
        for (key, _) in &props {
            self.parameters.states_itself(id, key);
        }
        // An `axes` pair sets the chrome of the container's axes; it is the
        // same relocation `/gui_def` accepts, so it goes through the same
        // table rather than a second one (see `widget::axes`).
        let props = Self::expand_axes(props);
        let props = Self::read_samples(props);
        // `focus` is the one key that is not a prop: it says where the keyboard
        // points, which is the host's state and not the widget's. So it is taken
        // out before the document is written -- a query must not report it, and a
        // reloaded def must not restore a focus nobody asked for.
        let (props, focus) = Self::take_focus(props);
        // `looping` is not a prop either: it is the loop switch `L` turns,
        // which is the host's, so a script turning it is the key turning it --
        // the next `L` starts from where the script left it, and the status
        // bar says which way it went.
        let (props, looping) = Self::take_flag(props, "looping");
        // `used` is not a prop either: it is a file the window's owner opened
        // or saved other than through the host's dialog, which goes first in
        // what was used recently, the host's list (`recent`)
        let (props, used): (Vec<_>, Vec<_>) = props.into_iter().partition(|(k, _)| k != "used");
        for (_, path) in used {
            match path.as_str() {
                Some(path) => self.used(path, false),
                None => diag::warn!("{GUI_SET}: used is a path"),
            }
        }
        // `kept` on a window is not a prop either: it is what the window's
        // document kept, laid over the widgets that keep with it
        let (props, kept): (Vec<_>, Vec<_>) = props
            .into_iter()
            .partition(|(k, _)| k != "kept" || !self.window_defs.contains_key(&id));
        for (_, state) in kept {
            self.lay_kept(id, &state, effects);
        }
        let keys: Vec<&String> = props.iter().map(|(k, _)| k).collect();
        // A key that writes into an element (a post window's text) is applied
        // to it and kept nowhere: the document holds props, not what was
        // written.
        let writes = |k: &str| {
            self.registry
                .root_of(id)
                .and_then(|root| self.window_defs.get(&root))
                .and_then(|tree| tree.find(id))
                .is_some_and(|w| matches!(&w.kind, widget::WidgetKind::Custom(el) if el.writes(k)))
        };
        // **What a set changes is what differs from where the widget
        // stands**: the document as last set, under what a hand has since
        // left it at. A key written with the value it stands at is applied
        // and marks nothing, so an owner that corrects every widget of a
        // panel after an edit draws again only what moved. What writes into
        // an element, reads again or opens is told every time.
        let stands = self.stands(id);
        let fresh: std::collections::HashSet<String> = props
            .iter()
            .filter(|(k, v)| {
                writes(k)
                    || matches!(k.as_str(), "reload" | "open")
                    || !stands.get(k.as_str()).is_some_and(|was| same_value(was, v))
            })
            .map(|(k, _)| k.clone())
            .collect();
        // nor are samples too many to hold: the view's file has them
        let long = |v: &Value| {
            v.as_array()
                .is_some_and(|a| a.len() as u64 * 4 >= crate::host::disk::long::LONG_BYTES)
        };
        let kept: Vec<(String, Value)> = (props.iter())
            .filter(|(k, v)| !writes(k) && !(k == "data" && long(v)))
            .cloned()
            .collect();
        let mut stood = self
            .registry
            .get(id)
            .map(|w| w.props.clone())
            .unwrap_or_default();
        if !self.registry.set(id, kept) {
            return false;
        }
        if props.iter().any(|(k, v)| k == "data" && long(v)) {
            // what stood before is not what stands now
            self.registry.restore(id, "data", None);
        }
        if let Some(on) = focus {
            self.set_focused(id, on, effects);
        }
        if let Some(on) = looping {
            // Said only when it moves: an owner re-sends the switch with every
            // correction of a view (a copy's, an edit's), and a status line
            // for a switch nobody turned reads as if one had been.
            // Where the owner reads its own switch the host's is the last
            // window's, so one that stands as it did here did not move.
            let root = self.registry.root_of(id);
            let own = root
                .and_then(|root| self.action_state(root, "loop", &self.clipboard))
                .and_then(|state| state.checked);
            let moved = self.monitor_loops() != on && own != Some(on);
            self.set_monitor_loop(on);
            if moved && let Some(root) = root {
                self.say(
                    root,
                    crate::host::status::Line {
                        kind: crate::host::status::Kind::Did,
                        widget: None,
                        verb: "loop".into(),
                        text: if on { "loop on" } else { "loop off" }.into(),
                    },
                );
                effects.push(HostEffect::Redraw(root));
            }
        }
        // A set can retarget a view's source or widen its channel run, which
        // changes what has to be recorded; the diff below is a no-op otherwise.
        let touches_source = fresh
            .iter()
            .any(|k| matches!(k.as_str(), "bus" | "rate" | "channels"));
        // And a set can start or stop a *recording* being followed: `fills` is
        // the client saying this buffer is being written into, and `buffer` is
        // which one it is.
        let touches_stream = fresh
            .iter()
            .any(|k| matches!(k.as_str(), "fills" | "buffer"));
        // And a set can bring a dialog up or take it down: its `open`, a
        // stack's page, a subtree shown or hidden, `modal` itself.
        let touches_dialog = fresh
            .iter()
            .any(|k| matches!(k.as_str(), "open" | "index" | "visible" | "modal"));
        // Mirror the change into the typed window tree the front renders. A
        // timeline view's shared keys (`view_*`, `sel_*`, `playhead_at`,
        // `cursor`, `link`) route through its navigation group instead, so a set on any
        // member applies group-wide (linked views).
        let mut is_timeline = false;
        // The extent an authored surface reaches before the props are applied,
        // so a set that *wrote into* it can be told from one that did not.
        let mut span_before = None;
        // Whether an answer the set carried opened something the element
        // floats of its own accord (its list, a note, a card).
        let mut opened = false;
        // What the set changed of the window's picture, marked once the
        // tree is let go: the widget, or all of the window for a style that
        // cascades down it
        let mut damaged = None;
        // A window that changed its scopes, whose sizes are read again
        let mut sized = None;
        // The marks of a list stated again, told to whoever follows them
        let mut marks = Vec::new();
        // What nothing took: a prop read only as the widget is built, one it
        // has not, or a value that is none of its.
        let mut declined: Vec<String> = Vec::new();
        let answers = self.answers(id);
        if let Some(root) = self.registry.root_of(id)
            && let Some(tree) = self.window_defs.unmarked(root)
        {
            let mut changed = false;
            let mut styled = false;
            let mut rescoped = false;
            // Whether every prop written is one the widget draws on its live
            // layer alone: the window's picture then stands as it is.
            let mut live = true;
            // ...or one that only adds to the end of what it draws
            let mut grows = true;
            if let Some(widget) = tree.find_mut(id) {
                is_timeline = widget.is_timeline();
                span_before = widget.kind.content_span();
                // **What it is the control of is stated, and it is told what
                // that shows** (`parameters`): nothing moves under a hand, or
                // under the bus that drives it
                let shown = widget.kind.control();
                let mut states = None;
                let mut ordered: Vec<_> = props.iter().collect();
                if let widget::WidgetKind::Custom(el) = &widget.kind {
                    ordered.sort_by_key(|(k, _)| !el.leads(k));
                }
                for (k, v) in ordered {
                    if let widget::WidgetKind::Custom(el) = &mut widget.kind
                        && el.states(k)
                    {
                        if self.parameters.state(id, &mut **el, k, v) {
                            states = Some(k);
                            // rows hold more than the values they state
                            if el.value_prop().is_none() && fresh.contains(k) {
                                changed = true;
                                live &= el.live_prop(k);
                                grows = false;
                            }
                        }
                    } else if !(is_timeline && concerns::is_timeline_key(k)) {
                        let fresh = fresh.contains(k);
                        live &= !fresh
                            || matches!(
                                &widget.kind,
                                widget::WidgetKind::Custom(el) if el.live_prop(k)
                            );
                        grows &= !fresh
                            || matches!(
                                &widget.kind,
                                widget::WidgetKind::Custom(el) if el.grows(k)
                            );
                        // The generic place props (`w`/`h`/`weight`/`x`/`y`)
                        // and the style props (`theme`/`color`) apply to any
                        // widget; everything else is the kind's own.
                        // ...and so do the props every widget carries
                        // (`menu`, `context`, `enabled`, `tip`). `enabled`
                        // composes down the tree like a theme, so it takes the
                        // same re-resolve.
                        let style = widget.style_apply(k, v) || widget.common_apply(k, v);
                        let applied = style
                            || (k == "gestures" && widget.gestures_apply(v))
                            || widget.place.apply(k, v)
                            || widget::apply_widget(widget, k, v);
                        // a window that enters or leaves a scope is drawn in
                        // that scope's tables
                        rescoped |= fresh
                            && applied
                            && id == root
                            && matches!(k.as_str(), "keys" | "metrics");
                        // (a type this host does not know is a document alone)
                        if fresh
                            && !applied
                            && !matches!(widget.kind, widget::WidgetKind::Unknown(_))
                        {
                            declined.push(k.clone());
                        }
                        // what a group stands on is the ground of all it holds
                        styled |= fresh && (style || (applied && k == "ground"));
                        changed |= fresh && applied;
                    }
                }
                if let widget::WidgetKind::Custom(el) = &mut widget.kind {
                    // a value a bound moved past is brought in, and is its
                    // parameter's where the parameter is its own
                    let settled = el.set_whole() && self.parameters.name_of(id) == id;
                    if states.is_some() && el.value_prop().is_none() {
                        self.parameters.join_parts(id, &mut **el);
                    } else {
                        self.parameters
                            .set(id, &mut **el, states.is_some() || settled, answers);
                    }
                    opened = el.take_opened();
                }
                if let Some(k) = states
                    && widget.kind.control() != shown
                {
                    changed = true;
                    live &= matches!(
                        &widget.kind,
                        widget::WidgetKind::Custom(el) if el.live_prop(k)
                    );
                    grows = false;
                }
            }
            if let Some(widget) = tree.find_mut(id)
                && let widget::WidgetKind::Custom(el) = &mut widget.kind
                && fresh.iter().any(|k| el.names_marks(k))
            {
                marks = el.take_marks();
            }
            // A style change re-resolves the window's theme references -- the
            // mutation point where a theme group cascades to its subtree.
            styled |= rescoped && self.styles.any_scoped();
            if styled {
                let colors = self.styles.theme_of(tree);
                widget::resolve_style(tree, &colors);
            }
            if rescoped {
                sized = Some(root);
            }
            grows &= changed && !styled;
            // a value the live layer draws moves no size, and neither does
            // what is added to the end of a picture; anything else may
            if styled || !(live || grows) {
                tree.measured.forget();
            }
            // a leaf of a dock shown, hidden or retitled is the dock's to place
            if changed {
                tree.sync_docks();
            }
            // what a set changed of one widget alone, marked, is drawn again
            // where the widget is: a source retargeted, a recording, a
            // dialog or a style cascading down the tree are the window's
            let alone = !styled && !touches_source && !touches_stream && !touches_dialog;
            if changed && !(live && !styled) {
                damaged = Some((root, !alone, grows));
            }
            if changed {
                effects.push(if live && !styled {
                    HostEffect::RedrawLive(root)
                } else if alone {
                    HostEffect::RedrawParts(root)
                } else {
                    HostEffect::Redraw(root)
                });
                if id == root
                    && keys.iter().any(|k| {
                        matches!(
                            k.as_str(),
                            "title" | "modified" | "closable" | "dock_tip" | "dock_icon"
                        )
                    })
                {
                    effects.push(HostEffect::Retitle(root));
                }
            }
        }
        // **A set nothing took is refused in words, and is not kept**: a
        // query answers what the widget is, never what it was asked to be.
        for key in declined {
            self.registry.restore(id, &key, stood.remove(&key));
            diag::warn!(
                "{GUI_SET} {id}: {key} is not set: this widget reads it only as it is built, \
                 has no such prop, or has none of that value"
            );
        }
        if let Some(def_id) = self.registry.root_of(id) {
            for args in marks {
                self.tell_owner(def_id, id, args, effects);
            }
        }
        if let Some(window) = sized {
            self.settle_sizes(window);
        }
        match damaged {
            Some((root, true, _)) => self.damage_whole(root),
            Some((root, _, true)) => self.damage.entry(root).or_default().grew(id),
            Some((root, ..)) => self.damage_widget(root, id),
            None => {}
        }
        // **The last floating thing opened wins**: what the answer opened
        // takes down whatever else floats over any window, unless a menu
        // opened after it was asked, which then wins over it.
        if opened {
            if self.menu_open() {
                self.close_own_popups_of(id);
            } else {
                effects.extend(
                    self.floated(None, Some(id))
                        .into_iter()
                        .map(HostEffect::Redraw),
                );
            }
        }
        // **a menu open over what they are about says them as they are**
        if fresh.contains("actions") {
            let reread = self.reread_popups(id);
            effects.extend(reread.into_iter().map(HostEffect::Redraw));
        }
        self.spread(effects);
        // A new list for a take is told to the answerer before the view asks
        // about it again: a view's own (`segments`), or one of the takes a
        // multitrack draws its boxes from (`lists`).
        if keys
            .iter()
            .any(|k| matches!(k.as_str(), "segments" | "lists"))
            // a view of long samples told to draw what needs them all, or
            // others, lets go of its list
            || !self.long.is_empty()
                && keys.iter().any(|k| {
                    matches!(k.as_str(), "data" | "view" | "layers" | "measure" | "fills")
                })
        {
            // its length too, so a view set in the same answer stands
            self.sync_lists();
        }
        if is_timeline {
            self.set_timeline_props(id, &props, effects);
        }
        // **what an axis counts in is what every time written by it reads**,
        // and a time told another ruler reads that one's
        if fresh
            .iter()
            .any(|k| widget::TimeCount::KEYS.contains(&k.as_str()) || *k == "shows")
        {
            self.sync_times(effects);
        }
        // **an application's window says the file it holds**: what the
        // project's entry keeps of it, as it opens and as it is saved as
        #[cfg(any(not(target_arch = "wasm32"), feature = "apps"))]
        if keys.iter().any(|k| *k == "dock_tip") && self.owns_audio(id) {
            self.keep_project_windows();
        }
        // A content change moves the extent the shared axis spans, so it has to
        // be re-registered: a moved or resized clip lengthens its lane, and an
        // **authored** surface's extent *is* what has been written into it.
        // Without this a roll stays on the axis it was defined with, so
        // everything painted into an empty one lands outside the window.
        let span_after = self
            .widget_kind(self.registry.root_of(id).unwrap_or(id), id)
            .and_then(|k| k.content_span());
        if span_after.is_some() && span_after != span_before {
            // Keeping the window, not refitting it: a roll is *written into*, a
            // note at a time, so a take that grows must scroll under a still
            // axis rather than zoom it out from under the notes just drawn --
            // the same rule a dragged clip follows, for the same reason. And
            // once the take runs past the right edge, the axis pages forward to
            // where it is still being written.
            //
            // A length that is *stated* is no writing: a view of the whole of
            // it goes on being one.
            if let Some(span) = span_after.filter(|_| fresh.contains("duration")) {
                self.set_timeline_total(id, span.ceil().max(0.0) as usize);
            }
            let ended = self.timeline_nav(id).map_or(0, |(_, total)| total);
            self.sync_track_totals_keeping_view();
            self.follow_timeline_end(id, ended, effects);
        }
        if touches_source {
            self.sync_bus_watches();
        }
        if touches_stream || touches_source {
            self.sync_buffer_streams();
        }
        if touches_dialog && let Some(root) = self.registry.root_of(id) {
            self.settle_dialog(root, effects);
        }
        // a window's menu shown in the dock's bar: the bar shows the new one
        if keys.iter().any(|k| k.as_str() == "menu")
            && let Some(bar) = self.menu_changed(id)
        {
            effects.push(HostEffect::Redraw(bar));
        }
        true
    }
}

impl Host {
    /// **Every time field told what the ruler it names counts in**
    /// ([`Element::counts_by`](widget::Element::counts_by)): as windows are
    /// defined, and when the unit, the tempo or the bars of an axis move.
    pub(super) fn sync_times(&mut self, effects: &mut Vec<HostEffect>) {
        let mut asked: Vec<(i32, i32, i32)> = Vec::new();
        self.shown_times.clear();
        for (def, tree) in self.window_defs.iter() {
            for widget in tree.descendants() {
                if let (Some(id), Some(el)) = (widget.id, widget.kind.as_element())
                    && let Some(ruler) = el.counts_by()
                {
                    asked.push((*def, id, ruler));
                    if el.shows().is_some() {
                        self.shown_times.push(concerns::ShownTime {
                            def: *def,
                            id,
                            ruler,
                        });
                    }
                }
            }
        }
        for (def, id, ruler) in asked {
            let count = self
                .registry
                .root_of(ruler)
                .and_then(|root| self.window_defs.get(&root))
                .and_then(|tree| tree.find(ruler))
                .and_then(|widget| widget.kind.editor())
                .map(widget::EditorProps::count)
                .unwrap_or_default();
            let news = self
                .window_defs
                .get_mut(&def)
                .and_then(|tree| tree.find_mut(id))
                .and_then(|widget| widget.kind.as_element_mut())
                .is_some_and(|el| el.count_in(&count));
            if news {
                // the figures of another unit take another room
                self.damage_whole(def);
                effects.push(HostEffect::Redraw(def));
            }
        }
    }

    /// **Where widget `id` stands**: the props its document was last set
    /// to, under what a hand has since left it at (`live_props`).
    fn stands(&self, id: i32) -> serde_json::Map<String, Value> {
        let mut props = self
            .registry
            .get(id)
            .map(|w| w.props.clone())
            .unwrap_or_default();
        props.extend(self.live_props(id));
        props
    }
}

/// Whether two values of a prop are the same as the widget reads them: a
/// number by its value whether it came as an integer or a float, a flag as
/// a flag or as its 0 or 1, and a list or a map as itself or as its JSON
/// text.
fn same_value(a: &Value, b: &Value) -> bool {
    let flag = |v: &Value| match v {
        Value::Bool(on) => Some(f64::from(u8::from(*on))),
        _ => v.as_f64(),
    };
    let parsed = |text: &str| serde_json::from_str::<Value>(text).ok();
    match (a, b) {
        (Value::Number(_) | Value::Bool(_), Value::Number(_) | Value::Bool(_)) => {
            flag(a) == flag(b)
        }
        (Value::String(text), Value::Array(_) | Value::Object(_)) => {
            parsed(text).is_some_and(|a| same_value(&a, b))
        }
        (Value::Array(_) | Value::Object(_), Value::String(text)) => {
            parsed(text).is_some_and(|b| same_value(a, &b))
        }
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(a, b)| same_value(a, b))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len()
                && x.iter()
                    .all(|(k, a)| y.get(k).is_some_and(|b| same_value(a, b)))
        }
        _ => a == b,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clausters_core::wire::osc::{OscMessage, OscPacket, OscType};
    use serde_json::json;

    fn window() -> Host {
        let mut host = Host::new();
        host.handle_packet(
            OscPacket::Message(OscMessage {
                addr: GUI_DEF.into(),
                args: vec![
                    OscType::Int(1),
                    OscType::String(
                        r#"{"type":"window","children":[
                            {"id":3,"type":"slider","value":0.25},
                            {"id":4,"type":"toggle","label":"loop","value":0},
                            {"id":5,"type":"button","label":"go","menu":[{"label":"New","verb":"new"}]}]}"#
                            .into(),
                    ),
                ],
            }),
            crate::host::protocol::ClientId::Udp(std::net::SocketAddr::from((
                std::net::Ipv4Addr::LOCALHOST,
                9000,
            ))),
        );
        host.damage_drawn(1);
        host
    }

    /// The window a def of one widget gives, `10` over `props`.
    fn holding(props: Value) -> Host {
        let mut host = Host::new();
        let mut child = props;
        child["id"] = json!(10);
        let def = json!({"type": "window", "children": [child]}).to_string();
        host.define(
            1,
            crate::host::guidef::GuiNode::parse(def.as_bytes()).expect("a def"),
        );
        host
    }

    fn set(host: &mut Host, props: &[(&str, Value)]) {
        let props = props
            .iter()
            .map(|(k, v)| (k.to_string(), v.clone()))
            .collect();
        assert!(host.set_props(10, props, &mut Vec::new()));
    }

    /// **A control set is the control built**: a bound moved past the value
    /// brings it in, in whatever order the props of the set come.
    #[test]
    fn a_control_set_holds_what_the_same_built_holds() {
        for kind in ["knob", "slider", "number"] {
            for (props, holds) in [
                (vec![("max", json!(2.0))], 2.0),
                (vec![("min", json!(5.0))], 5.0),
                (vec![("value", json!(20.0)), ("max", json!(30.0))], 20.0),
                (vec![("min", json!(20.0)), ("max", json!(0.0))], 3.0),
                (vec![("value", json!(20.0))], 10.0),
            ] {
                for back in [false, true] {
                    let mut props = props.clone();
                    if back {
                        props.reverse();
                    }
                    let mut host = holding(json!({"type": kind, "value": 3, "min": 0, "max": 10}));
                    set(&mut host, &props);
                    let value = host.stands(10).get("value").and_then(Value::as_f64);
                    assert_eq!(value, Some(holds), "{kind} {props:?}");
                }
            }
        }
    }

    /// **A prop nothing takes is not kept**: a query answers what the widget
    /// is, and one the widget has is not lost by a value that is none.
    #[test]
    fn a_set_nothing_takes_leaves_the_document_as_it_was() {
        let signal = json!({"type": "signal", "data": [0.0, 1.0], "navigable": 0});
        for (def, key, asked, stands) in [
            (signal, "navigable", json!(1), json!(0)),
            (json!({"type": "number"}), "ruler", json!(3), Value::Null),
            (
                json!({"type": "layout", "flow": "row"}),
                "flow",
                json!("stack"),
                json!("row"),
            ),
        ] {
            let mut host = holding(def);
            set(&mut host, &[(key, asked), ("tip", json!("said"))]);
            let now = host.stands(10);
            assert_eq!(now.get(key).cloned().unwrap_or_default(), stands, "{key}");
            assert_eq!(now.get("tip"), Some(&json!("said")), "the rest of it is");
        }
    }

    /// **Inline samples are set as they are defined**, though a message
    /// carries them as the text of a list.
    #[test]
    fn samples_set_as_the_text_of_a_list_are_the_samples() {
        let mut host = holding(json!({"type": "signal", "data": [0.0, 1.0]}));
        set(&mut host, &[("data", json!("[0.5, -0.5, 0.25]"))]);
        let held = || json!([0.5, -0.5, 0.25]);
        assert_eq!(host.stands(10).get("data"), Some(&held()));
        set(&mut host, &[("data", json!("keep"))]);
        set(&mut host, &[("data", json!("[no list"))]);
        assert_ne!(host.stands(10).get("data"), Some(&json!("[no list")));
    }

    /// **A curve's length stated again is shown whole**, where the whole was
    /// shown.
    #[test]
    fn a_curve_shown_whole_is_shown_whole_at_another_length() {
        let curve = json!({"type": "curve", "points": [0.0, 0.0, 1, 0.0, 1.0, 1.0, 1, 0.0],
                           "duration": 100.0});
        for to in [200.0, 50.0] {
            let mut host = holding(curve.clone());
            set(&mut host, &[("duration", json!(to))]);
            let (nav, total) = host.timeline_nav(10).expect("an axis");
            assert_eq!((nav.start, nav.len, total), (0.0, to, to as usize));
        }
    }

    /// **A set that writes what a widget stands at marks nothing and asks
    /// for no frame**, whatever form the value comes in (a float for an
    /// integer, a flag for its 0 or 1, a menu as its JSON text), and one
    /// that changes a value marks that widget alone.
    #[test]
    fn a_set_marks_what_it_changed_and_nothing_else() {
        let mut host = window();
        let mut effects = Vec::new();
        host.set_props(3, vec![("value".into(), json!(0.25))], &mut effects);
        host.set_props(4, vec![("value".into(), json!(false))], &mut effects);
        host.set_props(4, vec![("label".into(), json!("loop"))], &mut effects);
        let menu = json!(r#"[{"label":"New","verb":"new"}]"#);
        host.set_props(5, vec![("menu".into(), menu)], &mut effects);
        assert!(effects.is_empty(), "{effects:?}");
        assert!(
            host.damage(1)
                .is_none_or(|d| !d.is_whole() && d.widgets().is_empty())
        );
        host.set_props(4, vec![("value".into(), json!(1))], &mut effects);
        assert!(
            matches!(effects[..], [HostEffect::RedrawParts(1)]),
            "{effects:?}"
        );
        let marks = host.damage(1).expect("the window is marked");
        assert_eq!((marks.is_whole(), marks.widgets()), (false, &[4][..]));
    }
}
