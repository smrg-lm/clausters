//! **A file decoded from its top**, packet by packet: what a `DiskIn` streams
//! when the file is not read by arithmetic -- a compressed one, or any the
//! decoder reads -- and what a buffer is read from (`server::nrt`), through
//! the one door onto symphonia ([`Decoded::probe`]). It reads through the files the platform has
//! (`dsp::pcm::Source`), so the same code serves a native reader thread and
//! an offline render in a page, whose thread reads the page's files on the
//! spot.

/// **A file's header, read through symphonia**: its container, the default
/// audio track and what the container says of it, before anything is
/// decoded. What a header asks of a file (`server::nrt::probe_audio`) stops
/// here; what reads its samples goes on to [`Probed::decoded`].
pub(crate) struct Probed {
    format: Box<dyn symphonia::core::formats::FormatReader>,
    track_id: u32,
    /// The track's parameters, as the container states them.
    pub(crate) params: symphonia::core::codecs::audio::AudioCodecParameters,
    /// The container's short name (`"flac"`, `"mp3"`, ...).
    pub(crate) codec: String,
    /// The playable frames the container states, where it states them.
    pub(crate) frames: Option<u64>,
    label: String,
}

impl Probed {
    /// Probes `stream`, `ext` the probe's hint and `label` the source's name in
    /// an error.
    pub(crate) fn open(
        stream: symphonia::core::io::MediaSourceStream<'static>,
        ext: &str,
        label: &str,
    ) -> Result<Probed, String> {
        use symphonia::core::codecs::CodecParameters;
        use symphonia::core::formats::probe::Hint;
        use symphonia::core::formats::{FormatOptions, TrackType};
        use symphonia::core::meta::MetadataOptions;

        let err = |e: String| format!("{label}: {e}");
        let mut hint = Hint::new();
        if !ext.is_empty() {
            hint.with_extension(ext);
        }
        let format = symphonia::default::get_probe()
            .probe(
                &hint,
                stream,
                FormatOptions::default(),
                MetadataOptions::default(),
            )
            .map_err(|e| err(e.to_string()))?;
        let codec = format.format_info().short_name.to_string();
        let track = format
            .default_track(TrackType::Audio)
            .ok_or_else(|| err("no audio track".into()))?;
        let Some(CodecParameters::Audio(params)) = track.codec_params.as_ref() else {
            return Err(err("default track is not audio".into()));
        };
        let (track_id, params, frames) = (track.id, params.clone(), track.num_frames);
        Ok(Probed {
            format,
            track_id,
            params,
            codec,
            frames,
            label: label.to_string(),
        })
    }

    /// **The tags the container holds**, each by the name its standard
    /// field has (`Album artist`) or its own key where it has none, its
    /// value as text; pictures and binary values are left out.
    pub(crate) fn tags(&mut self) -> Vec<(String, String)> {
        use symphonia::core::meta::RawValue;
        let mut metadata = self.format.metadata();
        let Some(revision) = metadata.skip_to_latest() else {
            return Vec::new();
        };
        revision
            .media
            .tags
            .iter()
            .chain(revision.per_track.iter().flat_map(|t| &t.metadata.tags))
            .filter(|tag| !matches!(tag.raw.value, RawValue::Binary(_) | RawValue::Flag))
            .map(|tag| {
                let name = tag
                    .std
                    .as_ref()
                    .map(|std| words(format!("{std:?}").split('(').next().unwrap_or("")))
                    .filter(|name| !name.is_empty())
                    .unwrap_or_else(|| tag.raw.key.clone());
                (name, tag.raw.value.to_string())
            })
            .filter(|(_, value)| !value.trim().is_empty())
            .collect()
    }

    /// The channels the container states, 0 where it states none.
    pub(crate) fn channels(&self) -> usize {
        self.params.channels.as_ref().map_or(0, |c| c.count())
    }

    /// The sample rate the container states, 0 where it states none.
    pub(crate) fn sample_rate(&self) -> u32 {
        self.params.sample_rate.unwrap_or(0)
    }

