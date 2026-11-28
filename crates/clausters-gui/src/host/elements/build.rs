//! Constructing a typed [`WidgetKind`] from a generic GuiDef node -- the
//! wire-to-schema pass, one arm per widget type. The schema is the tree's
//! (`host::widget`); building it reads the elements' table, so it is written
//! here, in the elements' layer, and the shared prop-reading helpers are
//! the tree's (`widget::parse`).

use serde_json::{Map, Value};

use crate::host::elements::signal;
use crate::host::graphics::signal::DEFAULT_BASE_BUCKET;
use crate::host::graphics::signal::layers::Presentation;
use crate::host::guidef::GuiNode;
use crate::host::widget::parse::*;
use crate::host::widget::*;
use std::path::PathBuf;

/// Whether a container carries the `hug` prop: its size follows its content
/// rather than its container's. Off unless the wire says otherwise, so no
/// existing def moves.
fn hug(props: &Map<String, Value>) -> bool {
    props.get("hug").and_then(truthy).unwrap_or(false)
}

/// Builds the [`WidgetKind`] a GuiDef `node` names (an unknown type becomes
/// [`WidgetKind::Unknown`]). `blobs` are the `/gui_def` message's trailing bulk
/// payloads.
pub(super) fn build_kind(
    kind: &str,
    props: &Map<String, Value>,
    _has_children: bool,
    blobs: &[Vec<u8>],
) -> Result<WidgetKind, String> {
    Ok(match kind {
        "window" => WidgetKind::Window {
            title: props
                .get("title")
                .and_then(Value::as_str)
                .map(str::to_string),
            width: dimension(props, "w", DEFAULT_WINDOW.0),
            height: dimension(props, "h", DEFAULT_WINDOW.1),
            layout: Layout::parse(props),
            flow: Flow::parse(props),
            hug: hug(props),
            // On unless the window says otherwise: see `host::status::shown`.
            status: props.get("status").and_then(truthy).unwrap_or(true),
            plays: props.get("plays").and_then(truthy).unwrap_or(false),
            keys: props.get("keys").map(scopes).unwrap_or_default(),
            ask_close: props.get("ask_close").and_then(truthy).unwrap_or(false),
            main: main_of(props.get("main")),
            progress: progress_of(props.get("progress"), props.get("progress_label")),
            activation: props.get("activation").and_then(truthy).unwrap_or(false),
            history: props.get("history").and_then(truthy).unwrap_or(false),
            dock_page: props
                .get("dock_page")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_string),
            dock_edge: props
                .get("dock_edge")
                .and_then(Value::as_str)
                .and_then(DockEdge::parse),
            dock_tab: props.get("dock_tab").and_then(truthy).unwrap_or(false),
            dock_fold: props.get("dock_fold").and_then(truthy).unwrap_or(false),
            menu_shown: Default::default(),
            header: props
                .get("header")
                .and_then(Value::as_i64)
                .and_then(|id| i32::try_from(id).ok()),
            closable: props.get("closable").and_then(truthy).unwrap_or(true),
            modified: props.get("modified").and_then(truthy).unwrap_or(false),
            dock_tip: props
                .get("dock_tip")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_string),
            remember: props
                .get("remember")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_string),
        },
        // A container with no axes. `stack` -- one child at a time, the one
        // `index` names -- is one of the arrangements rather than a type of its
        // own: a layout with a selection instead of an arrangement. Nothing
        // else about it is a container's business, so it takes only a margin.
        "layout" if flow(props) == Some("stack") => WidgetKind::Stack {
            index: int_prop(props, "index", 0),
            margin: props
                .get("margin")
                .and_then(Value::as_f64)
                .map(|v| v as f32),
            hug: hug(props),
        },
        "layout" => WidgetKind::Panel {
            layout: Layout::parse(props),
            flow: Flow::parse(props),
            hug: hug(props),
            group: Group::parse(props),
        },
        // Two axes locked to one scale. What a patcher adds to a plane is its
        // boxes and the cords between them, so their presence is what tells
        // the two constructions apart. Without the `patcher` feature the fork
        // is not compiled and both readings are the workspace below -- the one
        // place a dropped family degrades to *something* rather than to
        // `Unknown`, because the wire name it shares is still a real widget.
        #[cfg(feature = "patcher")]
        "plane" if props.contains_key("boxes") || props.contains_key("cords") => {
            WidgetKind::Custom(crate::host::elements::patch::build(props, blobs)?)
        }
        "plane" => WidgetKind::Scroll {
            // The workspace's natural arrangement is free placement (the
            // virtual content area sizes from the placement extents), so the
            // flow defaults to `free` here, not `col`.
            layout: flow(props)
                .and_then(Layout::from_str)
                .unwrap_or(Layout::Free),
            flow: Flow::parse(props),
            view: ScrollView::parse(props),
        },
        // **One meaning left**: the free-standing ruler over a navigation
        // group. `field` used to be three things told apart by what was on it
        // -- a lane, a clip placed on its parent's axis, or this -- and the
        // first two are `multitrack` props now: a lane cannot sit in a
        // void, so it is always inside the view that owns it.
        "pane" => WidgetKind::Pane {
            editor: EditorProps::parse(props, RulerY::Off),
            label: label(props),
        },
        // A `field` naming a view is that view's **value ruler**: the same
        // free-standing ruler, on the other axis.
        "field" if props.contains_key("rules") => {
            WidgetKind::Custom(crate::host::elements::value_ruler::build(props, blobs)?)
        }
        "field" => WidgetKind::TimeRuler {
            editor: EditorProps::parse_ruler(props),
        },
        // No arm above answers to this name, so it is an **element**: a
        // built-in that has moved behind the trait, else whatever a program
        // registered, else nothing at all. The order is the invariant, not a
        // detail -- a built-in resolves first, so a registration can never
        // shadow one or change what a shipped def means; and a miss on both is
        // what an unrecognized type has always been.
        other => {
            let built = crate::host::elements::builtin(other)
                .map(|ctor| ctor(props, blobs))
                .or_else(|| element::build_registered(other, props, blobs));
            match built {
                Some(built) => WidgetKind::Custom(built?),
                None => WidgetKind::Unknown(other.to_string()),
            }
        }
    })
}

