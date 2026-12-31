//! **The window's actions as they read now**: what each verb addresses,
//! whether it is available and why not, as a menu, a key and a script read
//! it.

use super::*;

impl AudioEditor {
    /// **The window's actions as they read now**, by verb: what each
    /// addresses, whether it is available and why not, a switch's state and a
    /// choice's alternative in force. `undo`/`redo` and `pending` are the
    /// focused file's, which the editing context supplies.
    pub(crate) fn actions(
        &self,
        member: u32,
        server: ServerInstance,
        undo: bool,
        redo: bool,
        pending: bool,
        playing: bool,
    ) -> BTreeMap<&'static str, ActionState> {
        let view = &self.file.presentation;
        let views = match view.views {
            Views::Waveform => "view_wave",
            Views::Spectrogram => "view_spectrogram",
            Views::Stacked => "view_both",
        };
        let selected = view.selection.is_some_and(|(a, b)| b > a);
        let document = ActionTarget::Document {
            member,
            object: self.focused_file(),
        };
        // The window's verbs a take has no meaning for: a take has no grid,
        // and its spans are not boxes to split, join or quantize. With no
        // reading the host neither performs them nor lists their keys.
        const NOT_A_TAKE_S: &[&str] = &["split", "join", "quantize", "snap", crate::grid::LINES];
        verbs::WINDOW
            .iter()
            .chain(verbs::AUDIO)
            .filter(|verb| {
                !NOT_A_TAKE_S.contains(&verb.name) && crate::grid::of_verb(verb.name).is_none()
            })
            .map(|verb| {
                let name = verb.name;
                let window = is_window_s(name);
                let target = if window {
                    ActionTarget::Window
                } else {
                    document.clone()
                };
                let mut state = ActionState::new(verb, target);
                state.value = match verb.group {
                    Some("views") => Some(views.into()),
                    Some("tool") => Some(self.spectral().verb().into()),
                    _ => None,
                };
                state.checked = match name {
                    _ if crate::panels::entry_of(name).is_some() => {
                        crate::panels::checked(self, name)
                    }
                    "loop" => Some(view.looping),
                    "next_view" => {
                        state.icon = Some(self.view_icon().into());
                        None
                    }
                    "view_rms" => Some(view.rms),
                    crate::overview::VERB => Some(self.window_state.overview),
                    "envelope" => Some(self.envelope_panel()),
                    "hear_process" => Some(self.hearing()),
                    "hear_region" => Some(self.hearing_region()),
                    _ if crate::follow::Follow::of_verb(name).is_some() => {
                        self.window_state.follow.chosen_by(name)
                    }
                    _ if crate::ruler::ValueUnit::of_verb(name).is_some() => {
                        self.window_state.value_unit.chosen_by(name)
                    }
                    _ if crate::ruler::scale_of_verb(name).is_some() => {
                        crate::ruler::scale_of_verb(name).map(|s| s == self.spectrogram().scale)
                    }
                    _ if crate::ruler::Unit::of_verb(name).is_some() => {
                        self.window_state.ruler_unit.chosen_by(name)
                    }
                    _ => state.value.as_deref().map(|on| on == name),
                };
                if !window && !self.open_files.open {
                    state.refuse("no file is open");
                }
                match name {
                    super::files::CLOSE_UNCHANGED_VERB if self.unchanged_files().is_empty() => {
                        state.refuse(super::files::NONE_UNCHANGED);
                    }
                    "undo" if !undo => state.refuse("the file in focus has nothing to undo"),
                    "redo" if !redo => state.refuse("the file in focus has nothing to redo"),
                    clausters_document::history::GO_TO_STATE if !undo && !redo => {
                        state.refuse("the file in focus has no history");
                    }
                    "envelope" if self.window_state.envelope_widget.is_none() => {
                        state.refuse("this window has no envelope body");
                    }
                    "ruler_beats" => state.refuse(super::NO_BEATS),
                    "view_rms" if !view.layers.shows("peak") => {
                        state.refuse("no waveform is shown");
                    }
                    "apply" => {
                        if let Err(why) = self.apply_command() {
                            state.refuse(&why);
                        }
                    }
                    "hear_process" | "reset_process" | "cancel_process"
                        if self.in_hand().is_none() =>
                    {
                        state.refuse(super::in_hand::NONE);
                    }
                    "measure_region" if self.region_or_time().is_none() => {
                        state.refuse(super::region::NOTHING_TO_MEASURE);
                    }
                    "swap_channels" if self.file.channels != 2 => {
                        state.refuse(super::channels::NOT_STEREO);
                    }
                    "to_mono" if self.file.channels < 2 => {
                        state.refuse(super::channels::MONO);
                    }
                    "channel_matrix" if dialogs::matrix_of(self.file.channels).is_none() => {
                        state.refuse(super::channels::TOO_WIDE);
                    }
                    "hear_region" if !self.hearable() => {
                        state.refuse(super::region::NO_REGION);
                    }
                    _ => {}
                }
                // Work on the file in focus holds back what would edit, save or
                // close it; what only looks at it stays available.
                if matches!(
                    name,
                    "undo"
                        | "redo"
                        | clausters_document::history::GO_TO_STATE
                        | "cut"
                        | "paste"
                        | "mix"
                        | "delete"
                        | "save"
                        | "save_as"
                        | "close_file"
                        | "apply"
                        | "reset_process"
                        | "cancel_process"
                        | "gain"
                        | "normalize"
                        | "reverse"
                        | "swap_channels"
                        | "to_mono"
                        | "channel_matrix"
                        | "resample"
                        | "convert_bit_depth"
                ) || name.starts_with("spectral_")
                {
                    state.pending = pending;
                    if pending {
                        state.refuse("the file has pending work");
                    }
                }
                // A file is not edited while it plays; an Apply stops it.
                if playing && edits_contents(name) && name != "apply" {
                    state.refuse(PLAYING);
                }
                // Last: an empty selection is the one objection a host reads
                // for itself, so it must not hide another.
                if let Some(why) = self.banded(name) {
                    state.refuse(why);
                }
                let over_a_selection = matches!(
                    name,
                    "cut" | "copy" | "delete" | "gain" | "normalize" | "reverse"
                ) || name.starts_with("spectral_")
                    || (name == "apply" && self.in_hand() == Some(InHand::Effects));
                if over_a_selection && !selected {
                    state.refuse_unselected();
                }
                if matches!(name, "paste" | "mix") {
                    state.paste = Some(PasteTarget::Samples {
                        channels: self.edited_width(),
                        rate: self.file.rate,
                        connection: server.connection,
                        generation: server.generation,
                    });
                }
                (name, state)
            })
            .collect()
    }

    /// **The entries that name a channel, as they read now** (`fold_channel:2`),
    /// beside [`actions`](Self::actions): checked where the channel is chosen
    /// for the edits, folded, or the one shown.
    pub(crate) fn channel_actions(&self, member: u32) -> BTreeMap<String, ActionState> {
        let channels = self.file.channels;
        let verb = verbs::find(verbs::AUDIO, "edit_all_channels");
        let Some(verb) = verb.filter(|_| self.open_files.open && channels > 1) else {
            return BTreeMap::new();
        };
        let folded = &self.file.presentation.folded;
        let chosen = self.chosen();
        let state = |checked: bool| ActionState {
            kind: verbs::ActionKind::Toggle,
            checked: Some(checked),
            ..ActionState::new(
                &verb,
                ActionTarget::Document {
                    member,
                    object: self.focused_file(),
                },
            )
        };
        (0..channels)
            .flat_map(|c| {
                let edited = chosen.as_ref().is_some_and(|chosen| chosen.contains(&c));
                let alone = !folded.contains(&c) && folded.len() as u32 == channels - 1;
                [
                    (format!("edit_channel:{c}"), state(edited)),
                    (format!("fold_channel:{c}"), state(folded.contains(&c))),
                    (format!("solo_channel:{c}"), state(alone)),
                ]
            })
            .chain([("edit_all_channels".to_string(), state(chosen.is_none()))])
            .collect()
    }

    /// **The entries of the brush's menu, as they read now**: the width it has
    /// is checked.
    pub(crate) fn brush_actions(&self, member: u32) -> BTreeMap<String, ActionState> {
        let verb = verbs::find(verbs::AUDIO, "tool_brush");
        let target = || ActionTarget::Document {
            member,
            object: self.focused_file(),
        };
        let sizes = verb.map(|verb| {
            let sizes = self.window_state.spectral.brush_sizes();
            sizes.map(move |(name, on)| {
                let state = ActionState {
                    checked: Some(on),
                    group: Some("brush_size".into()),
                    ..ActionState::new(&verb, target())
                };
                (name, state)
            })
        });
        sizes.into_iter().flatten().collect()
    }
}
