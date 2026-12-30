//! Spectrogram view: what of an STFT is on the card, and the renderer that
//! draws it through `viewport::View`, reusing the waveform's navigation.
//!
//! A stored transform, held in memory or asked of a list, is on the card as
//! **tiles** ([`tiles`]): the ones a view lies over, at the level of its time
//! pyramid the screen can show, and what was looked at last. A pan or a zoom
//! writes the tiles it uncovers and nothing else, and what is not here yet is
//! drawn from a coarser tile that is. A rolling one is a ring in a texture of
//! its own, written a column at a time and drawn by the same shader as a
//! single tile. Drawing costs the same at any zoom: a quad that reads the
//! texels under each pixel.

pub mod tiles;

use crate::card::OnCard;
use std::ops::Range;

pub use clausters_core::analysis::stft::{
    REF_FLOOR, Stft, analysis_window, column_into, hop_capped, max_frames, quantize,
};

use crate::view::{Framing, Renderers, TimelineView};
use crate::viewport::{Axis, Unit, View};
use tiles::{Batch, COLUMNS, Grid, Index, Shown};

/// **The spectrogram's shader**, with the floor its magnitudes are
/// normalized to written in from the one place it is defined
/// (`clausters_core::analysis::stft::REF_FLOOR`), which its mean of the
/// columns under a pixel converts them to power with, and the length of its
/// map of tiles.
fn shader_source() -> String {
    include_str!("spectrogram.wgsl")
        .replace(
            "REF_FLOOR_DB",
            &format!("{:?}", clausters_core::analysis::stft::REF_FLOOR),
        )
        .replace("MAP_VECTORS", &MAP_VECTORS.to_string())
}

/// The most columns a **rolling** transform ([`Stft::rolling`]) retains: half
/// the texture dimension every device has.
pub const MAX_ROLLING_FRAMES: usize = 4096;

/// The entries the shader's map has room for, a vector of four each.
const MAP_VECTORS: usize = tiles::ROOM.div_ceil(4);

/// Frequency axis mapping for the spectrogram's vertical axis. Beyond the
/// classic linear/log pair, the two perceptual scales (mel and bark) map the
/// display coordinate through the shared closed forms in
/// `clausters_core::analysis::scale` -- the shader carries the identical formulas.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FreqScale {
    Linear,
    Log,
    Mel,
    Bark,
    /// **Equal-tempered notes**: MIDI note 0 at the bottom and 127 at the top
    /// at the view's reference tuning, an even step a semitone, its ruler
    /// naming the notes. The floor is note 0, and it carries the tuning
    /// (`ruler::axis_floor`).
    Note,
}

impl FreqScale {
    /// The scale's shader index (the `freq.z` uniform).
    pub(crate) fn index(self) -> u32 {
        match self {
            FreqScale::Linear => 0,
            FreqScale::Log => 1,
            FreqScale::Mel => 2,
            FreqScale::Bark => 3,
            FreqScale::Note => 4,
        }
    }