/// The spectral parameters a signal names, over `base` (its preset's): the
/// analysis size under whichever name this presentation calls it (`size_prop`
/// -- `fft_size` for the spectra, `window_size` for the time-frequency
/// texture), the hop, and the display. One function for the element and for a
/// clip's take, so a spectral clip is tuned exactly like a spectral view.
///
/// The other name is read too when the presentation's is absent, as a
/// `/gui_set` reads either: one field is behind them, and a view built as a
/// trace that will draw a spectrogram names the size its spectrogram uses.
fn spectral_props(
    props: &Map<String, Value>,
    base: signal::Spectral,
    size_prop: &str,
) -> signal::Spectral {
    let size = props
        .get(size_prop)
        .or_else(|| props.get("fft_size"))
        .or_else(|| props.get("window_size"))
        .and_then(Value::as_u64)
        .map(|n| n as usize)
        .filter(|n| clausters_core::fft::supports_analysis(*n))
        .unwrap_or(base.fft_size);
    signal::Spectral {
        fft_size: size,
        hop: props
            .get("hop")
            .and_then(Value::as_u64)
            .map(|n| (n as usize).max(1))
            .unwrap_or(size / 2),
        db_floor: number(props, "db_floor", base.db_floor),
        db_ceil: number(props, "db_ceil", base.db_ceil),
        freq_scale: parse_freq_scale(props),
        averaging: number(props, "averaging", base.averaging).clamp(0.0, 0.99),
        peak_hold: props.get("peak_hold").and_then(truthy).unwrap_or(false),
        colormap: int_prop(props, "colormap", base.colormap),
        wintype: int_prop(props, "wintype", base.wintype),
        normalize: props
            .get("normalize")
            .and_then(truthy)
            .unwrap_or(base.normalize),
        interpolate: props
            .get("interpolate")
            .and_then(truthy)
            .unwrap_or(base.interpolate),
        tuning: signal::tuning_of(number(props, "tuning", base.tuning)),
    }
}

