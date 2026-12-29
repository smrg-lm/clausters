//! **The region selected, alone**: the sound a region of the spectrum is,
//! rendered once into a file of its own, and the three uses of it -- heard
//! as the take plays, copied to the clipboard, and measured.
//!
//! What is rendered is what a change of level down to nothing takes out
//! (`/buffer_spectral`'s `isolate`), so the take with the region cut and the
//! region alone add up to the take. It reaches an analysis window past the
//! region on each side, where its cells still sound.
//!
//! None of it is an edit: the document is as it was, and the file goes when
//! another region is rendered over it, or with the take it is of -- unless a
//! copy names it, which is from then on a render as any other.

use clausters_core::analysis::statistics::{Report, db, db_aes17};

use super::region::{How, NO_REGION, NOTHING_TO_MEASURE, Region};
use super::*;
use crate::audio::spectral::{HEAR, MEASURED};
use crate::inspector::decibels;

/// **What a region alone is of**: another of any of these is another sound.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Key {
    region: Region,
    /// The samples it is of: the gain curve over them and the markers are
    /// heard and drawn past it, so a point moved renders nothing again.
    parts: parts::Tree,
    chosen: Option<Vec<u32>>,
    window: usize,
}

/// **A region rendered alone.**
#[derive(Clone, Debug)]
pub(super) struct Alone {
    key: Key,
    /// The stretch of the take the file stands for.
    first: u64,
    frames: u64,
    /// The file; `None` of a stretch of time measured, which is the take's
    /// own samples and is rendered to nothing.
    source: Option<SourceId>,
    report: Option<Report>,
    /// A copy names the file, so it is not this one's to delete.
    copied: bool,
}

/// What a region is rendered alone for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Use {
    Hear,
    Measure,
    Copy,
    /// A copy, and the region taken out once it is on the clipboard.
    Cut,
}

impl Use {
    /// The use a verb asks for, if it is one.
    pub(super) fn of(verb: &str) -> Option<Use> {
        Some(match verb {
            "measure_region" => Use::Measure,
            "copy" => Use::Copy,
            "copy_cut" => Use::Cut,
            _ => return None,
        })
    }

    /// The verb its progress is shown as.
    fn verb(self) -> &'static str {
        match self {
            Use::Hear => "hear_region",
            Use::Measure => "measure_region",
            Use::Copy => "copy",
            Use::Cut => "cut",
        }
    }
}

/// **A region alone, not landed yet**: the one there is already, or the file
/// its steps write.
#[derive(Debug)]
pub(super) struct Isolated {
    alone: Alone,
    file: Option<FileSource>,
    /// Where its statistics are written.
    statistics: String,
    /// The files only the render reads.
    scratch: Vec<String>,
    /// The take's revision when it was asked for.
    revision: u64,
    used: Use,
    seq: i64,
}

impl AudioEditor {
    /// What the region selected would be rendered alone as, if one is; a
    /// stretch of time, every frequency of it.
    fn alone_key(&self) -> Option<Key> {
        Some(Key {
            region: self.region_or_time()?,
            parts: self.file.contents.parts.clone(),
            chosen: self.chosen(),
            window: self.window_of(&self.window_state.spectral),
        })
    }

    /// The region selected as if `source` were what it was rendered in.
    #[cfg(test)]
    pub(super) fn hear_alone_as(&mut self, source: SourceId) {
        self.file.alone = self.alone_key().map(|key| Alone {
            key,
            first: 0,
            frames: 1,
            source: Some(source),
            report: None,
            copied: false,
        });
    }

    /// The region selected, rendered alone as it is now.
    fn alone(&self) -> Option<&Alone> {
        let key = self.alone_key()?;
        let held = self.file.alone.as_ref()?;
        let kept = |source| self.file.sources.contains_key(&source);
        (held.key == key && held.source.is_none_or(kept)).then_some(held)
    }

    /// [`alone`](Self::alone), where it is a file to be heard and copied.
    fn alone_file(&self) -> Option<&Alone> {
        self.alone().filter(|alone| alone.source.is_some())
    }