    /// The next scale in the cycling order (the `L` key).
    pub(crate) fn next(self) -> FreqScale {
        match self {
            FreqScale::Linear => FreqScale::Log,
            FreqScale::Log => FreqScale::Mel,
            FreqScale::Mel => FreqScale::Bark,
            FreqScale::Bark => FreqScale::Note,
            FreqScale::Note => FreqScale::Linear,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Uniforms {
    /// x = the first visible column, counted from the first tile of the map,
    /// y = how many are visible; z = the Nyquist frequency in Hz (the
    /// mel/bark mappings need the absolute axis); w = the map's first band.
    time: [f32; 4],
    /// x = d0, y = d1 of the visible frequency window in display coordinates
    /// [0, 1]; z = the frequency-scale index (0 linear, 1 log, 2 mel,
    /// 3 bark); w = normalized log-axis floor.
    freq: [f32; 4],
    /// x = lo_frac, y = hi_frac of the display dB window within the stored
    /// reference range (the colour scale); z = colormap index; w = the layer's
    /// own alpha.
    db: [f32; 4],
    /// xy = scale, zw = offset of the [`Framing`] that places the picture
    /// inside its viewport -- the identity for a view the window shows whole.
    rect: [f32; 4],
    /// x..y = what the columns cover across the element (`0` left, `1`
    /// right); z..w = the first column there is and the one past the last,
    /// counted as `time` is.
    cover: [f32; 4],
    /// x = whether each band is drawn at its own scale (`1`), against the
    /// loudest it is in the rows texture.
    shape: [f32; 4],
    /// The [`Place`]'s corner: whole pixels in xy, the part of one in zw.
    place: [f32; 4],
    /// xy = its size in pixels; z = whether it is read backwards.
    size: [f32; 4],
    /// x = the columns of a tile, y = its bins, z = the tiles across the map
    /// and w = the bins of a column.
    grid: [u32; 4],
    /// Where each tile is read from ([`tiles::Drawn`]).
    map: [[u32; 4]; MAP_VECTORS],
}

/// **Where a picture is drawn in its target**: `body`, in the window's pixels,
/// `off` whole pixels from where the target's corner is, and whether it is
/// read backwards.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Place {
    pub body: (f32, f32, f32, f32),
    pub off: (f32, f32),
    pub mirrored: bool,
}

/// GPU renderer for spectrograms: the pipeline that samples a picture's tiles
/// over a full-screen quad, plus the bind-group layout its textures are built
/// against.
///
/// **One of these serves a whole window** -- see [`Renderers`]. It carries
/// nothing about any particular analysis; a spectrogram element's own state is
/// its [`SpectrogramView`]'s.
///
/// [`Renderers`]: crate::view::Renderers
pub struct SpectrogramRenderer {
    pipeline: wgpu::RenderPipeline,
    bind_group_layout: wgpu::BindGroupLayout,
}

/// **One channel's GPU state**: the texture its tiles are layers of (or its
/// ring is the first of), the loudest of each bin, and the uniforms that
/// place the visible window. Drawn through the window's shared
/// [`SpectrogramRenderer`].
struct Card {
    texture: OnCard<wgpu::Texture>,
    /// **The loudest each bin is**, one texel a bin: what a band is drawn
    /// against when each band is at its own scale.
    rows: OnCard<wgpu::Texture>,
    bind_group: wgpu::BindGroup,
    uniform_buffer: OnCard<wgpu::Buffer>,
}

/// The layers a texture starts with. Never one: a backend over GL makes a
/// texture of one layer a plain one, which the shader's array cannot be.
const FIRST_LAYERS: u32 = 2;

impl Card {
    /// `layers` layers of `width` columns by `height` bins, with nothing
    /// written into them, and room for the loudest of `bins`.
    ///
    /// A row is a bin, the first the lowest, and the shader puts it at the
    /// bottom. R8Unorm holds the magnitudes as they are stored, a byte of the
    /// normalized range each, which is ample for a colormap.
    fn new(
        device: &wgpu::Device,
        renderer: &SpectrogramRenderer,
        (width, height, layers): (usize, usize, u32),
        bins: usize,
    ) -> Self {
        let texture = Self::texture(device, (width, height, layers));
        let rows = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("spectrogram rows"),
            size: extent(1, bins, 1),
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let uniform_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("spectrogram uniforms"),
            size: std::mem::size_of::<Uniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind_group = Self::bind(device, renderer, &uniform_buffer, &texture, &rows);
        Self {
            texture: OnCard::new(texture),
            rows: OnCard::new(rows),
            bind_group,
            uniform_buffer: OnCard::new(uniform_buffer),
        }
    }

    fn texture(
        device: &wgpu::Device,
        (width, height, layers): (usize, usize, u32),
    ) -> wgpu::Texture {
        device.create_texture(&wgpu::TextureDescriptor {
            label: Some("spectrogram texture"),
            size: extent(width, height, layers.max(FIRST_LAYERS)),
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_DST
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        })
    }

    fn bind(
        device: &wgpu::Device,
        renderer: &SpectrogramRenderer,
        uniforms: &wgpu::Buffer,
        texture: &wgpu::Texture,
        rows: &wgpu::Texture,
    ) -> wgpu::BindGroup {
        let layers = texture.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        let rows = rows.create_view(&wgpu::TextureViewDescriptor::default());
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("spectrogram bg"),
            layout: &renderer.bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniforms.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&layers),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&rows),
                },
            ],
        })
    }

    /// **Room for `layers`**, what is on the ones there are kept: copied on
    /// the card, since nothing else holds it.
    fn grow(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        renderer: &SpectrogramRenderer,
        layers: u32,
    ) {
        let was = self.texture.size();
        if layers <= was.depth_or_array_layers {
            return;
        }
        let texture = Self::texture(device, (was.width as usize, was.height as usize, layers));
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("spectrogram layers"),
        });
        encoder.copy_texture_to_texture(self.texture.as_image_copy(), texture.as_image_copy(), was);
        queue.submit([encoder.finish()]);
        self.bind_group = Self::bind(device, renderer, &self.uniform_buffer, &texture, &self.rows);
        self.texture = OnCard::new(texture);
    }

    /// Writes `bytes`, `width` columns of every row, into layer `layer` from
    /// column `x`.
    fn write(&self, queue: &wgpu::Queue, layer: u32, x: usize, bytes: &[u8], width: usize) {
        let height = self.texture.height();
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &self.texture,
                mip_level: 0,
                origin: wgpu::Origin3d {
                    x: x as u32,
                    y: 0,
                    z: layer,
                },
                aspect: wgpu::TextureAspect::All,
            },
            bytes,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(width as u32),
                rows_per_image: Some(height),
            },
            extent(width, height as usize, 1),
        );
    }

    /// Writes the loudest of each row, one byte a bin.
    fn write_rows(&self, queue: &wgpu::Queue, rows: &[u8]) {
        if rows.is_empty() {
            return;
        }
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &self.rows,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            rows,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(1),
                rows_per_image: Some(rows.len() as u32),
            },
            wgpu::Extent3d {
                width: 1,
                height: rows.len() as u32,
                depth_or_array_layers: 1,
            },
        );
    }

    fn write_uniforms(&self, queue: &wgpu::Queue, u: &Uniforms) {
        queue.write_buffer(&self.uniform_buffer, 0, bytemuck::bytes_of(u));
    }
}

