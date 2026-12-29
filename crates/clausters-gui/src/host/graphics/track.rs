//! The multitrack `track`/`clip` graphic unit: the DAW-style track view.
//!
//! A `track` is a horizontal track of the shared timeline; a `clip` is a placed
//! rectangle on it spanning `[offset, offset + dur]` in timeline sample units --
//! the model's **graphic unit** (length = duration). This module draws that
//! unit: a left header naming the track, the track field, and one framed
//! rectangle per clip with its label and a body -- a decimated waveform, or a
//! **piano-roll** of note events when the clip carries `notes` (the events
//! track's scalar-vertical view). Pure over a [`Draw`] (the flat-geometry
//! [`clausters_gui_draw::paint`] painter), so it is unit-testable without a window -- the
//! same posture as the static `plot`/`bpf` views.
//!
//! The tracks of one window share **one time axis** (aligned tracks): the frame
//! renderer computes the common span (the longest clip end) and maps every
//! track's clips through the same [`View`], so a clip at offset 8 lines up
//! across tracks. Placement/geometry is display logic -- this stays gui-side.

use clausters_apps::track_headers::{
    ARM, AUTOMATION, CONTROLS, EFFECTS, LANES, METER, MONITOR, SOLO,
};
use clausters_core::analysis::measure;
use clausters_core::graphs::mixer as ports;
use clausters_document::multitrack::recording::Monitor;

use super::meters::{self, fraction};
use super::signal::layers::Stack;
use super::signal::trace::{self, Trace, TraceStyle};
use crate::host::timeline;
use crate::host::values::SourceWindow;
use crate::viewport::View;
use clausters_gui_draw::draw::Draw;
use clausters_gui_draw::font;
use clausters_gui_draw::metrics::Metrics;
use clausters_gui_draw::paint::Mesh;
use clausters_gui_draw::rect::Rect;
use clausters_gui_draw::theme::{Theme, Touch};

/// A piano-roll note. Re-exported from [`super::pianoroll`], the module that
/// owns the note model and the drawing/hit-test primitives -- a clip's roll and
/// the dedicated `pianoroll` view share the one type so they never disagree on
/// geometry.
pub use crate::host::structures::notes::Note;

/// What a track reserves **left of its axis**, and what it carries there.
///
/// A track header used to be one number in the size table (`header_w`) holding
/// one string. It is a strip of controls: a name, the mute/solo pair, a level
/// fader -- so its width follows what it carries, and a track that carries more
/// says so. The parts are presence-driven: a track that names no `mute` prop
/// offers no mute button, so a header stays exactly the name strip it was
/// unless a script asks for more.
///
/// `w` overrides the whole calculation, because an explicit size always wins
/// over a natural one (the layout's own rule) -- and because the *shared* indent
/// of a navigation group is the widest wish on it
/// ([`crate::host::layout::group_indents`]), so one track declaring a wide header
/// moves the axis for the roll and the ruler stacked with it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Header {
    /// The declared width in **logical** pixels; `None` sizes it naturally.
    pub w: Option<f32>,
    /// The mute state, when the track offers the toggle.
    pub mute: Option<bool>,
    /// The solo state, when the track offers the toggle.
    pub solo: Option<bool>,
    /// **The dials the track offers**, in the order they are drawn: a
    /// strip's ports a hand turns -- its volume, its pan, its width.
    pub dials: Vec<Dial>,
    /// **Whether this track's automation rows are shown**, when the track offers
    /// the toggle. `None` on a track with no automation to show or hide -- a
    /// button for rows that do not exist is a button that does nothing.
    pub curves: Option<bool>,
    /// Whether some automation of the track is heard, shown or not; `None` on
    /// a track that has none.
    pub automated: Option<bool>,
    /// **The track's chain of effects**, when the track offers its switch.
    pub effects: Option<Chain>,
    /// Whether a curve drives what it targets, in the header of its own row.
    pub active: Option<bool>,
    /// Whether a hand on what a curve moves writes into it, in the header of
    /// its own row. Nothing of what is recorded on the track ([`Self::arm`]).
    pub writes: Option<bool>,
    /// **How many nesting columns the band's left edge gives up**
    /// ([`nest_w`]): one per folder that holds the track and one
    /// for its own number, drawn by whoever stacks the tracks. The header's
    /// own parts are laid out in what is left ([`own_band`]), so the band
    /// takes no width from the axis.
    pub nest: usize,
    /// **Whether the track's take lanes are shown**, when it holds lanes it
    /// does not play and offers the toggle: each drawn as a row under it.
    pub lanes: Option<bool>,
    /// Whether the track is armed for recording, when it offers the toggle.
    pub arm: Option<bool>,
    /// How the track's input is monitored, when it offers the switch.
    pub monitor: Option<Monitor>,
    /// Whether the input it is to hear always is not open yet.
    pub input_waits: bool,
    /// **What the track is producing**, one entry per channel: the level and
    /// the mark that waits, both linear amplitudes as the server's ballistics
    /// left them ([`clausters_core::analysis::measure::Ballistics`]), and the
    /// clip lamp over them.
    ///
    /// Empty when the track is not metered, which is the ordinary case: a multitrack
    /// nobody is playing has no meters to read. The *length* is what the layout
    /// depends on, so a hit test builds this with the same number of silent
    /// entries the drawing reads live values into -- otherwise a press would
    /// land on pixels the strip had moved.
    pub meters: Vec<meters::ChannelRead>,
    /// The track's own color, drawn as a strip down the band's left edge;
    /// `None` draws none.
    pub color: Option<clausters_gui_draw::theme::Tint>,
}

/// The part of a curve's row that is its switch, among the names of
/// [`CONTROLS`].
const ACTIVE: &str = "active";
/// And the part that is its arm.
const WRITES: &str = "writes";

/// **What a chain of effects is doing**, as its switch shows it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Chain {
    /// It holds none.
    #[default]
    Empty,
    /// Every one it holds is bypassed.
    Bypassed,
    /// Some effect of it is heard.
    On,
}

impl Chain {
    /// What the switch says under a resting pointer.
    pub fn said(self) -> &'static str {
        match self {
            Self::Empty => "No effects",
            Self::Bypassed => "Effects bypassed",
            Self::On => "Effects heard",
        }
    }
}

/// How strong the border of a track's `A` is while no automation of it is heard.
const UNHEARD: f32 = 0.4;

/// **How many dials a header lays out**: the strip's volume, pan and width.
pub const MAX_DIALS: usize = 3;

/// One dial of a header: a port of the track's strip, and where it stands.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Dial {
    /// The port it is the control of (`gain`, `pan`, `width`).
    pub port: &'static str,
    /// Where it stands, as a fraction of its range over `[0, 1]`.
    pub fraction: f32,
    /// Whether it is drawn on the live layer ([`draw_dials`]) rather than in
    /// the picture of the description, since a curve moves its port.
    pub live: bool,
}

impl Header {
    /// Whether the header carries anything below its name row.
    fn has_controls(&self) -> bool {
        self.mute.is_some()
            || self.solo.is_some()
            || !self.dials.is_empty()
            || self.curves.is_some()
            || self.effects.is_some()
            || self.active.is_some()
            || self.writes.is_some()
            || self.lanes.is_some()
            || self.arm.is_some()
            || self.monitor.is_some()
    }

    /// What the meter strip takes off the right edge of the band, in the
    /// coordinates of `m`: one thin column per channel and a hair between them,
    /// and nothing at all when the track is not metered.
    pub fn meter_w(&self, m: &Metrics) -> f32 {
        if self.meters.is_empty() {
            return 0.0;
        }
        let column = m.header_meter_w;
        self.meters.len() as f32 * column + (self.meters.len() - 1) as f32 * m.divider_w + m.pad
    }

    /// The width this header **wants**, in the coordinates of `m`: the size
    /// table's `header_w` for a name-only strip, widened to hold the control
    /// row when it carries one. A declared `w` replaces it outright.
    pub fn width(&self, m: &Metrics) -> f32 {
        if let Some(w) = self.w {
            return clausters_gui_draw::metrics::snap_px(w, m.ui_scale).max(0.0);
        }
        if !self.has_controls() {
            return m.header_w;
        }
        let toggles = [
            self.mute,
            self.solo,
            self.curves,
            self.effects.map(|chain| chain == Chain::On),
            self.active,
            self.writes,
            self.lanes,
            self.arm,
            self.monitor.map(|m| !m.is_off()),
        ]
        .iter()
        .filter(|t| t.is_some())
        .count();
        let controls = toggles + self.dials.len().min(MAX_DIALS);
        m.header_w
            .max(controls as f32 * (m.box_side + m.pad) + 2.0 * m.pad)
            + self.meter_w(m)
            + nest_w(self.nest, m)
    }
}

/// A header's parts, laid out inside its band. A part is `None` when the track
/// does not offer it **or** when the band is too small to draw it -- a short
/// track keeps its name and drops the controls, the way a natural size degrades
/// everywhere else.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HeaderParts {
    pub label: Rect,
    pub mute: Option<Rect>,
    pub solo: Option<Rect>,
    /// The cell of each of [`Header::dials`], by its index.
    pub dials: [Option<Rect>; MAX_DIALS],
    /// The automation toggle, when the track offers it.
    pub curves: Option<Rect>,
    /// The effects' switch, when the track offers it.
    pub effects: Option<Rect>,
    /// A curve's own switch, in its row's header.
    pub active: Option<Rect>,
    /// A curve's arm, in its row's header.
    pub writes: Option<Rect>,
    /// The take lanes' toggle, when the track offers it.
    pub lanes: Option<Rect>,
    /// The arm toggle, when the track offers it.
    pub arm: Option<Rect>,
    /// The monitor switch, when the track offers it.
    pub monitor: Option<Rect>,
    /// The meter strip along the right edge, when the track is metered.
    pub meters: Option<Rect>,
}

