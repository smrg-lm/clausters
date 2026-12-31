//! **A PCM file read at any frame**: the shape of a sound file whose samples
//! sit in one run of bytes, and a reader that lands on a frame by arithmetic.
//!
//! `DiskIn` decodes through symphonia and reaches a start frame by decoding up
//! to it, because a compressed format has no exact frame seek. That is the
//! right reading for a file played once from its top and the wrong one for a
//! take an editor places, cuts and locates into: an hour into a file is an
//! hour of decoding. A PCM file needs none of it -- frame `n` is `n` block
//! alignments past the start of its data -- so a part of a segment list that
//! names a file reads it through this module, and a file a list can name is a
//! PCM one.
//!
//! The parse is over any `Read + Seek`, so the same code reads a header from a
//! file natively and from bytes a page's host handed over. What it finds is a
//! [`Layout`]: where the samples start, how a frame is laid out and how many
//! there are. Nothing here holds the file open; each reader opens its own.
//!
//! # Three containers, one body
//!
//! A RIFF WAV counts its sizes in 32 bits, so it ends at 4 GB -- under seven
//! hours of 48 kHz stereo floats. The two standard ways past that keep the
//! samples exactly as a WAV lays them out and change only the header:
//!
//! - **RF64** (EBU Tech 3306) is a WAV whose `RIFF` says `RF64`, whose 32-bit
//!   sizes are all ones, and whose `ds64` chunk carries the real sizes in 64
//!   bits.
//! - **W64** (Sony Wave64) names every chunk by a 16-byte GUID and sizes it in
//!   64 bits, each size counting its own 24-byte header and each chunk padded
//!   to 8 bytes.
//!
//! A WAV written here keeps an RF64's room and becomes one at its close when
//! its body outgrew 32 bits, under the name it was given ([`header`]): a
//! `.wav` is never refused for its length.
//!
//! So a file is one [`Container`] -- chosen by its extension when one is
//! written, `.w64` or `.rf64`, a WAV otherwise -- and one body, and everything
//! that reads or writes a sample reads or writes it the same way in all
//! three. [`header`] writes the header of each, [`Writer`] streams a body
//! behind one and goes back to fill in the sizes, and [`Layout::parse`] reads
//! any of them.

use std::io::{Read, Seek, SeekFrom, Write};

use crate::platform::files::Whole;

/// How one sample is stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Encoding {
    /// 8-bit unsigned, centred on 128.
    U8,
    I16,
    I24,
    /// 24-bit samples each in a 4-byte slot, the top byte unused: a layout
    /// some writers use, read and never written (a file asked for in
    /// `int24` is written packed, [`Encoding::I24`]).
    I24In4,
    I32,
    F32,
    F64,
}

impl Encoding {
    /// The encoding a writer is asked for by name -- the writing family's
    /// names, `int8`, `int16`, `int24`, `int32`, `float` and `double`. Every
    /// encoding a file is read in is one a file is written in: an 8-bit WAV
    /// is unsigned, as the format has it.
    pub fn named(name: &str) -> Result<Self, String> {
        match name {
            "int8" => Ok(Encoding::U8),
            "int16" => Ok(Encoding::I16),
            "int24" => Ok(Encoding::I24),
            "int32" => Ok(Encoding::I32),
            "float" | "float32" => Ok(Encoding::F32),
            "double" | "float64" => Ok(Encoding::F64),
            other => Err(format!("unsupported sample format {other:?}")),
        }
    }

    /// **What a file in it holds of `sample`**: the nearest it can say, and
    /// no more than full scale in the formats of integers.
    #[must_use]
    pub fn held(self, sample: f32) -> f32 {
        let of = |bits: u16| {
            let steps = f64::from(quantize(sample, bits)) / 2.0f64.powi(i32::from(bits) - 1);
            steps as f32
        };
        match self {
            Encoding::U8 => of(8),
            Encoding::I16 => of(16),
            Encoding::I24 | Encoding::I24In4 => of(24),
            Encoding::I32 => of(32),
            Encoding::F32 | Encoding::F64 => sample,
        }
    }

    /// **Its name in the writing family**, the one [`Encoding::named`]
    /// reads back.
    pub fn name(self) -> &'static str {
        match self {
            Encoding::U8 => "int8",
            Encoding::I16 => "int16",
            Encoding::I24 | Encoding::I24In4 => "int24",
            Encoding::I32 => "int32",
            Encoding::F32 => "float",
            Encoding::F64 => "double",
        }
    }

    /// The format tag and bit depth a `fmt ` chunk states for it.
    fn tag_bits(self) -> (u16, u16) {
        match self {
            Encoding::U8 => (1, 8),
            Encoding::I16 => (1, 16),
            Encoding::I24 | Encoding::I24In4 => (1, 24),
            Encoding::I32 => (1, 32),
            Encoding::F32 => (3, 32),
            Encoding::F64 => (3, 64),
        }
    }

    /// Bytes per sample.
    pub fn bytes(self) -> usize {
        match self {
            Encoding::U8 => 1,
            Encoding::I16 => 2,
            Encoding::I24 => 3,
            Encoding::I24In4 | Encoding::I32 | Encoding::F32 => 4,
            Encoding::F64 => 8,
        }
    }

    /// One sample, decoded from its little-endian bytes.
    #[inline]
    pub fn decode(self, b: &[u8]) -> f32 {
        match self {
            Encoding::U8 => (b[0] as f32 - 128.0) / 128.0,
            Encoding::I16 => i16::from_le_bytes([b[0], b[1]]) as f32 / 32_768.0,
            Encoding::I24 => {
                let v = i32::from_le_bytes([0, b[0], b[1], b[2]]) >> 8;
                v as f32 / 8_388_608.0
            }
            Encoding::I24In4 => {
                let v = i32::from_le_bytes([0, b[0], b[1], b[2]]) >> 8;
                v as f32 / 8_388_608.0
            }
            Encoding::I32 => i32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f32 / 2_147_483_648.0,
            Encoding::F32 => f32::from_le_bytes([b[0], b[1], b[2], b[3]]),
            Encoding::F64 => {
                f64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]) as f32
            }
        }
    }
}

/// How a file's header is laid out around its samples.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Container {
    /// RIFF WAV: 32-bit sizes, so at most 4 GB; one written here is closed
    /// as an RF64 past that ([`header`]).
    Wav,
    /// Sony Wave64: GUID chunks with 64-bit sizes.
    W64,
    /// EBU RF64: a WAV with its sizes in a `ds64` chunk.
    Rf64,
}

impl Container {
    /// The container a file is written in, by its extension: `.w64` and
    /// `.rf64` name theirs, and anything else is a WAV.
    pub fn for_path(path: &str) -> Self {
        let ext = std::path::Path::new(path)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("");
        if ext.eq_ignore_ascii_case("w64") {
            Container::W64
        } else if ext.eq_ignore_ascii_case("rf64") {
            Container::Rf64
        } else {
            Container::Wav
        }
    }

    /// The container a `/buffer_write` header argument names: `w64` and
    /// `rf64` name theirs, and `wav` leaves it to the path, so a `.w64` path
    /// written with the default header is still a W64.
    pub fn for_header(header: &str, path: &str) -> Result<Self, String> {
        if header.eq_ignore_ascii_case("w64") {
            Ok(Container::W64)
        } else if header.eq_ignore_ascii_case("rf64") {
            Ok(Container::Rf64)
        } else if header.eq_ignore_ascii_case("wav") || header.eq_ignore_ascii_case("wave") {
            Ok(Container::for_path(path))
        } else {
            Err(format!("unsupported header format {header:?}"))
        }
    }