fn extent(width: usize, height: usize, layers: u32) -> wgpu::Extent3d {
    wgpu::Extent3d {
        width: width.max(1) as u32,
        height: height.max(1) as u32,
        depth_or_array_layers: layers,
    }
}

impl SpectrogramRenderer {
    pub fn new(device: &wgpu::Device, target: crate::view::Target) -> Self {
        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("spectrogram bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    // The vertex stage reads it too: the framing that places
                    // the picture inside its viewport rides these uniforms.
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("spectrogram shader"),
            source: wgpu::ShaderSource::Wgsl(shader_source().into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("spectrogram pl"),
            bind_group_layouts: &[Some(&bind_group_layout)],
            immediate_size: 0,
        });
        // **Alpha-blended, because a texture is a layer.** At the opaque
        // default this is the same picture the unblended pipeline drew; under
        // a stack it is what lets a spectrogram be read through, or read
        // through what is over it.
        let pipeline = target.pipeline(
            device,
            "spectrogram pipeline",
            &pipeline_layout,
            &shader,
            &[],
            Some(wgpu::BlendState::ALPHA_BLENDING),
        );

        Self {
            pipeline,
            bind_group_layout,
        }
    }

    fn draw(&self, pass: &mut wgpu::RenderPass<'_>, card: &Card) {
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &card.bind_group, &[]);
        pass.draw(0..3, 0..1);
    }
}

/// **A stored transform on the card**: the tiles held of it, on the same
/// layers of a texture a channel.
struct Tiled {
    grid: Grid,
    index: Index,
    cards: Vec<Card>,
    /// **The transform, a channel each, where it is in memory**: its tiles
    /// are cut as a view shows them. A list's come from whoever analyzes it
    /// ([`SpectrogramView::place`]).
    source: Option<Vec<Stft>>,
    /// Whether the loudest of each bin on the card is of tiles there no more.
    louder: bool,
}

impl Tiled {
    fn new(
        device: &wgpu::Device,
        renderer: &SpectrogramRenderer,
        grid: Grid,
        channels: usize,
        source: Option<Vec<Stft>>,
    ) -> Self {
        let size = (COLUMNS, grid.rows(), FIRST_LAYERS);
        Self {
            grid,
            index: Index::default(),
            cards: (0..channels.max(1))
                .map(|_| Card::new(device, renderer, size, grid.bins()))
                .collect(),
            source,
            louder: false,
        }
    }

    /// Puts a tile, its channels in turn, on the card.
    fn place(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        renderer: &SpectrogramRenderer,
        tile: tiles::Tile,
        bytes: &[u8],
    ) {
        let layer = self.index.place(&self.grid, tile, bytes);
        let of_channel = bytes.chunks_exact(self.grid.tile_bytes());
        for (card, bytes) in self.cards.iter_mut().zip(of_channel) {
            card.grow(device, queue, renderer, self.index.layers());
            card.write(queue, layer, 0, bytes, COLUMNS);
        }
        self.louder = true;
    }