/// Builds the signal element from the wire node: `view`, the source props and
/// `navigable` name a [`point`](signal::point) of the presentation * source *
/// capabilities product, and the rest of the props are read over its defaults.
/// One constructor, because there is one element.
pub(crate) fn signal_element(
    props: &Map<String, Value>,
    blobs: &[Vec<u8>],
) -> Result<signal::SignalElement, String> {
    let id: Option<i32> = props.get("id").and_then(Value::as_i64).map(|n| n as i32);
    // The point of the product the props name: the presentation, whether the
    // source is forward-only, and whether the view navigates.
    let view = props
        .get("view")
        .and_then(Value::as_str)
        .and_then(Presentation::parse)
        .unwrap_or_default();
    let live = props.contains_key("bus");
    // Whether a view navigates defaults **per presentation**: the views the
    // catalog grew as editors navigate unless told not to, and a spectrum is
    // the watching spectroscope unless it is asked to navigate -- its axis is
    // frequency, and a curve that pans under an idle drag is not what a
    // meter-like view has ever done.
    let navigable = props
        .get("navigable")
        .and_then(truthy)
        .unwrap_or(view != Presentation::Spectrum);
    let p = signal::point(view, live, navigable);
    let mut el = signal::SignalElement::from_preset(&p);

    // **A take that is a list of segments over files** names its channels
    // itself; a list that cannot be drawn is said and left out, as a prop
    // with a value a build does not read.
    let segments = props.get("segments").and_then(|v| {
        crate::host::disk::List::parse(v)
            .map_err(|_e| crate::host::diag::warn!("signal {id:?}: {_e}"))
            .ok()
    });
    let channels = segments.as_ref().map(|l| l.channels).unwrap_or_else(|| {
        props
            .get("channels")
            .and_then(Value::as_u64)
            .map(|n| (n as usize).max(1))
            .unwrap_or(1)
    });
    el.source = if p.live {
        signal::Source::Bus(signal::Bus {
            bus: int_prop(props, "bus", 0),
            rate: Rate::parse(props.get("rate").and_then(Value::as_str)),
            channels,
            window_ms: number(props, "window_ms", p.window_ms),
            trigger: number(props, "trigger", 0.0),
            hold: props.get("hold").and_then(truthy).unwrap_or(false),
            retention: number(props, "retention", 0.0).max(0.0),
        })
    } else {
        signal::Source::Data(signal::Data {
            samples: inline_samples("signal", id, props, blobs)?,
            channels,
            buffer: props
                .get("buffer")
                .and_then(Value::as_i64)
                .map(|n| n as i32),
            path: props.get("path").and_then(Value::as_str).map(PathBuf::from),
            cache: props
                .get("cache")
                .and_then(Value::as_str)
                .map(PathBuf::from),
            base_bucket: props
                .get("base_bucket")
                .and_then(Value::as_u64)
                .map(|n| (n as usize).max(1))
                .unwrap_or(DEFAULT_BASE_BUCKET),
            bulk: p.bulk,
            body: None,
            segments,
        })
    };

    // The value axis: a named side wins, an unnamed one keeps the preset's
    // (which is `None` -- auto-fitted -- only where the name meant that).
    el.value = signal::ValueRange {
        min: opt_number(props, "min").or(p.value.min),
        max: opt_number(props, "max").or(p.value.max),
    };

    el.spectral = spectral_props(props, p.spectral, p.size_prop);

    // **The layer stack**: the pictures drawn on the one body, back to front.
    // Two names for one field, as `fft_size`/`window_size` already are -- the
    // general `layers` and `measure`, which is what a stack of nothing but
    // measures has always been called. An unknown name keeps the preset's,
    // which is the protocol's posture everywhere else: a value a build does
    // not know reads as a prop that was not set.
    if let Some(stack) = props
        .get("layers")
        .or_else(|| props.get("measure"))
        .and_then(signal::Stack::parse)
    {
        // **The axis claim is checked here, and it is the one thing a stack
        // can get wrong.** Two layers on the body's vertical measuring two
        // different quantities is refused rather than resolved: whichever of
        // them lost would be drawn on a scale that is not its own, which is a
        // picture that lies about what it shows.
        stack
            .axis_domain()
            .map_err(|why| format!("signal: {why}"))?;
        el.layers = stack;
    }

    // The loudness layer's scale and guides, read at construction the way
    // `/gui_set` reads them: the parameters of a measure live with the measure.
    if let Some(x) = opt_number(props, "loudness_target") {
        el.loudness.target = x as f64;
    }
    if let Some(x) = opt_number(props, "loudness_scale").filter(|x| *x > 0.0) {
        el.loudness.scale = x as f64;
    }
    if let Some(b) = props.get("loudness_ruler").and_then(truthy) {
        el.loudness.ruler = b;
    }
    if let Some(b) = props.get("loudness_stats").and_then(truthy) {
        el.loudness.stats = b;
    }

    el.display = signal::Display {
        overlay: props.get("overlay").and_then(truthy).unwrap_or(false),
        label: label(props),
        folded: props.get("folded").map_or(0, signal::folded_mask),
    };
    // The y strip's default unit is the axis' own: hertz where a texture is on
    // it, the value unit where the traces are -- so a stack that put a wave on
    // a spectrogram's body is ruled in the unit the wave is read in.
    let ruler_y = match el.axis_domain() {
        signal::Domain::Frequency => RulerY::Hz,
        _ if p.ruler_y == RulerY::Hz => RulerY::Norm,
        _ => p.ruler_y,
    };
    el.editor = EditorProps::parse(props, ruler_y);
    el.editor.ruler = Ruler::parse_with(props, p.ruler);
    // **Air above full scale, on the axis that measures amplitude.** A
    // time-frequency picture's vertical is hertz and stops at Nyquist; a
    // trace's is a value, and a floating-point signal can leave the +/-1 the
    // domain names -- so that one axis can be opened past its domain.
    // It follows the **stack's axis**, not the presentation: a body ruled in
    // hertz is a body with a texture on its axis, whatever else is drawn over
    // it.
    let (measure, headroom) = el.vertical_measure();
    el.editor.y_headroom = headroom;
    el.editor.y_measure = measure;

    // The capabilities the preset welded to the name, as the props they are:
    // whether a view navigates, carries a selection or edits back is a choice
    // over any presentation, and the six names only ever froze six of them.
    let cap = |key: &str, default: bool| props.get(key).and_then(truthy).unwrap_or(default);
    // Not a capability but the same shape of answer: whether the buffer is
    // being written into as it is drawn, which only the client knows.
    el.fills = props.get("fills").and_then(truthy).unwrap_or(false);
    el.owner_copies = props.get("copies").and_then(Value::as_str) == Some("owner");
    el.caps = signal::Caps {
        navigable: cap("navigable", el.caps.navigable),
        selectable: cap("selectable", el.caps.selectable),
        editable: cap("editable", el.caps.editable),
    };

    el.refresh_analysis();
    // Inline samples are measured here, which is the element's first mutation
    // point: a def that names a loudness measure draws its curve on the frame
    // it is built for, not on the one after.
    el.refresh_loudness();
    Ok(el)
}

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
        let kind = build_kind(node.kind.as_str(), props, !node.children.is_empty(), blobs)?;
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