    /// The name a header argument and a page give it.
    pub fn name(self) -> &'static str {
        match self {
            Container::Wav => "wav",
            Container::W64 => "w64",
            Container::Rf64 => "rf64",
        }
    }

    /// Whether `ext` (without the dot) names a container written here.
    pub fn names(ext: &str) -> bool {
        ["wav", "wave", "w64", "rf64"]
            .iter()
            .any(|e| ext.eq_ignore_ascii_case(e))
    }
}

/// Wave64's chunk GUIDs: the four-letter id, then the same tail for all but
/// `riff`.
const W64_RIFF: [u8; 16] = [
    0x72, 0x69, 0x66, 0x66, 0x2E, 0x91, 0xCF, 0x11, 0xA5, 0xD6, 0x28, 0xDB, 0x04, 0xC1, 0x00, 0x00,
];
const W64_TAIL: [u8; 12] = [
    0xF3, 0xAC, 0xD3, 0x11, 0x8C, 0xD1, 0x00, 0xC0, 0x4F, 0x8E, 0xDB, 0x8A,
];

/// Wave64's `list` GUID, which does not follow the others' tail.
const W64_LIST: [u8; 16] = [
    0x6C, 0x69, 0x73, 0x74, 0x2F, 0x91, 0xCF, 0x11, 0xA5, 0xD6, 0x28, 0xDB, 0x04, 0xC1, 0x00, 0x00,
];

/// The four-letter id of a Wave64 chunk's GUID, where it is one of theirs:
/// its own first four, or `LIST` for the list's.
fn w64_id(guid: &[u8]) -> Option<[u8; 4]> {
    if guid == W64_LIST {
        return Some(*b"LIST");
    }
    (guid[4..16] == W64_TAIL).then_some([guid[0], guid[1], guid[2], guid[3]])
}

fn w64_guid(id: &[u8; 4]) -> [u8; 16] {
    let mut g = [0u8; 16];
    g[..4].copy_from_slice(id);
    g[4..].copy_from_slice(&W64_TAIL);
    g
}

/// Where a PCM file keeps its samples and how they are laid out.
#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    /// The file it describes.
    pub path: String,
    /// The header around the samples.
    pub container: Container,
    /// The byte offset of frame 0.
    pub data_offset: u64,
    pub channels: usize,
    pub sample_rate: f64,
    pub encoding: Encoding,
    /// Whole frames of samples; a trailing partial frame is not one.
    pub frames: u64,
}

impl Layout {
    /// **The shape of a file read somewhere else**: in a page, where the host
    /// reads the page's files and hands the samples over already decoded, so
    /// the offset and the encoding are the host's to know and are not kept.
    pub fn read_elsewhere(path: &str, channels: usize, sample_rate: f64, frames: u64) -> Self {
        Layout {
            path: path.to_string(),
            container: Container::for_path(path),
            data_offset: 0,
            channels,
            sample_rate,
            encoding: Encoding::F32,
            frames,
        }
    }

    /// Bytes per frame.
    pub fn frame_bytes(&self) -> usize {
        self.channels * self.encoding.bytes()
    }

    /// Reads the header of the file at `path`.
    pub fn open(path: &str) -> Result<Self, String> {
        let mut file =
            crate::platform::files::File::open(path).map_err(|e| format!("{path}: {e}"))?;
        Self::parse(&mut file, path)
    }

    /// Reads a header from `source`, describing the file at `path`: a WAV,
    /// an RF64 or a W64, whatever its name says.
    pub fn parse<R: Read + Seek>(source: &mut R, path: &str) -> Result<Self, String> {
        Self::parse_within(source, path, None)
    }

    /// [`Layout::parse`] over the **head** of a file whose whole length is
    /// `len`: what a page reads to learn where a file's samples are without
    /// reading them. `None` takes the source's own end.
    pub fn parse_within<R: Read + Seek>(
        source: &mut R,
        path: &str,
        len: Option<u64>,
    ) -> Result<Self, String> {
        let err = |e: &str| format!("{path}: {e}");
        let io = |e: std::io::Error| format!("{path}: {e}");
        let mut head = [0u8; 16];
        source.read_exact(&mut head[..12]).map_err(io)?;
        let end = match len {
            Some(len) => len,
            None => source.seek(SeekFrom::End(0)).map_err(io)?,
        };
        let (container, found) = match (&head[0..4], &head[8..12]) {
            (b"RIFF", b"WAVE") => (Container::Wav, riff_chunks(source, end, false)),
            (b"RF64", b"WAVE") => (Container::Rf64, riff_chunks(source, end, true)),
            _ => {
                source.seek(SeekFrom::Start(0)).map_err(io)?;
                source.read_exact(&mut head).map_err(io)?;
                if head != W64_RIFF {
                    return Err(err("not a PCM WAV, RF64 or W64 file"));
                }
                (Container::W64, w64_chunks(source, end))
            }
        };
        let (fmt, data_offset, size) = found.map_err(|e| err(&e))?;
        let (encoding, channels, sample_rate) = parse_fmt(&fmt).map_err(|e| err(&e))?;
        let frame = (channels * encoding.bytes()) as u64;
        // A data chunk still being written, or one whose size a writer never
        // went back to fill in, says less than the file holds; the file's own
        // length is the bound.
        let held = end.saturating_sub(data_offset);
        let bytes = match size {
            Some(size) if size > 0 => size.min(held),
            _ => held,
        };
        Ok(Layout {
            path: path.to_string(),
            container,
            data_offset,
            channels,
            sample_rate,
            encoding,
            frames: bytes / frame,
        })
    }
}

/// A RIFF or RF64 body's `fmt ` chunk and where its samples are: the bytes
/// of the format, the data's offset and its size (`None` when the header
/// does not say). An RF64 states the data's size in its `ds64` chunk, and the
/// 32-bit size of its `data` chunk is all ones.
fn riff_chunks<R: Read + Seek>(
    source: &mut R,
    end: u64,
    rf64: bool,
) -> Result<(Vec<u8>, u64, Option<u64>), String> {
    let io = |e: std::io::Error| e.to_string();
    let mut fmt = None;
    let mut ds64_data = None;
    let mut at = 12u64;
    source.seek(SeekFrom::Start(at)).map_err(io)?;
    while at + 8 <= end {
        let mut chunk = [0u8; 8];
        source.read_exact(&mut chunk).map_err(io)?;
        let size = u32::from_le_bytes([chunk[4], chunk[5], chunk[6], chunk[7]]) as u64;
        let body = at + 8;
        match &chunk[0..4] {
            b"fmt " => {
                let mut bytes = vec![0u8; size.min(64) as usize];
                source.read_exact(&mut bytes).map_err(io)?;
                fmt = Some(bytes);
            }
            b"ds64" if rf64 => {
                let mut bytes = [0u8; 24];
                source.read_exact(&mut bytes).map_err(io)?;
                ds64_data = Some(u64::from_le_bytes(bytes[8..16].try_into().unwrap()));
            }
            b"data" => {
                let fmt = fmt.ok_or("the data chunk comes before the format")?;
                let size = if size == u32::MAX as u64 {
                    ds64_data
                } else {
                    Some(size)
                };
                return Ok((fmt, body, size));
            }
            _ => {}
        }
        // Chunks are padded to an even length.
        at = body + size + (size & 1);
        source.seek(SeekFrom::Start(at)).map_err(io)?;
    }
    Err("no data chunk".into())
}