    /// **Cuts what `shown` lies over and is not on the card**, of a
    /// transform in memory: the tiles a pan or a zoom uncovers, and none
    /// where it uncovered none.
    fn cut(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        renderer: &SpectrogramRenderer,
        shown: &Shown,
    ) {
        let Some(mut stfts) = self.source.take() else {
            return;
        };
        let seen = self.grid.seen(shown);
        for tile in seen.each() {
            if self.index.holds(tile) {
                continue;
            }
            let mut bytes = Vec::with_capacity(stfts.len() * self.grid.tile_bytes());
            for stft in &mut stfts {
                if tile.level > 0 {
                    stft.build_pyramid();
                }
                bytes.extend_from_slice(&tiles::cut(stft, &self.grid, tile));
            }
            self.place(device, queue, renderer, tile, &bytes);
        }
        self.source = Some(stfts);
    }

    /// **The frames its columns cover**: everything for a transform of a
    /// whole signal, and for one of a run of it from where it is drawn to the
    /// end of its last column. Nothing lies before a take's start or past its
    /// end, so a run from the take's first frame is drawn from the start and
    /// one whose windows reach the end is drawn to it: its first and last
    /// columns reach the edges rather than leaving half a window dark there.
    fn covers(&self) -> (f64, f64) {
        let g = &self.grid;
        let a = g.drawn_origin();
        // what is left past the last window is shorter than a hop, the most a
        // transform of the whole take leaves
        let ends = g.origin + g.frames * g.hop + g.window > g.total;
        (
            if g.origin == 0 { f64::NEG_INFINITY } else { a },
            if ends {
                f64::INFINITY
            } else {
                a + (g.frames * g.hop) as f64
            },
        )
    }
}

/// What a view draws: a stored transform's tiles, or a live one's ring.
enum Picture {
    Tiled(Tiled),
    Ring(Stft, Box<Card>),
}

/// **How many other analyses a view keeps the tiles of**
/// ([`SpectrogramView::recall`]): the one drawn and these two cover going back
/// and forth between the analyses being compared.
pub const SHELVED: usize = 2;

/// **The bins a view of `len` of the frequency axis from `start` reads**
/// (`0, 1` the whole of it), on `scale` at the reference `tuning`, with the
/// ones beside them a smooth picture is drawn through.
pub(crate) fn bins_shown(
    grid: &Grid,
    scale: FreqScale,
    tuning: f32,
    (start, len): (f64, f64),
) -> Range<usize> {
    let mut axis = Axis::normalized(Unit::Hz);
    axis.set_span(start, len);
    let nyquist = f64::from(grid.nyquist()).max(1.0);
    let floor = crate::host::ruler::axis_floor(scale, f64::from(tuning), nyquist);
    let bins = grid.bins();
    let at = |d: f64| {
        let hz = crate::host::ruler::display_to_hz(d.clamp(0.0, 1.0), nyquist, scale, floor);
        hz / nyquist * bins as f64 + 0.5
    };
    let a = (at(axis.start()).floor() - 2.0).max(0.0) as usize;
    let b = (at(axis.start() + axis.len()).ceil() + 3.0).max(1.0) as usize;
    let b = b.min(bins);
    a.min(b - 1)..b
}

/// A spectrogram's picture, a texture a channel, with the display state
/// (frequency window, scale, dB window), satisfying [`TimelineView`].
pub struct SpectrogramView {
    picture: Picture,
    /// **The tiles of other analyses of the same take**, the latest first: a
    /// window size, a hop or a window shape tried and left, kept so that
    /// going back to it draws it at once rather than analyzing the take
    /// again ([`SHELVED`] of them).
    shelved: Vec<Tiled>,
    /// The vertical display axis: the visible slice of the frequency display
    /// coordinate, normalized (`0, 1` = the whole axis).
    freq: Axis,
    scale: FreqScale,
    db_floor: f32,
    db_ceil: f32,
    /// 0 = viridis, 1 = magma, 2 = grayscale.
    colormap: u32,
    /// The weight this texture draws at as one layer of a stack; `1` alone on
    /// its body.
    alpha: f32,
    /// The frequency window's start, snapshotted for absolute drag panning.
    drag_freq_start: f64,
    /// Where each channel's picture sits inside the viewport it is drawn
    /// with, and in its target.
    places: Vec<(Framing, Place)>,
    /// The quantized column a rolling push uploads through -- held so a landing
    /// column allocates nothing.
    scratch: Vec<u8>,
    /// Each frequency band drawn at its own scale.
    normalize: bool,
    /// Drawn smooth between the bins and the columns, rather than in blocks.
    interpolate: bool,
    /// The reference A4 of a note axis, in hertz.
    tuning: f32,
}