    /// **The steps that render the region selected alone**, for `used`; none
    /// when it is rendered already. **A stretch of time is only measured**:
    /// every frequency of it is the take as it is.
    pub(super) fn isolate(&self, used: Use, seq: i64) -> Result<(Vec<Step>, Isolated), String> {
        let key = self.alone_key().ok_or(NOTHING_TO_MEASURE)?;
        let measured = used == Use::Measure;
        let held = match measured {
            true => self.alone(),
            false => self.alone_file(),
        };
        if let Some(alone) = held {
            let isolated = Isolated {
                alone: alone.clone(),
                file: None,
                statistics: String::new(),
                scratch: Vec::new(),
                revision: self.file.revision,
                used,
                seq,
            };
            return Ok((Vec::new(), isolated));
        }
        if measured && self.region().is_none() {
            return self.measured_time(key, seq);
        }
        // one revision renders many: each file has a number of its own
        let number = self.window_state.shared.number();
        let mut read = self.render_output(&format!("context-{number}"), used.verb())?;
        read.peaks.clear();
        let out = self.render_output(&format!("alone-{number}"), used.verb())?;
        let statistics = format!("{}.json", out.path);
        let how = How {
            edit: "isolate",
            db: 0.0,
            window: key.window,
        };
        let mut made = self
            .render_region(&key.region, &how, &read, &out)?
            .ok_or("the region is past the end of the take")?;
        let source = self.window_state.shared.id_of(&out.path);
        let file = FileSource {
            path: out.path,
            peaks: out.peaks,
            frames: made.frames,
            channels: self.edited_width(),
            rate: self.file.rate,
            render: true,
            version: 0,
        };
        // **measured over the region's own time**: what sounds past its ends
        // is no part of how loud it is inside them
        let lead = key.region.span.0 - made.first;
        let own = key.region.span.1.min(self.length()) - key.region.span.0;
        let measure = renders::Output {
            path: String::new(),
            peaks: String::new(),
            statistics: statistics.clone(),
            format: out.format,
            label: out.label,
        };
        made.steps.push(renders::consolidate(
            &sources::list(
                &[part(source, lead, lead + own)],
                &Sources::from([(source, file.clone())]),
                file.channels,
                file.rate,
            ),
            &measure,
        ));
        let isolated = Isolated {
            alone: Alone {
                key,
                first: made.first,
                frames: made.frames,
                source: Some(source),
                report: None,
                copied: false,
            },
            file: Some(file),
            scratch: vec![read.path, statistics.clone()],
            statistics,
            revision: self.file.revision,
            used,
            seq,
        };
        Ok((made.steps, isolated))
    }

    /// The one step that measures the stretch of time of `key` in the take.
    fn measured_time(&self, key: Key, seq: i64) -> Result<(Vec<Step>, Isolated), String> {
        let (first, end) = key.region.span;
        let end = end.min(self.length());
        if end <= first {
            return Err(NOTHING_TO_MEASURE.into());
        }
        let list = self.edited_list(first, end)?;
        let number = self.window_state.shared.number();
        let made = self.render_output(&format!("measure-{number}"), Use::Measure.verb())?;
        let statistics = format!("{}.json", made.path);
        let out = renders::Output {
            path: String::new(),
            peaks: String::new(),
            statistics: statistics.clone(),
            ..made
        };
        let isolated = Isolated {
            alone: Alone {
                key,
                first,
                frames: end - first,
                source: None,
                report: None,
                copied: false,
            },
            file: None,
            statistics,
            scratch: Vec::new(),
            revision: self.file.revision,
            used: Use::Measure,
            seq,
        };
        Ok((vec![renders::consolidate(&list, &out)], isolated))
    }

    /// **A region alone landed**: the one before it goes, and what it was
    /// rendered for is put in `out`.
    pub(super) fn land_alone(
        &mut self,
        isolated: Isolated,
        out: &mut Outcome,
    ) -> Result<(), String> {
        let Isolated {
            mut alone,
            file,
            statistics,
            scratch,
            revision,
            used,
            seq,
        } = isolated;
        // **another region was selected while it was rendered to be heard**:
        // it is not what is waited for, and what sounds goes on until that is
        let passed = used == Use::Hear && self.alone_key().is_some_and(|key| key != alone.key);
        if passed && let Some(file) = file {
            out.delete_files.extend(scratch);
            out.delete_files
                .extend(file.files(&self.window_state.analyses));
            return Ok(());
        }
        if let Some(file) = file {
            out.delete_files.extend(scratch);
            alone.report = Some(Report::read(&statistics)?);
            out.delete_files.extend(self.forget_alone());
            if let Some(source) = alone.source {
                self.add_source_as(source, file);
            }
        } else if !statistics.is_empty() {
            alone.report = Some(Report::read(&statistics)?);
            out.delete_files.push(statistics);
            out.delete_files.extend(self.forget_alone());
        }
        if matches!(used, Use::Copy | Use::Cut) {
            alone.copied = true;
            out.clipboard = Some(self.copy_alone(&alone).to_json());
        }
        if used == Use::Cut {
            out.continued = Some(Continued {
                file: self.focused_file(),
                before_revision: revision,
                gesture: "cut".into(),
                values: alone.key.region.values(),
                seq,
            });
        }
        out.written = Some(json!({"statistics": alone.measured(self.file.rate)}));
        self.file.alone = Some(alone);
        Ok(())
    }