/// **The chunks of the WAV, RF64 or W64 file at `path` that hold more than
/// its samples and its cue points**, by their ids, in the order they come:
/// regions, notes, tags, a broadcast extension, anything a writer of samples
/// and markers leaves out. What only frames the samples (`fmt `, `data`,
/// `fact`, `ds64`), padding (`JUNK`, `PAD `) and the markers a save writes
/// again ([`cue_points`]: the `cue ` chunk and a `LIST` of `adtl`) are not
/// among them. Empty for another container, and for a file that cannot be
/// read.
#[must_use]
pub fn chunks_beside(path: &str) -> Vec<String> {
    let Ok(mut source) = crate::platform::files::File::open(path) else {
        return Vec::new();
    };
    let Some((_, chunks, _)) = walk(&mut source) else {
        return Vec::new();
    };
    let mut ids = Vec::new();
    for chunk in &chunks {
        let framing = matches!(
            &chunk.id,
            b"fmt " | b"data" | b"fact" | b"ds64" | b"JUNK" | b"junk" | b"PAD " | b"cue "
        );
        let mut kind = [0u8; 4];
        let marks = &chunk.id == b"LIST"
            && source.seek(SeekFrom::Start(chunk.body)).is_ok()
            && source.read_exact(&mut kind).is_ok()
            && &kind == b"adtl";
        if !framing && !marks {
            ids.push(String::from_utf8_lossy(&chunk.id).trim_end().to_string());
        }
    }
    ids
}

/// One chunk of a file: its id, where its body starts and how long it is.
struct Chunk {
    id: [u8; 4],
    body: u64,
    size: u64,
}

/// **Every chunk of a WAV, an RF64 or a W64**, in order, with the container
/// and where the file ends; `None` for any other file. An RF64's samples are
/// as long as its `ds64` says.
fn walk<R: Read + Seek>(source: &mut R) -> Option<(Container, Vec<Chunk>, u64)> {
    let end = source.seek(SeekFrom::End(0)).ok()?;
    let mut head = [0u8; 16];
    source.seek(SeekFrom::Start(0)).ok()?;
    source.read_exact(&mut head[..12]).ok()?;
    let mut chunks = Vec::new();
    if matches!(&head[0..4], b"RIFF" | b"RF64") && &head[8..12] == b"WAVE" {
        let container = if &head[0..4] == b"RF64" {
            Container::Rf64
        } else {
            Container::Wav
        };
        let (mut at, mut ds64_data) = (12u64, None);
        while at + 8 <= end {
            let mut chunk = [0u8; 8];
            source.seek(SeekFrom::Start(at)).ok()?;
            source.read_exact(&mut chunk).ok()?;
            let id = [chunk[0], chunk[1], chunk[2], chunk[3]];
            let mut size = u64::from(u32::from_le_bytes([chunk[4], chunk[5], chunk[6], chunk[7]]));
            if &id == b"ds64" {
                let mut sizes = [0u8; 16];
                source.read_exact(&mut sizes).ok()?;
                ds64_data = Some(u64::from_le_bytes(sizes[8..16].try_into().ok()?));
            }
            if &id == b"data" && size == u64::from(u32::MAX) {
                size = ds64_data.unwrap_or(end - at - 8);
            }
            chunks.push(Chunk {
                id,
                body: at + 8,
                size,
            });
            at += 8 + size + (size & 1);
        }
        return Some((container, chunks, end));
    }
    source.seek(SeekFrom::Start(0)).ok()?;
    source.read_exact(&mut head).ok()?;
    if head != W64_RIFF {
        return None;
    }
    let mut at = 40u64;
    while at + 24 <= end {
        let mut chunk = [0u8; 24];
        source.seek(SeekFrom::Start(at)).ok()?;
        source.read_exact(&mut chunk).ok()?;
        let size = u64::from_le_bytes(chunk[16..24].try_into().ok()?);
        if size < 24 {
            break;
        }
        if let Some(id) = w64_id(&chunk[..16]) {
            chunks.push(Chunk {
                id,
                body: at + 24,
                size: size - 24,
            });
        }
        at += size.div_ceil(8) * 8;
    }
    Some((Container::W64, chunks, end))
}

/// The body of a chunk, up to a mebibyte; `None` past that or unreadable.
fn body_of<R: Read + Seek>(source: &mut R, chunk: &Chunk) -> Option<Vec<u8>> {
    if chunk.size > 1 << 20 {
        return None;
    }
    let mut body = vec![0u8; chunk.size as usize];
    source.seek(SeekFrom::Start(chunk.body)).ok()?;
    source.read_exact(&mut body).ok()?;
    Some(body)
}

/// **The cue points of the file at `path`**: each its frame and its label
/// (empty for none), in the order of their frames -- the markers a WAV, an
/// RF64 or a W64 keeps in its `cue ` chunk, named by the `labl` entries of
/// its `LIST` `adtl` chunk. Empty for another file, and for one with none.
#[must_use]
pub fn cue_points(path: &str) -> Vec<(u64, String)> {
    match crate::platform::files::File::open(path) {
        Ok(mut source) => cue_points_in(&mut source),
        Err(_) => Vec::new(),
    }
}

/// [`cue_points`] over any source.
#[must_use]
pub fn cue_points_in<R: Read + Seek>(source: &mut R) -> Vec<(u64, String)> {
    let Some((_, chunks, _)) = walk(source) else {
        return Vec::new();
    };
    let mut labels = std::collections::HashMap::new();
    for chunk in chunks.iter().filter(|c| &c.id == b"LIST") {
        let Some(body) = body_of(source, chunk).filter(|b| b.starts_with(b"adtl")) else {
            continue;
        };
        let mut at = 4;
        while at + 8 <= body.len() {
            let size = u32::from_le_bytes(body[at + 4..at + 8].try_into().unwrap()) as usize;
            let Some(data) = body.get(at + 8..at + 8 + size) else {
                break;
            };
            if &body[at..at + 4] == b"labl" && size >= 4 {
                let id = u32::from_le_bytes(data[0..4].try_into().unwrap());
                let text = String::from_utf8_lossy(&data[4..]);
                labels.insert(id, text.trim_end_matches('\0').to_string());
            }
            at += 8 + size + (size & 1);
        }
    }
    let Some(cue) = chunks.iter().find(|c| &c.id == b"cue ") else {
        return Vec::new();
    };
    let Some(body) = body_of(source, cue).filter(|b| b.len() >= 4) else {
        return Vec::new();
    };
    let count = u32::from_le_bytes(body[0..4].try_into().unwrap()) as usize;
    let mut points: Vec<(u64, String)> = body[4..]
        .as_chunks::<24>()
        .0
        .iter()
        .take(count)
        .map(|point| {
            let id = u32::from_le_bytes(point[0..4].try_into().unwrap());
            let frame = u32::from_le_bytes(point[20..24].try_into().unwrap());
            (
                u64::from(frame),
                labels.get(&id).cloned().unwrap_or_default(),
            )
        })
        .collect();
    points.sort_by_key(|(frame, _)| *frame);
    points
}