/// One of a header's interactive parts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeaderPart {
    Mute,
    Solo,
    /// The dial of [`Header::dials`] at this index.
    Dial(usize),
    /// **The automation toggle**: show or hide the rows under this track.
    ///
    /// A facility rather than a design -- which rows a multitrack shows is the
    /// multitrack's, and reaching every one of them from a track's header is the
    /// shortest thing that makes a multitrack with automation readable while
    /// the rules that replace it are worked out.
    Curves,
    /// **The effects' switch**: the whole chain bypassed, or heard again.
    Effects,
    /// **A curve's switch**, in its own row: whether it drives what it
    /// targets.
    Active,
    /// **A curve's arm**, in its own row: whether a hand on what it moves
    /// writes into it.
    Writes,
    /// **The fold toggle** of a folder: the tracks it holds hidden or shown.
    /// It is in the folder's nesting column rather than among the controls,
    /// so the multitrack that lays the columns out finds it there.
    Fold,
    /// **The take lanes' toggle**: the lanes the track does not play shown
    /// as rows under it, or hidden.
    Lanes,
    /// **The arm toggle**: whether the next recording writes on the track.
    Arm,
    /// **The monitor switch**: whether the track's input is heard, in turn
    /// off, auto and on.
    Monitor,
    /// **The meter strip**: a press on it puts its clip lamps out, as one on a
    /// `meter` does.
    Meters,
    /// **The band itself**, where no control is -- what makes the track
    /// pointable at. A header is a surface and not just a shelf for three
    /// buttons: the space beside them is how a track is selected, and how one
    /// is asked for.
    Body,
}

/// Lays a header's parts out inside its `band`: the name on the top row, the
/// controls on a row under it, in the order they matter in ([`CONTROLS`]): where
/// there is no room for all, the last are not drawn. The renderer and the hit-test both call this, so
/// a button is pressed on the pixels it is drawn on.
pub fn header_parts(band: Rect, header: &Header, m: &Metrics) -> HeaderParts {
    let band = own_band(band, header, m);
    let inner = Rect::new(
        band.x + m.pad,
        band.y + m.pad,
        (band.w - 2.0 * m.pad).max(0.0),
        (band.h - 2.0 * m.pad).max(0.0),
    );
    // **The strip comes off the right before anything is laid out**, so the
    // name and the controls have the width that is actually theirs -- a meter
    // drawn over a name would be a meter drawn over a name.
    let strip = header.meter_w(m);
    let meters = (strip > 0.0 && inner.w > strip).then(|| {
        Rect::new(
            inner.x + inner.w - strip + m.pad,
            inner.y,
            strip - m.pad,
            inner.h,
        )
    });
    let inner = Rect::new(
        inner.x,
        inner.y,
        if meters.is_some() {
            inner.w - strip
        } else {
            inner.w
        },
        inner.h,
    );
    let name_h = font::height(m.text_scale);
    let label = Rect::new(inner.x, inner.y, inner.w, name_h.min(inner.h));
    let mut parts = HeaderParts {
        label,
        mute: None,
        solo: None,
        dials: [None; MAX_DIALS],
        curves: None,
        effects: None,
        active: None,
        writes: None,
        lanes: None,
        arm: None,
        monitor: None,
        meters,
    };
    // The control row needs a row of its own under the name; a track too short
    // for both keeps the name.
    let row_h = m.box_side.min(inner.h - name_h - m.pad);
    if !header.has_controls() || row_h < m.box_side * 0.5 {
        return parts;
    }
    let row_y = inner.y + name_h + m.pad;
    let mut x = inner.x;
    let right = inner.x + inner.w;
    // **Knobs, not grooves.** A header is a narrow band beside a track and a
    // horizontal groove long enough to be read takes the width the name needs
    // -- so each control of a port is a dial, which reads and turns in the
    // space a header actually has, and takes a square cell like the toggles
    // beside it.
    // **A curve's own two are no choice of a reader's**, so they are none of
    // the controls named there
    let named = CONTROLS.iter().map(|(name, ..)| *name);
    for control in [ACTIVE, WRITES].into_iter().chain(named) {
        let slot = match control {
            ACTIVE => header.active.map(|_| &mut parts.active),
            WRITES => header.writes.map(|_| &mut parts.writes),
            EFFECTS => header.effects.map(|_| &mut parts.effects),
            METER => continue,
            ports::MUTE => header.mute.map(|_| &mut parts.mute),
            SOLO => header.solo.map(|_| &mut parts.solo),
            AUTOMATION => header.curves.map(|_| &mut parts.curves),
            LANES => header.lanes.map(|_| &mut parts.lanes),
            ARM => header.arm.map(|_| &mut parts.arm),
            MONITOR => header.monitor.map(|_| &mut parts.monitor),
            port => header
                .dials
                .iter()
                .take(MAX_DIALS)
                .position(|dial| dial.port == port)
                .map(|i| &mut parts.dials[i]),
        };
        let Some(slot) = slot else {
            continue;
        };
        // the first with no room ends the row: nothing after it takes its
        // place
        if x + m.box_side > right {
            break;
        }
        *slot = Some(Rect::new(x, row_y, m.box_side, row_h));
        x += m.box_side + m.pad;
    }
    parts
}

/// The header part under `(x, y)`, if any -- the press's read of
/// [`header_parts`].
pub fn header_hit(band: Rect, header: &Header, m: &Metrics, x: f64, y: f64) -> Option<HeaderPart> {
    let parts = header_parts(band, header, m);
    let band = own_band(band, header, m);
    let over = |r: Option<Rect>| r.is_some_and(|r| r.contains(x, y));
    if over(parts.mute) {
        Some(HeaderPart::Mute)
    } else if over(parts.solo) {
        Some(HeaderPart::Solo)
    } else if let Some(i) = (0..MAX_DIALS).find(|&i| over(parts.dials[i])) {
        Some(HeaderPart::Dial(i))
    } else if over(parts.curves) {
        Some(HeaderPart::Curves)
    } else if over(parts.effects) {
        Some(HeaderPart::Effects)
    } else if over(parts.active) {
        Some(HeaderPart::Active)
    } else if over(parts.writes) {
        Some(HeaderPart::Writes)
    } else if over(parts.lanes) {
        Some(HeaderPart::Lanes)
    } else if over(parts.arm) {
        Some(HeaderPart::Arm)
    } else if over(parts.monitor) {
        Some(HeaderPart::Monitor)
    } else if over(parts.meters) {
        Some(HeaderPart::Meters)
    } else if band.contains(x, y) {
        Some(HeaderPart::Body)
    } else {
        None
    }
}

/// **How wide a track's own column is**, in the coordinates of `m`: room for
/// a short number in the caption's size (`t12`, `g3`).
pub fn nest_column_w(m: &Metrics) -> f32 {
    (font::width("t00", m.caption_scale) + m.pad * 0.5).round()
}

/// **How far a folder indents what it holds**: a strip that says whose the
/// rows are and no more, so a deep track keeps its header.
pub fn nest_step(m: &Metrics) -> f32 {
    m.pad.round().max(3.0 * m.divider_w)
}

/// What `columns` nesting columns take off a header: the track's own number,
/// after a step per folder that holds it.
pub fn nest_w(columns: usize, m: &Metrics) -> f32 {
    match columns {
        0 => 0.0,
        n => (n - 1) as f32 * nest_step(m) + nest_column_w(m),
    }
}

/// **The part of a header's `band` that is the header's own**: what is left
/// right of its nesting columns ([`Header::nest`]).
pub fn own_band(band: Rect, header: &Header, m: &Metrics) -> Rect {
    let nest = nest_w(header.nest, m).min(band.w);
    Rect::new(band.x + nest, band.y, band.w - nest, band.h)
}

/// **How deep the resize strip along a header's edges is**, in logical
/// pixels -- the same allowance a box's own edges have, since it is the same
/// question: how close to an edge a hand has to be to mean it.
pub const EDGE_PX: f32 = 5.0;

/// **The level a vertical drag of `dy` device pixels leaves**, from the level
/// `from` the press found, clamped to `[0, 1]`.
///
/// A knob turns by a **relative** drag, and that is not a detail of the
/// drawing: a dial has no left and right end to put the pointer between, so an
/// absolute reading would jump the value to wherever the press landed. The
/// arithmetic is the one every knob in this host uses
/// ([`controls::drag_fraction_delta`]), so a header's dial and a `knob`
/// widget's turn by the same distance for the same drag.
///
/// [`controls::drag_fraction_delta`]: super::controls::drag_fraction_delta
pub fn level_after(from: f32, dy: f64, cell: Rect) -> f32 {
    (from + super::controls::drag_fraction_delta(dy, cell.h)).clamp(0.0, 1.0)
}

