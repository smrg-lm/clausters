//! **A def says what to look like, not what to destroy.**
//!
//! A `/gui_def` over a tree the host is already drawing used to replace it
//! whole: every widget freed, every widget built again, and everything the host
//! itself had put on them gone with it. That is the branch's oldest complaint at
//! its root -- *the zoom is not restored, it is never destroyed* -- and it is why
//! a clip appearing in one lane took the zoom, the scroll and the selection of
//! every other lane in the window with it.
//!
//! So the host **reconciles**: it walks the tree it holds beside the tree it was
//! handed, matches widget to widget, and carries its own state across. This is
//! the field's standard answer (the DOM's reconciler, Qt's `DelegateModel`) and
//! it arrived here from a bug report rather than from a book.
//!
//! # What decides that two widgets are the same widget
//!
//! **Identity by id, order by index, both.** A widget with an id is matched by
//! it, wherever it moved to, which is what makes re-parenting a clip cheap: an
//! id survives a move and a path does not, and re-parenting is the
//! multitrack's most common gesture. A widget with **no** id -- a clip's
//! bodies, which the wire deliberately does not address -- is matched by
//! position among its siblings of the same kind.
//!
//! A match also requires the same **kind**, read as the wire spells it -- the
//! registry already holds one type string per registered id, so the comparison
//! is the def's own word against the def's own word and needs nothing new
//! stored. An id reused for a different widget is a different widget, and
//! carrying a waveform's zoom onto a knob would be the "keeps too much" failure
//! this design was warned about.
//!
//! # What survives, and why it is exactly this
//!
//! The host's own state, and nothing else:
//!
//! - **The window on the axis** (`view_start`/`view_len`, `y_start`/`y_len`) --
//!   the zoom and the scroll, which a navigation gesture writes every frame and
//!   which nothing reports, because screen state is the host's.
//! - **The selection** (`sel_start`/`sel_len`, `sel_min`/`sel_max`, and the
//!   per-widget mark a marquee left) -- what the hand is holding.
//! - **The active layer and what is hidden** -- which of a container's layered
//!   contents the hand is on, and which of them are drawn.
//! - **Where a window's bar shows its menu from** -- its own, the dock's bar,
//!   or another window's -- which the dock decides and no def can say.
//! - **Where a popover stands** -- the press that asked for it decided, and
//!   no def can say.
//!
//! # The bulk is kept by being asked for
//!
//! A def has to name every widget in the subtree it redraws, and a clip's samples
//! are the largest payload in the system -- so a lane redrawn because one clip moved
//! would carry every other clip's audio with it, which is the same failure as
//! freeing a zoom because a neighbour moved, one order of magnitude up. The wire's
//! word for it is `"data": "keep"`, and the carry below is what honours it: the run
//! and the resolved pyramid travel from the widget that survived onto the widget
//! that replaced it, both behind an `Arc`, so a keep costs two refcount bumps.
//!
//! It is **asked for** rather than inferred from silence, because silence already
//! means something else here: a clip that states no source has no take body at all,
//! and that is how a roll-only clip is spelled. A def that says keep and names a
//! widget the host does not hold is a keep with nothing to keep -- reported, rather
//! than drawn as an empty waveform nobody can explain.
//!
//! # Another document in the same window
//!
//! A window that opens another file keeps its widgets, and two documents
//! number their contents alike. What a hand made of a view is the document's
//! it was made on: where the window says it shows another one (its `document`
//! prop), none of it is carried -- the window on the axis, the selection, the
//! layers, an element's own view -- and what is the window's stays: its panels
//! where the hand put them, its sections folded, the width of its headers
//! ([`Element::carry_window`](super::element::Element::carry_window)).
//!
//! # And the def still wins where it says something
//!
//! Carrying the host's value *over* a value the def stated would take away the
//! one channel a script has for moving a view. So the rule is the wire's own --
//! **nothing said is nothing written**: a key the def states is the def's, a key
//! it leaves out keeps what the host had. A script that wants to move the window
//! says `view_start`; a script redrawing a lane says nothing about it and the
//! reader's window stands.
//!
//! That is the division this milestone exists to draw: **the client says what it
//! redrew; the host decides what that costs.**

use crate::host::diag;
use std::collections::HashMap;

use serde_json::{Map, Value};

use super::super::guidef::GuiNode;
use super::super::protocol::GUI_DEF;
use super::kept::With;
use super::parse::keeps_bulk;
use super::{Widget, WidgetKind};

/// The prop keys a surviving widget keeps unless the def states them.
///
/// Every one is written by the host itself -- a drag, a wheel, a marquee -- and
/// reported by nothing, which is what makes them the host's to keep. The list is
/// short on purpose: keeping too much is worse than the defect it replaces.
const HOST_OWNED: [&str; 9] = [
    "view_start",
    "view_len",
    "y_start",
    "y_len",
    "sel_start",
    "sel_len",
    "sel_min",
    "sel_max",
    "sel_mask",
];

