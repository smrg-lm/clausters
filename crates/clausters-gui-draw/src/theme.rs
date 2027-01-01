//! The theme: every chrome color as a named **role**, in one table.
//!
//! No paint site names an RGBA literal -- it names a role of this struct, so
//! the host has exactly one look, replaceable as a whole. A partial overlay
//! (the `[gui.theme]` config table, a `--theme` TOML file, `/gui_theme`, a
//! container's `theme` prop) renames only the roles it lists, in
//! `"#rrggbb[aa]"` form. Roles are colors and only colors: a widget's parts
//! are named by function here, never addressed individually, and anything
//! particular to one visualization (the spectrogram's colormap) stays that
//! widget's own prop.
//!
//! **Two looks, from one specification.** The roles are those of the design
//! system the host's look is specified from (`docs/decisions.md`, "The
//! host's look is specified from one design system, not drawn piece by
//! piece"), over greys of the host's own that reach neither black nor white
//! (there, "Neither look reaches black or white, and a shadow shows on every
//! side"): dark ([`Theme::dark`], the default) and light
//! ([`Theme::light`]), which the reserved key [`LOOK`] of a table picks
//! before the roles it names apply. The chrome's roles are that set's
//! semantic colors, and each also answers to the specification's own name
//! ([`ALIASES`]: `foreground` is [`text`](Theme::text), `popover` is
//! [`popup`](Theme::popup), `border` is [`separator`](Theme::separator),
//! `ring` is [`focus`](Theme::focus)); the one it cannot take is `accent`,
//! which here carries a widget's function (a slider's fill, a meter's bar),
//! so the specification's accent, what is under the hand, is
//! [`hover`](Theme::hover). A domain view (a trace, a meter, the keys, the
//! code) keeps the colors of its field and takes its neutrals from the set.
//!
//! Where one rgb serves several alphas (a selection's fill vs. its edge), the
//! role stores the opaque color and the paint site derives with
//! [`with_alpha`] -- multiplied, so a translucent themed role stays
//! translucent.

/// An RGBA color: what every role of the table is.
pub type Color = [f32; 4];

/// `color` with its alpha multiplied by `a` -- the one sanctioned derivation
/// at a paint site (fills vs. edges of one role).
pub fn with_alpha(color: Color, a: f32) -> Color {
    [color[0], color[1], color[2], color[3] * a]
}

/// `top` laid over `under` (source over): the opaque color a translucent
/// role shows as where nothing blends it, such as a surface cleared to it.
pub fn over(top: Color, under: Color) -> Color {
    let a = top[3];
    let mix = |i: usize| top[i] * a + under[i] * (1.0 - a);
    [mix(0), mix(1), mix(2), a + under[3] * (1.0 - a)]
}