impl SpectrogramView {
    /// A view of a transform in memory, a channel each, or `None` of none.
    pub fn new(
        device: &wgpu::Device,
        renderer: &SpectrogramRenderer,
        stfts: Vec<Stft>,
    ) -> Option<Self> {
        let grid = Grid::of_stft(stfts.first()?);
        let channels = stfts.len();
        let tiled = Tiled::new(device, renderer, grid, channels, Some(stfts));
        Some(Self::of(Picture::Tiled(tiled)))
    }

    /// A view of a take analyzed elsewhere, with the tiles of `batch`.
    pub fn of_batch(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        renderer: &SpectrogramRenderer,
        batch: &Batch,
    ) -> Self {
        let tiled = Tiled::new(device, renderer, batch.grid, batch.channels, None);
        let mut view = Self::of(Picture::Tiled(tiled));
        view.place(device, queue, renderer, batch, false);
        view
    }

    fn of(picture: Picture) -> Self {
        Self {
            picture,
            shelved: Vec::new(),
            freq: Axis::normalized(Unit::Hz),
            scale: FreqScale::Log,
            db_floor: -90.0,
            db_ceil: 0.0,
            colormap: 0,
            alpha: 1.0,
            drag_freq_start: 0.0,
            places: Vec::new(),
            scratch: Vec::new(),
            normalize: false,
            interpolate: false,
            tuning: 440.0,
        }
    }

    /// An empty **retained live** view: a ring of `capacity` columns and the
    /// texture behind it, both allocated once. Columns arrive through
    /// [`push_columns`](SpectrogramView::push_columns).
    pub fn rolling(
        device: &wgpu::Device,
        renderer: &SpectrogramRenderer,
        capacity: usize,
        window_size: usize,
        hop: usize,
        sample_rate: f32,
    ) -> Self {
        let stft = Stft::rolling(capacity, window_size / 2, hop, window_size, sample_rate);
        let card = Self::ring_card(device, renderer, &stft);
        Self::of(Picture::Ring(stft, Box::new(card)))
    }

    /// Somewhere for a ring's columns: the first layer of a texture as wide.
    fn ring_card(device: &wgpu::Device, renderer: &SpectrogramRenderer, ring: &Stft) -> Card {
        let size = (ring.capacity(), ring.n_bins(), FIRST_LAYERS);
        Card::new(device, renderer, size, ring.n_bins())
    }

    /// Pushes newly analyzed columns (frame-major, `n_bins` each) into the ring
    /// and writes **only those texels**. The texture, the bind group and the
    /// analysis all survive the tick.
    pub fn push_columns(&mut self, queue: &wgpu::Queue, columns: &[f32]) {
        let Picture::Ring(ring, card) = &mut self.picture else {
            return;
        };
        let n_bins = ring.n_bins();
        if n_bins == 0 {
            return;
        }
        self.scratch.resize(n_bins, 0);
        for col in columns.chunks_exact(n_bins) {
            let texel = ring.push_column(col);
            for (o, m) in self.scratch.iter_mut().zip(col) {
                *o = quantize(*m);
            }
            card.write(queue, 0, texel, &self.scratch, 1);
        }
    }

    /// Follows a live change of the retained span. The ring keeps its newest
    /// columns and the texture is rebuilt around them -- one full upload per
    /// `retention` change.
    pub fn set_retention(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        renderer: &SpectrogramRenderer,
        capacity: usize,
    ) {
        let wanted = capacity.clamp(1, MAX_ROLLING_FRAMES);
        let Picture::Ring(ring, card) = &mut self.picture else {
            return;
        };
        if ring.capacity() == wanted {
            return;
        }
        ring.set_capacity(wanted);
        **card = Self::ring_card(device, renderer, ring);
        let mut texels = vec![0u8; wanted * ring.n_bins()];
        for f in 0..ring.n_frames() {
            let x = ring.texel_of(f);
            for (row, m) in texels.chunks_exact_mut(wanted).zip(ring.column(f)) {
                row[x] = quantize(*m);
            }
        }
        card.write(queue, 0, 0, &texels, wanted);
    }

    /// The live transform it draws, or `None` where it draws a stored one.
    pub fn ring(&self) -> Option<&Stft> {
        match &self.picture {
            Picture::Ring(ring, _) => Some(ring),
            Picture::Tiled(_) => None,
        }
    }

    /// **The grid of the list it draws**, whose tiles are analyzed elsewhere
    /// and asked for; `None` for a ring and for a transform in memory.
    pub fn list(&self) -> Option<&Grid> {
        match &self.picture {
            Picture::Tiled(t) if t.source.is_none() => Some(&t.grid),
            _ => None,
        }
    }

