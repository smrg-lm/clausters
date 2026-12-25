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

use super::*;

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
}