/// **A track's toggle in `r`**, with its `letter`, filled with `lit` while it
/// is `on`: the mixer's own switch ([`super::controls::lit_switch`]). The header's M, S, A and L and a
/// folder's fold toggle in the nesting band are this one control.
pub(crate) fn draw_toggle(
    d: &mut Draw,
    r: Rect,
    on: bool,
    letter: &str,
    lit: clausters_gui_draw::theme::Color,
) {
    let size = d.m.caption_scale;
    super::controls::lit_switch(d, on, Some(letter), None, r, Some(lit), false, size);
}

/// **A toggle whose border says something its fill does not**: `rung`, how
/// strong a border of its color it has, wide enough to be read as one, whether
/// the toggle is on or not. A track's `A` is lit while its automation is shown
/// and rung while it has any, faintly while none is heard; a chain's `E` is
/// lit while it is heard and rung while there is one.
pub(crate) fn draw_rung_toggle(
    d: &mut Draw,
    r: Rect,
    (on, rung): (bool, Option<f32>),
    letter: &str,
    lit: clausters_gui_draw::theme::Color,
) {
    draw_toggle(d, r, on, letter, lit);
    if let Some(strength) = rung {
        let (mesh, m, _) = d.parts();
        let ring = clausters_gui_draw::theme::with_alpha(lit, strength);
        mesh.round_border(r, 2.0 * m.divider_w, m.radius_md, ring);
    }
}

/// Draws a header's controls into `band` (the name is drawn by [`draw`], which
/// owns the ellipsis against the band it actually got).
fn draw_header_controls(d: &mut Draw, band: Rect, header: &Header) {
    let (mesh, m, theme) = d.parts();
    let parts = header_parts(band, header, m);
    draw_meter_strip(mesh, m, theme, parts.meters, &header.meters);
    let mut toggle =
        |rect: Option<Rect>, on: bool, letter: &str, lit: clausters_gui_draw::theme::Color| {
            if let Some(r) = rect {
                draw_toggle(&mut Draw::new(mesh, m, theme), r, on, letter, lit);
            }
        };
    toggle(parts.mute, header.mute == Some(true), "M", theme.mute);
    toggle(parts.solo, header.solo == Some(true), "S", theme.solo);
    // **`A` in a curve's own row**, lit while it drives what it targets
    // and **`W` beside it**, lit while a hand on what it moves writes into it
    toggle(parts.active, header.active == Some(true), "A", theme.accent);
    toggle(parts.writes, header.writes == Some(true), "W", theme.warn);
    // **`L` for the take lanes**, lit while they are shown as rows
    toggle(parts.lanes, header.lanes == Some(true), "L", theme.accent);
    // **`R` for a track armed, and `I` for its input**, brighter while it is
    // heard always than while it is heard when the track plays nothing
    toggle(parts.arm, header.arm == Some(true), "R", theme.warn);
    let always = header.monitor == Some(Monitor::On) && !header.input_waits;
    toggle(
        parts.monitor,
        header.monitor.is_some_and(|m| !m.is_off()),
        "I",
        if always { theme.hilite } else { theme.warning },
    );
    let mut d = Draw::new(mesh, m, theme);
    // **`A` for the automation under this track**, lit when its rows are shown
    // -- the toggle reads as on when there is something to see -- and rung
    // while there is any, shown or not: faintly while none is heard
    if let Some(r) = parts.curves {
        let ring = (header.automated).map(|heard| if heard { 1.0 } else { UNHEARD });
        let states = (header.curves == Some(true), ring);
        draw_rung_toggle(&mut d, r, states, "A", theme.accent);
    }
    // **`E` for the effects**, lit while they are heard and rung while the
    // chain has any
    if let (Some(r), Some(chain)) = (parts.effects, header.effects) {
        draw_chain_switch(&mut d, r, chain);
    }
    for (dial, cell) in header.dials.iter().zip(parts.dials) {
        if !dial.live {
            draw_dial(&mut d, cell, dial.fraction);
        }
    }
}

/// **The switch of a chain of effects in `r`**: a track's header's, and the
/// one in a box's name line.
fn draw_chain_switch(d: &mut Draw, r: Rect, chain: Chain) {
    let states = (chain == Chain::On, (chain != Chain::Empty).then_some(1.0));
    draw_rung_toggle(d, r, states, "E", d.theme.effects);
}

/// One dial. The same one a `knob` widget draws, and deliberately: a control
/// that read one way here and another way there would be two controls.
fn draw_dial(d: &mut Draw, cell: Option<Rect>, fraction: f32) {
    if let Some(r) = cell {
        let radius = (r.w.min(r.h) * 0.5 - 1.0).max(2.0);
        super::controls::knob_dial(
            d,
            r.x + r.w * 0.5,
            r.y + r.h * 0.5,
            radius,
            fraction,
            true,
            Touch::Away,
        );
    }
}

/// **A header's live dials alone**, for the ports whose value moves with
/// what plays (a curve drives them).
pub fn draw_dials(d: &mut Draw, rect: Rect, header: &Header, indent: f32) {
    let band = timeline::gutter_band(rect, indent);
    let cells = {
        let (_, m, _) = d.parts();
        header_parts(band, header, m).dials
    };
    for (dial, cell) in header.dials.iter().zip(cells) {
        if dial.live {
            draw_dial(d, cell, dial.fraction);
        }
    }
}

/// **A header's meters alone**, where [`draw`] puts them: what a track draws
/// of the sound, apart from everything it draws of the description -- the
/// part of a header a level moves.
pub fn draw_meters(d: &mut Draw, rect: Rect, header: &Header, indent: f32) {
    let (mesh, m, theme) = d.parts();
    let band = timeline::gutter_band(rect, indent);
    let parts = header_parts(band, header, m);
    draw_meter_strip(mesh, m, theme, parts.meters, &header.meters);
}

/// **A track shows what it produces**: one column per channel down the right
/// edge of the header, over the amplitude the track is making *after
/// everything has been applied* -- its clips' gains, its curves and its fader.
///
/// It is the one place in a multitrack where the picture is of the **sound** rather
/// than of the description, which is why it is worth the strip: everything else
/// in a header says what was asked for, and this says what came out.
///
/// The column stands in decibels ([`clausters_core::analysis::measure::meter_fraction`])
/// and is drawn by [`meters::draw_column`], the one column in this host -- so a
/// track's meter, a `meter` widget and a mixer's strip read alike, down to
/// where the green becomes red. Its clip lamp is a `meter`'s too
/// ([`meters::draw_bare_lamp`]), over the column and with no figure.
fn draw_meter_strip(
    mesh: &mut clausters_gui_draw::paint::Mesh,
    m: &Metrics,
    theme: &clausters_gui_draw::theme::Theme,
    rect: Option<Rect>,
    channels: &[meters::ChannelRead],
) {
    let Some(rect) = rect else { return };
    if channels.is_empty() || rect.w <= 0.0 || rect.h <= 0.0 {
        return;
    }
    let gaps = (channels.len() - 1) as f32 * m.divider_w;
    let column = ((rect.w - gaps) / channels.len() as f32).max(1.0);
    let scale = meters::Scale::decibels();
    let lamp = meters::bare_lamp_h(rect.h, m);
    let over = rect;
    let rect = Rect::new(
        rect.x,
        rect.y + lamp + m.divider_w,
        rect.w,
        rect.h - lamp - m.divider_w,
    );
    for (i, read) in channels.iter().enumerate() {
        let x = rect.x + i as f32 * (column + m.divider_w);
        meters::draw_bare_lamp(
            &mut Draw::new(mesh, m, theme),
            Rect::new(x, over.y, column, lamp),
            read.clipped.is_some(),
        );
        meters::draw_column(
            mesh,
            m,
            theme,
            Rect::new(x, rect.y, column, rect.h),
            measure::meter_fraction(read.level, measure::METER_FLOOR_DB),
            measure::meter_fraction(read.mark, measure::METER_FLOOR_DB),
            scale,
        );
    }
}

/// The track body of a track's `rect`: the part right of the header band, and
/// above the time-ruler strip when the track draws one (`ruler`). The renderer
/// and the hit-test both call this, so a clip occupies the same pixels either
/// way -- pass the same flag (a track with `Ruler::Off` reserves no strip, which
/// is the un-rulered default).
///
/// `indent` is the **group's**, not the track's own header width (see
/// [`crate::host::layout::group_indents`]): a track sharing an axis with a roll or a
/// ruler starts its body where they all do.
pub fn track_body(rect: Rect, ruler: bool, indent: f32, m: &Metrics) -> Rect {
    let hw = indent.min(rect.w);
    let rh = if ruler { m.ruler_h.min(rect.h) } else { 0.0 };
    Rect::new(
        rect.x + hw,
        rect.y,
        (rect.w - hw).max(0.0),
        (rect.h - rh).max(0.0),
    )
}

/// The x pixel of a timeline sample position inside the track `body`, or `None`
/// when it falls outside the visible window. The playhead reads it: the engine
/// clock is a timeline position like any other, so it lands on the same axis the
/// clips are placed on.
pub fn playhead_x(body: Rect, nav: &View, pos: f64) -> Option<f32> {
    (pos >= nav.start && pos <= nav.start + nav.len).then(|| to_x(pos, nav, body) as f32)
}