/// What the def said about each widget it named: the props it stated, and the
/// type it called it.
///
/// Built once per def rather than searched per widget: a reconcile is on the
/// path of every redraw, and a tree with a thousand clips would otherwise walk
/// the document a thousand times.
#[derive(Default)]
pub struct Said<'a> {
    props: HashMap<i32, &'a Map<String, Value>>,
    kinds: HashMap<i32, &'a str>,
    /// Whether the window shows another document than the one it held.
    another: bool,
}

impl<'a> Said<'a> {
    /// Reads a def.
    pub fn of(node: &'a GuiNode, root_id: i32) -> Self {
        let mut said = Self::default();
        said.collect(node, Some(root_id));
        said
    }

    fn collect(&mut self, node: &'a GuiNode, id: Option<i32>) {
        if let Some(id) = id {
            self.props.insert(id, &node.props);
            self.kinds.insert(id, node.kind.as_str());
        }
        for child in &node.children {
            self.collect(child, child.id);
        }
    }
}

/// Brings the tree the host holds up to the tree it was handed, keeping what is
/// the host's.
///
/// `held` is what is on screen, `fresh` the tree just built from `def`, and
/// `root_id` the def's own id (the root's, which its JSON does not carry).
/// `was` is the type each id was registered under **before** this def replaced
/// it -- the registry's own record, read before it is overwritten, which is what
/// makes "the same kind" a comparison of the wire's word with the wire's word.
/// `another` says the window now shows another document, whose view is its
/// own. `away` is what the widgets that left the tree before were left as,
/// which the ones back in it take and the ones gone from it now join.
/// `fresh` is edited in place and is what the host then draws.
pub fn reconcile(
    held: &Widget,
    fresh: &mut Widget,
    def: &GuiNode,
    root_id: i32,
    was: &HashMap<i32, String>,
    another: bool,
    away: &mut Away,
) {
    let said = Said {
        another,
        ..Said::of(def, root_id)
    };
    // Every widget the host holds, by id, so a match is by **identity** and not
    // by where the widget used to sit. That is the whole reason this is a
    // reconcile and not an addressing scheme: a clip dragged to another lane is
    // the same clip, and a path to it went stale exactly when it moved.
    let mut index = HashMap::new();
    index_by_id(held, &mut index);
    let empty = Map::new();
    let top = said.props.get(&root_id).copied().unwrap_or(&empty);
    carry(held, fresh, &said, was, &index, top);
    // **A widget that remembers keeps what the hand left it as**, matched by
    // the name it remembers under rather than by id or position: a section a
    // hand folded, a panel's column it scrolled, the divider it moved. That
    // state is the hand's, the same a window's close keeps and its next
    // definition finds, so an owner composing its window again (an edit, a
    // panel's row added) says nothing of it even where it states the
    // section's first fold; the sections and the strips of an application's
    // panels have no id, which is why the name is the match.
    //
    // **And it outlives the widget's being away**: a panel closed takes its
    // widgets out of the tree, and shown again it is as it was left.
    if another {
        away.retain(|_, (with, _)| *with != With::Document);
    }
    kept_by_name(held, another, away);
    if !away.is_empty() {
        lay_by_name(fresh, away);
        for widget in fresh.descendants() {
            if let Some(remember) = &widget.remember {
                away.remove(&remember.name);
            }
        }
    }
}

/// What the widgets a window no longer holds were left as, by the names they
/// remember under, with what each keeps it.
pub type Away = HashMap<String, (With, Map<String, Value>)>;

/// What each widget of `widget`'s tree that remembers keeps now, by its name;
/// where the window shows `another` document, not what is kept with the one
/// it showed.
fn kept_by_name(widget: &Widget, another: bool, into: &mut Away) {
    if let Some(remember) = &widget.remember
        && !(another && remember.with == With::Document)
    {
        let state = widget.kept();
        if !state.is_empty() {
            into.insert(remember.name.clone(), (remember.with, state));
        }
    }
    for child in &widget.children {
        kept_by_name(child, another, into);
    }
}

/// Whether `state` holds where a hand left a divider.
pub(crate) fn divided(state: &Map<String, Value>) -> bool {
    (state.keys()).any(|key| matches!(key.as_str(), "weight" | "w" | "h"))
}

/// `kept`, by name, set on the widgets of `widget`'s tree that remember
/// those names, as a set of their props.
fn lay_by_name(widget: &mut Widget, kept: &Away) {
    if let Some((_, state)) = widget.remember.as_ref().and_then(|r| kept.get(&r.name)) {
        for (key, value) in widget.takes_kept(state) {
            // a divider's size is the place's and not the kind's own
            let _ = widget.place.apply(key, value) || super::apply_widget(widget, key, value);
        }
        // a divider a hand moved stays the hand's
        widget.place.split_moved |= divided(state);
    }
    for child in &mut widget.children {
        lay_by_name(child, kept);
    }
}