/// **`points` written into the file at `path` as its cue points**, each a
/// frame and a label (empty for none): a `cue ` chunk and a `LIST` `adtl`
/// chunk of `labl` entries, added after what the file holds, and its size
/// said again -- a WAV's and a W64's header, an RF64's `ds64`. What a save
/// does to the file it has just written; a file that holds cue points
/// already is refused, and so is a WAV they would take past 4 GB.
///
/// # Errors
/// A file that is no WAV, RF64 or W64, or that cannot be written.
pub fn write_cue_points(path: &str, points: &[(u64, String)]) -> Result<(), String> {
    if points.is_empty() {
        return Ok(());
    }
    let err = |e: std::io::Error| format!("{path}: {e}");
    let mut file = crate::platform::files::File::edit(path).map_err(err)?;
    let (container, chunks, end) =
        walk(&mut file).ok_or_else(|| format!("{path}: not a WAV, RF64 or W64 file"))?;
    if chunks.iter().any(|c| &c.id == b"cue ") {
        return Err(format!("{path} holds cue points already"));
    }
    let mut cue = (points.len() as u32).to_le_bytes().to_vec();
    let mut labels = b"adtl".to_vec();
    for (i, (frame, label)) in points.iter().enumerate() {
        let id = i as u32 + 1;
        let frame =
            u32::try_from(*frame).map_err(|_| format!("{path}: a cue point past 2^32 frames"))?;
        cue.extend(id.to_le_bytes());
        cue.extend(frame.to_le_bytes());
        cue.extend(b"data");
        cue.extend([0u8; 8]);
        cue.extend(frame.to_le_bytes());
        if !label.is_empty() {
            let size = 4 + label.len() + 1;
            labels.extend(b"labl");
            labels.extend((size as u32).to_le_bytes());
            labels.extend(id.to_le_bytes());
            labels.extend(label.as_bytes());
            labels.push(0);
            if size & 1 == 1 {
                labels.push(0);
            }
        }
    }
    let mut added = Vec::new();
    let chunk = |added: &mut Vec<u8>, id: &[u8; 4], body: &[u8]| match container {
        Container::Wav | Container::Rf64 => {
            added.extend(id);
            added.extend((body.len() as u32).to_le_bytes());
            added.extend(body);
            if body.len() & 1 == 1 {
                added.push(0);
            }
        }
        Container::W64 => {
            let guid = if id == b"LIST" {
                W64_LIST
            } else {
                w64_guid(id)
            };
            added.extend(guid);
            added.extend((body.len() as u64 + 24).to_le_bytes());
            added.extend(body);
            added.resize(added.len().div_ceil(8) * 8, 0);
        }
    };
    chunk(&mut added, b"cue ", &cue);
    if labels.len() > 4 {
        chunk(&mut added, b"LIST", &labels);
    }
    // a chunk starts where the one before it ends, padded as the container
    // pads: a WAV's to an even length, a W64's to 8
    let align = match container {
        Container::Wav | Container::Rf64 => 2,
        Container::W64 => 8,
    };
    let from = end.div_ceil(align) * align;
    let total = from + added.len() as u64;
    if container == Container::Wav && total - 8 > u64::from(u32::MAX) {
        return Err(format!("{path}: its cue points would take it past 4 GB"));
    }
    file.seek(SeekFrom::Start(end)).map_err(err)?;
    file.write_all(&vec![0u8; (from - end) as usize])
        .map_err(err)?;
    file.write_all(&added).map_err(err)?;
    match container {
        Container::Wav => {
            file.seek(SeekFrom::Start(4)).map_err(err)?;
            file.write_all(&((total - 8) as u32).to_le_bytes())
                .map_err(err)?;
        }
        Container::Rf64 => {
            let ds64 = chunks
                .iter()
                .find(|c| &c.id == b"ds64")
                .ok_or_else(|| format!("{path}: an RF64 with no ds64"))?;
            file.seek(SeekFrom::Start(ds64.body)).map_err(err)?;
            file.write_all(&(total - 8).to_le_bytes()).map_err(err)?;
        }
        Container::W64 => {
            file.seek(SeekFrom::Start(16)).map_err(err)?;
            file.write_all(&total.to_le_bytes()).map_err(err)?;
        }
    }
    file.flush().map_err(err)
}

/// **The tags of the RIFF or RF64 file at `path`**: its `LIST` `INFO`
/// chunk's fields, each by the name the field is known by (`INAM` is the
/// title, `IART` the artist, ...) or its own id where it has none, in the
/// order they come. Empty for another container, for a file with none and
/// for one that cannot be read.
#[must_use]
pub fn tags(path: &str) -> Vec<(String, String)> {
    match crate::platform::files::File::open(path) {
        Ok(mut source) => tags_in(&mut source),
        Err(_) => Vec::new(),
    }
}

/// [`tags`] over any source: what a page reads from the head it was handed.
#[must_use]
pub fn tags_in<R: Read + Seek>(source: &mut R) -> Vec<(String, String)> {
    chunk_in(source, b"LIST", |body| body.starts_with(b"INFO"))
        .map(|body| info_fields(&body[4..]))
        .unwrap_or_default()
}

/// **The time reference of a Broadcast Wave file**: the frame of the day,
/// counted from midnight at the file's own rate, its first frame was
/// recorded at -- the `bext` chunk's `TimeReference` (EBU Tech 3285), what
/// a spot to the original time places its samples by. `None` for a file
/// with no `bext` chunk, another container, or one that cannot be read.
#[must_use]
pub fn time_reference_in<R: Read + Seek>(source: &mut R) -> Option<u64> {
    // Description (256), Originator (32), OriginatorReference (32),
    // OriginationDate (10) and OriginationTime (8) come first
    const AT: usize = 338;
    let body = chunk_in(source, b"bext", |body| body.len() >= AT + 8)?;
    let low = u32::from_le_bytes(body[AT..AT + 4].try_into().ok()?);
    let high = u32::from_le_bytes(body[AT + 4..AT + 8].try_into().ok()?);
    Some(u64::from(high) << 32 | u64::from(low))
}

/// **The body of the first chunk `id` of a RIFF or RF64 file that `accept`
/// takes**, up to a mebibyte long: what a reader of one of its metadata
/// chunks walks the file for. `None` for another container, for a file
/// with none, and for one that cannot be read.
fn chunk_in<R: Read + Seek>(
    source: &mut R,
    id: &[u8; 4],
    accept: impl Fn(&[u8]) -> bool,
) -> Option<Vec<u8>> {
    let mut head = [0u8; 12];
    source.seek(SeekFrom::Start(0)).ok()?;
    source.read_exact(&mut head).ok()?;
    if !matches!(&head[0..4], b"RIFF" | b"RF64") || &head[8..12] != b"WAVE" {
        return None;
    }
    let end = source.seek(SeekFrom::End(0)).ok()?;
    let mut at = 12u64;
    while at + 8 <= end {
        let mut chunk = [0u8; 8];
        if source.seek(SeekFrom::Start(at)).is_err() || source.read_exact(&mut chunk).is_err() {
            break;
        }
        let size = u64::from(u32::from_le_bytes([chunk[4], chunk[5], chunk[6], chunk[7]]));
        if &chunk[0..4] == b"data" && size == u64::from(u32::MAX) {
            break;
        }
        if &chunk[0..4] == id && (4..=1 << 20).contains(&size) {
            let mut body = vec![0u8; size as usize];
            if source.read_exact(&mut body).is_ok() && accept(&body) {
                return Some(body);
            }
        }
        at += 8 + size + (size & 1);
    }
    None
}

