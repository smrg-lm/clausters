//! **The typed tree, built from the generic one**: a [`Widget`] from a
//! GuiDef node, each kind by the elements' table ([`build`]), the
//! properties every widget carries read beside it, and the children after.
//! Written in the elements' layer, beside the table it reads, so the tree's
//! layer names no element.

use serde_json::Value;

use crate::host::elements::build;
use crate::host::guidef::GuiNode;
use crate::host::widget::parse::*;
use crate::host::widget::*;

/// **The typed tree, built from the generic one** by the elements' table:
/// written beside the table it reads, so the tree's layer names no element.
impl Widget {
    /// Interprets a generic [`GuiNode`] (and the blobs carried beside it in the
    /// `/gui_def` message) into a typed widget tree. `root_id` is the def id from
    /// the OSC argument, used for the root whose JSON carries no `id`.
    pub fn from_node(root_id: i32, node: &GuiNode, blobs: &[Vec<u8>]) -> Result<Widget, String> {
        let mut widget = Self::build(Some(root_id), node, blobs)?;
        Self::link_lanes(&mut widget, root_id);
        Ok(widget)
    }

    /// Links every un-linked free-standing `timeruler` of a window into one
    /// navigation group keyed by the window root.
    ///
    /// A free-standing ruler exists to rule what is beside it, so one dropped
    /// into a window with nothing said is asking for that window's axis. Every
    /// other timeline view stays out -- a `waveform` beside a multitrack is
    /// showing its own buffer, and joining it to the multitrack's axis would
    /// be a guess; a `multitrack` owns its own stack, so its lanes share an
    /// axis by construction rather than by being linked one to another.
    pub(crate) fn link_lanes(widget: &mut Widget, root_id: i32) {
        if let WidgetKind::TimeRuler { editor } = &mut widget.kind
            && editor.link.is_none()
        {
            editor.link = Some(root_id);
        }
        for child in &mut widget.children {
            Self::link_lanes(child, root_id);
        }
    }

    /// **A dock is handed its leaves**, its children once they are built:
    /// the first its work, the others its panels, each with what its bar
    /// shows, the name it keeps under, its kind (`panel`: `beside`, the
    /// default, or `band`), the side of the work it stands on at first
    /// (`side`: right by default, a band's the bottom), how long it would be
    /// across it (its `w`, or its `h` above or under the work) and, for a
    /// band, how long what it shows is and whether it fills itself with it
    /// (a `layout`, which does not scroll), and whether it starts folded
    /// (`dock_folded`). A group among them draws no strip of its own: its
    /// title is its panel's bar; and the work, a group, no wash: it stands on
    /// the window's ground.
    fn seed_dock(widget: &mut Widget, node: &GuiNode) {
        use crate::host::dock::{
            PaneLook, Side,
            within::{Kind, Leaf},
        };

        let WidgetKind::Dock { dock } = &mut widget.kind else {
            return;
        };
        let Some(dock) = crate::host::dock::within::of_mut(dock.as_mut()) else {
            return;
        };
        let mut leaves = Vec::new();
        let logical = clausters_gui_draw::metrics::Metrics::default();
        for (at, (child, n)) in widget.children.iter_mut().zip(&node.children).enumerate() {
            let props = &n.props;
            let kind = props
                .get("panel")
                .and_then(Value::as_str)
                .and_then(Kind::named)
                .filter(|_| at > 0)
                .unwrap_or_default();
            let side = props
                .get("side")
                .and_then(Value::as_str)
                .and_then(Side::named)
                .unwrap_or(match kind {
                    Kind::Band => Side::Bottom,
                    Kind::Beside => Side::Right,
                });
            let (content_w, content_h) = child.hug_size(&logical, 1.0);
            let text = |key: &str| {
                props
                    .get(key)
                    .and_then(Value::as_str)
                    .filter(|t| !t.is_empty())
                    .map(str::to_string)
            };
            let flag =
                |key: &str, default: bool| props.get(key).and_then(truthy).unwrap_or(default);
            leaves.push(Leaf {
                key: docked::leaf_key(child.id, at),
                name: child.remember.as_ref().map(|r| r.name.clone()),
                look: PaneLook {
                    title: text("title"),
                    tab: flag("dock_tab", false),
                    fold: flag("dock_fold", false),
                    closable: flag("closable", true),
                    tip: text("dock_tip"),
                    ..PaneLook::default()
                },
                shown: child.place.shown,
                kind,
                side,
                length: Length::of(props, if side.row() { "w" } else { "h" }),
                // a band says how long it opens by its declared length, where
                // what it shows fills whatever it is given
                content: Length::of(props, if side.row() { "w" } else { "h" })
                    .map(|length| length.px(&logical, 1.0))
                    .or(if side.row() { content_w } else { content_h }),
                fills: matches!(child.kind, WidgetKind::Panel { .. }),
                folded: flag("dock_folded", false),
            });
            if let WidgetKind::Panel { group, .. } = &mut child.kind {
                group.docked = true;
                group.work = at == 0;
            }
        }
        dock.seed(leaves);
    }