fn index_by_id<'a>(widget: &'a Widget, into: &mut HashMap<i32, &'a Widget>) {
    if let Some(id) = widget.id {
        into.insert(id, widget);
    }
    for child in &widget.children {
        index_by_id(child, into);
    }
}

fn carry<'a>(
    held: &Widget,
    fresh: &mut Widget,
    said: &Said<'a>,
    was: &HashMap<i32, String>,
    index: &HashMap<i32, &Widget>,
    inherited: &'a Map<String, Value>,
) {
    // A widget with no id of its own is a body, and what the wire said about it
    // was said on the container that holds it -- so the container's stated keys
    // are the ones that count here.
    let says = fresh
        .id
        .and_then(|id| said.props.get(&id).copied())
        .unwrap_or(inherited);

    if !said.another
        && let (Some(was), Some(now)) = (held.kind.editor(), fresh.kind.editor_mut())
    {
        // The vertical window is a window over one quantity, so it is carried
        // by what it measures rather than by key ([`EditorProps::carry_y`]).
        now.carry_y(
            was,
            (!says.contains_key("y_start"), !says.contains_key("y_len")),
        );
        for key in HOST_OWNED {
            if says.contains_key(key) {
                continue;
            }
            match key {
                "view_start" => now.x_start = was.x_start,
                "view_len" => now.x_len = was.x_len,
                "sel_start" => now.sel_start = was.sel_start,
                "sel_len" => now.sel_len = was.sel_len,
                "sel_min" => now.sel_min = was.sel_min,
                "sel_max" => now.sel_max = was.sel_max,
                "sel_mask" => now.sel_mask = was.sel_mask.clone(),
                _ => {}
            }
        }
    }
    // **What a hand made of an element's own view** (a reader's zoom of its
    // rows, its scroll): the host's, like the window above, and stated by no
    // def, so a panel shown or hidden beside it changes none of it.
    if let (Some(before), Some(now)) = (held.kind.as_element(), fresh.kind.as_element_mut()) {
        now.carry_window(before);
        if !said.another {
            now.carry_view(before);
        }
    }
    // **The bulk, when the def asked for it.** Unlike everything above this is
    // not the host's state -- the samples are the client's, and the client is
    // saying it did not change them. So it is honoured only where it was said,
    // and a keep the element cannot make sense of is a warning rather than a
    // silently empty picture.
    if keeps_bulk(says)
        && let (Some(before), Some(now)) = (held.kind.as_element(), fresh.kind.as_element_mut())
        && !now.samples_mut().is_some_and(|s| s.keep_bulk(before))
    {
        unkept(fresh.id);
    }
    // **What the host loaded of a buffer the def names again** carries with
    // no word from the def ([`Samples::carry_resolved`](super::element::Samples)):
    // it is the host's own download, and the same buffer is the same samples
    // until the server or the owner says they are not. A def that says
    // `reload` is the owner saying exactly that, and the picture is carried
    // anyway, to be drawn until the new one has come: the element keeps the
    // read owed.
    let reloads = says
        .get("reload")
        .is_some_and(|v| v.as_bool() == Some(true) || v.as_f64().is_some_and(|n| n != 0.0));
    if let (Some(before), Some(now)) = (held.kind.as_element(), fresh.kind.as_element_mut())
        && now
            .samples_mut()
            .is_some_and(|samples| samples.carry_resolved(before))
        && reloads
    {
        now.set("reload", &Value::from(1));
    }
    // Nothing on the wire sets the mark a marquee left, so there is no "the def
    // said so" case for it: it is the host's, always.
    fresh.selected = held.selected && !said.another;
    // Nor where a popover stands, which the press that asked for it decided:
    // a popover defined again while it is up stays there.
    if let (WidgetKind::Panel { group: was, .. }, WidgetKind::Panel { group: now, .. }) =
        (&held.kind, &mut fresh.kind)
        && now.popover
    {
        now.anchor = was.anchor;
    }
    // Nor where a window's bar shows its menu from, which the dock decided: a
    // window rebuilt showing its own drew a second bar under the dock's for
    // the frame before the dock decided again.
    if let (
        WidgetKind::Window {
            menu_shown: was, ..
        },
        WidgetKind::Window {
            menu_shown: now, ..
        },
    ) = (&held.kind, &mut fresh.kind)
    {
        now.clone_from(was);
    }
    // **A dock keeps its arrangement**: where the hand left its panels,
    // folded or not, how wide: the host's, as a zoom is, and stated by no
    // def. Its leaves are matched by the names they keep under, else by key.
    if let (WidgetKind::Dock { dock: was }, WidgetKind::Dock { dock: now }) =
        (&held.kind, &mut fresh.kind)
    {
        now.carry(was.as_ref());
    }
    if !said.another && !says.contains_key("layer") {
        fresh.layer = held.layer;
    }
    if !said.another && !says.contains_key("hidden") {
        fresh.visible = held.visible;
    }

    // The children: by id where there is one, by position among the same kind
    // where there is not.
    let mut taken = vec![false; held.children.len()];
    for child in fresh.children.iter_mut() {
        match child.id {
            // By id, **anywhere** in the tree the host holds.
            Some(id) => {
                match index.get(&id) {
                    Some(before) if same_kind(said, was, id, &before.kind, &child.kind) => {
                        carry(before, child, said, was, index, says)
                    }
                    // Nothing to carry from: the id is new, or it names a
                    // different kind of widget than it did. Ordinary -- except
                    // for a def that said keep, which named bulk that is not in
                    // this message and is not on the host either.
                    _ => {
                        if said.props.get(&id).is_some_and(|p| keeps_bulk(p)) {
                            unkept(Some(id));
                        }
                        let says = said.props.get(&id).copied().unwrap_or(says);
                        descend(child, said, was, index, says);
                    }
                }
            }
            // A body, which the wire does not address: the first child of its
            // kind, among this parent's, that nothing has claimed. Order is the
            // only key it has, and it has no reason to move between parents.
            None => {
                let at = held.children.iter().position(|c| {
                    c.id.is_none()
                        && std::mem::discriminant(&c.kind) == std::mem::discriminant(&child.kind)
                });
                match at {
                    Some(at) if !taken[at] => {
                        taken[at] = true;
                        carry(&held.children[at], child, said, was, index, says);
                    }
                    // A body its container did not have before -- a clip that
                    // grows a take. Its keep names bulk nobody holds.
                    _ => {
                        if keeps_bulk(says) {
                            unkept(fresh.id);
                        }
                        descend(child, said, was, index, says);
                    }
                }
            }
        }
    }
    // **A layer the def hid or showed is so**, whatever the child it is was
    // carried from: the list is said of the container, and of it whole.
    if let Some(names) = says.get("hidden").and_then(Value::as_str)
        && let Some(mut layers) = crate::host::layers::Selection::of(fresh)
    {
        layers.set_hidden(names);
    }
}