/// The fields of an `INFO` list's body, named.
fn info_fields(mut body: &[u8]) -> Vec<(String, String)> {
    let mut fields = Vec::new();
    while body.len() >= 8 {
        let id = &body[0..4];
        let size = u32::from_le_bytes([body[4], body[5], body[6], body[7]]) as usize;
        let Some(text) = body.get(8..8 + size) else {
            break;
        };
        let value = String::from_utf8_lossy(text)
            .trim_end_matches('\0')
            .trim()
            .to_string();
        if !value.is_empty() {
            let name = match id {
                b"INAM" => "Title",
                b"IART" => "Artist",
                b"IPRD" => "Album",
                b"ICMT" => "Comment",
                b"ICRD" => "Date",
                b"IGNR" => "Genre",
                b"ITRK" | b"IPRT" => "Track",
                b"ISFT" => "Software",
                b"ICOP" => "Copyright",
                b"IENG" => "Engineer",
                b"ISRC" => "Source",
                b"IKEY" => "Keywords",
                _ => "",
            };
            let name = if name.is_empty() {
                String::from_utf8_lossy(id).trim_end().to_string()
            } else {
                name.to_string()
            };
            fields.push((name, value));
        }
        let step = 8 + size + (size & 1);
        body = body.get(step..).unwrap_or_default();
    }
    fields
}

/// A W64 body's `fmt ` chunk and where its samples are. Each chunk is a GUID
/// and a 64-bit size that counts its own 24 bytes, padded to 8.
fn w64_chunks<R: Read + Seek>(
    source: &mut R,
    end: u64,
) -> Result<(Vec<u8>, u64, Option<u64>), String> {
    let io = |e: std::io::Error| e.to_string();
    let mut fmt = None;
    // The riff GUID, the file size and the wave GUID.
    let mut at = 40u64;
    while at + 24 <= end {
        source.seek(SeekFrom::Start(at)).map_err(io)?;
        let mut chunk = [0u8; 24];
        source.read_exact(&mut chunk).map_err(io)?;
        let size = u64::from_le_bytes(chunk[16..24].try_into().unwrap());
        if size < 24 {
            return Err("a chunk smaller than its own header".into());
        }
        let body = at + 24;
        if chunk[..16] == w64_guid(b"fmt ") {
            let mut bytes = vec![0u8; (size - 24).min(64) as usize];
            source.read_exact(&mut bytes).map_err(io)?;
            fmt = Some(bytes);
        } else if chunk[..16] == w64_guid(b"data") {
            let fmt = fmt.ok_or("the data chunk comes before the format")?;
            return Ok((fmt, body, Some(size - 24)));
        }
        at += size.div_ceil(8) * 8;
    }
    Err("no data chunk".into())
}

/// **The header of a file whose body is `data_bytes` of samples**, in its
/// container: what a writer puts before the samples, and writes again once it
/// knows how many there were.
///
/// **A WAV keeps room to become an RF64**, the way EBU Tech 3306 says to
/// write one: a `JUNK` chunk the size of a `ds64` before its format, so the
/// header is as long as an RF64's. A body past what 32 bits count is then the
/// same header in place, `RIFF` turned to `RF64` and `JUNK` to `ds64` with
/// the real sizes: a writer that only learns the length at its close (a
/// render, a recording, a page's writer in pieces) never has to move the
/// samples, and a `.wav` of hours is written rather than refused at 4 GB.
pub fn header(
    container: Container,
    channels: usize,
    sample_rate: f64,
    encoding: Encoding,
    data_bytes: u64,
) -> Result<Vec<u8>, String> {
    let (tag, bits) = encoding.tag_bits();
    let channels16 = u16::try_from(channels).map_err(|_| format!("{channels} channels"))?;
    let rate = sample_rate.round() as u32;
    let block = channels16 * encoding.bytes() as u16;
    let mut fmt = Vec::with_capacity(16);
    fmt.extend_from_slice(&tag.to_le_bytes());
    fmt.extend_from_slice(&channels16.to_le_bytes());
    fmt.extend_from_slice(&rate.to_le_bytes());
    fmt.extend_from_slice(&(rate * u32::from(block)).to_le_bytes());
    fmt.extend_from_slice(&block.to_le_bytes());
    fmt.extend_from_slice(&bits.to_le_bytes());
    let mut out = Vec::with_capacity(104);
    match container {
        Container::Wav => {
            match u32::try_from(72 + data_bytes) {
                // what 32 bits count: a WAV, the ds64's room left as JUNK
                Ok(riff) => {
                    out.extend_from_slice(b"RIFF");
                    out.extend_from_slice(&riff.to_le_bytes());
                    out.extend_from_slice(b"WAVEJUNK");
                    out.extend_from_slice(&28u32.to_le_bytes());
                    out.extend_from_slice(&[0u8; 28]);
                    out.extend_from_slice(b"fmt ");
                    out.extend_from_slice(&16u32.to_le_bytes());
                    out.extend_from_slice(&fmt);
                    out.extend_from_slice(b"data");
                    out.extend_from_slice(&(data_bytes as u32).to_le_bytes());
                }
                Err(_) => {
                    return header(Container::Rf64, channels, sample_rate, encoding, data_bytes);
                }
            }
        }
        Container::Rf64 => {
            let frames = data_bytes / u64::from(block.max(1));
            out.extend_from_slice(b"RF64");
            out.extend_from_slice(&u32::MAX.to_le_bytes());
            out.extend_from_slice(b"WAVEds64");
            out.extend_from_slice(&28u32.to_le_bytes());
            // The RIFF size counts everything after its own eight bytes.
            out.extend_from_slice(&(72 + data_bytes).to_le_bytes());
            out.extend_from_slice(&data_bytes.to_le_bytes());
            out.extend_from_slice(&frames.to_le_bytes());
            out.extend_from_slice(&0u32.to_le_bytes());
            out.extend_from_slice(b"fmt ");
            out.extend_from_slice(&16u32.to_le_bytes());
            out.extend_from_slice(&fmt);
            out.extend_from_slice(b"data");
            out.extend_from_slice(&u32::MAX.to_le_bytes());
        }
        Container::W64 => {
            out.extend_from_slice(&W64_RIFF);
            // The whole file: this header's 104 bytes and the body, which
            // is the last chunk and so is not padded.
            out.extend_from_slice(&(104 + data_bytes).to_le_bytes());
            out.extend_from_slice(&w64_guid(b"wave"));
            out.extend_from_slice(&w64_guid(b"fmt "));
            out.extend_from_slice(&40u64.to_le_bytes());
            out.extend_from_slice(&fmt);
            out.extend_from_slice(&w64_guid(b"data"));
            out.extend_from_slice(&(24 + data_bytes).to_le_bytes());
        }
    }
    Ok(out)
}

/// The integer a `bits`-bit file stores for the sample `s`: scaled by what
/// [`Encoding::decode`] divides by, rounded, and held to the integers there
/// are, so `1.0`, which is one past the largest, is the largest. **An integer
/// read from a file is written back as itself**, and a file saved with no edit
/// holds the samples it held. Every writer quantizes through it, so a file and
/// a page's piece of one hold the same bytes for the same samples.
pub fn quantize(s: f32, bits: u16) -> i32 {
    let scale = (1u64 << (bits - 1)) as f64;
    (f64::from(s) * scale).round().clamp(-scale, scale - 1.0) as i32
}