/// **The span being recorded**, `from` to `to` in timeline samples, over the
/// track `body`: a block that grows under the play cursor.
pub fn draw_recording(d: &mut Draw, body: Rect, nav: &View, from: f64, to: f64) {
    let (mesh, m, theme) = d.parts();
    let (from, to) = (from.max(nav.start), to.min(nav.start + nav.len));
    if to <= from {
        return;
    }
    let (left, right) = (to_x(from, nav, body), to_x(to, nav, body));
    let r = Rect::new(
        left as f32,
        body.y,
        ((right - left) as f32).max(m.trace_w),
        body.h,
    );
    let ink = theme.warn;
    mesh.rect(r, clausters_gui_draw::theme::with_alpha(ink, 0.35));
    mesh.border(r, m.divider_w, ink);
}

/// Maps sample position `s` to an x pixel inside `body` through `nav`.
fn to_x(s: f64, nav: &View, body: Rect) -> f64 {
    body.x as f64 + (s - nav.start) / nav.len.max(1.0) * body.w as f64
}

/// The x pixel range a clip's `[offset, offset + dur]` span occupies inside the
/// track `body` through the shared `nav`, clamped to the body. Returns `None`
/// when the clip has no duration or falls entirely outside the visible window.
///
/// **A clip that is on screen is drawn, however short it is** -- as a *line*
/// when it gets that short. A span thinner than `min_w` is widened to it (kept
/// inside the body, so a clip at the far edge grows leftwards instead of hanging
/// out), and `min_w` is the **hairline** every drawn line in the host uses,
/// nothing more: the alternative is a clip that exists, plays and is addressable
/// but occupies no pixel -- nothing to see, nothing to grab, and no way back
/// except guessing where to zoom.
///
/// **The floor is a hairline and not a grabbable width**, which is the whole
/// difference. A floor wide enough to aim at (a grip's worth) is a floor that
/// *lies about the length*: the clip stops narrowing as the reader zooms out and
/// stops widening as they zoom in, so the picture says "this clip is about that
/// long" at every scale and the one thing a timeline exists to show is the one
/// thing it stops showing. A hairline says only "a clip is here" -- the line
/// tracks the zoom the whole way down, and zooming *in* is what brings it back
/// to a width the hand can take (where the grip is over the line, since a clip
/// this narrow is all grip). What is not floored at all is a clip off the window
/// entirely: a line at the edge would claim a clip is there.
pub fn clip_x_range(
    body: Rect,
    nav: &View,
    offset: f64,
    dur: f64,
    min_w: f32,
) -> Option<(f32, f32)> {
    if dur <= 0.0 {
        return None;
    }
    let lo = body.x as f64;
    let hi = (body.x + body.w) as f64;
    let (ux0, ux1) = (to_x(offset, nav, body), to_x(offset + dur, nav, body));
    if ux1 <= lo || ux0 >= hi {
        return None; // off the window: not drawn at all
    }
    let (x0, x1) = (ux0.clamp(lo, hi), ux1.clamp(lo, hi));
    let w = (x1 - x0).max(min_w as f64).min(hi - lo);
    let x0 = x0.min(hi - w);
    (w > 0.0).then_some((x0 as f32, (x0 + w) as f32))
}

/// One clip's rectangle inside the track `body`, given the x range its span
/// occupies (`clip_x_range`) -- the renderer and the hit-test both call it, so a
/// clip's body is edited on the pixels it is drawn on.
pub fn clip_rect(body: Rect, x0: f32, x1: f32) -> Rect {
    Rect::new(x0, body.y + 1.0, x1 - x0, (body.h - 2.0).max(0.0))
}

/// A clip's **own** time axis: the part of `[0, dur]` its drawn rectangle `cr`
/// shows, in clip-local units. A clip rectangle is clamped to the track body, so
/// a clip half-scrolled off the left is drawn starting at some `t > 0` -- this is
/// that window.
///
/// It is what makes a clip a coordinate system rather than a rectangle the track
/// keeps redrawing: everything inside one (its bodies, its break-points, its
/// notes) maps through `(cr, this)` alone, with no reference to the track's
/// gutter, the group's window or the clip's offset on it. Move the same clip to
/// another track, another window or another zoom and it draws the same.
pub fn clip_local_view(body: Rect, nav: &View, offset: f64, dur: f64, cr: Rect) -> View {
    if dur <= 0.0 || cr.w <= 0.0 {
        return View::full(1);
    }
    // The track's mapping, run once, at the two edges of the drawn rectangle:
    // this is the last place a clip's contents look at the track's window.
    let at = |x: f32| {
        let sample = nav.start + nav.len * ((x - body.x) as f64 / body.w.max(1.0) as f64);
        (sample - offset).clamp(0.0, dur)
    };
    let (start, end) = (at(cr.x), at(cr.x + cr.w));
    View {
        start,
        len: (end - start).max(f64::EPSILON),
    }
}

/// The x pixel a clip-local time falls on inside the clip rect `cr`.
fn local_x(cr: Rect, local: &View, t: f64) -> f32 {
    (cr.x as f64 + (t - local.start) / local.len * cr.w as f64) as f32
}

/// The clip-local time an x pixel of `cr` falls on -- the inverse of [`local_x`].
fn local_t(cr: Rect, local: &View, x: f64) -> f64 {
    local.start + local.len * (x - cr.x as f64) / cr.w.max(1.0) as f64
}

/// **How a header is held**, which its band is drawn by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hold {
    /// Not at all.
    No,
    /// It is what the hand holds.
    Held,
    /// A folder over it is held, so what is done to the folder reaches it.
    Within,
}

/// Draws one track into `rect`: the header (with `label` and its
/// controls) and the track field. **Not** its clips -- those are widgets the
/// layout places, drawn from their own placements ([`draw_clip`]), so the track
/// draws what a track is and nothing else.
///
/// `ruler` reserves the bottom strip for the time ruler (drawn by the frame
/// renderer, which owns the tick math); the playhead is an overlay over the
/// clips.
pub fn draw(
    d: &mut Draw,
    rect: Rect,
    label: Option<&str>,
    header: &Header,
    ruler: bool,
    indent: f32,
    hold: Hold,
) {
    let (mesh, m, theme) = d.parts();
    // The header band on the left -- the group's indent, so every member of the
    // axis starts its body at the same x. What the track puts in that band is
    // its own (a name, and the controls it offers).
    let band = timeline::gutter_band(rect, indent);
    // a header out of the clip draws nothing of itself: a strip of the
    // body a scroll draws again asks no name and no controls
    let shown = mesh.clip().is_none_or(|c| {
        c.x < band.x + band.w && band.x < c.x + c.w && c.y < band.y + band.h && band.y < c.y + c.h
    });
    if shown {
        draw_band(mesh, m, theme, rect, band, label, header, indent, hold);
    }
    let body = track_body(rect, ruler, indent, m);
    if body.w > 0.0 && body.h > 0.0 {
        mesh.rect(body, theme.track);
        mesh.border(body, m.divider_w, theme.frame);
    }
}

/// How much of a held header's wash one under it has ([`Hold::Within`]).
const WITHIN_WASH: f32 = 0.4;

/// **The header band of [`draw`]**: its ground, the track's color, the
/// selection's wash, the name and the controls.
#[allow(clippy::too_many_arguments)] // `draw`'s own, handed on
fn draw_band(
    mesh: &mut Mesh,
    m: &Metrics,
    theme: &Theme,
    rect: Rect,
    band: Rect,
    label: Option<&str>,
    header: &Header,
    indent: f32,
    hold: Hold,
) {
    mesh.rect(band, theme.header);
    let parts = header_parts(band, header, m);
    let band = own_band(band, header, m);
    // **The track's own color**, a strip down the band's left edge: what
    // finds a track among many, and what its boxes are tinted with.
    if let Some(color) = header.color {
        let strip = (m.pad * 0.5).max(m.divider_w);
        mesh.rect(
            Rect::new(band.x, band.y, strip.min(band.w), band.h),
            color.on(theme),
        );
    }
    // **A selected track says so on its header**, in the two roles every
    // selection in this host is drawn in: the wash a held clip has, and its
    // edge. It is a wash over the band rather than a replacement of it, so the
    // name and the three controls go on reading as themselves. **One a held
    // folder holds has a fainter wash and no edge**: it goes where the folder
    // goes, and is not what is held.
    match hold {
        Hold::Held => {
            mesh.rect(band, theme.selected_fill);
            mesh.border(band, m.divider_w, theme.selected_edge);
        }
        Hold::Within => {
            let wash = clausters_gui_draw::theme::with_alpha(theme.selected_fill, WITHIN_WASH);
            mesh.rect(band, wash);
        }
        Hold::No => {}
    }
    if let Some(t) = label {
        font::text_ellipsis(
            mesh,
            t,
            parts.label.x,
            parts.label.y,
            parts.label.w,
            m.text_scale,
            theme.text,
        );
    }
    draw_header_controls(
        &mut Draw::new(mesh, m, theme),
        timeline::gutter_band(rect, indent),
        header,
    );
}