    /// The track's decoder, to read its samples from the top.
    pub(crate) fn decoded(self) -> Result<Decoded, String> {
        use symphonia::core::codecs::audio::AudioDecoderOptions;
        let decoder = symphonia::default::get_codecs()
            .make_audio_decoder(&self.params, &AudioDecoderOptions::default())
            .map_err(|e| format!("{}: {e}", self.label))?;
        Ok(Decoded {
            channels: self.channels(),
            sample_rate: self.sample_rate(),
            format: self.format,
            decoder,
            track_id: self.track_id,
            path: self.label,
        })
    }
}

/// An open file, its decoder and the track it plays.
pub(crate) struct Decoded {
    format: Box<dyn symphonia::core::formats::FormatReader>,
    decoder: Box<dyn symphonia::core::codecs::audio::AudioDecoder>,
    track_id: u32,
    /// The file's channel count; 0 until a packet says, where the container
    /// does not.
    pub(crate) channels: usize,
    /// The file's sample rate; 0 until a packet says, where the container
    /// does not.
    pub(crate) sample_rate: u32,
    /// The file it reads, which also names it in an error.
    path: String,
}

impl Decoded {
    /// Opens `path` to decode from its top: what a `DiskIn` streams, which
    /// has to know its channels before it reads a packet.
    pub(crate) fn open(path: &str) -> Result<Decoded, String> {
        let file = crate::dsp::pcm::Source::open(path).map_err(|e| format!("{path}: {e}"))?;
        let stream =
            symphonia::core::io::MediaSourceStream::new(Box::new(file), Default::default());
        let ext = std::path::Path::new(path)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("");
        let decoded = Decoded::probe(stream, ext, path)?;
        if decoded.channels == 0 {
            return Err(format!("{path}: could not determine channel count"));
        }
        Ok(decoded)
    }

    /// **The one door onto symphonia**, read whole: what `stream` holds,
    /// probed ([`Probed::open`]), and its decoder. A buffer read whole
    /// (`server::nrt`) and a stream (`DiskIn`) both decode through it, so one
    /// file is one set of samples for both.
    pub(crate) fn probe(
        stream: symphonia::core::io::MediaSourceStream<'static>,
        ext: &str,
        label: &str,
    ) -> Result<Decoded, String> {
        Probed::open(stream, ext, label)?.decoded()
    }

    /// **The next packet's samples**, interleaved, in `out` (emptied first):
    /// `Ok(true)` while there is one, `Ok(false)` at the end of the file. A
    /// packet that does not decode is passed over, as a player does.
    pub(crate) fn next(&mut self, out: &mut Vec<f32>) -> Result<bool, String> {
        use symphonia::core::errors::Error as SymError;

        out.clear();
        loop {
            match self.format.next_packet() {
                Ok(Some(packet)) => {
                    if packet.track_id != self.track_id {
                        continue;
                    }
                    match self.decoder.decode(&packet) {
                        Ok(decoded) => {
                            let spec = decoded.spec();
                            if self.channels == 0 {
                                self.channels = spec.channels().count();
                            }
                            if self.sample_rate == 0 {
                                self.sample_rate = spec.rate();
                            }
                            decoded.copy_to_vec_interleaved(out);
                            return Ok(true);
                        }
                        Err(SymError::DecodeError(_)) => continue,
                        Err(e) => return Err(format!("{}: {e}", self.path)),
                    }
                }
                Ok(None) => return Ok(false),
                Err(e) => return Err(format!("{}: {e}", self.path)),
            }
        }
    }

    /// **From the top again**, exactly: the file opened anew rather than
    /// sought, since a compressed format has no exact frame seek.
    // Only a stream starts again, and streams are the SynthDef family's.
    #[cfg_attr(not(feature = "synth"), allow(dead_code))]
    pub(crate) fn again(&mut self) -> Result<(), String> {
        *self = Decoded::open(&self.path)?;
        Ok(())
    }
}

/// A name written in one word of capitals, `AlbumArtist`, as words:
/// `Album artist`.
fn words(name: &str) -> String {
    let mut out = String::new();
    for (i, c) in name.chars().enumerate() {
        if c.is_ascii_uppercase() && i > 0 {
            out.push(' ');
            out.push(c.to_ascii_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}