/// Appends `samples`, encoded, to `out`: the body every container shares.
pub fn encode(samples: &[f32], encoding: Encoding, out: &mut Vec<u8>) {
    out.reserve(samples.len() * encoding.bytes());
    match encoding {
        Encoding::F32 => samples
            .iter()
            .for_each(|s| out.extend_from_slice(&s.to_le_bytes())),
        Encoding::F64 => samples
            .iter()
            .for_each(|&s| out.extend_from_slice(&(s as f64).to_le_bytes())),
        Encoding::U8 => samples
            .iter()
            .for_each(|&s| out.push((quantize(s, 8) + 128) as u8)),
        Encoding::I16 | Encoding::I24 | Encoding::I24In4 | Encoding::I32 => {
            let bits = encoding.tag_bits().1;
            let width = encoding.bytes();
            for &s in samples {
                out.extend_from_slice(&quantize(s, bits).to_le_bytes()[..width]);
            }
        }
    }
}

/// **A file written as it goes**: a header with no sizes yet, the body
/// appended as it arrives, and the header written again with the sizes at
/// [`Writer::finalize`]. The container is the path's ([`Container::for_path`]).
///
/// The file takes its name at [`Writer::finalize`] ([`Whole`]): a writer
/// dropped before leaves whatever was at the path as it was. A recording is
/// written where it was asked for instead ([`Writer::record`]).
pub struct Writer {
    path: String,
    file: std::io::BufWriter<Whole>,
    container: Container,
    channels: usize,
    sample_rate: f64,
    encoding: Encoding,
    data_bytes: u64,
    bytes: Vec<u8>,
}

impl Writer {
    /// Creates the file at `path` for `channels` channels at `sample_rate`,
    /// in the encoding named `sample_format` ([`Encoding::named`]).
    pub fn create(
        path: &str,
        channels: usize,
        sample_rate: f64,
        sample_format: &str,
    ) -> Result<Self, String> {
        Self::create_in(
            path,
            Container::for_path(path),
            channels,
            sample_rate,
            sample_format,
        )
    }

    /// [`Writer::create`] in a container a caller names rather than the
    /// path's.
    pub fn create_in(
        path: &str,
        container: Container,
        channels: usize,
        sample_rate: f64,
        sample_format: &str,
    ) -> Result<Self, String> {
        let file = || Whole::create(path).map_err(|e| format!("{path}: {e}"));
        Self::over(path, file, container, channels, sample_rate, sample_format)
    }

    /// [`Writer::create`] **at the path from the first sample**, over what is
    /// there: what a recording is written with, so a process that dies under
    /// it leaves what was recorded.
    pub fn record(
        path: &str,
        channels: usize,
        sample_rate: f64,
        sample_format: &str,
    ) -> Result<Self, String> {
        let file = || Whole::in_place(path).map_err(|e| format!("{path}: {e}"));
        let container = Container::for_path(path);
        Self::over(path, file, container, channels, sample_rate, sample_format)
    }

    /// The header written over `file`, which is made once the rest is known
    /// to be writable.
    fn over(
        path: &str,
        file: impl FnOnce() -> Result<Whole, String>,
        container: Container,
        channels: usize,
        sample_rate: f64,
        sample_format: &str,
    ) -> Result<Self, String> {
        let encoding = Encoding::named(sample_format)?;
        let head = header(container, channels, sample_rate, encoding, 0)
            .map_err(|e| format!("{path}: {e}"))?;
        let mut file = std::io::BufWriter::with_capacity(1 << 16, file()?);
        file.write_all(&head).map_err(|e| format!("{path}: {e}"))?;
        Ok(Self {
            path: path.to_string(),
            file,
            container,
            channels,
            sample_rate,
            encoding,
            data_bytes: 0,
            bytes: Vec::new(),
        })
    }

    /// Appends interleaved samples. A WAV that grows past 4 GB is closed as
    /// an RF64 ([`header`]).
    pub fn write(&mut self, samples: &[f32]) -> Result<(), String> {
        let add = (samples.len() * self.encoding.bytes()) as u64;
        self.bytes.clear();
        encode(samples, self.encoding, &mut self.bytes);
        self.file
            .write_all(&self.bytes)
            .map_err(|e| format!("{}: {e}", self.path))?;
        self.data_bytes += add;
        Ok(())
    }

    /// Pads the body as the container wants, writes the header again with
    /// the sizes, and names the file.
    pub fn finalize(mut self) -> Result<(), String> {
        let err = |e: std::io::Error| format!("{}: {e}", self.path);
        // A RIFF chunk is padded to an even length. W64 pads to 8, but the
        // data is the last chunk, and a reader that sizes a W64 by its file's
        // length would read the padding as one more frame.
        let pad = match self.container {
            Container::Wav | Container::Rf64 => (self.data_bytes & 1) as usize,
            Container::W64 => 0,
        };
        self.file.write_all(&[0u8; 8][..pad]).map_err(err)?;
        let head = header(
            self.container,
            self.channels,
            self.sample_rate,
            self.encoding,
            self.data_bytes,
        )
        .map_err(|e| format!("{}: {e}", self.path))?;
        self.file.seek(SeekFrom::Start(0)).map_err(err)?;
        self.file.write_all(&head).map_err(err)?;
        let file = self.file.into_inner().map_err(|e| err(e.into_error()))?;
        file.finish().map_err(err)
    }
}

/// The `fmt ` chunk: the encoding, the channel count and the rate.
fn parse_fmt(fmt: &[u8]) -> Result<(Encoding, usize, f64), String> {
    if fmt.len() < 16 {
        return Err("a format chunk too short to read".into());
    }
    let u16_at = |i: usize| u16::from_le_bytes([fmt[i], fmt[i + 1]]);
    let mut tag = u16_at(0);
    let channels = u16_at(2) as usize;
    let sample_rate = u32::from_le_bytes([fmt[4], fmt[5], fmt[6], fmt[7]]) as f64;
    let block = u16_at(12) as usize;
    let bits = u16_at(14);
    // WAVE_FORMAT_EXTENSIBLE names the real format in the first two bytes of
    // its sub-format GUID.
    if tag == 0xFFFE {
        if fmt.len() < 26 {
            return Err("an extensible format chunk too short to read".into());
        }
        tag = u16_at(24);
    }
    let encoding = match (tag, bits) {
        (1, 8) => Encoding::U8,
        (1, 16) => Encoding::I16,
        // The block says how wide a sample's slot is: 24 bits are packed
        // in three bytes, or kept in four.
        (1, 24) if channels > 0 && block == 4 * channels => Encoding::I24In4,
        (1, 24) => Encoding::I24,
        (1, 32) => Encoding::I32,
        (3, 32) => Encoding::F32,
        (3, 64) => Encoding::F64,
        _ => return Err(format!("format {tag} at {bits} bits is not PCM")),
    };
    if channels == 0 || sample_rate <= 0.0 {
        return Err("a format with no channels or no rate".into());
    }
    Ok((encoding, channels, sample_rate))
}

/// An open PCM file, read by frame.
pub struct Reader {
    layout: Layout,
    file: crate::platform::files::File,
    bytes: Vec<u8>,
}

impl Reader {
    /// Opens the file `layout` describes.
    pub fn open(layout: &Layout) -> Result<Self, String> {
        let file = crate::platform::files::File::open(&layout.path)
            .map_err(|e| format!("{}: {e}", layout.path))?;
        Ok(Self {
            layout: layout.clone(),
            file,
            bytes: Vec::new(),
        })
    }