    /// The region alone let go of: the files to delete, none when a copy
    /// names it.
    fn forget_alone(&mut self) -> Vec<String> {
        let Some(old) = self.file.alone.take().filter(|old| !old.copied) else {
            return Vec::new();
        };
        let gone = old.source.and_then(|source| {
            self.file.rates.remove(&source);
            self.file.sources.remove(&source)
        });
        gone.map(|gone| gone.files(&self.window_state.analyses))
            .unwrap_or_default()
    }

    /// The clipboard of a region alone: the file, whole, what sounds before
    /// the region's own start counted apart.
    fn copy_alone(&self, alone: &Alone) -> Clipboard {
        let width = self.edited_width();
        let file = alone.source.map(|source| part(source, 0, alone.frames));
        let mut list = self.file_list(&self.tree_of(file.as_slice()));
        list.channels = width;
        let files = list.files.values().map(|f| f.path.to_string()).collect();
        let id = self.window_state.shared.keep_copy(list);
        let held = HeldCopy { id, files };
        Clipboard::held_segments(width, alone.frames, self.file.rate, held)
            .leading(alone.key.region.span.0.saturating_sub(alone.first))
    }

    /// **Whether the region selected is heard alone**: `on`, the other way
    /// with none. Turned on with no region selected it is refused.
    pub(super) fn hear_region(&mut self, on: Option<bool>) -> (Option<String>, Vec<Correction>) {
        let on = on.unwrap_or(!self.window_state.alone);
        if on && self.region().is_none() {
            // a switch the hand turned is put back
            self.window_state.region_told = Value::Null;
            return (Some(NO_REGION.into()), Vec::new());
        }
        self.window_state.alone = on;
        self.file.alone_asked = None;
        (None, Vec::new())
    }

    /// Whether the switch has something to act on: a region to hear, or
    /// itself to be turned off.
    pub(super) fn hearable(&self) -> bool {
        self.window_state.alone || self.region().is_some()
    }

    /// Whether the region selected is heard alone.
    pub(super) fn hearing_region(&self) -> bool {
        self.window_state.alone
    }

    /// **Whether the region selected is to be rendered alone now**, because
    /// it is what is heard and it is not what is rendered: once for each
    /// region, and not while a hand is still sweeping it.
    pub(crate) fn follow_region(&mut self) -> bool {
        if !self.window_state.alone || self.window_state.sweeping || !self.open_files.open {
            return false;
        }
        // a stretch of time is heard as it is
        let wanted = self.region().is_some() && self.alone_file().is_none();
        let Some(key) = self.alone_key().filter(|_| wanted) else {
            return false;
        };
        if self.file.alone_asked.as_ref() == Some(&key) {
            return false;
        }
        self.file.alone_asked = Some(key);
        true
    }

    /// **Whether what is to be heard is a region that is not rendered yet**,
    /// or one a hand is still sweeping: what plays goes on with what it plays
    /// until it is.
    pub(crate) fn awaits_region(&self) -> bool {
        self.window_state.alone
            && self.open_files.open
            && (self.window_state.sweeping
                || (self.region().is_some() && self.alone_file().is_none()))
    }