macro_rules! theme_roles {
    ($( $(#[$doc:meta])* $name:ident = [$r:expr, $g:expr, $b:expr, $a:expr]; )+) => {
        /// The host's color roles. One instance per host; every paint site
        /// reads one role.
        #[derive(Debug, Clone, PartialEq)]
        pub struct Theme {
            $( $(#[$doc])* pub $name: Color, )+
        }

        impl Theme {
            /// **The dark look**: neutrals from a dark grey up, never black,
            /// and the default.
            pub fn dark() -> Self {
                Self { $( $name: [$r, $g, $b, $a], )+ }
            }
        }

        impl Default for Theme {
            fn default() -> Self {
                Self::dark()
            }
        }

        impl Theme {
            /// Every role name, in declaration order.
            pub const NAMES: &'static [&'static str] = &[$(stringify!($name),)+];

            /// Sets one role by name, or by the specification's name for it
            /// ([`ALIASES`]). `false` if no such role exists.
            pub fn set(&mut self, name: &str, color: Color) -> bool {
                match canonical(name) {
                    $( stringify!($name) => { self.$name = color; true } )+
                    _ => false,
                }
            }

            /// Reads one role by name, or by the specification's name for it.
            pub fn get(&self, name: &str) -> Option<Color> {
                match canonical(name) {
                    $( stringify!($name) => Some(self.$name), )+
                    _ => None,
                }
            }
        }
    };
}

theme_roles! {
    // -- Window chrome --
    /// The window clear color, the backdrop under everything.
    background = [0.176, 0.176, 0.176, 1.0];
    /// A panel's translucent fill over the backdrop.
    panel = [0.22, 0.22, 0.22, 1.0];
    /// Primary text: labels, values, readouts.
    text = [0.98, 0.98, 0.98, 1.0];
    /// De-emphasized text (the node tree's parameter lines).
    text_dim = [0.706, 0.706, 0.706, 1.0];
    /// De-emphasized in-view labels (a lane's name tag).
    label_dim = [0.706, 0.706, 0.706, 1.0];
    /// The **status bar**'s band along the window's bottom edge
    /// (`host::status`): a shade off the backdrop, so the strip reads as a
    /// place the window talks rather than as a panel holding something.
    status_bar = [0.22, 0.22, 0.22, 1.0];

    // -- Surfaces --
    /// A **card**'s ground: a dialog's, a hover card's, a section raised off
    /// the window.
    card = [0.22, 0.22, 0.22, 1.0];
    /// The **primary** fill: the button that does what a form is for.
    primary = [0.898, 0.898, 0.898, 1.0];
    /// The text on [`primary`](Theme::primary).
    primary_text = [0.090, 0.090, 0.090, 1.0];
    /// The **secondary** fill: a secondary button, a chosen segment.
    secondary = [0.22, 0.22, 0.22, 1.0];
    /// The text on [`secondary`](Theme::secondary).
    secondary_text = [0.980, 0.980, 0.980, 1.0];
    /// The **muted** fill: a ghost button under the pointer, a block of
    /// code in a page.
    muted = [0.251, 0.251, 0.251, 1.0];
    /// The **toggled** fill: a toggle that is on, a tool whose state is on
    /// or whose choice is in force. Translucent ink, so it reads on any
    /// ground it is laid over, a bar of the `secondary` fill included.
    toggled = [1.0, 1.0, 1.0, 0.16];
    /// The text on [`hover`](Theme::hover): an entry of a list under the
    /// pointer or the keyboard.
    hover_text = [0.980, 0.980, 0.980, 1.0];
    /// The edge of a field the hand types in.
    input = [1.0, 1.0, 1.0, 0.22];
    /// What a raised surface casts on the window: the ink of every
    /// elevation's shadow, its alpha the strongest layer's.
    shadow = [0.0, 0.0, 0.0, 0.45];
    /// What a dialog lays over the window behind it, which is out of reach
    /// while it is up.
    scrim = [0.0, 0.0, 0.0, 0.1];

    // -- Controls --
    /// A control's body fill (slider, knob, scope field).
    field = [0.176, 0.176, 0.176, 1.0];
    /// The ground of the views that hold rows or a drawing (a track's
    /// header, the node tree, a plot).
    track = [0.145, 0.145, 0.145, 1.0];
    /// What a value rides in: a slider's groove, a progress bar's length.
    groove = [0.145, 0.145, 0.145, 1.0];
    /// The groove from its least value to the handle: what the value fills.
    groove_fill = [0.337, 0.337, 0.337, 1.0];
    /// What a hand takes a value by: a slider's handle, a fader's cap.
    handle = [0.29, 0.871, 0.502, 1.0];
    /// A knob's disc.
    knob = [0.145, 0.145, 0.145, 1.0];
    /// The rim around a knob's disc.
    knob_edge = [0.145, 0.145, 0.145, 1.0];
    /// The mark on a knob's disc that points at its value.
    knob_mark = [0.29, 0.871, 0.502, 1.0];
    /// A **dial** in a line of control: a mixer's pan and sends, a track
    /// header's level. Neutral, as a fader's cap is, so that what is colored
    /// in a mixer is the signal and a switch that is on.
    dial = [0.337, 0.337, 0.337, 1.0];
    /// The mark on that dial.
    dial_mark = [0.98, 0.98, 0.98, 1.0];
    /// A **fader's cap**.
    cap = [0.831, 0.831, 0.831, 1.0];
    /// The line across a fader's cap, at the level it says.
    cap_line = [0.090, 0.090, 0.090, 1.0];
    /// A track muted: its mute switch, on.
    mute = [0.941, 0.541, 0.235, 1.0];
    /// A track soloed: its solo switch, on.
    solo = [0.949, 0.8, 0.251, 1.0];
    /// Effects that are heard: a track's and a box's switch of its chain, on.
    effects = [0.655, 0.545, 0.980, 1.0];
    /// Sends: a strip's switch of what it sends to the buses, on.
    sends = [0.220, 0.741, 0.973, 1.0];
    /// The color that carries a widget's function: a slider's fill, a knob's
    /// pointer, a meter's bar, the live views' frame.
    accent = [0.29, 0.871, 0.502, 1.0];
    /// The accent's quiet form (an unlit toggle, a knob's arc).
    accent_dim = [0.337, 0.337, 0.337, 1.0];
    /// The accent's lit form (a window's edge marker, a solo that is on).
    hilite = [0.29, 0.871, 0.502, 1.0];
    /// What the pointer is over: a row of an open list, a flat button, a
    /// tab. A quiet lift off the ground it sits on, so it reads as *under the
    /// hand* without competing with what is chosen.
    hover = [0.282, 0.282, 0.282, 1.0];
    /// The text of something that cannot be acted on now: a disabled control,
    /// a disabled entry of a menu.
    text_disabled = [0.549, 0.549, 0.549, 1.0];
    /// The ground of what opens over the window (a list, a menu, a tip), and
    /// of the menu bar a menu opens from. Opaque, since it covers whatever it
    /// opened over.
    popup = [0.22, 0.22, 0.22, 1.0];
    /// A line between groups: a menu's separator, a toolbar's, a group's frame.
    separator = [1.0, 1.0, 1.0, 0.165];

    // -- Data traces --
    /// A drawn signal or curve (scope trace, bpf curve, automation curve).
    trace = [0.40, 0.85, 0.62, 1.0];
    /// The brighter trace of the phase scope's beam.
    trace_bright = [0.45, 0.90, 0.66, 1.0];
    /// The **measured body** drawn inside a signal's envelope (an RMS layer).
    /// Translucent by role rather than by the layer's own `opacity`: a body is
    /// read *against* the envelope it sits in, so it has to let the peaks
    /// through wherever the two overlap. A stack's own `opacity` still applies
    /// on top of it.
    trace_body = [0.85, 0.94, 0.70, 0.62];
    /// **The reconstruction** drawn over a signal's samples (the `signal`
    /// measure): the band-limited waveform between them. An ink of its own
    /// because it is read *against* the samples it is drawn over, and warm so
    /// it does not read as another channel.
    trace_signal = [0.98, 0.55, 0.35, 0.95];
    /// **The loudness curve** drawn over a signal (the `momentary` and `short`
    /// measures): what a meter would have read at each point of the take.
    ///
    /// An ink of its own, and cool where the reconstruction is warm, because it
    /// is the one layer that does *not* measure the same axis as the picture
    /// under it -- it is read against its own LU scale and against the target
    /// line, not against the samples it crosses.
    trace_loudness = [0.55, 0.78, 0.98, 0.95];
    /// **The loudness target and the edges of its scale**: the line a delivery
    /// specification names (EBU R 128's -23 LUFS) and the bounds of the strip
    /// the curve is drawn in. Quiet, because a guide is read *behind* the
    /// curve it is a reference for.
    trace_guide = [0.45, 0.58, 0.72, 0.55];
    /// A curve's grabbable break-point.
    point = [0.98, 0.98, 0.98, 1.0];

    // -- Frames --
    /// The neutral frame of the editor views (piano roll, tracks, patch).
    frame = [1.0, 1.0, 1.0, 0.2];
    /// The frame of the timeline views (waveform, spectrogram).
    view_frame = [0.25, 0.45, 0.38, 1.0];
    /// The frame of the live info view (the node tree).
    frame_info = [0.30, 0.45, 0.60, 1.0];
    /// The frame of the measuring plot.
    frame_plot = [0.45, 0.55, 0.70, 1.0];

    // -- View fields, lanes and grids --
    /// The dark body of the heavy views (waveform, spectrogram, patch).
    view_field = [0.176, 0.176, 0.176, 1.0];
    /// A lane's background: the piano roll's grid.
    lane = [0.176, 0.176, 0.176, 1.0];
    /// A track's header strip.
    header = [0.22, 0.22, 0.22, 1.0];
    /// The alternate, darker lane: the roll's black-key rows, and the gutter
    /// a roll in hertz draws its ruler in.
    lane_alt = [0.145, 0.145, 0.145, 1.0];
    /// The divider line between stacked channels (a multichannel view's
    /// rows, never a track's lanes).
    channel_divider = [1.0, 1.0, 1.0, 0.2];
    /// A view's reference grid (the phase scope's cross and square).
    grid = [1.0, 1.0, 1.0, 0.2];
    /// A fine grid line (the piano roll's row lines).
    grid_line = [0.243, 0.243, 0.243, 1.0];
    /// The zero baseline of a value axis.
    baseline = [0.337, 0.337, 0.337, 1.0];
    /// The ground a **text plate** lays under a caption drawn over a picture: a
    /// translucent dark box, so a name over a waveform, a spectrogram or a roll
    /// reads without hiding what it is written on. Its alpha is the whole role
    /// -- an opaque plate would be a label with a background, which is a
    /// different thing.
    plate = [0.141, 0.141, 0.141, 0.66];

    /// The ring around the widget holding the keyboard focus. Its own role
    /// rather than the accent: what is focused and what is *active* are two
    /// different questions, and a window answers both at once.
    focus = [0.58, 0.58, 0.58, 1.0];

    // -- Navigation chrome --
    /// The selection color; fills and edges derive by alpha.
    selection = [0.376, 0.647, 0.98, 1.0];
    /// The playhead line -- the one that **sweeps**, whose position is the
    /// engine's.
    playhead = [0.95, 0.55, 0.30, 0.9];
    /// The **position cursor**: the line a click on the ruler places, where a
    /// playback starts and a paste lands. Cooler and quieter than the
    /// playhead's warm line, because the two are on screen at once and the eye
    /// has to tell "where I put it" from "where the music is" without reading
    /// either twice.
    cursor = [0.898, 0.898, 0.898, 1.0];
    /// Ruler tick labels.
    ruler_text = [0.706, 0.706, 0.706, 1.0];
    /// Ruler tick lines.
    ruler_line = [0.541, 0.541, 0.541, 1.0];

    // -- Placed objects (clips, patch boxes) --
    /// A placed object's fill (a clip's body, a patch member box).
    object_fill = [0.19, 0.255, 0.365, 1.0];
    /// A placed object's edge.
    object_edge = [0.45, 0.60, 0.85, 1.0];
    /// A patch box's central band (the def-name band): **white**, so the name
    /// reads as black text on white ([`box_text`](Theme::box_text)) and the box
    /// stands out on the dark canvas. Distinct from
    /// [`object_fill`](Theme::object_fill) (a clip's body) -- a patch box
    /// is its own thing.
    box_fill = [0.95, 0.96, 0.97, 1.0];
    /// A patch box's central-band text (the def name) -- near-black, for the
    /// white [`box_fill`](Theme::box_fill) band.
    box_text = [0.09, 0.10, 0.12, 1.0];
    /// A patch **value** box's central band (a `const` literal / parameter box,
    /// set apart from the white UGen boxes so a data box reads as data): a pale
    /// cream, still black-text ([`box_text`](Theme::box_text)).
    value_fill = [0.98, 0.94, 0.80, 1.0];
    /// A patch box's port strips (top inlets and bottom outlets, one color) --
    /// dark grey, framing the white middle band ([`box_fill`](Theme::box_fill)).
    port_strip = [0.22, 0.22, 0.22, 1.0];
    /// A patch box's wiring port (the cell a cord connects to: its edge and pin).
    port = [0.75, 0.82, 0.92, 1.0];
    /// A patch **audio** (`ar`) cord -- the signal path. The rate reads by
    /// **colour** (all cords share one weight): the three are contrasting
    /// primaries -- audio **red**, control **blue**, init **yellow** -- legible
    /// against each other and the dark field.
    cord = [0.95, 0.34, 0.32, 1.0];
    /// A patch **control** (`kr`) cord (blue).
    cord_control = [0.28, 0.56, 0.98, 1.0];
    /// A patch **init** (`ir`) cord -- a scalar wire, also drawn dashed (yellow).
    cord_init = [0.98, 0.78, 0.20, 1.0];
    /// The live/rendered marker (a sounding patch wire).
    live = [0.95, 0.72, 0.25, 1.0];

    // -- Notes and events --
    /// A note's fill in the piano roll.
    note_fill = [0.55, 0.80, 0.62, 1.0];
    /// A note's edge.
    note_edge = [0.78, 0.95, 0.82, 1.0];
    /// The tint over the notes of a staff's second voice, so two voices on
    /// one staff read apart; the first voice's is the notes' own ink.
    voice_2 = [0.95, 0.55, 0.15, 0.55];
    /// The third voice's tint.
    voice_3 = [0.25, 0.75, 0.35, 0.55];
    /// The fourth voice's tint.
    voice_4 = [0.65, 0.40, 0.90, 0.55];
    /// What is selected, filled: a note, a box, a track's header. A grey
    /// as far from the header's as the light look's is, the other way.
    selected_fill = [0.361, 0.361, 0.361, 1.0];
    /// What is selected, its edge.
    selected_edge = [1.0, 1.0, 1.0, 1.0];
    /// A velocity bar.
    velocity = [0.70, 0.55, 0.90, 1.0];
    /// The OSC markers' background.
    osc_markers = [0.145, 0.145, 0.145, 1.0];
    /// A marker flag (an OSC marker, an overview's pressed key).
    flag = [0.95, 0.75, 0.45, 1.0];
    /// The oscilloscope's trigger-level line.
    trigger = [0.85, 0.80, 0.40, 0.5];
    /// The negative/warning readout (the phase scope's anti-correlation).
    warn = [1.0, 0.392, 0.404, 1.0];

    // -- States --
    /// **Up and well**: a session ready, a thing that worked.
    success = [0.29, 0.871, 0.502, 1.0];
    /// **Under way, or a caution**: a session running code.
    warning = [0.984, 0.749, 0.141, 1.0];
    /// **Down, or failed**: a session stopped, an action that destroys.
    destructive = [1.0, 0.392, 0.404, 1.0];

    // -- Meters --
    /// The well a meter's column stands in: darker than any panel it sits on,
    /// because a column is read against its own empty space and a well that
    /// matched the header would leave one track's meter indistinguishable from
    /// the next.
    meter_field = [0.129, 0.129, 0.129, 1.0];
    /// A meter's column below the alignment level
    /// (`clausters_core::analysis::measure::METER_WARN_DB`): the level a mix works at.
    meter_low = [0.24, 0.78, 0.44, 1.0];
    /// Its column from the alignment level to the hot end
    /// (`clausters_core::analysis::measure::METER_HOT_DB`): headroom being used. Held
    /// across the middle of that span, with a short blend
    /// (`METER_BLEND_DB`) at each end, so a column at -12 dB reads amber
    /// rather than a yellow-green on its way to red.
    meter_mid = [0.95, 0.80, 0.25, 1.0];
    /// Its column from the hot end (`clausters_core::analysis::measure::METER_HOT_DB`)
    /// to the top: the last decibels, where a peak that grows any further
    /// clips. Reached at -6 and held to the top, or the column would read
    /// amber at -6 and red only at full scale, which says the opposite of what
    /// the mark means.
    meter_high = [0.92, 0.28, 0.22, 1.0];
    /// The **lamp above a meter's column**: lit when the signal was flattened
    /// and left lit until a hand puts it out. Brighter and flatter than
    /// `meter_high`, because it is a latched statement about the past and not
    /// another band of the level: a cap the same red as the column's top would
    /// read as the column having grown.
    meter_clip = [1.0, 0.22, 0.18, 1.0];

    // -- The keyboard --
    /// A playable white key.
    key_white = [0.898, 0.898, 0.898, 1.0];
    /// The piano roll's dimmer white key.
    key_white_dim = [0.831, 0.831, 0.831, 1.0];
    /// A black key.
    key_black = [0.169, 0.169, 0.169, 1.0];
    /// A pressed white key.
    key_pressed = [0.16, 0.57, 0.355, 1.0];
    /// A pressed black key.
    key_pressed_black = [0.25, 0.60, 0.42, 1.0];
    /// An inactive (out-of-range) white key.
    key_inactive = [0.42, 0.43, 0.46, 1.0];
    /// An inactive black key.
    key_inactive_black = [0.24, 0.25, 0.28, 1.0];
    /// The gap/edge line between keys.
    key_gap = [0.141, 0.141, 0.141, 1.0];
    /// The octave label on a playable key.
    key_label = [0.349, 0.349, 0.349, 1.0];
    /// The octave label in the piano roll's key gutter.
    key_label_dim = [0.302, 0.302, 0.302, 1.0];
    /// The keyboard overview strip's background.
    key_overview = [0.275, 0.275, 0.275, 1.0];
    /// The overview's active-range band.
    key_overview_active = [0.361, 0.361, 0.361, 1.0];
    /// The overview's black-key marks.
    key_overview_black = [0.141, 0.141, 0.141, 1.0];

    // -- The series palette (multichannel traces, cycled) --
    /// Channel 1 of the series palette (the classic mono trace).
    series_1 = [0.30, 0.78, 0.55, 1.0];
    /// Channel 2 of the series palette.
    series_2 = [0.95, 0.72, 0.25, 1.0];
    /// Channel 3 of the series palette.
    series_3 = [0.45, 0.65, 0.95, 1.0];
    /// Channel 4 of the series palette.
    series_4 = [0.90, 0.45, 0.60, 1.0];

    // -- Code (the `code` element's highlighting) --
    /// A keyword, and a constant the language names (`None`, `true`).
    syntax_keyword = [0.337, 0.612, 0.839, 1.0];
    /// A keyword that moves control or brings a module in (`if`, `return`, `import`).
    syntax_control = [0.773, 0.525, 0.753, 1.0];
    /// A name: a variable, a property, a parameter.
    syntax_name = [0.612, 0.863, 0.996, 1.0];
    /// A function's name, where it is defined and where it is called.
    syntax_function = [0.863, 0.863, 0.667, 1.0];
    /// A type, and a name that starts with a capital (a class).
    syntax_type = [0.306, 0.788, 0.690, 1.0];
    /// A number.
    syntax_number = [0.710, 0.808, 0.659, 1.0];
    /// A string.
    syntax_string = [0.808, 0.569, 0.471, 1.0];
    /// A regular expression written as a literal.
    syntax_regexp = [0.820, 0.412, 0.412, 1.0];
    /// A comment.
    syntax_comment = [0.416, 0.600, 0.333, 1.0];
    /// An operator, punctuation, an escape inside a string.
    syntax_operator = [0.831, 0.831, 0.831, 1.0];
    /// A match of the find bar's query, under the text.
    find_match = [0.0, 1.0, 1.0, 0.541];
    /// The match of the find bar's query that is selected.
    find_current = [1.0, 0.0, 1.0, 0.541];
    /// The bracket by the caret and the one it pairs with.
    bracket_match = [0.196, 0.549, 0.510, 0.322];
    /// A bracket by the caret that nothing closes.
    bracket_mismatch = [0.733, 0.333, 0.333, 0.267];
}

/// **The code's roles on a light ground**, its syntax and its marks: what
/// [`Theme::overlay`] puts in them when a table turns the background light
/// and names none of them. The roles' defaults are their values on the dark
/// ground.
pub const CODE_LIGHT: &[(&str, Color)] = &[
    ("syntax_keyword", [0.000, 0.000, 1.000, 1.0]),
    ("syntax_control", [0.686, 0.000, 0.859, 1.0]),
    ("syntax_name", [0.000, 0.439, 0.757, 1.0]),
    ("syntax_function", [0.475, 0.369, 0.149, 1.0]),
    ("syntax_type", [0.149, 0.498, 0.600, 1.0]),
    ("syntax_number", [0.035, 0.525, 0.345, 1.0]),
    ("syntax_string", [0.639, 0.082, 0.082, 1.0]),
    ("syntax_regexp", [0.686, 0.000, 0.859, 1.0]),
    ("syntax_comment", [0.000, 0.502, 0.000, 1.0]),
    ("syntax_operator", [0.220, 0.227, 0.259, 1.0]),
    ("find_match", [1.0, 1.0, 0.0, 0.329]),
    ("find_current", [1.0, 0.416, 0.0, 0.329]),
    ("bracket_match", [0.196, 0.549, 0.510, 0.322]),
    ("bracket_mismatch", [0.733, 0.333, 0.333, 0.267]),
];

/// The code's roles on the dark ground: their defaults.
const CODE_DARK: &[(&str, Color)] = &[
    ("syntax_keyword", [0.337, 0.612, 0.839, 1.0]),
    ("syntax_control", [0.773, 0.525, 0.753, 1.0]),
    ("syntax_name", [0.612, 0.863, 0.996, 1.0]),
    ("syntax_function", [0.863, 0.863, 0.667, 1.0]),
    ("syntax_type", [0.306, 0.788, 0.690, 1.0]),
    ("syntax_number", [0.710, 0.808, 0.659, 1.0]),
    ("syntax_string", [0.808, 0.569, 0.471, 1.0]),
    ("syntax_regexp", [0.820, 0.412, 0.412, 1.0]),
    ("syntax_comment", [0.416, 0.600, 0.333, 1.0]),
    ("syntax_operator", [0.831, 0.831, 0.831, 1.0]),
    ("find_match", [0.0, 1.0, 1.0, 0.541]),
    ("find_current", [1.0, 0.0, 1.0, 0.541]),
    ("bracket_match", [0.196, 0.549, 0.510, 0.322]),
    ("bracket_mismatch", [0.733, 0.333, 0.333, 0.267]),
];

/// **The specification's names for the host's roles**, which a table may
/// write instead: `(its name, the role)`. Its `accent` is not among them,
/// since the host's [`accent`](Theme::accent) carries a widget's function;
/// what the specification calls accent, the fill under the hand, is
/// [`hover`](Theme::hover).
pub const ALIASES: &[(&str, &str)] = &[
    ("foreground", "text"),
    ("card_foreground", "text"),
    ("popover", "popup"),
    ("popover_foreground", "text"),
    ("primary_foreground", "primary_text"),
    ("secondary_foreground", "secondary_text"),
    ("muted_foreground", "text_dim"),
    ("accent_foreground", "hover_text"),
    ("border", "separator"),
    ("ring", "focus"),
];

/// The role `name` names: itself, or the one its specification's name is.
pub fn canonical(name: &str) -> &str {
    ALIASES
        .iter()
        .find(|(alias, _)| *alias == name)
        .map_or(name, |&(_, role)| role)
}

/// **The reserved key of a table that picks the look** (`"dark"` or
/// `"light"`): the whole theme is put back to that look before any role the
/// table names applies, whatever order the entries come in -- what
/// `scale` is to the size roles.
pub const LOOK: &str = "look";

/// **The light look, every role of it** but the code's ([`CODE_LIGHT`]):
/// neutrals between a light grey and a dark one, never white, and the domain
/// colors that read on that ground.
const LIGHT: &[(&str, &str)] = &[
    ("background", "#f5f5f5"),
    ("panel", "#e1e1e1"),
    ("text", "#1a1a1a"),
    ("text_dim", "#4d4d4d"),
    ("label_dim", "#4d4d4d"),
    ("status_bar", "#e1e1e1"),
    ("card", "#f5f5f5"),
    ("primary", "#262626"),
    ("primary_text", "#f5f5f5"),
    ("secondary", "#e1e1e1"),
    ("secondary_text", "#1f1f1f"),
    ("muted", "#dadada"),
    ("toggled", "#00000029"),
    ("hover_text", "#1f1f1f"),
    ("input", "#9c9c9c"),
    ("field", "#f5f5f5"),
    ("track", "#ebebeb"),
    ("accent", "#16a34a"),
    ("accent_dim", "#c4c4c4"),
    ("hilite", "#16a34a"),
    ("hover", "#d2d2d2"),
    ("text_disabled", "#858585"),
    ("popup", "#f5f5f5"),
    ("separator", "#bcbcbc"),
    ("trace", "#16a34a"),
    ("trace_bright", "#15803d"),
    ("point", "#1a1a1a"),
    ("frame", "#aeaeae"),
    ("view_field", "#f5f5f5"),
    ("lane", "#f5f5f5"),
    ("header", "#e1e1e1"),
    ("lane_alt", "#d9d9d9"),
    ("channel_divider", "#aeaeae"),
    ("grid", "#00000047"),
    ("grid_line", "#c8c8c8"),
    ("baseline", "#b0b0b0"),
    ("plate", "#f5f5f5b3"),
    ("focus", "#828282"),
    ("selection", "#3b82f6"),
    ("cursor", "#262626"),
    ("ruler_text", "#4d4d4d"),
    ("ruler_line", "#6e6e6e"),
    ("object_fill", "#cfe0f8"),
    ("object_edge", "#3b82f6"),
    ("port_strip", "#c4c4c4"),
    ("port", "#737373"),
    ("note_edge", "#14532d"),
    ("selected_fill", "#b8b8b8"),
    ("selected_edge", "#262626"),
    ("osc_markers", "#dcdcdc"),
    ("warn", "#e7000b"),
    ("success", "#16a34a"),
    ("warning", "#d97706"),
    ("destructive", "#e7000b"),
    ("meter_field", "#c2c2c2"),
    ("key_white", "#f5f5f5"),
    ("key_white_dim", "#eeeeee"),
    ("key_black", "#262626"),
    ("key_inactive", "#bcbcbc"),
    ("key_inactive_black", "#a1a1a1"),
    ("key_gap", "#8a8a8a"),
    ("key_label", "#6b6b6b"),
    ("key_label_dim", "#6b6b6b"),
    ("key_overview", "#dcdcdc"),
    ("key_overview_active", "#bcbcbc"),
    ("key_overview_black", "#5f5f5f"),
    ("series_1", "#16a34a"),
    ("groove", "#b2b2b2"),
    ("groove_fill", "#737373"),
    ("knob_edge", "#727272"),
    ("handle", "#16a34a"),
    ("knob", "#f5f5f5"),
    ("knob_mark", "#16a34a"),
    ("dial", "#727272"),
    ("dial_mark", "#f5f5f5"),
    ("cap", "#404040"),
    ("cap_line", "#f5f5f5"),
    ("mute", "#c2410c"),
    ("solo", "#facc15"),
    ("effects", "#7c3aed"),
    ("sends", "#0369a1"),
    ("trace_body", "#14532d9e"),
    ("trace_signal", "#c2410cf2"),
    ("trace_loudness", "#1d4ed8f2"),
    ("trace_guide", "#475569b3"),
    ("view_frame", "#86b39b"),
    ("frame_info", "#93b0cc"),
    ("frame_plot", "#a3b3c9"),
    ("playhead", "#c2410ce6"),
    ("box_fill", "#d9dce1"),
    ("box_text", "#171a1f"),
    ("value_fill", "#fde9b3"),
    ("cord", "#dc2626"),
    ("cord_control", "#2563eb"),
    ("cord_init", "#a16207"),
    ("live", "#b45309"),
    ("note_fill", "#15803d"),
    ("velocity", "#7e22ce"),
    ("voice_2", "#f28c268c"),
    ("voice_3", "#4ade808c"),
    ("voice_4", "#a855f78c"),
    ("flag", "#b45309"),
    ("trigger", "#a16207cc"),
    ("meter_low", "#147538"),
    ("meter_mid", "#965b06"),
    ("meter_high", "#c81e1e"),
    ("meter_clip", "#d00000"),
    ("key_pressed", "#16a34a"),
    ("key_pressed_black", "#22c55e"),
    ("series_2", "#b45309"),
    ("series_3", "#2563eb"),
    ("series_4", "#be185d"),
    ("shadow", "#00000038"),
    ("scrim", "#0000001a"),
];

/// **The roles that follow another**: what a hand takes a value by carries a
/// widget's function, so a table that names the accent alone colors it too.
const FOLLOWS: &[(&str, &str)] = &[
    ("handle", "accent"),
    ("knob_mark", "accent"),
    ("groove_fill", "accent_dim"),
];

impl Theme {
    /// **The light look**: neutrals from a light grey down, with the code's
    /// colors for a light ground ([`CODE_LIGHT`]).
    pub fn light() -> Self {
        let mut t = Self::dark();
        for (role, hex) in LIGHT {
            let set = parse_hex(hex).is_some_and(|c| t.set(role, c));
            debug_assert!(set, "the light look names {role} as {hex}");
        }
        for (role, color) in CODE_LIGHT {
            t.set(role, *color);
        }
        t
    }

    /// The look `name` names (`"dark"` or `"light"`).
    pub fn look(name: &str) -> Option<Self> {
        match name {
            "dark" => Some(Self::dark()),
            "light" => Some(Self::light()),
            _ => None,
        }
    }

    /// The series palette color for channel `ch`, cycled.
    pub fn series(&self, ch: usize) -> Color {
        [self.series_1, self.series_2, self.series_3, self.series_4][ch % 4]
    }

    /// Overlays `(role, "#rrggbb[aa]")` pairs onto this theme. Unknown roles
    /// and unparsable colors are skipped and reported back as warnings, so a
    /// stale theme file degrades to the default look, never to an error.
    ///
    /// **Code follows the ground.** A table that takes the background from
    /// dark to light, or back, and names none of the code's roles (its
    /// syntax and its marks), also puts their set for the new ground in them
    /// ([`CODE_LIGHT`]): a light theme reads its code without naming fourteen
    /// more colors, and one that names any of them keeps what it named.
    ///
    /// **A control follows the accent.** A table that names `accent` colors a
    /// slider's handle and a knob's mark with it, and one that names
    /// `accent_dim` a groove's fill, unless the table or one under it gave
    /// those a color of their own ([`FOLLOWS`]).
    ///
    /// The reserved key [`LOOK`] comes first, whatever its place: it puts
    /// the whole theme back to that look, and the roles named apply over it.
    pub fn overlay<'a, I>(&mut self, entries: I) -> Vec<String>
    where
        I: IntoIterator<Item = (&'a str, &'a str)>,
    {
        let entries: Vec<(&str, &str)> = entries.into_iter().collect();
        let mut warnings = Vec::new();
        for (_, name) in entries.iter().filter(|(role, _)| *role == LOOK) {
            match Self::look(name) {
                Some(look) => *self = look,
                None => warnings.push(format!("theme: unknown look '{name}'")),
            }
        }
        let was_light = self.is_light();
        let mut names_code = false;
        let names = |role: &str| entries.iter().any(|(r, _)| canonical(r) == role);
        let led: Vec<(&str, &str)> = FOLLOWS
            .iter()
            .filter(|(role, source)| names(source) && !names(role) && self.follows(role, source))
            .copied()
            .collect();
        for (role, hex) in entries.into_iter().filter(|(role, _)| *role != LOOK) {
            names_code |= CODE_LIGHT.iter().any(|(r, _)| *r == role);
            match parse_hex(hex) {
                Some(color) => {
                    if !self.set(role, color) {
                        warnings.push(format!("theme: unknown role '{role}'"));
                    }
                }
                None => warnings.push(format!("theme: bad color '{hex}' for role '{role}'")),
            }
        }
        for (role, source) in led {
            if let Some(color) = self.get(source) {
                self.set(role, color);
            }
        }
        let light = self.is_light();
        if light != was_light && !names_code {
            for (role, color) in if light { CODE_LIGHT } else { CODE_DARK } {
                self.set(role, *color);
            }
        }
        warnings
    }

    /// Whether `role` still says what `source` or a look gave it, so no table
    /// has given it a color of its own.
    fn follows(&self, role: &str, source: &str) -> bool {
        let now = self.get(role);
        now == self.get(source) || now == Self::dark().get(role) || now == Self::light().get(role)
    }

    /// Whether the theme's ground is light: a background nearer white than
    /// black.
    pub fn is_light(&self) -> bool {
        luminance(self.background) > 0.18
    }
}

impl Theme {
    /// Overlays a JSON object of `role: "#rrggbb[aa]"` pairs -- the `theme`
    /// prop's shape, the same table the TOML file carries. Non-string values
    /// are reported like bad colors.
    pub fn overlay_json(
        &mut self,
        table: &serde_json::Map<String, serde_json::Value>,
    ) -> Vec<String> {
        self.overlay(
            table
                .iter()
                .map(|(k, v)| (k.as_str(), v.as_str().unwrap_or(""))),
        )
    }

    /// The single `color` prop's theme: `base` with the roles that carry a
    /// widget's function re-seeded from one color -- the accent family
    /// (`accent`, its dim and lit forms), the trace pair, the first series
    /// color (so a multichannel view's cycle starts at the given color) and
    /// the placed-object pair (a clip's body). The quiet/lit forms derive by
    /// the same ratio the default theme uses, so one hex behaves like the
    /// default green does.
    pub fn accent_seeded(base: &Theme, color: Color) -> Theme {
        let mut t = base.clone();
        t.accent = color;
        t.handle = color;
        t.knob_mark = color;
        t.accent_dim = scale_rgb(color, 0.65);
        t.groove_fill = t.accent_dim;
        t.hilite = toward_white(color, 0.18);
        t.trace = color;
        t.trace_bright = toward_white(color, 0.10);
        t.series_1 = color;
        t.object_fill = scale_rgb(color, 0.45);
        t.object_edge = color;
        t
    }
}

impl Theme {
    /// **This theme as a widget out of the hand's reach draws through it**: the
    /// text in the disabled role, and the roles that carry a control's function
    /// taken halfway back to the field they sit on.
    ///
    /// Derived rather than declared part by part, for the reason a `color`
    /// prop is: a disabled control is the same drawing in quieter roles, so no
    /// element has a second picture of itself to keep in step.
    pub fn disabled(&self) -> Theme {
        let quiet = |c: Color| mix(c, self.field, 0.6);
        Theme {
            text: self.text_disabled,
            text_dim: self.text_disabled,
            label_dim: self.text_disabled,
            accent: quiet(self.accent),
            accent_dim: quiet(self.accent_dim),
            groove_fill: quiet(self.groove_fill),
            hilite: quiet(self.hilite),
            handle: quiet(self.handle),
            knob_mark: quiet(self.knob_mark),
            dial: quiet(self.dial),
            dial_mark: quiet(self.dial_mark),
            cap: quiet(self.cap),
            cap_line: quiet(self.cap_line),
            mute: quiet(self.mute),
            solo: quiet(self.solo),
            effects: quiet(self.effects),
            sends: quiet(self.sends),
            trace: quiet(self.trace),
            point: quiet(self.point),
            ..self.clone()
        }
    }
}

/// **What the hand does over a part that moves**: nothing, stands over it,
/// or holds it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Touch {
    #[default]
    Away,
    Over,
    Holds,
}

impl Theme {
    /// **`color` under the hand**: taken toward the text a quarter of the way
    /// while the pointer stands over what it draws and two fifths while a
    /// hand holds it, so it stands further off the ground in either look.
    pub fn touched(&self, color: Color, touch: Touch) -> Color {
        let far = match touch {
            Touch::Away => return color,
            Touch::Over => 0.25,
            Touch::Holds => 0.4,
        };
        let lit = mix(color, self.text, far);
        [lit[0], lit[1], lit[2], color[3]]
    }

    /// **A note's fill at `velocity`** (`0` to `1`): its ink over the ground
    /// it lies on, so a soft one is near the ground in either look, and never
    /// so near that it is not seen.
    pub fn note_at(&self, velocity: f32) -> Color {
        let fill = mix(self.lane, self.note_fill, velocity.clamp(0.15, 1.0));
        [fill[0], fill[1], fill[2], 1.0]
    }
}

impl Theme {
    /// **This theme as a picture shown where it is not edited draws
    /// through it**: its traces, every channel's, in the disabled text's
    /// grey. A group's row draws the samples it sums this way, the same
    /// view of each take as its box's, so a reader sees what goes into the
    /// sum and that it is edited on the tracks it comes from.
    pub fn greyed(&self) -> Theme {
        let grey = self.text_disabled;
        Theme {
            trace: grey,
            trace_bright: grey,
            series_1: grey,
            series_2: grey,
            series_3: grey,
            series_4: grey,
            ..self.clone()
        }
    }

    /// **The text color that reads on `fill`**: the theme's `text`, unless it
    /// is too close to the fill to read (a contrast under 4.5:1, the floor for
    /// text at a control's size) and the `background` reads better there.
    ///
    /// A fill that carries a state (a pressed button, a chosen option, a
    /// selected row) is an accent role, and a theme is free to make it light:
    /// light text on a light accent is a label nobody can read. So text over a
    /// fill asks here instead of naming `text`.
    pub fn text_on(&self, fill: Color) -> Color {
        let on_text = contrast(self.text, fill);
        let on_back = contrast(self.background, fill);
        if on_text >= 4.5 || on_text >= on_back {
            self.text
        } else {
            self.background
        }
    }
}

impl Theme {
    /// **The edge of a switch filled with `fill`**: the fill itself where it
    /// stands off the panel, and otherwise the fill taken toward the text
    /// until it does -- a yellow on a white ground is seen by its edge.
    pub fn edge_of(&self, fill: Color) -> Color {
        (0..=8)
            .map(|k| mix(fill, self.text, k as f32 * 0.1))
            .find(|edge| contrast(*edge, self.panel) >= 3.0)
            .unwrap_or(self.text)
    }
}

/// The relative luminance of an sRGB colour (alpha ignored).
fn luminance(c: Color) -> f32 {
    let lin = |v: f32| {
        if v <= 0.040_45 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * lin(c[0]) + 0.7152 * lin(c[1]) + 0.0722 * lin(c[2])
}

/// The contrast ratio of two colours, from 1 (the same) to 21.
fn contrast(a: Color, b: Color) -> f32 {
    let (la, lb) = (luminance(a), luminance(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

/// `a` taken `k` of the way toward `b`, alpha included.
fn mix(a: Color, b: Color, k: f32) -> Color {
    [
        a[0] + (b[0] - a[0]) * k,
        a[1] + (b[1] - a[1]) * k,
        a[2] + (b[2] - a[2]) * k,
        a[3] + (b[3] - a[3]) * k,
    ]
}

/// `color` with its rgb scaled by `k` (alpha kept) -- the dim derivation.
fn scale_rgb(c: Color, k: f32) -> Color {
    [c[0] * k, c[1] * k, c[2] * k, c[3]]
}

/// `color` mixed `k` of the way toward white (alpha kept) -- the lit derivation.
fn toward_white(c: Color, k: f32) -> Color {
    [
        c[0] + (1.0 - c[0]) * k,
        c[1] + (1.0 - c[1]) * k,
        c[2] + (1.0 - c[2]) * k,
        c[3],
    ]
}

/// Parses `"#rrggbb"` / `"#rrggbbaa"` (the `#` optional) into a [`Color`].
pub fn parse_hex(s: &str) -> Option<Color> {
    let hex = s.strip_prefix('#').unwrap_or(s);
    if !matches!(hex.len(), 6 | 8) || !hex.is_ascii() {
        return None;
    }
    let byte = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok();
    let (r, g, b) = (byte(0)?, byte(2)?, byte(4)?);
    let a = if hex.len() == 8 { byte(6)? } else { 255 };
    Some([
        r as f32 / 255.0,
        g as f32 / 255.0,
        b as f32 / 255.0,
        a as f32 / 255.0,
    ])
}

/// **A color as a script names it**: one of its own, or a theme's role, which
/// follows the theme it is drawn in.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Tint {
    Rgba(Color),
    Role(&'static str),
}

impl Tint {
    /// `#rrggbb[aa]`, or the name of a role; `None` for anything else.
    pub fn parse(text: &str) -> Option<Self> {
        let name = canonical(text);
        let role = Theme::NAMES.iter().find(|role| **role == name);
        role.map(|role| Tint::Role(role))
            .or_else(|| parse_hex(text).map(Tint::Rgba))
    }

    /// The color, under `theme`.
    pub fn on(self, theme: &Theme) -> Color {
        match self {
            Tint::Rgba(color) => color,
            Tint::Role(role) => theme.get(role).unwrap_or(theme.accent),
        }
    }
}

/// Formats a [`Color`] back to `"#rrggbb"` or `"#rrggbbaa"`.
pub fn to_hex(c: Color) -> String {
    let b = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    if c[3] >= 1.0 {
        format!("#{:02x}{:02x}{:02x}", b(c[0]), b(c[1]), b(c[2]))
    } else {
        format!(
            "#{:02x}{:02x}{:02x}{:02x}",
            b(c[0]),
            b(c[1]),
            b(c[2]),
            b(c[3])
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tint_is_a_color_or_a_role() {
        let theme = Theme::light();
        assert_eq!(Tint::parse("accent").unwrap().on(&theme), theme.accent);
        assert_eq!(Tint::parse("ring").unwrap().on(&theme), theme.focus);
        assert_eq!(
            Tint::parse("#ff0000").unwrap().on(&theme),
            [1.0, 0.0, 0.0, 1.0]
        );
        assert_eq!(Tint::parse("mauve"), None);
    }

    #[test]
    fn code_follows_the_ground_unless_a_table_names_its_colors() {
        let light = |role: &str| CODE_LIGHT.iter().find(|(r, _)| *r == role).unwrap().1;
        let mut t = Theme::default();
        assert!(!t.is_light());
        t.overlay([("background", "#ffffff")]);
        assert!(t.is_light());
        assert_eq!(t.syntax_keyword, light("syntax_keyword"));
        assert_eq!(t.syntax_comment, light("syntax_comment"));
        assert_eq!(t.find_match, light("find_match"));
        // a second light table changes nothing it does not name
        t.overlay([("text", "#000000")]);
        assert_eq!(t.syntax_keyword, light("syntax_keyword"));
        // back to dark, the defaults
        t.overlay([("background", "#101010")]);
        assert_eq!(t.syntax_keyword, Theme::default().syntax_keyword);
        assert_eq!(t.find_match, Theme::default().find_match);
        // a table that names one keeps what it named and changes no other
        t.overlay([("background", "#ffffff"), ("syntax_string", "#112233")]);
        assert_eq!(t.syntax_string, parse_hex("#112233").unwrap());
        assert_eq!(t.syntax_keyword, Theme::default().syntax_keyword);
    }

    /// The two grounds name the same roles, every one a role, and the dark
    /// one is the defaults.
    #[test]
    fn the_code_sets_name_the_same_roles() {
        fn names(set: &[(&'static str, Color)]) -> Vec<&'static str> {
            set.iter().map(|(r, _)| *r).collect()
        }
        assert_eq!(names(CODE_LIGHT), names(CODE_DARK));
        let t = Theme::default();
        for (role, color) in CODE_DARK {
            assert_eq!(t.get(role), Some(*color), "{role}");
        }
    }

    #[test]
    fn text_on_a_light_fill_turns_dark_and_on_a_dark_one_stays_light() {
        let t = Theme::default();
        assert_eq!(t.text_on(t.background), t.text);
        assert_eq!(
            t.text_on([1.0, 0.85, 0.55, 1.0]),
            t.background,
            "light amber"
        );
        assert_eq!(t.text_on(t.accent_dim), t.text);
    }

    /// The measured body is translucent, so one of the envelope's own color
    /// disappears over it at any alpha: it has to be another ink, lighter in
    /// the dark look and darker in the light one.
    #[test]
    fn the_measured_body_reads_over_the_envelope_in_both_looks() {
        for t in [Theme::dark(), Theme::light()] {
            let body = t.trace_body;
            for ch in 0..4 {
                let under = t.series(ch);
                let shift = (0..3)
                    .map(|i| ((body[i] - under[i]) * body[3]).abs())
                    .fold(0.0, f32::max);
                assert!(shift > 0.15, "channel {ch}: {shift}");
            }
        }
    }

    /// **A table that names the accent alone colors the controls**, in either
    /// look and over another table, and one that gave them a color keeps it.
    #[test]
    fn a_control_follows_the_accent_until_it_is_given_a_color() {
        for look in ["dark", "light"] {
            let mut t = Theme::look(look).unwrap();
            t.overlay([("accent", "#e08840"), ("accent_dim", "#8a5428")]);
            assert_eq!((t.handle, t.knob_mark), (t.accent, t.accent), "{look}");
            assert_eq!(t.groove_fill, t.accent_dim, "{look}");
            t.overlay([("accent", "#4090e0")]);
            assert_eq!(t.handle, t.accent, "{look}, a table over another");
            t.overlay([("handle", "#ffffff"), ("accent", "#ff0000")]);
            assert_eq!(t.handle, [1.0; 4], "{look}, a color of its own");
            t.overlay([("accent", "#00ff00")]);
            assert_eq!(t.handle, [1.0; 4], "{look}, kept under another accent");
            assert_eq!(t.knob_mark, t.accent, "{look}");
        }
    }

    /// **The light look says every role**, so none is the dark one's by
    /// omission: a role added with no light value fails here.
    #[test]
    fn the_light_look_names_every_role() {
        let named: Vec<&str> = LIGHT
            .iter()
            .map(|(role, _)| *role)
            .chain(CODE_LIGHT.iter().map(|(role, _)| *role))
            .collect();
        let missing: Vec<&&str> = Theme::NAMES
            .iter()
            .filter(|role| !named.contains(role))
            .collect();
        assert!(missing.is_empty(), "no light value: {missing:?}");
    }

    /// **What is drawn to be read stands 3:1 off its ground**, in both looks:
    /// the floor for a graphic (WCAG 1.4.11), a translucent ink measured as it
    /// falls on the ground.
    #[test]
    fn every_ink_of_a_picture_reads_on_its_ground_in_both_looks() {
        const INKS: &[(&str, &[&str])] = &[
            (
                "view_field",
                &[
                    "trace",
                    "trace_bright",
                    "trace_signal",
                    "trace_loudness",
                    "playhead",
                    "cursor",
                    "point",
                    "trigger",
                    "series_1",
                    "series_2",
                    "series_3",
                    "series_4",
                ],
            ),
            ("lane", &["note_fill", "note_edge", "playhead", "velocity"]),
            (
                "background",
                &[
                    "cord",
                    "cord_control",
                    "cord_init",
                    "live",
                    "accent",
                    "handle",
                ],
            ),
            ("osc_markers", &["flag"]),
            (
                "meter_field",
                &["meter_low", "meter_mid", "meter_high", "meter_clip"],
            ),
            (
                "panel",
                &["ruler_text", "text_dim", "label_dim", "cap", "mute"],
            ),
            ("knob", &["knob_mark"]),
            ("dial", &["dial_mark"]),
            ("cap", &["cap_line"]),
            ("key_white", &["key_pressed"]),
            ("key_black", &["key_pressed_black"]),
            ("box_fill", &["box_text"]),
            ("value_fill", &["box_text"]),
        ];
        let mut faint = Vec::new();
        for (look, t) in [("dark", Theme::dark()), ("light", Theme::light())] {
            for (ground, inks) in INKS {
                let under = t.get(ground).expect("a role");
                for ink in *inks {
                    let c = over(t.get(ink).expect("a role"), under);
                    let ratio = contrast(c, under);
                    if ratio < 3.0 {
                        faint.push(format!("{look}: {ink} on {ground} {ratio:.2}"));
                    }
                }
            }
        }
        assert!(faint.is_empty(), "{faint:#?}");
    }

    #[test]
    fn hex_round_trips() {
        for hex in ["#000000", "#ffffff", "#4dc78c", "#8cbff2bf"] {
            assert_eq!(to_hex(parse_hex(hex).unwrap()), hex);
        }
        assert_eq!(parse_hex("4dc78c"), parse_hex("#4dc78c"));
    }

    #[test]
    fn hex_rejects_malformed() {
        for bad in ["", "#fff", "#12345", "#1234567", "#gggggg", "#123456789"] {
            assert!(parse_hex(bad).is_none(), "{bad:?} should not parse");
        }
    }

    #[test]
    fn partial_overlay_keeps_the_rest() {
        let mut theme = Theme::default();
        let warnings = theme.overlay([("accent", "#ff0000")]);
        assert!(warnings.is_empty());
        assert_eq!(theme.accent, [1.0, 0.0, 0.0, 1.0]);
        assert_eq!(
            theme.text,
            Theme::default().text,
            "unlisted roles keep the default"
        );
    }

    /// **A line between groups reads as well in either look**: laid over its
    /// ground it is a grey, and the two contrasts are about the same.
    #[test]
    fn the_separator_over_its_ground_is_a_grey_in_both_looks() {
        let [dark, light] = [Theme::dark(), Theme::light()].map(|t| {
            let shown = over(t.separator, t.background);
            assert_eq!(shown[3], 1.0);
            contrast(shown, t.background)
        });
        assert!(
            dark > 1.5 && (dark - light).abs() < 0.2,
            "{dark} vs {light}"
        );
    }

    /// **Neighbouring grounds are told apart, and none is black or white**:
    /// the greys that stand beside each other keep a step between them in
    /// both looks, a menu is on its bar's ground, and the deepest ground of
    /// the dark look and the lightest of the light one are greys.
    #[test]
    fn neighbouring_grounds_are_told_apart_and_none_is_an_extreme() {
        const PAIRS: &[(&str, &str)] = &[
            ("background", "panel"),
            ("lane", "lane_alt"),
            ("header", "track"),
            ("panel", "meter_field"),
            ("panel", "groove"),
            ("popup", "hover"),
            ("panel", "selected_fill"),
            ("key_overview", "key_overview_active"),
        ];
        const GROUNDS: &[&str] = &[
            "background",
            "panel",
            "popup",
            "card",
            "field",
            "track",
            "groove",
            "knob",
            "view_field",
            "lane",
            "lane_alt",
            "osc_markers",
            "meter_field",
            "key_black",
            "key_gap",
            "key_overview",
            "key_overview_black",
        ];
        for (look, t) in [("dark", Theme::dark()), ("light", Theme::light())] {
            let at = |role: &str| t.get(role).expect("a role");
            for (a, b) in PAIRS {
                let ratio = contrast(at(a), at(b));
                assert!(ratio > 1.07, "{look}: {a} beside {b} {ratio:.2}");
            }
        }
        let dark = Theme::dark();
        assert_eq!(dark.popup, dark.secondary);
        for role in GROUNDS {
            let c = dark.get(role).expect("a role");
            assert!(c[0] >= 0.125, "{role} is black: {c:?}");
            let c = Theme::light().get(role).expect("a role");
            assert!(c[0] <= 0.965, "{role} is white: {c:?}");
        }
    }

    #[test]
    fn overlay_warns_and_continues() {
        let mut theme = Theme::default();
        let warnings = theme.overlay([
            ("no_such_role", "#112233"),
            ("text", "nonsense"),
            ("field", "#101010"),
        ]);
        assert_eq!(warnings.len(), 2);
        assert_eq!(
            theme.text,
            Theme::default().text,
            "a bad color leaves the role"
        );
        assert_eq!(
            theme.field,
            parse_hex("#101010").unwrap(),
            "later entries still apply"
        );
    }

    #[test]
    fn every_name_sets_and_gets() {
        let mut theme = Theme::default();
        for name in Theme::NAMES {
            assert!(theme.get(name).is_some());
            assert!(theme.set(name, [0.1, 0.2, 0.3, 1.0]));
        }
    }

    #[test]
    fn series_cycles() {
        let theme = Theme::default();
        assert_eq!(theme.series(0), theme.series_1);
        assert_eq!(theme.series(5), theme.series_2);
    }

    #[test]
    fn with_alpha_multiplies() {
        assert_eq!(with_alpha([0.2, 0.4, 0.6, 0.5], 0.5), [0.2, 0.4, 0.6, 0.25]);
    }

    #[test]
    fn accent_seeded_recolors_the_function_roles_only() {
        let base = Theme::default();
        let red = [1.0, 0.0, 0.0, 1.0];
        let t = Theme::accent_seeded(&base, red);
        assert_eq!(t.accent, red);
        assert_eq!(t.trace, red);
        assert_eq!(t.series_1, red, "the series cycle re-seeds at the color");
        assert_eq!(t.object_edge, red);
        assert!(
            t.accent_dim[0] < 1.0 && t.accent_dim[0] > 0.0,
            "dim derives"
        );
        assert!(t.hilite[1] > 0.0, "lit derives toward white");
        assert_eq!(t.text, base.text, "non-function roles keep the base");
        assert_eq!(t.series_2, base.series_2, "the rest of the cycle stands");
    }

    #[test]
    fn overlay_json_reads_the_prop_shape() {
        let mut t = Theme::default();
        let table: serde_json::Map<String, serde_json::Value> =
            serde_json::from_str(r##"{"accent": "#ff0000", "panel": 3}"##).unwrap();
        let warnings = t.overlay_json(&table);
        assert_eq!(t.accent, [1.0, 0.0, 0.0, 1.0]);
        assert_eq!(
            warnings.len(),
            1,
            "a non-string value warns like a bad color"
        );
    }

    /// **Two looks, picked by a key that comes first**: a table that says
    /// `look` is laid over that look whatever its order, the light one is
    /// its own neutrals with the code on a light ground, and an
    /// unknown look warns and changes nothing.
    #[test]
    fn a_look_is_picked_before_the_roles_a_table_names() {
        let light = Theme::light();
        assert!(light.is_light() && !Theme::dark().is_light());
        assert_eq!(light.background, Theme::light().background);
        assert_eq!(light.text, Theme::light().text);
        let code = |role: &str| CODE_LIGHT.iter().find(|(r, _)| *r == role).unwrap().1;
        assert_eq!(light.syntax_keyword, code("syntax_keyword"));

        let mut t = Theme::default();
        let warnings = t.overlay([("selection", "#112233"), ("look", "light")]);
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(
            t.selection,
            parse_hex("#112233").unwrap(),
            "the role over the look"
        );
        assert_eq!(t.background, light.background);
        // back to dark: every role of the light one is gone
        t.overlay([("look", "dark")]);
        assert_eq!(t, Theme::dark());
        assert_eq!(t.overlay([("look", "sepia")]).len(), 1);
        assert_eq!(t, Theme::dark());
    }

    /// **The specification's names reach the host's roles**, both ways, and
    /// its `accent` is not one of them.
    #[test]
    fn the_specification_names_its_roles() {
        let mut t = Theme::default();
        assert!(
            t.overlay([("foreground", "#010203"), ("border", "#040506")])
                .is_empty()
        );
        assert_eq!(t.text, parse_hex("#010203").unwrap());
        assert_eq!(t.get("border"), Some(t.separator));
        assert_eq!(t.get("muted_foreground"), Some(t.text_dim));
        for (alias, role) in ALIASES {
            assert!(Theme::NAMES.contains(role), "{alias} names {role}");
            assert!(
                !Theme::NAMES.contains(alias),
                "{alias} is a role of its own"
            );
        }
        assert_eq!(t.get("accent"), Some(t.accent), "the host's own accent");
    }
}