    /// The layout it reads.
    pub fn layout(&self) -> &Layout {
        &self.layout
    }

    /// Reads up to `frames` frames from `frame` on into `out`, interleaved,
    /// replacing what it held. Returns how many frames were read: fewer at the
    /// end of the file, none past it.
    pub fn read(
        &mut self,
        frame: u64,
        frames: usize,
        out: &mut Vec<f32>,
    ) -> std::io::Result<usize> {
        read_frames(
            &mut self.file,
            &self.layout,
            frame,
            frames,
            &mut self.bytes,
            out,
        )
    }
}

/// Frames read at a time by [`fold_blocks`].
const FOLD_BLOCK: usize = 1 << 14;

/// **The PCM file at `path`, read from its first frame to its last a block
/// at a time**, each block handed to `fold` interleaved, while `live`
/// holds, and `progress` told the frames done and the frames it comes to:
/// the one pass every measure of a whole file makes (its peaks, its
/// statistics). Answers the file's layout and the frames read.
pub fn fold_blocks(
    path: &str,
    live: &std::sync::atomic::AtomicBool,
    mut progress: impl FnMut(u64, u64),
    mut fold: impl FnMut(&[f32]),
) -> Result<(Layout, u64), String> {
    let layout = Layout::open(path)?;
    let mut reader = Reader::open(&layout)?;
    let mut block = Vec::new();
    let mut at = 0;
    while at < layout.frames {
        if !live.load(std::sync::atomic::Ordering::Acquire) {
            return Err(crate::platform::CALLED_OFF.into());
        }
        let read = reader
            .read(at, FOLD_BLOCK, &mut block)
            .map_err(|e| format!("{path}: {e}"))?;
        if read == 0 {
            break;
        }
        fold(&block);
        at += read as u64;
        progress(at, layout.frames);
    }
    Ok((layout, at))
}

/// [`Reader::read`] over any source: up to `frames` frames from `frame` on,
/// decoded into `out` through the scratch `bytes`.
pub fn read_frames<R: Read + Seek>(
    source: &mut R,
    layout: &Layout,
    frame: u64,
    frames: usize,
    bytes: &mut Vec<u8>,
    out: &mut Vec<f32>,
) -> std::io::Result<usize> {
    out.clear();
    let available = layout.frames.saturating_sub(frame);
    let frames = (frames as u64).min(available) as usize;
    if frames == 0 {
        return Ok(0);
    }
    let width = layout.frame_bytes();
    bytes.resize(frames * width, 0);
    source.seek(SeekFrom::Start(layout.data_offset + frame * width as u64))?;
    source.read_exact(bytes)?;
    let encoding = layout.encoding;
    out.extend(
        bytes
            .chunks_exact(encoding.bytes())
            .map(|b| encoding.decode(b)),
    );
    Ok(frames)
}
#[cfg(test)]
mod tests {
    use super::*;

    /// **An integer decoded and encoded is itself**, every one of 8 and 16
    /// bits and a spread of the wider ones' with both ends: a file saved with
    /// no edit is the file that was opened.
    #[test]
    fn an_integer_read_is_written_back_as_itself() {
        let through = |encoding: Encoding, bytes: &[u8]| {
            let mut out = Vec::new();
            encode(&[encoding.decode(bytes)], encoding, &mut out);
            assert_eq!(out, bytes, "{encoding:?}");
        };
        for v in 0..=u8::MAX {
            through(Encoding::U8, &[v]);
        }
        for v in i16::MIN..=i16::MAX {
            through(Encoding::I16, &v.to_le_bytes());
        }
        let ends = 1i32 << 23;
        for v in (-ends..ends).step_by(997).chain([ends - 1, -1, 0, 1]) {
            through(Encoding::I24, &v.to_le_bytes()[..3]);
            through(Encoding::I24In4, &v.to_le_bytes());
        }
        // 32 bits are more than a sample holds: the ones it says come back
        for v in (i32::MIN..i32::MAX - 256).step_by(1 << 20) {
            through(Encoding::I32, &v.to_le_bytes());
        }
        assert_eq!(quantize(1.0, 32), i32::MAX);
        assert_eq!(quantize(-2.0, 16), i32::from(i16::MIN));
    }

    /// **24 bits in four bytes** read as the file has them: the slot's width
    /// is the format's block, not the bit depth's.
    #[test]
    fn twenty_four_bits_in_four_byte_slots_read_back() {
        let samples = [0.5f32, -0.25, 0.999, -1.0];
        let mut body = Vec::new();
        encode(&samples, Encoding::I24In4, &mut body);
        assert_eq!(body.len(), samples.len() * 4);
        let mut file = header(
            Container::Wav,
            2,
            48_000.0,
            Encoding::I24In4,
            body.len() as u64,
        )
        .unwrap();
        file.extend_from_slice(&body);
        let mut source = std::io::Cursor::new(file);
        let layout = Layout::parse(&mut source, "x.wav").unwrap();
        assert_eq!(layout.encoding, Encoding::I24In4);
        assert_eq!((layout.channels, layout.frames), (2, 2));
        let (mut bytes, mut out) = (Vec::new(), Vec::new());
        read_frames(&mut source, &layout, 0, 2, &mut bytes, &mut out).unwrap();
        for (read, wrote) in out.iter().zip(samples) {
            assert!((read - wrote).abs() < 1e-6, "{read} for {wrote}");
        }
    }