/// **Below a widget that matched nothing, the widgets that do.** A container
/// a client numbers afresh on every def -- an id-less layout it names before
/// sending -- has nothing to carry from, and the walk used to stop there: every
/// widget inside it was rebuilt bare, its zoom, its selection and the summary
/// the host had loaded with it, although each of them kept its own id. Identity
/// is by id *anywhere* in the held tree, so the walk goes on through the
/// stranger and matches what it holds.
fn descend<'a>(
    fresh: &mut Widget,
    said: &Said<'a>,
    was: &HashMap<i32, String>,
    index: &HashMap<i32, &Widget>,
    inherited: &'a Map<String, Value>,
) {
    for child in fresh.children.iter_mut() {
        let says = child
            .id
            .and_then(|id| said.props.get(&id).copied())
            .unwrap_or(inherited);
        match child
            .id
            .and_then(|id| index.get(&id).map(|before| (id, before)))
        {
            Some((id, before)) if same_kind(said, was, id, &before.kind, &child.kind) => {
                carry(before, child, said, was, index, says)
            }
            _ => descend(child, said, was, index, says),
        }
    }
}

/// Says that a `keep` named bulk the host does not have.
///
/// It is a warning and not an error because the def is otherwise good: the
/// widget is built, placed and drawn, and only its picture is empty. What makes
/// it worth saying out loud is that an empty waveform looks exactly like a
/// waveform of silence, so the one failure this word can produce is the one a
/// reader cannot see.
fn unkept(id: Option<i32>) {
    match id {
        Some(id) => diag::warn!("{GUI_DEF} {id}: `data: keep` with nothing held to keep"),
        None => diag::warn!("{GUI_DEF}: `data: keep` on a body with nothing held to keep"),
    }
}

/// Whether the widget this id named before and the one it names now are the
/// same **kind** of widget.
///
/// The wire's word against the wire's word where both are known, since that is
/// the only comparison that separates two elements the typed tree spells the
/// same way. Where the registry has no record -- an id it never held -- the typed
/// variant is the honest fallback.
fn same_kind(
    said: &Said<'_>,
    was: &HashMap<i32, String>,
    id: i32,
    held: &WidgetKind,
    fresh: &WidgetKind,
) -> bool {
    match (was.get(&id), said.kinds.get(&id)) {
        (Some(before), Some(now)) => before == now,
        _ => std::mem::discriminant(held) == std::mem::discriminant(fresh),
    }
}