    /// The frames its columns cover, or `None` for a ring.
    #[cfg(test)]
    pub(crate) fn covers(&self) -> Option<(f64, f64)> {
        match &self.picture {
            Picture::Tiled(t) => Some(t.covers()),
            Picture::Ring(..) => None,
        }
    }

    /// The channels it draws.
    pub fn channels(&self) -> usize {
        match &self.picture {
            Picture::Tiled(t) => t.cards.len(),
            Picture::Ring(..) => 1,
        }
    }

    /// Nyquist, in hertz: the top of the frequency axis.
    pub fn nyquist(&self) -> f32 {
        match &self.picture {
            Picture::Tiled(t) => t.grid.nyquist(),
            Picture::Ring(ring, _) => ring.nyquist(),
        }
    }

    /// **Whether it has nothing to show yet**: a list none of whose tiles
    /// came.
    pub fn is_empty(&self) -> bool {
        matches!(&self.picture, Picture::Tiled(t) if t.source.is_none() && t.index.is_empty())
    }

    /// The tiles of `grid` it has, drawn or kept aside, or `None` where it
    /// draws none of that grid.
    pub fn held(&self, grid: &Grid) -> Option<&Index> {
        let drawn = match &self.picture {
            Picture::Tiled(t) if t.source.is_none() => Some(t),
            _ => None,
        };
        drawn
            .into_iter()
            .chain(&self.shelved)
            .find(|t| t.grid == *grid)
            .map(|t| &t.index)
    }

    /// **Takes the tiles of `batch`**, for every channel. Of another analysis
    /// than the one drawn, they are drawn in its place and what it had is
    /// kept aside; of a take `edited` since, or of another length, nothing it
    /// had is of it any more and all of it goes.
    pub fn place(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        renderer: &SpectrogramRenderer,
        batch: &Batch,
        edited: bool,
    ) {
        let same = |t: &Tiled| t.source.is_none() && t.cards.len() == batch.channels.max(1);
        let stands = !edited
            && matches!(&self.picture, Picture::Tiled(t)
                if same(t) && t.grid.total == batch.grid.total);
        if !stands {
            self.shelved.clear();
            let new = Tiled::new(device, renderer, batch.grid, batch.channels, None);
            self.picture = Picture::Tiled(new);
        } else if !self.recall(&batch.grid) && self.list() != Some(&batch.grid) {
            let new = Tiled::new(device, renderer, batch.grid, batch.channels, None);
            self.draw_instead(new);
        }
        let Picture::Tiled(drawn) = &mut self.picture else {
            return;
        };
        for (tile, bytes) in &batch.tiles {
            drawn.place(device, queue, renderer, *tile, bytes);
        }
    }

    /// **Draws `new` and keeps aside what was drawn**, first, letting the
    /// oldest go past [`SHELVED`]. A picture not begun is nothing to go back
    /// to.
    fn draw_instead(&mut self, new: Tiled) {
        let was = std::mem::replace(&mut self.picture, Picture::Tiled(new));
        if let Picture::Tiled(was) = was
            && was.source.is_none()
            && !was.index.is_empty()
        {
            self.shelved.insert(0, was);
            self.shelved.truncate(SHELVED);
        }
    }

    /// **Brings back the tiles of `grid`**, when they are kept aside, and
    /// keeps the ones drawn in their place.
    pub fn recall(&mut self, grid: &Grid) -> bool {
        let Some(i) = self.shelved.iter().position(|t| t.grid == *grid) else {
            return false;
        };
        let found = self.shelved.remove(i);
        self.draw_instead(found);
        true
    }

    /// **The weight this texture is drawn at** as one layer of a stack, in
    /// `[0, 1]` -- a uniform write, like every other display control here.
    pub fn set_alpha(&mut self, alpha: f32) {
        self.alpha = alpha.clamp(0.0, 1.0);
    }

    /// **How the magnitudes are shaped** before the colours: each band at
    /// its own scale (`normalize`), drawn smooth rather than in blocks
    /// (`interpolate`), and the reference A4 a note axis is laid out at
    /// (`tuning`). Uniform writes, like the display.
    pub fn set_shaping(&mut self, normalize: bool, interpolate: bool, tuning: f32) {
        self.normalize = normalize;
        self.interpolate = interpolate;
        self.tuning = tuning;
    }