    /// **The region alone `file` is heard as**, while a region is selected in
    /// it: the last one rendered, until the next one is. A hand that sweeps
    /// the next has nothing selected for a moment, and what is heard waits for it to
    /// let go.
    pub(super) fn heard_alone<'a>(&self, file: &'a AudioFileState) -> Option<&'a Alone> {
        let sweeping = self.window_state.sweeping && std::ptr::eq(file, &self.file);
        let on = self.window_state.alone && (sweeping || self.region_of(file).is_some());
        let held = file.alone.as_ref().filter(|_| on)?;
        (held
            .source
            .is_some_and(|source| file.sources.contains_key(&source)))
        .then_some(held)
    }

    /// What the region selected measures alone, as a script reads it; `null`
    /// until it is rendered.
    pub(super) fn region_statistics(&self) -> Value {
        self.alone()
            .map_or(Value::Null, |alone| alone.measured(self.file.rate))
    }

    /// The rows the panel shows of it, its peak and its level, the level counted
    /// from a full scale sine's.
    pub(super) fn region_rows(&self) -> Vec<Value> {
        let Some(alone) = self.alone() else {
            return Vec::new();
        };
        let read = alone.readings(self.file.rate);
        let several = self.file.channels > 1;
        let name = |field: &str, channel: u32| match several {
            true => format!("{field} ({})", channel + 1),
            false => field.to_string(),
        };
        read.iter()
            .flat_map(|r| {
                [
                    json!([name("Peak", r.channel), decibels(db(r.peak), "dBFS")]),
                    json!([name("RMS", r.channel), decibels(db_aes17(r.rms), "dB")]),
                ]
            })
            .collect()
    }

    /// **What the status bar says of the region alone**: its level, its
    /// channels together.
    pub(super) fn region_fact(&self) -> Option<Value> {
        let read = self.alone()?.readings(self.file.rate);
        let count = read.len().max(1) as f64;
        let square: f64 = read.iter().map(|r| r.rms * r.rms).sum();
        let text = decibels(db_aes17((square / count).sqrt()), "dB RMS");
        Some(crate::chrome::fact("region", "Region alone: level", &text))
    }

    /// **What the panel is corrected with** where what it shows of the
    /// region moved since it was last told.
    pub(crate) fn region_told(&mut self) -> Vec<Correction> {
        if !self.window_state.spectral_visible || !self.open_files.open {
            self.window_state.region_told = Value::Null;
            return Vec::new();
        }
        let now = json!([self.hearing_region(), self.region_rows(), self.hearable()]);
        if now == self.window_state.region_told {
            return Vec::new();
        }
        let ids = &self.window_state.dialogs.ids;
        let told = [
            (HEAR, "value", &now[0]),
            (MEASURED, "rows", &now[1]),
            (HEAR, "enabled", &now[2]),
        ];
        let corrections = told
            .into_iter()
            .filter_map(|(name, prop, value)| {
                Some(Correction {
                    widget: i64::from(*ids.get(name)?),
                    props: json!({ prop: value }),
                })
            })
            .collect();
        self.window_state.region_told = now;
        corrections
    }
}

/// What one channel of a region alone measures over the region's own stretch
/// of time, linear.
struct Reading {
    /// The channel, of the take.
    channel: u32,
    peak: f64,
    rms: f64,
    /// The integral of its square over time, in full scale squared by
    /// seconds.
    energy: f64,
}

impl Alone {
    fn readings(&self, rate: f64) -> Vec<Reading> {
        let Some(report) = &self.report else {
            return Vec::new();
        };
        let channels = report.channels.iter().enumerate();
        channels
            .map(|(at, channel)| {
                let seconds = report.frames as f64 / rate;
                let chosen = self.key.chosen.as_ref().and_then(|c| c.get(at).copied());
                Reading {
                    channel: chosen.unwrap_or(at as u32),
                    peak: f64::from(channel.peak),
                    rms: channel.rms,
                    energy: channel.rms * channel.rms * seconds,
                }
            })
            .collect()
    }

    fn measured(&self, rate: f64) -> Value {
        let read = self.readings(rate);
        let channels: Vec<Value> = read
            .iter()
            .map(|r| {
                json!({"channel": r.channel, "peak": r.peak, "rms": r.rms,
                    "energy": r.energy})
            })
            .collect();
        json!({ "channels": channels })
    }

    /// The file it is, which also tells one region heard alone from another.
    pub(super) fn source(&self) -> Option<SourceId> {
        self.source
    }

