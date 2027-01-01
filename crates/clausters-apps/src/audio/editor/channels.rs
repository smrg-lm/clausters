//! Which channels of the take are folded -- the reader's view of a stack too
//! tall to read whole -- and **which ones an edit acts on**: both held here so
//! a menu, a key, a hand and a script ask one state.
//!
//! # An edit of chosen channels is the edit, over fewer channels
//!
//! A copy, a paste, a mix, a reverse, a process and the gain curve read the
//! take through [`AudioEditor::edited_list`], which is as wide as the channels
//! chosen, and are written as they would be over a take of that width. What
//! they made then goes over those channels and no others
//! ([`AudioEditor::put_over`]): a render of the span, the chosen channels read
//! from what was made and the rest from the list, spliced in as every edit's
//! render is. So a take stays one list of parts, each over one file, and its
//! channels never come apart in time.

//!
//! # The take's own channels
//!
//! Another order, fewer or more ([`AudioEditor::remix`]) is an edit of the
//! whole take by one matrix. Where each channel is one there was, nothing is
//! rendered: the parts read their files' channels in the new order. Where one
//! is a mix, the take is rendered. How many it is goes with the list
//! (`parts::Take::channels`), so an undo gives back the channels there were.

use clausters_core::dsp::channel_matrix::ChannelMatrix;
use clausters_core::graphs::audio_editor::MAX_CHANNELS;
use clausters_document::multitrack::Matrix;

use super::*;

/// Why a take that is not stereo has no two channels to swap.
pub(super) const NOT_STEREO: &str =
    "only a stereo take has a left and a right: the channel matrix orders any other's";
/// Why a mono take is not made one.
pub(super) const MONO: &str = "the take is mono already";
/// Why the window has no matrix for a take: it is wider than one.
pub(super) const TOO_WIDE: &str =
    "the channel matrix has room for 16 channels: a script's orders those of a wider take";

impl AudioFileState {
    /// **`contents` held in place of what was**, which it answers: as many
    /// channels as they say, the ones folded and chosen still its own; at the
    /// rate and in the depth they say ([`super::format`]).
    pub(super) fn hold(&mut self, contents: parts::Take) -> parts::Take {
        let channels = contents.channels.unwrap_or(self.opened_channels);
        if channels != self.channels {
            self.channels = channels;
            self.presentation.folded.clear();
            self.presentation.edited.clear();
        }
        self.hold_format(&contents);
        std::mem::replace(&mut self.contents, contents)
    }
}

impl AudioEditor {
    /// The folded channels, in order.
    pub fn folded(&self) -> Vec<u32> {
        self.file.presentation.folded.iter().copied().collect()
    }

    /// What the take's pictures are corrected with: its folded channels.
    fn folded_corrections(&self) -> Vec<Correction> {
        self.pictures()
            .map(|widget| Correction {
                widget: i64::from(widget),
                props: json!({ "folded": self.folded() }),
            })
            .collect()
    }

    /// The channel a request names, or why it names none of the take's.
    fn channel_of(&self, channel: Option<u64>) -> Result<u32, String> {
        match channel {
            Some(c) if c < u64::from(self.file.channels) => Ok(c as u32),
            Some(c) => Err(format!(
                "channel {c} is not one of the take's {} channels",
                self.file.channels
            )),
            None => Err("a channel is named by its index, from 0".into()),
        }
    }

    /// **The channels an edit acts on**, in order, or `None` for the whole
    /// take.
    pub(super) fn chosen(&self) -> Option<Vec<u32>> {
        self.file.chosen()
    }

    /// What the history adds to the name of an edit of the channels chosen;
    /// nothing where the edit is of every one.
    pub(super) fn on_channels(&self) -> String {
        match self.chosen().as_deref() {
            None => String::new(),
            Some([one]) => format!(" on channel {}", one + 1),
            Some(many) => {
                let many: Vec<String> = many.iter().map(|c| (c + 1).to_string()).collect();
                format!(" on channels {}", many.join(", "))
            }
        }
    }

    /// **The channels an edit acts on**, every one of them when none was
    /// chosen.
    pub fn edited_channels(&self) -> Vec<u32> {
        self.chosen()
            .unwrap_or_else(|| (0..self.file.channels).collect())
    }