    /// Sets the display state from widget props: the dB window (contrast), the
    /// frequency-axis scale and the colormap (0 = viridis, 1 = magma, 2 =
    /// grayscale). Everything lands in the shader uniforms, so a live
    /// `/gui_set` retunes the view with zero recompute.
    pub fn set_display(&mut self, db_floor: f32, db_ceil: f32, scale: FreqScale, colormap: u32) {
        self.db_floor = db_floor;
        self.db_ceil = db_ceil;
        self.scale = scale;
        self.colormap = colormap % 3;
    }

    /// The normalized bottom of the frequency axis (~20 Hz / Nyquist, MIDI
    /// note 0 on a note axis) -- the same `f_lo` the shader's display->bin
    /// mapping uses, exposed so a ruler places its ticks with the identical
    /// geometry.
    pub fn log_floor(&self) -> f32 {
        crate::host::ruler::axis_floor(
            self.scale,
            f64::from(self.tuning),
            f64::from(self.nyquist()),
        ) as f32
    }

    /// Sets the visible frequency window from normalized display coordinates
    /// (`start, len` with `0, 1` = the full axis; clamped) -- the live
    /// `y_start`/`y_len` props of the editor-grade widget.
    pub fn set_freq_window(&mut self, start: f64, len: f64) {
        self.freq.set_span(start, len);
    }

    /// Sets where channel `channel`'s picture sits inside the viewport it is
    /// drawn with (see [`Framing`]) -- a shader uniform, so a view cut by the
    /// window edge costs nothing extra to draw.
    pub fn set_framing(&mut self, channel: usize, framing: Framing, place: Place) {
        if self.places.len() <= channel {
            self.places
                .resize(channel + 1, (Framing::IDENTITY, Place::default()));
        }
        self.places[channel] = (framing, place);
    }

    /// Records channel `channel`'s draw.
    pub fn draw_channel(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        renderers: &Renderers,
        channel: usize,
    ) {
        let card = match &self.picture {
            Picture::Tiled(t) => t.cards.get(channel),
            Picture::Ring(_, card) => (channel == 0).then_some(&**card),
        };
        if let Some(card) = card {
            renderers.spectrogram.draw(pass, card);
        }
    }

    /// The uniforms every channel shares, over what `view` shows: the time
    /// window, the tiles it is read from and the display state.
    ///
    /// The frequency window is expressed in *display* coordinates `[0, 1]`
    /// (the screen's vertical axis), not in bins. The mapping from that
    /// display coordinate to a bin happens in the shader over the full axis,
    /// so zoom/pan use a plain linear screen anchor and the point under the
    /// cursor stays fixed on every scale.
    fn uniforms(&self, view: &View, shown: Option<&Shown>) -> Uniforms {
        let across = |s: f64| ((s - view.start) / view.len.max(f64::MIN_POSITIVE)) as f32;
        let mut map = [[tiles::MISSING; 4]; MAP_VECTORS];
        let (time, cover, grid) = match (&self.picture, shown) {
            (Picture::Tiled(t), Some(shown)) => {
                let drawn = t.index.draw(&t.grid, shown);
                for (i, entry) in drawn.map.iter().enumerate() {
                    map[i / 4][i % 4] = *entry;
                }
                let hop = t.grid.hop_at(drawn.level) as f64;
                let first = (drawn.first * COLUMNS) as f64;
                let (a, b) = t.covers();
                (
                    [
                        ((view.start - t.grid.drawn_origin()) / hop - first) as f32,
                        (view.len / hop) as f32,
                        drawn.band as f32,
                    ],
                    [
                        across(a),
                        across(b),
                        -first as f32,
                        (t.grid.columns(drawn.level) as f64 - first) as f32,
                    ],
                    [COLUMNS, t.grid.rows(), drawn.across, t.grid.bins()],
                )
            }
            (Picture::Ring(ring, _), _) => {
                // the ring twice over, so its window is one run of columns
                // wherever the newest one landed
                let (start, len) = ring.time_fraction(view.start, view.len);
                let width = ring.tex_width() as f32;
                map[0] = [tiles::entry(0, 0, 0); 4];
                (
                    [start * width, len * width, 0.0],
                    [f32::NEG_INFINITY, f32::INFINITY, 0.0, width],
                    [ring.capacity(), ring.n_bins(), 2, ring.n_bins()],
                )
            }
            (Picture::Tiled(t), None) => (
                [0.0, 1.0, 0.0],
                [0.0, 1.0, 0.0, 1.0],
                [1, 1, 1, t.grid.bins()],
            ),
        };
        let span = -REF_FLOOR;
        let lo = ((self.db_floor - REF_FLOOR) / span).clamp(0.0, 1.0);
        let hi = ((self.db_ceil - REF_FLOOR) / span).clamp(0.0, 1.0);
        Uniforms {
            time: [time[0], time[1], self.nyquist(), time[2]],
            freq: [
                self.freq.start() as f32,
                (self.freq.start() + self.freq.len()) as f32,
                self.scale.index() as f32,
                self.log_floor(),
            ],
            db: [lo, hi, self.colormap as f32, self.alpha],
            rect: [1.0, 1.0, 0.0, 0.0],
            cover,
            shape: [
                f32::from(u8::from(self.normalize)),
                f32::from(u8::from(self.interpolate)),
                0.0,
                0.0,
            ],
            place: [0.0; 4],
            size: [1.0, 1.0, 0.0, 0.0],
            grid: grid.map(|n| n as u32),
            map,
        }
    }
}