    /// A directory of this test's own, emptied first.
    fn scratch(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("clausters-pcm-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// **Three containers, one body**: what a writer writes in each reads
    /// back frame for frame, from anywhere in it, and the header says what
    /// was written.
    #[test]
    fn every_container_reads_back_what_was_written() {
        let dir = scratch("containers");
        let values: Vec<f32> = (0..2_001 * 2)
            .map(|i| ((i % 97) as f32 - 48.0) / 64.0)
            .collect();
        for (name, container) in [
            ("t.wav", Container::Wav),
            ("t.w64", Container::W64),
            ("t.rf64", Container::Rf64),
        ] {
            for (format, step) in [
                ("double", 0.0),
                ("float", 0.0),
                ("int32", 1e-7),
                ("int24", 2e-7),
                ("int16", 6e-5),
                ("int8", 1.6e-2),
            ] {
                let path = dir.join(format!("{format}-{name}"));
                let path = path.to_str().unwrap();
                let mut w = Writer::create(path, 2, 44_100.0, format).unwrap();
                // In two runs, as a stream arrives.
                w.write(&values[..1_000]).unwrap();
                w.write(&values[1_000..]).unwrap();
                w.finalize().unwrap();
                let layout = Layout::open(path).unwrap();
                assert_eq!(layout.container, container, "{path}");
                assert_eq!(layout.encoding.name(), format, "{path}");
                assert_eq!((layout.channels, layout.frames), (2, 2_001), "{path}");
                assert_eq!(layout.sample_rate, 44_100.0);
                let mut reader = Reader::open(&layout).unwrap();
                let mut out = Vec::new();
                assert_eq!(reader.read(1_500, 501, &mut out).unwrap(), 501);
                for (i, v) in out.iter().enumerate() {
                    assert!((v - values[3_000 + i]).abs() <= step, "{path}: {i}");
                }
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// **A WAV keeps an RF64's room and becomes one past 4 GB**, in place:
    /// the two headers are one length, so a writer that learns at its close
    /// that the body outgrew 32 bits rewrites the header and nothing else.
    #[test]
    fn a_wav_becomes_an_rf64_in_place_past_four_gigabytes() {
        let wav = header(Container::Wav, 1, 48_000.0, Encoding::I16, 100).unwrap();
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(&wav[12..16], b"JUNK", "the ds64's room, kept");
        let past = header(Container::Wav, 1, 48_000.0, Encoding::I16, 5 << 30).unwrap();
        assert_eq!(&past[0..4], b"RF64");
        assert_eq!(&past[12..16], b"ds64");
        assert_eq!(wav.len(), past.len(), "one length, so nothing moves");
        let rf64 = header(Container::Rf64, 1, 48_000.0, Encoding::I16, 5 << 30).unwrap();
        assert_eq!(past, rf64);
        let w64 = header(Container::W64, 1, 48_000.0, Encoding::I16, 5 << 30).unwrap();
        assert_eq!(w64.len(), 104);
    }

    /// **A `.wav` that grew past 4 GB reads back as the RF64 it became**:
    /// the header a writer rewrites at its close over a body it never moved.
    /// Written as the header of a body past 32 bits over a short one, since
    /// a real one is gigabytes; what is checked is that the reader takes
    /// the header the writer left.
    #[test]
    fn a_wav_promoted_at_its_close_reads_as_an_rf64() {
        let dir = scratch("promoted");
        let path = dir.join("long.wav");
        let path = path.to_str().unwrap();
        let mut w = Writer::create(path, 1, 48_000.0, "float").unwrap();
        w.write(&[0.25, -0.5, 0.75]).unwrap();
        w.finalize().unwrap();
        let mut bytes = std::fs::read(path).unwrap();
        let head = header(Container::Wav, 1, 48_000.0, Encoding::F32, 12).unwrap();
        assert_eq!(&bytes[..head.len()], &head[..], "a WAV while it fits");
        // the same body under the header it would get past 4 GB, its ds64
        // stating the body's real size
        let mut rf64 = header(Container::Wav, 1, 48_000.0, Encoding::F32, 5 << 30).unwrap();
        rf64[28..36].copy_from_slice(&12u64.to_le_bytes());
        bytes[..rf64.len()].copy_from_slice(&rf64);
        std::fs::write(path, &bytes).unwrap();
        let layout = Layout::open(path).unwrap();
        assert_eq!(layout.container, Container::Rf64);
        assert_eq!(layout.frames, 3);
        let mut out = Vec::new();
        Reader::open(&layout).unwrap().read(0, 3, &mut out).unwrap();
        assert_eq!(out, [0.25, -0.5, 0.75]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A compressed or foreign file is refused by name rather than read as
    /// noise.
    #[test]
    fn a_file_that_is_not_pcm_wav_is_refused() {
        let dir = scratch("foreign");
        let path = dir.join("x.wav");
        std::fs::write(&path, b"OggS not a wave file at all").unwrap();
        let e = Layout::open(path.to_str().unwrap()).unwrap_err();
        assert!(e.contains("not a PCM WAV"), "{e}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// **A file's cue points are its markers**: written after its samples
    /// in each container, read back with their labels, the samples where
    /// they were, nothing left that a save would lose, and a second writing
    /// refused.
    #[test]
    fn cue_points_are_written_and_read_in_each_container() {
        let dir = std::env::temp_dir().join(format!("clausters-cues-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let points = vec![
            (0, "intro".to_string()),
            (3, String::new()),
            (5, "end".into()),
        ];
        for name in ["marked.wav", "marked.rf64", "marked.w64"] {
            let path = dir.join(name);
            let at = path.to_str().unwrap();
            let mut writer = Writer::create(at, 1, 48000.0, "int16").unwrap();
            writer
                .write(&[0.0, 0.25, 0.5, -0.5, 0.125, 1.0, 0.0])
                .unwrap();
            writer.finalize().unwrap();
            write_cue_points(at, &points).unwrap();
            assert_eq!(cue_points(at), points, "{name}");
            assert_eq!(Layout::open(at).unwrap().frames, 7, "{name}");
            assert!(chunks_beside(at).is_empty(), "{name}");
            assert!(write_cue_points(at, &points).is_err(), "{name}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// **The chunks beside the samples are named**, after the data too, but
    /// for the markers a save writes again, and a file this writes has none.
    #[test]
    fn the_chunks_beside_the_samples_are_named() {
        let dir = std::env::temp_dir().join(format!("clausters-chunks-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("marked.wav");
        let at = path.to_str().unwrap();
        let mut bytes = header(Container::Wav, 1, 48000.0, Encoding::I16, 4).unwrap();
        bytes.extend([0u8; 4]);
        bytes.extend(b"cue \x04\0\0\0\0\0\0\0LIST\x03\0\0\0abc\0");
        bytes.extend(b"LIST\x04\0\0\0adtl");
        std::fs::write(&path, &bytes).unwrap();
        assert_eq!(chunks_beside(at), ["LIST"], "the markers are written again");
        let plain = header(Container::Wav, 1, 48000.0, Encoding::I16, 0).unwrap();
        std::fs::write(&path, plain).unwrap();
        assert!(chunks_beside(at).is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// **A WAV's INFO fields are its tags**, named, after the samples too;
    /// a file with none has none.
    #[test]
    fn a_wavs_info_fields_are_its_tags() {
        let dir = scratch("tags");
        let path = dir.join("tagged.wav");
        let at = path.to_str().unwrap();
        let mut bytes = header(Container::Wav, 1, 48000.0, Encoding::I16, 4).unwrap();
        bytes.extend([0u8; 4]);
        let mut info = b"INFO".to_vec();
        info.extend(b"INAM\x05\0\0\0Tone\0\0");
        info.extend(b"ICMT\x04\0\0\0abc\0");
        info.extend(b"IXYZ\x02\0\0\0hi");
        bytes.extend(b"LIST");
        bytes.extend((info.len() as u32).to_le_bytes());
        bytes.extend(&info);
        std::fs::write(&path, &bytes).unwrap();
        assert_eq!(
            tags(at),
            [
                ("Title".to_string(), "Tone".to_string()),
                ("Comment".to_string(), "abc".to_string()),
                ("IXYZ".to_string(), "hi".to_string()),
            ]
        );
        let plain = header(Container::Wav, 1, 48000.0, Encoding::I16, 0).unwrap();
        std::fs::write(&path, plain).unwrap();
        assert!(tags(at).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// **A Broadcast Wave's time reference is its `bext` chunk's**, both
    /// halves of it, after the samples too; a file with none has none.
    #[test]
    fn a_broadcast_waves_time_reference_is_read() {
        let mut bytes = header(Container::Wav, 1, 48000.0, Encoding::I16, 4).unwrap();
        bytes.extend([0u8; 4]);
        let reference: u64 = (1 << 32) + 1_728_000_000;
        let mut bext = vec![0u8; 602];
        bext[338..346].copy_from_slice(&reference.to_le_bytes());
        bytes.extend(b"bext");
        bytes.extend((bext.len() as u32).to_le_bytes());
        bytes.extend(&bext);
        let mut read = std::io::Cursor::new(bytes);
        assert_eq!(time_reference_in(&mut read), Some(reference));
        let plain = header(Container::Wav, 1, 48000.0, Encoding::I16, 0).unwrap();
        assert_eq!(time_reference_in(&mut std::io::Cursor::new(plain)), None);
    }
}