    /// How wide what an edit acts on is.
    pub(super) fn edited_width(&self) -> u32 {
        self.chosen()
            .map_or(self.file.channels, |chosen| chosen.len() as u32)
    }

    /// `tree`, of the take's width, narrowed to the channels chosen.
    pub(super) fn of_chosen(&self, tree: parts::Tree) -> parts::Tree {
        match self.chosen() {
            Some(chosen) => {
                let route: Vec<i32> = chosen.iter().map(|c| *c as i32).collect();
                self.routed(&tree, self.file.channels, &route)
            }
            None => tree,
        }
    }

    /// **What an edit of the span `from..to` reads**: the take there, as wide
    /// as the channels chosen.
    pub(super) fn edited_list(&self, from: u64, to: u64) -> Result<renders::List, String> {
        let mut list = self.render_list(from, to)?;
        if let Some(chosen) = self.chosen() {
            list = list.narrowed(&chosen);
        }
        Ok(list)
    }

    /// **What an edit made, put over `frames` of the take from `start`**:
    /// `made`, as wide as the channels chosen, in place of what they held.
    /// With every channel in it that is a splice of the list; over some, it
    /// is a render of the span more, which `steps` gains. Answers the list
    /// after it. A block that runs past the take makes it longer.
    pub(super) fn put_over(
        &mut self,
        start: u64,
        frames: u64,
        made: parts::Tree,
        verb: &str,
        steps: &mut Vec<Step>,
    ) -> Result<parts::Tree, String> {
        let put = match self.chosen() {
            None => made,
            Some(chosen) => {
                let over = self.render_list(start, (start + frames).min(self.length()))?;
                let block = sources::list(
                    &made.to_vec(),
                    &self.file.sources,
                    chosen.len() as u32,
                    self.file.rate,
                );
                let out = self.render_output("channels", verb)?;
                steps.push(renders::over_channels(&over, &chosen, &block, frames, &out));
                let id = self.rendered(&out, frames, self.file.rate);
                self.tree_of(&[part(id, 0, frames)])
            }
        };
        let end = (start + frames).min(self.length());
        let list = &self.file.contents.parts;
        Ok(list.replace(start, end, &put, &self.rates_of())?)
    }

    /// What the take's pictures are corrected with: the channels chosen.
    fn chosen_corrections(&self) -> Vec<Correction> {
        self.pictures()
            .map(|widget| Correction {
                widget: i64::from(widget),
                props: json!({ "edited": self.chosen().unwrap_or_default() }),
            })
            .collect()
    }

    /// **The channels an edit acts on, set** (`[0, 2]`): every one of them
    /// for none, for null and for the whole take named.
    pub(super) fn edit_channels(&mut self, channels: &Value) -> (Option<String>, Vec<Correction>) {
        let mut named = BTreeSet::new();
        for channel in channels.as_array().into_iter().flatten() {
            match self.channel_of(channel.as_u64()) {
                Ok(c) => named.insert(c),
                Err(why) => return (Some(why), Vec::new()),
            };
        }
        self.choose(named);
        (None, self.chosen_corrections())
    }

    /// **`channel` chosen by a hand**: alone, or -- it being alone already --
    /// the whole take again; `beside` the ones chosen, or taken from them.
    pub(super) fn edit_channel(
        &mut self,
        channel: Option<u64>,
        beside: bool,
    ) -> (Option<String>, Vec<Correction>) {
        let channel = match self.channel_of(channel) {
            Ok(c) => c,
            Err(why) => return (Some(why), Vec::new()),
        };
        let mut chosen: BTreeSet<u32> = self.edited_channels().into_iter().collect();
        if beside {
            // the last one chosen stays: an edit acts on something
            if !chosen.remove(&channel) || chosen.is_empty() {
                chosen.insert(channel);
            }
        } else if chosen.len() == 1 && chosen.contains(&channel) {
            chosen.clear();
        } else {
            chosen = BTreeSet::from([channel]);
        }
        self.choose(chosen);
        (None, self.chosen_corrections())
    }