    /// **Every dock of the tree told what its leaves say now**: each
    /// shown or hidden as its `shown` says, with its title. What a set that
    /// changed a leaf's props is followed by. Answers whether a layout moved.
    pub(crate) fn sync_docks(&mut self) -> bool {
        let mut changed = false;
        if let WidgetKind::Dock { dock } = &mut self.kind
            && let Some(dock) = crate::host::dock::within::of_mut(dock.as_mut())
        {
            let leaves: Vec<(i32, bool, Option<String>)> = self
                .children
                .iter()
                .enumerate()
                .map(|(at, c)| {
                    let title = match &c.kind {
                        WidgetKind::Panel { group, .. } => group.title.clone(),
                        _ => None,
                    };
                    (docked::leaf_key(c.id, at), c.place.shown, title)
                })
                .collect();
            changed |= dock.sync(&leaves);
        }
        for child in &mut self.children {
            changed |= child.sync_docks();
        }
        changed
    }

    pub(crate) fn build(
        id: Option<i32>,
        node: &GuiNode,
        blobs: &[Vec<u8>],
    ) -> Result<Widget, String> {
        let id = id.or(node.id);
        let props = &node.props;
        let kind = build::build_kind(node.kind.as_str(), props, !node.children.is_empty(), blobs)?;
        // A window's `glyphs` are the outlines of characters its text uses,
        // taken before anything in it is measured or drawn.
        if let (WidgetKind::Window { .. }, Some(glyphs)) =
            (&kind, props.get("glyphs").and_then(Value::as_object))
        {
            clausters_gui_draw::font::outline::set(glyphs);
        }
        // Only containers carry children into the typed tree; a leaf's children
        // (if any) are ignored.
        let children = match kind {
            WidgetKind::Window { .. }
            | WidgetKind::Panel { .. }
            | WidgetKind::Scroll { .. }
            | WidgetKind::Stack { .. }
            | WidgetKind::Dock { .. }
            | WidgetKind::Pane { .. } => node
                .children
                .iter()
                .map(|c| Self::build(None, c, blobs))
                .collect::<Result<Vec<_>, _>>()?,
            _ => Vec::new(),
        };
        let gestures = props.get("gestures").and_then(|v| {
            let mut map = GestureMap::of_kind(&kind);
            map.overlay(v).then_some(map)
        });
        let mut widget = Widget {
            id,
            kind,
            measured: Default::default(),
            place: Place::parse(props),
            gestures,
            theme_over: props.get("theme").and_then(Value::as_object).cloned(),
            color: props
                .get("color")
                .and_then(Value::as_str)
                .and_then(clausters_gui_draw::theme::Tint::parse),
            opacity: props.get("opacity").and_then(opacity_value),
            radius: props.get("radius").and_then(radius_value),
            theme: None,
            alpha: 1.0,
            visible: true,
            span: parse::span(props),
            window: SourceWindow::declared(props),
            layer: crate::host::layers::Layer::Placement,
            selected: false,
            menu: props.get("menu").map(crate::host::menu::parse),
            actions: props
                .get("actions")
                .and_then(actions_of)
                .unwrap_or_default(),
            context: props.get("context").map(crate::host::menu::parse),
            enabled: props.get("enabled").and_then(truthy).unwrap_or(true),
            live: true,
            tip: props
                .get("tip")
                .and_then(Value::as_str)
                .filter(|t| !t.is_empty())
                .map(str::to_string),
            shortcut: props
                .get("shortcut")
                .and_then(Value::as_str)
                .filter(|v| !v.is_empty())
                .map(str::to_string),
            takes: props
                .get("takes")
                .map(crate::host::widget::takes::parse)
                .unwrap_or_default(),
            remember: (node.kind != "window")
                .then(|| {
                    props
                        .get("remember")
                        .and_then(crate::host::widget::kept::parse)
                })
                .flatten(),
            children,
        };
        widget.bind_pane();
        Self::seed_dock(&mut widget, node);
        // The active **edit layer**, last: it is named by what the container
        // holds, so it can only be resolved once the bodies are built. A name
        // nothing answers to leaves the placement active, the way an unknown
        // prop leaves the widget as it was.
        if let Some(mut sel) = crate::host::layers::Selection::of(&mut widget) {
            if let Some(names) = props.get("hidden").and_then(Value::as_str) {
                sel.set_hidden(names);
            }
            if let Some(layer) = props
                .get("layer")
                .and_then(Value::as_str)
                .and_then(|name| sel.parse(name))
            {
                sel.set(layer);
            }
        }
        Ok(widget)
    }
}