impl TimelineView for SpectrogramView {
    fn total_samples(&self) -> usize {
        match &self.picture {
            Picture::Tiled(t) => t.grid.total,
            Picture::Ring(ring, _) => ring.total_samples(),
        }
    }

    fn upload(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        renderers: &mut Renderers,
        view: &View,
        render_width_px: u32,
    ) {
        let mut shown = None;
        if let Picture::Tiled(t) = &mut self.picture {
            let window = (self.freq.start(), self.freq.len());
            let shown = shown.insert(Shown {
                start: view.start,
                len: view.len,
                width: f64::from(render_width_px),
                bins: bins_shown(&t.grid, self.scale, self.tuning, window),
            });
            t.index.look(&t.grid, shown);
            t.cut(device, queue, &renderers.spectrogram, shown);
            // A band's scale is the whole take's where it is here, so a zoom
            // does not change how loud a band looks.
            if self.normalize && std::mem::take(&mut t.louder) {
                for (channel, card) in t.cards.iter().enumerate() {
                    card.write_rows(queue, &t.index.loudest(&t.grid, channel));
                }
            }
        }
        let shared = self.uniforms(view, shown.as_ref());
        let cards = match &self.picture {
            Picture::Tiled(t) => &t.cards[..],
            Picture::Ring(_, card) => std::slice::from_ref(&**card),
        };
        for (channel, card) in cards.iter().enumerate() {
            let (framing, place) = self
                .places
                .get(channel)
                .copied()
                .unwrap_or((Framing::IDENTITY, Place::default()));
            card.write_uniforms(
                queue,
                &Uniforms {
                    rect: [
                        framing.scale[0],
                        framing.scale[1],
                        framing.offset[0],
                        framing.offset[1],
                    ],
                    place: [
                        place.body.0.floor() - place.off.0,
                        place.body.1.floor() - place.off.1,
                        place.body.0.fract(),
                        place.body.1.fract(),
                    ],
                    size: [
                        place.body.2.max(1e-3),
                        place.body.3.max(1e-3),
                        f32::from(u8::from(place.mirrored)),
                        0.0,
                    ],
                    ..shared
                },
            );
        }
    }

    fn draw(&self, pass: &mut wgpu::RenderPass<'_>, renderers: &Renderers) {
        for channel in 0..self.channels() {
            self.draw_channel(pass, renderers, channel);
        }
    }

    /// `L` cycles the frequency scale (linear -> log -> mel -> bark); `[` / `]`
    /// lower/raise the dB floor (contrast); `/` cycles the colormap.
    fn on_char(&mut self, c: char) -> bool {
        match c {
            'l' | 'L' => {
                self.scale = self.scale.next();
                true
            }
            '[' => {
                self.db_floor = (self.db_floor - 5.0).max(REF_FLOOR + 5.0);
                true
            }
            ']' => {
                self.db_floor = (self.db_floor + 5.0).min(self.db_ceil - 5.0);
                true
            }
            '/' => {
                self.colormap = (self.colormap + 1) % 3;
                true
            }
            _ => false,
        }
    }

    fn on_vertical_zoom(&mut self, factor: f64, anchor: f64) -> bool {
        self.freq.zoom(factor, anchor);
        true
    }

    fn on_vertical_drag_begin(&mut self) {
        self.drag_freq_start = self.freq.start();
    }

    fn on_vertical_drag(&mut self, total: f64) -> bool {
        // Low frequency is at the bottom, so dragging down (total > 0) moves the
        // window down with the cursor. Absolute from the snapshot.
        self.freq
            .set_start(self.drag_freq_start + total * self.freq.len());
        true
    }
}