    /// Keeps `channels` as the ones chosen; all of them are none.
    fn choose(&mut self, mut channels: BTreeSet<u32>) {
        if channels.len() as u32 == self.file.channels {
            channels.clear();
        }
        self.file.presentation.edited = channels;
    }

    /// **Folds `channel` to a strip, or unfolds it** when it is folded.
    pub(super) fn fold_channel(
        &mut self,
        channel: Option<u64>,
    ) -> (Option<String>, Vec<Correction>) {
        match self.channel_of(channel) {
            Ok(c) => {
                if !self.file.presentation.folded.remove(&c) {
                    self.file.presentation.folded.insert(c);
                }
                (None, self.folded_corrections())
            }
            Err(why) => (Some(why), Vec::new()),
        }
    }

    /// **Unfolds `channel`**, a press on its strip's name.
    pub(super) fn unfold_channel(
        &mut self,
        channel: Option<u64>,
    ) -> (Option<String>, Vec<Correction>) {
        match self.channel_of(channel) {
            Ok(c) => {
                self.file.presentation.folded.remove(&c);
                (None, self.folded_corrections())
            }
            Err(why) => (Some(why), Vec::new()),
        }
    }

    /// **Shows `channel` alone**: every other channel folded.
    pub(super) fn solo_channel(
        &mut self,
        channel: Option<u64>,
    ) -> (Option<String>, Vec<Correction>) {
        match self.channel_of(channel) {
            Ok(c) => {
                self.file.presentation.folded =
                    (0..self.file.channels).filter(|o| *o != c).collect();
                (None, self.folded_corrections())
            }
            Err(why) => (Some(why), Vec::new()),
        }
    }

    /// **Unfolds every channel.**
    pub(super) fn show_all_channels(&mut self) -> (Option<String>, Vec<Correction>) {
        self.file.presentation.folded.clear();
        (None, self.folded_corrections())
    }

    /// **The take made of its channels by a matrix**: `swap_channels`, a stereo
    /// one's two; `to_mono`, all of them averaged into one; `channel_matrix`,
    /// `values`' first. One entry of the history, the whole take whatever is
    /// selected or chosen.
    pub(super) fn remix(
        &mut self,
        verb: &str,
        values: &[Value],
        out: &mut Outcome,
    ) -> (Option<String>, Vec<Correction>) {
        match self.remixed(verb, values) {
            Ok(None) => (None, Vec::new()),
            Ok(Some((label, list, channels, steps))) => {
                let before = self.file.contents.clone();
                let after = parts::Take {
                    parts: list,
                    channels: Some(channels),
                    ..before.clone()
                };
                self.file.hold(after);
                out.record = Some(self.record(label, &before));
                // a row for each channel, and a meter of as many
                out.restructure = true;
                out.planned_steps = steps.clone();
                out.steps = Some(steps_json(&steps));
                out.changed = true;
                out.version += 1;
                (None, self.reread())
            }
            Err(why) => (Some(why), Vec::new()),
        }
    }

    /// The list [`remix`](Self::remix) leaves, what it is called, how many
    /// channels it is and the steps that make it; none for a matrix that
    /// leaves every channel as it is.
    #[allow(clippy::type_complexity)] // the four things its doc names, read once
    fn remixed(
        &mut self,
        verb: &str,
        values: &[Value],
    ) -> Result<Option<(&'static str, parts::Tree, u32, Vec<Step>)>, String> {
        let width = self.file.channels as usize;
        let (label, matrix) = match verb {
            "swap_channels" if width != 2 => return Err(NOT_STEREO.into()),
            "swap_channels" => (
                "swap left and right",
                ChannelMatrix::routing(&[1, 0], width, width),
            ),
            "to_mono" if width < 2 => return Err(MONO.into()),
            "to_mono" => ("convert to mono", ChannelMatrix::mix(width, 1)),
            _ => (
                "channel matrix",
                matrix_said(values.first().unwrap_or(&Value::Null), width)?,
            ),
        };
        let route = matrix.as_routing();
        let same: Vec<i32> = (0..width as i32).collect();
        if route.as_deref() == Some(&same) {
            return Ok(None);
        }
        let frames = self.length();
        let (list, steps) = match route {
            _ if frames == 0 => (self.file.contents.parts.clone(), Vec::new()),
            // nothing is rendered: the parts name other channels of their files
            Some(route) => {
                let list = self.routed(&self.file.contents.parts, self.file.channels, &route);
                (list, Vec::new())
            }
            None => {
                let whole = self.render_list(0, frames)?;
                let made = self.render_output("remixed", verb)?;
                let step = renders::convert(&whole, &matrix, &made);
                let id = self.rendered_as(&made, frames, self.file.rate, matrix.outputs() as u32);
                (self.tree_of(&[part(id, 0, frames)]), vec![step])
            }
        };
        Ok(Some((label, list, matrix.outputs() as u32, steps)))
    }
}