/// Draws one clip's own box into the rectangle the layout placed it at: its
/// fill, its edge and its `label`. Its **bodies** are children, drawn after it
/// from their own placements (each by its own `draw_body`), so they land over it.
///
/// A **selected** clip is drawn in the selection's own roles, the same two a
/// selected note is drawn in (`pianoroll::draw_notes`): one hand holding
/// several boxes looks the same whichever boxes they are.
/// A box of a **color of its own** (`color`, the region's) is tinted with it.
pub fn draw_clip(
    d: &mut Draw,
    cr: Rect,
    selected: bool,
    color: Option<clausters_gui_draw::theme::Color>,
) {
    let (mesh, m, theme) = d.parts();
    let (fill, edge) = if selected {
        (theme.selected_fill, theme.selected_edge)
    } else {
        (theme.object_fill, theme.object_edge)
    };
    // **A box of a color of its own** is tinted with it, over the fill the
    // theme gives the state it is in, so a selection still reads as one and
    // the contents keep the contrast the theme chose for them.
    let fill = color.map_or(fill, |color| {
        clausters_gui_draw::theme::over(
            clausters_gui_draw::theme::with_alpha(color, CLIP_TINT),
            fill,
        )
    });
    mesh.rect(cr, fill);
    mesh.border(cr, m.divider_w, edge);
}

/// **How strongly a box's own color tints its fill**: enough to tell the
/// box apart, little enough to keep its contents legible.
const CLIP_TINT: f32 = 0.45;

/// How much of the ground a fade's veil lays over what it silences: enough
/// to read as greyed, little enough to keep what is under it legible.
const FADE_VEIL: f32 = 0.6;

/// One fade as a box draws it: how long, in the box's own frames, and the
/// envelope segment's shape (`clausters_core::math::envshape` number and curvature).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FadeEdge {
    pub length: f64,
    pub shape: i32,
    pub curve: f32,
}

/// **The silenced part of a box's fades, veiled**: above each one's envelope
/// segment -- from the silent corner to full level for the fade in, from full
/// level to the silent corner for the fade out -- traced through
/// `clausters_core::math::envshape::shape_value`, the function the reader plays it
/// with. The segment itself, with the corners a hand drags, is the box's
/// `fade:` layer, a curve drawn over this.
///
/// Drawn over the box's ground and under its contents, **translucent**; what
/// the fade silences of those is greyed on its own along the same lines
/// ([`fade_lines`]) and still seen, so a box in front greys nothing of the
/// one behind it. A box of samples draws no veil: its samples are drawn at the fade
/// and what it takes away greyed by the renderer
/// (`crate::host::graphics::signal::gain`).
pub fn draw_clip_fades(d: &mut Draw, cr: Rect, lines: &[Vec<[f32; 2]>]) {
    let (mesh, _m, theme) = d.parts();
    let veil = fade_veil(theme);
    for step in lines.iter().flat_map(|line| line.windows(2)) {
        let ([x0, y0], [x1, y1]) = (step[0], step[1]);
        mesh.quad([[x0, cr.y], [x1, cr.y], [x1, y1], [x0, y0]], veil);
    }
}

/// The color a fade lays over what it silences.
pub fn fade_veil(theme: &clausters_gui_draw::theme::Theme) -> clausters_gui_draw::theme::Color {
    clausters_gui_draw::theme::with_alpha(theme.panel, FADE_VEIL)
}

/// **The level of a box's fades across its rectangle**, a line for each fade
/// that shows, a couple of pixels at a time: above it is what the fade
/// silences. `local` is the box's own window over `[0, dur]`
/// (`clip_local_view`), so a box scrolled half off still gives the part of its
/// fade that shows, at the shape it has. A fade under a pixel gives none.
pub fn fade_lines(
    cr: Rect,
    local: &View,
    dur: f64,
    fade_in: FadeEdge,
    fade_out: FadeEdge,
) -> Vec<Vec<[f32; 2]>> {
    let bottom = cr.y + cr.h;
    let (left, right) = (cr.x, cr.x + cr.w);
    let mut lines = Vec::new();
    // One segment from `x0` (level `from`) to `x1` (level `to`), inside the
    // box's rectangle.
    let mut segment = |x0: f32, x1: f32, from: f32, to: f32, fade: FadeEdge| {
        if (x1 - x0).abs() < 1.0 {
            return;
        }
        let y = |x: f32| {
            let t = ((x - x0) / (x1 - x0)).clamp(0.0, 1.0);
            let level =
                clausters_core::math::envshape::shape_value(fade.shape, fade.curve, from, to, t);
            bottom - level.clamp(0.0, 1.0) * cr.h
        };
        let (a, b) = (x0.max(left), x1.min(right));
        if b <= a {
            return;
        }
        let steps = ((b - a) / 2.0).ceil().max(1.0) as usize;
        let at = |k: usize| a + (b - a) * k as f32 / steps as f32;
        lines.push((0..=steps).map(|k| [at(k), y(at(k))]).collect());
    };
    if fade_in.length > 0.0 {
        let x1 = local_x(cr, local, fade_in.length.min(dur));
        segment(local_x(cr, local, 0.0), x1, 0.0, 1.0, fade_in);
    }
    if fade_out.length > 0.0 {
        let x0 = local_x(cr, local, (dur - fade_out.length).max(0.0));
        segment(x0, local_x(cr, local, dur), 1.0, 0.0, fade_out);
    }
    lines
}

/// Which **ends** of a clip are on screen, read off the clip's own axis: the
/// slice of `[0, dur]` its drawn rectangle shows. A clip scrolled half off the
/// left is drawn starting at some `t > 0`, and its start is not on screen at
/// all -- the left edge of its rectangle is the *window's* edge, not the clip's.
///
/// This is what a grip has to ask before it draws: an affordance at the pixel a
/// clamp landed on says "the clip ends here", which is a lie, and it was read
/// as one before there was a grip at all (the plain border did it).
pub fn clip_ends_on_screen(local: &View, dur: f64) -> (bool, bool) {
    // A pixel of slack: the clamp is float arithmetic, and an end exactly at
    // the window's edge is on screen.
    let eps = (dur * 1e-6).max(0.5);
    (local.start <= eps, local.start + local.len >= dur - eps)
}

/// The two **grips** of a clip drawn at `cr`: the strips at its ends a press
/// takes as an edge, `None` where the end is off screen
/// ([`clip_ends_on_screen`]). Nothing is drawn on them: the pointer's shape
/// over one says what a press there does.
///
/// **A clip keeps a middle**, which is what moves it: a grip takes no more
/// than a third of the clip, so on a narrow one the two grips narrow and the
/// body between them stays as wide as either.
///
/// **A clip narrower than one grip is all grip**, and it is the one that gets
/// the reader out of the corner: its **end**, the edge that lengthens it (the
/// start when the end is the one off screen). Thirds of a few pixels are parts
/// no press can choose between, and a clip shrunk to a sliver that could only
/// be moved could never be made longer again.
///
/// The one grip is **as wide as the clip and no wider**, down to the hairline a
/// collapsed clip is drawn as ([`clip_x_range`]): a grip is a promise the press
/// keeps, so it can only be offered on pixels the press can be given. A clip
/// drawn as a line therefore carries its expand grip *on the line* -- enough to
/// take once the zoom has widened it, and never a plate hanging over the trace
/// that is not the clip's.
pub fn clip_grips(cr: Rect, ends: (bool, bool), m: &Metrics) -> (Option<Rect>, Option<Rect>) {
    let strip = |x: f32, w: f32| Rect::new(x, cr.y, w, cr.h);
    if cr.w < m.grip_w {
        return match ends {
            (_, true) => (None, Some(cr)),
            (true, false) => (Some(cr), None),
            (false, false) => (None, None),
        };
    }
    let w = m.grip_w.min(cr.w / 3.0);
    (
        ends.0.then(|| strip(cr.x, w)),
        ends.1.then(|| strip(cr.x + cr.w - w, w)),
    )
}

/// Which end of a clip the pointer is asking about: the half it is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClipSide {
    Start,
    End,
}

/// The grip a pointer at `cursor_x` is **on** -- the strip under the cursor, and
/// `None` anywhere else on the clip.
///
/// **An affordance is drawn where it acts, and nowhere else.** This used to
/// light the grip of whichever *half* the pointer was in, so a strip a dozen
/// pixels wide announced itself from the middle of the clip -- and then the
/// press there did not resize, because the middle of a clip is its body and the
/// body is what a body element (a roll's notes, a curve's points) is grabbed
/// through. A grip lit that far from its own pixels is a promise the press
/// cannot keep, and the reader learns to distrust the mark rather than the
/// distance. Lit only over its own strip, the two agree: what is lit is what
/// the press takes (`interact::clip_part` reads the same [`clip_grips`]), and a
/// pointer over the body lights nothing because nothing there resizes.
pub fn clip_grip_at(
    cr: Rect,
    ends: (bool, bool),
    m: &Metrics,
    cursor_x: f32,
) -> Option<(Rect, ClipSide)> {
    let (start, end) = clip_grips(cr, ends, m);
    let on = |r: &Rect| cursor_x >= r.x && cursor_x <= r.x + r.w;
    start
        .filter(on)
        .map(|r| (r, ClipSide::Start))
        .or_else(|| end.filter(on).map(|r| (r, ClipSide::End)))
}

/// **The mark that a clip is held**, into whichever mesh is painted over its
/// bodies.
///
/// It is drawn twice on purpose and neither is redundant: [`draw_clip`] paints
/// the held *fill* under the bodies, where it shows through an empty clip and
/// through the air around a trace, and this paints the held *edge* over them.
/// The reason is the one the name already gives: a body drawn over the box
/// covers whatever the box drew, and the time-frequency texture -- which is not
/// mesh at all but a GPU pass after every mesh -- covers it outright. So a
/// spectral clip could be taken by a marquee, moved, and never look taken;
/// which of the two happened is exactly what a hand cannot tell.
pub fn draw_clip_selection(d: &mut Draw, cr: Rect) {
    let (mesh, m, theme) = d.parts();
    mesh.border(cr, m.divider_w, theme.selected_edge);
}