    /// **`file`'s list with the region alone in it**: as long as the take,
    /// the region's file where it was, and silence everywhere else.
    pub(super) fn list(&self, file: &AudioFileState) -> parts::Tree {
        let rates = parts::Rates {
            join: file.rate,
            of: &file.rates,
        };
        let width = file.channels as usize;
        let mut silence = file.contents.parts.to_vec();
        for part in &mut silence {
            part.channels = Some(vec![-1; width]);
        }
        let silence = parts::Tree::from_parts(&silence, &rates).unwrap_or_default();
        let end = (self.first + self.frames).min(silence.frames());
        let Some(source) = self.source.filter(|_| self.first < end) else {
            return silence;
        };
        let mut alone = part(source, 0, end - self.first);
        alone.channels = self.key.chosen.as_ref().map(|chosen| {
            let at = |c| chosen.iter().position(|chosen| *chosen == c);
            (0..file.channels)
                .map(|c| at(c).map_or(-1, |at| at as i32))
                .collect()
        });
        parts::Tree::from_parts(&[alone], &rates)
            .and_then(|alone| silence.replace(self.first, end, &alone, &rates))
            .unwrap_or(silence)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::takes::HeldList;
    use clausters_core::analysis::statistics::Statistics;

    /// **A region heard alone is a list as long as the take**, its file where
    /// the region was, in the channel it is of, and silence elsewhere; with
    /// the switch off or the region gone the take is heard as it is, and a
    /// copied file is not let go of.
    #[test]
    fn what_is_heard_is_the_region_in_a_silent_take() {
        let folder = std::env::temp_dir().join(format!("clausters-alone-{}", std::process::id()));
        std::fs::create_dir(&folder).unwrap();
        let mut e = new_json(
            &json!({"path": "/in/a.wav", "workspace": folder, "frames": 96_000,
                "channels": 2, "rate": 48_000})
            .to_string(),
        )
        .unwrap();
        e.edit_channels(&json!([1]));
        let request = json!({"start": 1.0, "end": 1.5, "low": 100.0, "high": 900.0});
        e.select_region(&request, &mut Outcome::default());
        let plain = e.held_takes(48_000.0, |_, _| true).remove(0);
        e.hear_region(Some(true));
        let land = |e: &mut AudioEditor, used: Use| {
            let (_, isolated) = e.isolate(used, 0).unwrap();
            if !isolated.statistics.is_empty() {
                let mut measured = Statistics::new(1, 48_000.0);
                measured.push(&vec![0.5; 24_000]);
                measured.finish().write(&isolated.statistics).unwrap();
            }
            let mut out = Outcome::default();
            e.land_alone(isolated, &mut out).unwrap();
            out
        };
        land(&mut e, Use::Hear);
        let heard = e.held_takes(48_000.0, |_, _| true).remove(0);
        assert_ne!(heard.revision, plain.revision, "the engine is told");
        let HeldList::Parts(list) = heard.list else {
            panic!("a take is parts");
        };
        let alone = e.file.alone.clone().unwrap();
        let mut at = 0;
        for part in list.tree.to_vec() {
            let range = part.source.range.unwrap();
            match Some(part.source.source) == alone.source {
                true => {
                    assert_eq!((at, part.channels), (alone.first, Some(vec![-1, 0])));
                }
                false => assert_eq!(part.channels, Some(vec![-1, -1])),
            }
            at += range.end - range.start;
        }
        assert_eq!(at, 96_000);
        let read = &e.region_statistics()["channels"][0];
        assert_eq!(
            (&read["channel"], &read["energy"]),
            (&json!(1), &json!(0.125))
        );

        // copied, its file outlives the next region's render
        let out = land(&mut e, Use::Copy);
        let copy: Clipboard = serde_json::from_str(&out.clipboard.unwrap()).unwrap();
        assert_eq!(copy.lead(), 48_000 - alone.first);
        let next = json!({"start": 0.5, "end": 0.6, "low": 100.0, "high": 900.0});
        e.select_region(&next, &mut Outcome::default());
        land(&mut e, Use::Hear);
        let held = |e: &AudioEditor, alone: &Alone| {
            let source = alone.source.expect("a file");
            e.file.sources.contains_key(&source)
        };
        assert!(held(&e, &alone));
        let second = e.file.alone.clone().unwrap();
        e.select_region(&request, &mut Outcome::default());
        land(&mut e, Use::Hear);
        assert!(!held(&e, &second));

        e.set_span(None);
        let back = e.held_takes(48_000.0, |_, _| true).remove(0);
        assert_eq!(back.revision, plain.revision, "no region, no silence");

        // a stretch of time measured is no file, and is read as a region is
        let made = e.file.sources.len();
        e.set_span(Some((0.0, 24_000.0)));
        let out = land(&mut e, Use::Measure);
        assert_eq!(out.written.unwrap()["statistics"], e.region_statistics());
        assert_eq!(e.region_statistics()["channels"][0]["energy"], json!(0.125));
        assert!(e.file.sources.len() < made, "the region before it goes");
        assert!(e.isolate(Use::Measure, 0).unwrap().0.is_empty(), "kept");
        std::fs::remove_dir_all(folder).unwrap();
    }
}