/// **The matrix a request says**, over a take `width` channels wide: which
/// channel each one of the result is (`[1, 0]`, `-1` for silence), or its gains
/// over the take's (`[[0.5, 0.5]]`).
fn matrix_said(said: &Value, width: usize) -> Result<ChannelMatrix, String> {
    let matrix: Matrix = serde_json::from_value(said.clone()).map_err(|_| {
        "a channel matrix is a channel of the take for each one of the result, or its gains"
            .to_string()
    })?;
    let outputs = matrix.outputs();
    if !(1..=MAX_CHANNELS).contains(&outputs) {
        return Err(format!("a take is from 1 to {MAX_CHANNELS} channels"));
    }
    let read = match &matrix {
        Matrix::Routing(map) => map.iter().map(|c| (*c).max(-1) + 1).max().unwrap_or(0) as usize,
        Matrix::Gains(rows) => rows.iter().map(Vec::len).max().unwrap_or(0),
    };
    if read > width {
        return Err(format!(
            "the matrix reads channel {} and the take has {width}",
            read - 1
        ));
    }
    if let Matrix::Gains(rows) = &matrix
        && !rows.iter().flatten().all(|gain| (*gain as f32).is_finite())
    {
        return Err("a channel matrix's gains are numbers".into());
    }
    Ok(matrix.core(width))
}

#[cfg(test)]
mod tests {
    use super::super::tests::opened;
    use super::*;

    /// **What a matrix cannot say is refused with why**, and one that leaves
    /// every channel as it is makes no entry.
    #[test]
    fn a_matrix_is_read_whole_or_refused() {
        let mut stereo = opened(2);
        let mut said = |matrix: Value| {
            let mut out = Outcome::default();
            let (why, _) = stereo.remix("channel_matrix", &[matrix], &mut out);
            (why, out.record.is_some())
        };
        for wrong in [
            json!([]),
            json!([0, 2]),
            json!([[0.5, 0.5, 0.5]]),
            json!("left"),
            json!(vec![0; MAX_CHANNELS + 1]),
        ] {
            let (why, recorded) = said(wrong.clone());
            assert!(why.is_some() && !recorded, "{wrong}");
        }
        assert_eq!(said(json!([0, 1])), (None, false));
        assert_eq!(said(json!([[1.0, 0.0], [0.0, 1.0]])), (None, false));
        assert_eq!(said(json!([1])), (None, true));
    }

    /// **Other channels are not the ones folded or chosen before**, and an
    /// edit of the channels chosen is not what this is: it is of the take.
    #[test]
    fn a_take_of_another_width_folds_and_chooses_none() {
        let mut editor = opened(4);
        editor.file.presentation.folded.insert(3);
        editor.file.presentation.edited.insert(2);
        let mut out = Outcome::default();
        assert_eq!(
            editor.remix("swap_channels", &[], &mut out).0.as_deref(),
            Some(NOT_STEREO)
        );
        assert_eq!(editor.remix("to_mono", &[], &mut out).0, None);
        assert_eq!(editor.file.channels, 1);
        assert!(editor.file.presentation.folded.is_empty());
        assert!(editor.file.presentation.edited.is_empty());
        assert!(out.restructure && out.record.is_some());
        assert_eq!(
            editor.remix("to_mono", &[], &mut out).0.as_deref(),
            Some(MONO)
        );
    }
}