/// **A box veiled whole**: the panel's color over its picture, so what is
/// on it reads as there and not as what plays -- a box of a take lane a
/// track does not play.
pub fn draw_clip_veil(d: &mut Draw, cr: Rect) {
    let (mesh, _m, theme) = d.parts();
    mesh.rect(
        cr,
        clausters_gui_draw::theme::with_alpha(theme.panel, LANE_VEIL),
    );
}

/// **A held box's frame, over everything drawn in it**: the selection's edge
/// at twice a divider's width. A box's fill says it is held only where
/// nothing covers it, and a box of a color of its own, a long fade's veil or
/// a take's picture covers most of it *(found 2026-12-10: a violet box held
/// changed by a few levels, and a box under a long fade not at all)*; the
/// field marks a selected box by its frame as well as its fill.
pub fn draw_clip_held(d: &mut Draw, cr: Rect) {
    let (mesh, m, theme) = d.parts();
    mesh.border(cr, 2.0 * m.divider_w, theme.selected_edge);
}

/// **How much of a box of a take lane its veil hides**: enough to tell it
/// from the comp's, little enough to read its take.
const LANE_VEIL: f32 = 0.5;

/// **What a box's name line says of it besides its name**, each a mark
/// before the name ([`draw_clip_label`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ClipMarks {
    /// A lock holds it: its position, its length or everything.
    pub locked: bool,
    /// It does not sound.
    pub muted: bool,
    /// Its chain of effects, a switch after the marks where it has any.
    pub effects: Chain,
}

/// Draws a clip's **name**, into whichever mesh is painted over its bodies.
///
/// It is a separate call because a name has to read: drawn with the box, the
/// take's trace goes over it, and the time-frequency texture -- which is not
/// mesh at all but a GPU pass after every mesh -- hides it outright. So the box
/// is the base mesh's and the name is the overlay's, the same split the
/// playhead and the selection already take.
///
/// The name is **kept inside the box it names**: `cr` is the clip's *visible*
/// rectangle (the span clamped to the track), so a name written at its own
/// length runs out of a clip narrower than the string -- over the neighbour that
/// starts there, which is the one place it must never be. It truncates with the
/// ellipsis instead, the rule every other single line in the host follows, and
/// a clip with no room for a glyph draws no name rather than a stray mark.
///
/// **A box's name, and what its marks say of it**, at its top left on the
/// plates a caption is drawn on. **A box locked** has a padlock first, in the
/// name's ink -- an edit of what the lock holds is refused, and the mark
/// says so before the hand tries. **A box muted** has an `M` in the meter's
/// clip red, and its name in the disabled text's grey -- the box is there
/// and edited, and it does not sound. The name follows the marks, as long
/// as the box has room for it.
pub fn draw_clip_label(d: &mut Draw, cr: Rect, label: &str, marks: ClipMarks) {
    let (pad, scale) = (d.m.pad, d.m.caption_scale);
    let ink = if marks.muted {
        d.theme.text_disabled
    } else {
        d.theme.text
    };
    let lock = super::controls::icon("lock", 'L').to_string();
    let shown = [
        (marks.locked, lock.as_str(), ink),
        (marks.muted, "M", d.theme.meter_clip),
    ];
    let (mut x, end) = (cr.x + pad, cr.x + cr.w - pad);
    for (_, mark, color) in shown.into_iter().filter(|(on, ..)| *on) {
        let Some(plate) = super::plate_text(d, mark, x, cr.y + pad, end - x, scale, color) else {
            return;
        };
        // the next plate a pad clear of this one's
        x = plate.x + plate.w + pad * 1.5;
    }
    if marks.effects != Chain::Empty
        && let Some(switch) = clip_effects_switch(cr, marks, d.m)
    {
        draw_chain_switch(d, switch, marks.effects);
        x = switch.x + switch.w + pad;
    }
    super::plate_text(d, label, x, cr.y + pad, end - x, scale, ink);
}

/// **Where a box's switch of its effects is**, in its name line: after the
/// marks and before the name, as tall as a caption's plate. `None` where the
/// box has no effects, or no room for it. The drawing and the press both read
/// it here.
pub fn clip_effects_switch(cr: Rect, marks: ClipMarks, m: &Metrics) -> Option<Rect> {
    if marks.effects == Chain::Empty {
        return None;
    }
    let (pad, scale) = (m.pad, m.caption_scale);
    let lock = super::controls::icon("lock", 'L').to_string();
    let marked = [(marks.locked, lock.as_str()), (marks.muted, "M")]
        .into_iter()
        .filter(|(on, _)| *on)
        .map(|(_, mark)| font::width_in(font::Family::Figures, mark, scale) + 2.0 * pad)
        .sum::<f32>();
    let side = font::height(scale) + pad;
    let r = Rect::new(cr.x + pad * 0.5 + marked, cr.y + pad * 0.5, side, side);
    (r.x + r.w + pad * 0.5 <= cr.x + cr.w && r.y + r.h <= cr.y + cr.h).then_some(r)
}

/// The **source** sample position an x pixel of a clip's body falls on: the
/// pixel maps back through the clip's own axis to a clip-local time, and that
/// through the clip's **window** onto the contents ([`SourceWindow`]).
///
/// `None` where the window is off the contents -- a clip stretched past the end
/// of a buffer it does not loop. Nothing was recorded there, so nothing is
/// drawn and nothing is read; the alternative is a flat line that looks like
/// silence somebody recorded.
///
/// This is the whole reason a take's picture scrolls and trims *with* the clip
/// instead of squashing into whatever rectangle the clip currently has: it is
/// drawn from the source, per visible pixel, through a window that says which
/// part of the source that is.
pub fn clip_source_at(
    cr: Rect,
    local: &View,
    window: &SourceWindow,
    dur: f64,
    total: f64,
    x: f32,
) -> Option<f64> {
    if dur <= 0.0 {
        return None;
    }
    window.source_at(local_t(cr, local, x as f64), dur, total)
}

