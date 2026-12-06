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
            place: Place::parse(props),
            gestures,
            theme_over: props.get("theme").and_then(Value::as_object).cloned(),
            color: props
                .get("color")
                .and_then(Value::as_str)
                .and_then(clausters_gui_draw::theme::parse_hex),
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