/// Draws a clip's signal body inside the *visible* part of the clip (`cr`),
/// reading its samples through the one column source every signal view shares
/// ([`Trace`]) -- a loaded take answers from its peak pyramid, an inline sketch
/// straight off its slice, and the drawing is the same either way.
///
/// The body is drawn **from the source, per visible pixel**, mapped back
/// through the clip's own axis, which is what makes it scroll and stretch with
/// the view instead of squashing into whatever slice is on screen. Never
/// resolves finer than the screen -- the one graphics rule.
// mesh + rect + axis + span + source + range + look: one body's draw.
// The rect, the axis it is placed on, the source, its domain and what it
// measures: distinct inputs to one drawing pass, as in `draw_channel` below it.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_take(
    d: &mut Draw,
    cr: Rect,
    local: &View,
    window: &SourceWindow,
    dur: f64,
    trace: &Trace,
    min: f32,
    max: f32,
    layers: &Stack,
    lanes: crate::host::bands::Lanes,
    overlay: bool,
    sample_rate: f64,
    written: Option<u64>,
) {
    let (mesh, m, theme) = d.parts();
    let total = trace.frames() as f64;
    if total < 2.0 || cr.w < 1.0 || cr.h <= 0.0 {
        return;
    }
    // **Every channel is drawn**, stacked, exactly as the standalone view
    // stacks its rows: a clip is a picture of the contents and a stereo take
    // whose right channel is nowhere on it is a picture of half of one -- which
    // is also what an edit on that channel would land in, invisibly. `overlay`
    // is the same choice the standalone view offers, and it arrives the same
    // way (the element's own prop), so the two never disagree about what a
    // channel is.
    //
    // **The rows are the view's** (`lanes`, its folds and strips), with the
    // box's floor of one control and no scroll of its own; a take whose
    // channels do not fit at that floor is drawn **overlaid**, every channel
    // on one row, rather than as lines too thin to read -- and a hand that
    // zooms the track by its edge gets the rows back.
    let channels = trace.channels().max(1);
    let placed = if overlay {
        None
    } else {
        lanes.placed(channels, cr.h, m.control_h)
    };
    let rows = if placed.is_some() { channels } else { 1 };
    // **The window is drawn a run at a time**, each run a stretch of clip time
    // over which it stays inside the contents -- one run for the ordinary case,
    // one per iteration for a looping clip, and none at all where a clip
    // reaches past contents it does not loop. Each run is an *affine* window,
    // which is what lets one renderer draw all of them: the wrap lives in the
    // run list rather than in the maps, so nothing downstream has to know
    // whether a clip loops.
    let runs = window.runs(local.start, local.start + local.len, dur, total);
    for ch in 0..channels {
        let row = placed.map_or(cr, |lanes| lanes.rect(cr, rows, ch));
        if row.h <= 0.0 {
            continue;
        }
        let y_at = move |v: f32| row.y + row.h * (1.0 - fraction(v, min, max));
        // The line and the fill read one rule, so a take cannot be filled to a
        // baseline that was never drawn (or drawn one it does not reach).
        if let Some(b) = crate::waveform::baseline_of(min, max) {
            let y = y_at(b);
            mesh.line([row.x, y], [row.x + row.w, y], m.divider_w, theme.baseline);
        }
        for &(from, to, source0) in &runs {
            // The run's own rectangle: the pixels its stretch of clip time
            // covers, which is what bounds the drawing to it.
            let (x0, x1) = (local_x(cr, local, from), local_x(cr, local, to));
            let run_rect = Rect::new(x0, row.y, (x1 - x0).max(0.0), row.h);
            if run_rect.w < 0.5 {
                continue;
            }
            // Inside a run the window is affine, whichever kind it is: the
            // source frame at its start plus the time since, or the fitted
            // mapping over the whole span.
            // ...at `rate` frames of source per unit of clip time, which is
            // one for a source written at the rate the clip is measured in and
            // the ratio between the two otherwise.
            let rate = window.frames_per_unit();
            let src = move |x: f32| match window.fit {
                true => (local_t(cr, local, x as f64) / dur * total).clamp(0.0, total),
                false => source0 + (local_t(cr, local, x as f64) - from) * rate,
            };
            let x_of = move |s: f64| match window.fit {
                true => local_x(cr, local, s / total * dur),
                false => local_x(cr, local, from + (s - source0) / rate),
            };
            // **The samples this run draws are the placement's, not the
            // source's.** Where a box reads its source at another rate the two
            // are different grids: the engine resamples as it plays, so what it
            // produces is the reconstruction read on the box's own samples, and
            // those are the dots worth drawing. The grid is stated from the
            // box's zero rather than from this run, so panning does not slide
            // the dots by a fraction of a sample.
            let grid = (rate - 1.0).abs().gt(&1e-9).then(|| {
                let first = source0 - from.rem_euclid(1.0) * rate;
                (first, rate)
            });
            // One picture per measure, the envelope first and the level body
            // inside it.
            for (measure, alpha) in layers.drawn_measures() {
                trace::draw_channel(
                    mesh,
                    run_rect,
                    trace,
                    ch,
                    src,
                    x_of,
                    y_at,
                    TraceStyle::new(
                        clausters_gui_draw::theme::with_alpha(
                            trace::measure_color(theme, measure, theme.selection),
                            alpha,
                        ),
                        m.divider_w,
                    )
                    .with_dots(m.point_radius)
                    .with_measure(measure)
                    .with_rate(sample_rate)
                    .with_grid(grid)
                    .with_written(written),
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {

    use super::*;

    /// **A header out of the clip draws nothing of itself**: a track drawn
    /// clipped to its body is its body's picture alone.
    #[test]
    fn a_header_out_of_the_clip_draws_nothing() {
        let (m, theme) = (Metrics::default(), Theme::default());
        let rect = Rect::new(0.0, 0.0, 400.0, 60.0);
        let body = track_body(rect, false, 120.0, &m);
        let clip = Rect::new(body.x + 50.0, 0.0, 100.0, 60.0);
        let header = Header {
            w: Some(120.0),
            ..Header::default()
        };
        let mut drawn = Mesh::new();
        drawn.set_clip(Some(clip));
        draw(
            &mut Draw::new(&mut drawn, &m, &theme),
            rect,
            Some("strings"),
            &header,
            false,
            120.0,
            Hold::Held,
        );
        let mut alone = Mesh::new();
        alone.set_clip(Some(clip));
        alone.rect(body, theme.track);
        alone.border(body, m.divider_w, theme.frame);
        assert_eq!(drawn.triangle_bounds(), alone.triangle_bounds());
    }
    use clausters_gui_draw::paint::Mesh;
    use clausters_gui_draw::theme::Theme;

    fn track() -> Rect {
        // A 500-wide track: header 96 + a 404-wide track body.
        Rect::new(0.0, 0.0, 500.0, 60.0)
    }

    #[test]
    fn a_header_widens_for_what_it_carries_and_a_declared_width_wins() {
        let m = Metrics::default();
        // A name-only strip is exactly what it always was.
        assert_eq!(Header::default().width(&m), m.header_w);
        // The width a header asks for is the width its parts fit in: whatever
        // it carries, asking is enough to be able to draw it.
        let full = Header {
            mute: Some(false),
            solo: Some(false),
            dials: vec![Dial {
                port: "gain",
                fraction: 0.8,
                live: false,
            }],
            ..Header::default()
        };
        assert!(full.width(&m) >= m.header_w);
        let band = Rect::new(0.0, 0.0, full.width(&m), 60.0);
        let parts = header_parts(band, &full, &m);
        assert!(parts.mute.is_some() && parts.solo.is_some() && parts.dials[0].is_some());
        // ...and a compact table sizes it down, not the other way round: the
        // roles move together, so the parts still fit.
        let compact = Metrics::generated(0.8);
        let band = Rect::new(0.0, 0.0, full.width(&compact), 60.0);
        assert!(header_parts(band, &full, &compact).dials[0].is_some());
        // An explicit width wins over both, even a narrow one.
        let declared = Header {
            w: Some(40.0),
            ..full.clone()
        };
        assert_eq!(declared.width(&m), 40.0);
    }

    #[test]
    fn a_header_drops_its_controls_before_its_name_when_the_band_is_small() {
        let m = Metrics::default();
        let header = Header {
            mute: Some(true),
            solo: Some(false),
            dials: vec![Dial {
                port: "gain",
                fraction: 0.5,
                live: false,
            }],
            ..Header::default()
        };
        let band = Rect::new(0.0, 0.0, header.width(&m), 60.0);
        let parts = header_parts(band, &header, &m);
        assert!(parts.mute.is_some() && parts.solo.is_some() && parts.dials[0].is_some());
        // A track too short for a second row keeps the name and nothing else.
        let short = header_parts(Rect::new(0.0, 0.0, band.w, 16.0), &header, &m);
        assert_eq!((short.mute, short.solo, short.dials[0]), (None, None, None));
        assert!(short.label.h > 0.0);
        // ...and one too narrow for all of them keeps the first, whole: the
        // last are dropped rather than drawn as a stub.
        let narrow = header_parts(Rect::new(0.0, 0.0, 60.0, 60.0), &header, &m);
        assert!(narrow.dials[0].is_some() && narrow.solo.is_none());
    }

    #[test]
    fn track_body_reserves_the_header_strip() {
        let body = track_body(
            track(),
            false,
            Metrics::default().header_w,
            &Metrics::default(),
        );
        assert_eq!(
            (body.x, body.w),
            (
                Metrics::default().header_w,
                500.0 - Metrics::default().header_w
            )
        );
        assert_eq!(
            body.h,
            track().h,
            "no ruler, no strip: the track is full height"
        );
    }

    #[test]
    fn track_body_reserves_the_ruler_strip_when_the_lane_has_one() {
        let ruled = track_body(
            track(),
            true,
            Metrics::default().header_w,
            &Metrics::default(),
        );
        assert_eq!(ruled.h, track().h - Metrics::default().ruler_h);
        // The header is unaffected: the strip comes off the bottom.
        assert_eq!(
            (ruled.x, ruled.w),
            (
                Metrics::default().header_w,
                500.0 - Metrics::default().header_w
            )
        );
    }

    #[test]
    fn playhead_x_places_the_clock_on_the_shared_axis() {
        let body = track_body(
            track(),
            false,
            Metrics::default().header_w,
            &Metrics::default(),
        );
        let nav = View::full(400);
        // Halfway through the timeline: halfway across the track body.
        let x = playhead_x(body, &nav, 200.0).unwrap();
        assert!((x - (body.x + body.w * 0.5)).abs() < 0.5);
        // Past the end of the window: nothing to draw.
        assert!(playhead_x(body, &nav, 500.0).is_none());
    }

    #[test]
    fn clip_x_range_places_the_clip_by_offset_and_duration() {
        let body = track_body(
            track(),
            false,
            Metrics::default().header_w,
            &Metrics::default(),
        );
        let nav = View::full(400); // 1 sample per pixel over the 404-wide body-ish
        // A clip at [100, 200): starts a quarter in, one-quarter wide.
        let (x0, x1) = clip_x_range(body, &nav, 100.0, 100.0, 0.0).unwrap();
        let px_per = body.w as f64 / 400.0;
        assert!((x0 as f64 - (body.x as f64 + 100.0 * px_per)).abs() < 0.5);
        assert!((x1 as f64 - (body.x as f64 + 200.0 * px_per)).abs() < 0.5);
    }

    #[test]
    fn clip_x_range_clips_to_the_body_and_drops_the_invisible() {
        let body = track_body(
            track(),
            false,
            Metrics::default().header_w,
            &Metrics::default(),
        );
        let nav = View {
            start: 150.0,
            len: 100.0,
        };
        // A clip [0, 100) ends before the window: fully invisible. It stays
        // invisible whatever floor the drawing carries -- a sliver at the edge
        // would claim a clip is there.
        assert!(clip_x_range(body, &nav, 0.0, 100.0, 0.0).is_none());
        assert!(clip_x_range(body, &nav, 0.0, 100.0, 12.0).is_none());
        // A clip [100, 400) overlaps the left edge: clamped to the body start.
        let (x0, _) = clip_x_range(body, &nav, 100.0, 300.0, 0.0).unwrap();
        assert_eq!(x0, body.x);
        // A zero-duration clip draws nothing.
        assert!(clip_x_range(body, &nav, 160.0, 0.0, 12.0).is_none());

        // **A clip on screen is drawn however short it is** -- as the line the
        // floor is. A hundredth of a sample is a fortieth of a pixel here: with
        // no floor the rectangle is geometry the rasterizer has nothing to put
        // down, which is a clip that plays, answers a query and occupies no
        // pixel. The floor the layout passes is the hairline, so what comes
        // back marks where the clip is and claims nothing about its length --
        // widen it to a grabbable strip instead and the clip would stop
        // narrowing as the reader zooms out.
        let (x0, x1) = clip_x_range(body, &nav, 160.0, 0.01, 0.0).expect("still a clip");
        assert!(x1 - x0 < 1.0, "under a pixel: {}", x1 - x0);
        let (x0, x1) = clip_x_range(body, &nav, 160.0, 0.01, 1.0).expect("drawn");
        assert!((x1 - x0 - 1.0).abs() < 0.01, "{x0}..{x1}");
        // A span the floor does not reach is untouched: the drawing follows the
        // zoom everywhere above the line, which is the whole picture.
        let (x0, x1) = clip_x_range(body, &nav, 160.0, 10.0, 1.0).expect("drawn");
        let px_per = body.w as f64 / 100.0;
        assert!(((x1 - x0) as f64 - 10.0 * px_per).abs() < 0.5, "{x0}..{x1}");
        // ...and it is kept inside the track: at the far edge it grows leftwards
        // rather than hanging out of the body it belongs to.
        let (x0, x1) = clip_x_range(body, &nav, 249.99, 0.01, 12.0).expect("drawn");
        assert!(
            x1 <= body.x + body.w + 0.01,
            "{x1} past {}",
            body.x + body.w
        );
        assert!((x1 - x0 - 12.0).abs() < 0.01);
    }

    /// The geometry a clip is drawn with, for a track spanning `nav`: the
    /// rectangle the layout would place it at and the clip's own axis. The
    /// tests below draw bodies exactly as the frame does -- through
    /// `(rect, local)` and nothing else.
    fn placed(offset: f64, dur: f64, nav: &View) -> (Rect, View) {
        let m = Metrics::default();
        let body = track_body(track(), false, m.header_w, &m);
        let (x0, x1) = clip_x_range(body, nav, offset, dur, m.grip_w).expect("the clip is visible");
        let cr = clip_rect(body, x0, x1);
        (cr, clip_local_view(body, nav, offset, dur, cr))
    }

    #[test]
    fn a_lane_draws_its_header_and_field_and_no_clip() {
        // What a track is: a header band and a field. Its clips are widgets the
        // layout places, so they are not the track's to draw.
        let mut m = Mesh::new();
        let metrics = Metrics::default();
        draw(
            &mut Draw::new(&mut m, &metrics, &Theme::default()),
            track(),
            Some("drums"),
            &Header::default(),
            false,
            metrics.header_w,
            Hold::No,
        );
        assert!(!m.is_empty(), "the header and the track field draw");

        // ...and a clip's box is drawn from its own placement.
        let before = m.vertex_count();
        let (cr, _) = placed(0.0, 100.0, &View::full(400));
        draw_clip(
            &mut Draw::new(&mut m, &metrics, &Theme::default()),
            cr,
            false,
            None,
        );
        assert!(m.vertex_count() > before);
        // The name is the overlay's, so it is not in that count: drawn with the
        // box, a take's trace (or a spectral clip's texture) would bury it.
        let mut over = Mesh::new();
        draw_clip_label(
            &mut Draw::new(&mut over, &metrics, &Theme::default()),
            cr,
            "a",
            ClipMarks::default(),
        );
        assert!(!over.is_empty(), "the name draws over the bodies");
    }

    /// A clip's name stays inside the clip: `cr` is the *visible* rectangle, so
    /// a name at its own length runs over whatever starts where this clip ends.
    #[test]
    fn a_clip_name_is_truncated_to_the_box_it_names() {
        let metrics = Metrics::default();
        let theme = Theme::default();
        let wide = Rect::new(0.0, 0.0, 400.0, 40.0);
        let narrow = Rect::new(0.0, 0.0, 40.0, 40.0);

        let mut full = Mesh::new();
        draw_clip_label(
            &mut Draw::new(&mut full, &metrics, &theme),
            wide,
            "a take",
            ClipMarks::default(),
        );
        let right = |m: &Mesh| m.positions().map(|(x, _)| x).fold(f32::MIN, f32::max);
        assert!(right(&full) <= wide.w, "a name that fits stays put");

        let mut cut = Mesh::new();
        draw_clip_label(
            &mut Draw::new(&mut cut, &metrics, &theme),
            narrow,
            "a take",
            ClipMarks::default(),
        );
        assert!(!cut.is_empty(), "a narrow clip still says what it can");
        assert!(
            right(&cut) <= narrow.w,
            "the name bleeds past the clip ({} > {})",
            right(&cut),
            narrow.w
        );

        // No room for a glyph: no stray mark where a name would have been.
        let mut none = Mesh::new();
        draw_clip_label(
            &mut Draw::new(&mut none, &metrics, &theme),
            Rect::new(0.0, 0.0, 2.0, 40.0),
            "a take",
            ClipMarks::default(),
        );
        assert!(none.is_empty(), "a sliver of a clip draws no name");
    }

    /// **A box muted is marked where its name is**: a red `M` first and its
    /// name after it, in grey, still inside the box.
    #[test]
    fn a_muted_box_is_marked_with_a_red_m_before_its_name() {
        let metrics = Metrics::default();
        let theme = Theme::default();
        let cr = Rect::new(0.0, 0.0, 400.0, 40.0);
        let mut muted = Mesh::new();
        let marks = ClipMarks {
            muted: true,
            ..ClipMarks::default()
        };
        draw_clip_label(
            &mut Draw::new(&mut muted, &metrics, &theme),
            cr,
            "a take",
            marks,
        );
        let inks: Vec<_> = muted.colors_by_y().map(|(_, c)| c).collect();
        assert!(inks.contains(&theme.meter_clip), "the red mark");
        assert!(inks.contains(&theme.text_disabled), "the name, greyed");
        let right = muted.positions().map(|(x, _)| x).fold(f32::MIN, f32::max);
        let mut plain = Mesh::new();
        draw_clip_label(
            &mut Draw::new(&mut plain, &metrics, &theme),
            cr,
            "a take",
            ClipMarks::default(),
        );
        let plain_right = plain.positions().map(|(x, _)| x).fold(f32::MIN, f32::max);
        assert!(
            right > plain_right && right <= cr.w,
            "the name moves past the mark"
        );
    }

    /// **A box locked is marked where its name is**: a padlock first, in
    /// the name's ink, and its name after it, still inside the box.
    #[test]
    fn a_locked_box_is_marked_with_a_padlock_before_its_name() {
        let metrics = Metrics::default();
        let theme = Theme::default();
        let cr = Rect::new(0.0, 0.0, 400.0, 40.0);
        let right = |marks: ClipMarks| {
            let mut mesh = Mesh::new();
            draw_clip_label(
                &mut Draw::new(&mut mesh, &metrics, &theme),
                cr,
                "a take",
                marks,
            );
            mesh.positions().map(|(x, _)| x).fold(f32::MIN, f32::max)
        };
        let locked = ClipMarks {
            locked: true,
            ..ClipMarks::default()
        };
        let both = ClipMarks {
            muted: true,
            ..locked
        };
        let (plain, locked, both) = (right(ClipMarks::default()), right(locked), right(both));
        assert!(locked > plain, "the name moves past the padlock");
        assert!(both > locked && both <= cr.w, "and past the M after it");
    }

    #[test]
    fn a_body_reads_the_source_through_the_axis_under_zoom_and_pan() {
        // The bug this pins: a partially visible clip must draw the *part of its
        // take that is on screen*, not squash the whole take into the visible
        // sliver -- so a pixel maps back through the axis to the source.
        let m = Metrics::default();
        let track_rect = track_body(track(), false, m.header_w, &m);
        let (dur, total) = (400.0, 1000.0);

        // A **fitted** clip: 400 units of timeline showing 1000 frames of
        // contents, which is the picture a time stretch would make. Fully
        // zoomed out its ends map to the take's ends.
        let fit = SourceWindow {
            fit: true,
            ..SourceWindow::default()
        };
        let at = |cr, local: &View, x| clip_source_at(cr, local, &fit, dur, total, x).unwrap();
        let (cr, local) = placed(0.0, dur, &View::full(400));
        assert!(at(cr, &local, cr.x) < 1.0);
        assert!(at(cr, &local, cr.x + cr.w) > total - 1.0);

        // Zoomed into the clip's second half: the track's left edge is now the
        // middle of the take, and the visible span is the half after it. The
        // clip's own axis says so - it starts at t=200 of a 400-long clip.
        let zoomed = View {
            start: 200.0,
            len: 200.0,
        };
        let (zcr, zlocal) = placed(0.0, dur, &zoomed);
        assert!((zlocal.start - 200.0).abs() < 1.0 && (zlocal.len - 200.0).abs() < 1.0);
        let left = at(zcr, &zlocal, track_rect.x);
        let right = at(zcr, &zlocal, track_rect.x + track_rect.w);
        assert!(
            (left - 500.0).abs() < 5.0,
            "the left edge is mid-take, not 0"
        );
        assert!((right - total).abs() < 5.0);
    }
}
