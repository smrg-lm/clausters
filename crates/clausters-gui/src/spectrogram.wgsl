// The decibels a stored magnitude of 0 stands for: the core's REF_FLOOR,
// written in where the shader is made (`spectrogram::shader_source`).
const REF_FLOOR: f32 = REF_FLOOR_DB;
// log2(10): a power of ten as one of two, which WGSL has.
const LOG2_10: f32 = 3.3219281;

// Spectrogram shader. A single full-screen triangle reads the magnitudes from
// the layers of one texture, each a tile of the transform (x = column, y =
// bin): `u.map` says which layer has the tile under a pixel, at the level of
// the time pyramid the zoom asks for or, where that one is not here yet, at a
// coarser one. A live view's ring is the same picture made of one tile. So
// panning and zooming only move what is read and rendering costs the same at
// any zoom. Magnitude is mapped to colour with a viridis approximation. The
// same WGSL runs unchanged under WebGPU.

struct Uniforms {
    // x = the first visible column, counted from the map's first tile, y = how
    // many are visible; z = Nyquist Hz (the mel/bark mappings need the absolute
    // frequency axis); w = the map's first band.
    time: vec4<f32>,
    // x = d0, y = d1 of the visible frequency window in display coords [0,1];
    // z = scale index (0 linear, 1 log, 2 mel, 3 bark, 4 notes); w = the
    // normalized axis floor (20 Hz / Nyquist, MIDI note 0 / Nyquist on notes).
    freq: vec4<f32>,
    // x = lo_frac, y = hi_frac of the display dB window; z = colormap index;
    // w = the layer's own alpha (1 where it is the only picture on the body).
    db: vec4<f32>,
    // xy = scale, zw = offset placing the picture inside its viewport. A
    // viewport positions but does not cut, so a view hanging off the window
    // edge is drawn for its full rectangle and the part outside clip space is
    // rasterized away. The identity (1, 1, 0, 0) for a view shown whole.
    rect: vec4<f32>,
    // x..y = what the columns cover across the element (0 left .. 1 right): a
    // run of a longer take draws nothing past its columns. z..w = the first
    // column there is and the one past the last, counted as `time` is.
    cover: vec4<f32>,
    // x = 1 where each frequency band is drawn at its own scale: lifted so
    // the loudest it is (the rows texture) is the top of the range. y = 1
    // where the picture is drawn smooth rather than in blocks.
    shape: vec4<f32>,
    // **Where the picture's top left corner is in the target**, whole pixels in
    // xy and what is left of one in zw. Apart, since the same picture is drawn
    // in the window and, for a part of it drawn again, in a texture some whole
    // pixels off: what a pixel samples is then the same number in both.
    place: vec4<f32>,
    // xy = the picture's size in pixels; z = 1 where it is read backwards.
    size: vec4<f32>,
    // x = the columns of a tile, y = its bins, z = the tiles across the map,
    // w = the bins of a column.
    grid: vec4<u32>,
    // **Where each tile is read from**, a row of tiles a band from the first:
    // bits 0..12 the layer, 12..20 how many levels over the map's that layer's
    // tile is, 20..28 the column of it this one starts at; all ones where
    // nothing here is of it.
    map: array<vec4<u32>, MAP_VECTORS>,
};

@group(0) @binding(0) var<uniform> u: Uniforms;
@group(0) @binding(1) var tex: texture_2d_array<f32>;
@group(0) @binding(2) var rows: texture_2d<f32>;

// **The stored magnitude of bin `row` of column `col`**, or -1 where no tile
// of it is here; a band lifted to its own scale where the view asks for it. A
// row nothing has measured (a live ring) is left as it is.
fn level(col: f32, row: f32) -> f32 {
    let c = u32(clamp(col, max(u.cover.z, 0.0),
        min(u.cover.w, f32(u.grid.x * u.grid.z)) - 1.0));
    let r = u32(clamp(row, 0.0, f32(u.grid.w) - 1.0));
    let band = i32(r / u.grid.y) - i32(u.time.w);
    let at = band * i32(u.grid.z) + i32(c / u.grid.x);
    if band < 0 || at >= 4 * MAP_VECTORS {
        return -1.0;
    }
    let tile = u.map[at / 4][at % 4];
    if tile == 0xffffffffu {
        return -1.0;
    }
    let x = (tile >> 20u) + ((c % u.grid.x) >> min((tile >> 12u) & 0xffu, 31u));
    let texel = vec2<i32>(i32(x), i32(r % u.grid.y));
    var m = textureLoad(tex, texel, i32(tile & 0xfffu), 0).r;
    if u.shape.x > 0.5 {
        let top = textureLoad(rows, vec2<i32>(0, i32(r)), 0).r;
        if top > 0.0 {
            m = min(1.0, m + 1.0 - top);
        }
    }
    return m;
}

// **The magnitude at column `c` and bin `r`**, both counted from the edge of
// the first, drawn smooth along the axes where a texel is larger than a pixel
// (`along_t`, `along_v`): a line between the two columns whose middles the
// pixel lies between, and a Catmull-Rom through the four rows around it, which
// goes through every bin's own magnitude with no crease. What it draws between
// two bins or two columns nothing measured: a look the view asks for, never
// the default.
fn smoothed(c: f32, r: f32, along_t: bool, along_v: bool) -> f32 {
    if !along_t {
        return rows_at(floor(c), r, along_v);
    }
    let k = floor(c - 0.5);
    let m0 = rows_at(k, r, along_v);
    let m1 = rows_at(k + 1.0, r, along_v);
    if m0 < 0.0 || m1 < 0.0 {
        // the column the pixel is in, which is one of the two
        return select(m0, m1, floor(c) > k);
    }
    return mix(m0, m1, c - 0.5 - k);
}

// The magnitude of column `col` at `r`, through the rows around it where
// `curve` asks for it. The curve is clamped, since it may overshoot a peak and
// a magnitude may not.
fn rows_at(col: f32, r: f32, curve: bool) -> f32 {
    if !curve {
        return level(col, floor(r));
    }
    let k = floor(r - 0.5);
    let g = r - 0.5 - k;
    let m0 = level(col, k - 1.0);
    let m1 = level(col, k);
    let m2 = level(col, k + 1.0);
    let m3 = level(col, k + 2.0);
    if min(min(m0, m1), min(m2, m3)) < 0.0 {
        // the row the pixel is in, which is one of the middle two
        return select(m1, m2, floor(r) > k);
    }
    let c = m1 + 0.5 * g * (m2 - m0
        + g * (2.0 * m0 - 5.0 * m1 + 4.0 * m2 - m3
        + g * (3.0 * (m1 - m2) + m3 - m0)));
    return clamp(c, 0.0, 1.0);
}

struct VsOut {
    @builtin(position) pos: vec4<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vi: u32) -> VsOut {
    var corners = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(3.0, -1.0),
        vec2<f32>(-1.0, 3.0),
    );
    let xy = corners[vi];
    var out: VsOut;
    out.pos = vec4<f32>(xy * u.rect.xy + u.rect.zw, 0.0, 1.0);
    return out;
}

// Viridis colormap polynomial fit (Matt Zucker). t in [0, 1].
fn viridis(t: f32) -> vec3<f32> {
    let c0 = vec3<f32>(0.2777273272234177, 0.005407344544966578, 0.3340998053353061);
    let c1 = vec3<f32>(0.1050930431085774, 1.404613529898575, 1.384590162594685);
    let c2 = vec3<f32>(-0.3308618287255563, 0.214847559468213, 0.09509516302823659);
    let c3 = vec3<f32>(-4.634230498983486, -5.799100973351585, -19.33244095627987);
    let c4 = vec3<f32>(6.228269936347081, 14.17993336680509, 56.69055260068105);
    let c5 = vec3<f32>(4.776384997670288, -13.74514537774601, -65.35303263337234);
    let c6 = vec3<f32>(-5.435455855934631, 4.645852612178535, 26.3124352495832);
    return c0 + t * (c1 + t * (c2 + t * (c3 + t * (c4 + t * (c5 + t * c6)))));
}

// Magma colormap polynomial fit (Matt Zucker). t in [0, 1].
fn magma(t: f32) -> vec3<f32> {
    let c0 = vec3<f32>(-0.002136485053939, -0.000749655052795, -0.005386127855323);
    let c1 = vec3<f32>(0.2516605407371642, 0.6775232436837668, 2.494026599312351);
    let c2 = vec3<f32>(8.353717279216625, -3.577719514958484, 0.3144679030132573);
    let c3 = vec3<f32>(-27.66873308576866, 14.26473078096533, -13.64921318813922);
    let c4 = vec3<f32>(52.17613981234068, -27.94360607168351, 12.94416944238394);
    let c5 = vec3<f32>(-50.76852536473588, 29.04658282127291, 4.23415299384598);
    let c6 = vec3<f32>(18.65570506591883, -11.48977351997711, -5.601961508734096);
    return c0 + t * (c1 + t * (c2 + t * (c3 + t * (c4 + t * (c5 + t * c6)))));
}

fn colormap(t: f32, which: f32) -> vec3<f32> {
    let x = clamp(t, 0.0, 1.0);
    if which < 0.5 {
        return viridis(x);
    } else if which < 1.5 {
        return magma(x);
    }
    return vec3<f32>(x, x, x);
}

// Hertz -> mel and its inverse (O'Shaughnessy), the same closed form as
// `clausters_core::scale` so the ruler ticks land on the shader's rows.
fn hz_to_mel(f: f32) -> f32 {
    return 2595.0 * log(1.0 + f / 700.0) / 2.302585092994046;
}
fn mel_to_hz(m: f32) -> f32 {
    return 700.0 * (pow(10.0, m / 2595.0) - 1.0);
}

// Hertz -> bark and its inverse (Traunmuller's closed form; -0.53 at 0 Hz is
// the axis floor the display normalizes against), matching the core.
fn hz_to_bark(f: f32) -> f32 {
    return 26.81 * f / (1960.0 + f) - 0.53;
}
fn bark_to_hz(z: f32) -> f32 {
    let zc = clamp(z, -0.53, 26.279999);
    return 1960.0 * (zc + 0.53) / (26.28 - zc);
}

// **The frequency at height `screen_y`**, over Nyquist: 0 at the bottom (low
// frequency) .. 1 at the top. The visible frequency window is a sub-range of
// display space; it maps to a normalized bin over the full axis: linear,
// geometric (log), or through the perceptual mel/bark forms over the absolute
// axis 0..Nyquist.
fn bin_at(screen_y: f32) -> f32 {
    let d = clamp(mix(u.freq.x, u.freq.y, screen_y), 0.0, 1.0);
    let nyq = max(u.time.z, 1.0);
    var bin_norm: f32;
    if u.freq.z < 0.5 {
        bin_norm = d;
    } else if u.freq.z < 1.5 {
        // Log axis from the floor (freq.w) up to Nyquist (1.0): f_lo^(1 - d).
        bin_norm = pow(u.freq.w, 1.0 - d);
    } else if u.freq.z < 2.5 {
        // Mel axis: even display steps are even mel steps (mel(0) = 0).
        bin_norm = mel_to_hz(d * hz_to_mel(nyq)) / nyq;
    } else if u.freq.z < 3.5 {
        // Bark axis, normalized from the formula's own floor at 0 Hz.
        let z0 = hz_to_bark(0.0);
        bin_norm = bark_to_hz(mix(z0, hz_to_bark(nyq), d)) / nyq;
    } else {
        // Note axis: MIDI 0 at the floor (freq.w) to 127 at the top, an even
        // step a semitone.
        bin_norm = u.freq.w * exp2(127.0 * d / 12.0);
    }
    return bin_norm;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    // the pixel's place in the picture, from the pixel itself: what the
    // rasterizer interpolates, and a difference between two pixels, are a
    // little other in every viewport the picture is drawn through
    let at = (in.pos.xy - u.place.xy - u.place.zw) / u.size.xy;
    var across = at.x;
    if u.size.z > 0.5 {
        across = 1.0 - at.x;
    }
    // the column under the pixel, no further than the take has them
    let c = clamp(u.time.x + across * u.time.y, u.cover.z, u.cover.w);
    let screen_y = 1.0 - at.y;
    let bin_norm = bin_at(screen_y);
    // Row 0 is bin 0 (low frequency), so the bottom shows the lowest.
    // Row k is centred on (k + 0.5) / rows and bin k measures k / rows of
    // Nyquist, so a frequency is read half a row up: each bin is drawn
    // centred on its own frequency, not from it up to the next one's. A row
    // over Nyquist (a note axis at a low rate) measured nothing.
    let past = bin_norm > 1.0;
    let bins = f32(u.grid.w);
    let r = clamp(bin_norm * bins + 0.5, 0.0, bins);
    // **Every pixel shows a magnitude the analysis measured.** Where a pixel
    // covers more than one texel, along either axis, it shows the largest of
    // them: the bins a pixel row spans on a log axis's upper octaves or in a
    // short row, and the columns a pixel spans when the texture is finer in
    // time than the screen. Reading one would draw the two texels nearest the
    // pixel's middle, and a narrow line between them would not be there at
    // all. It is the reading a waveform's pixel makes of its samples, made of
    // the magnitudes. Where a texel is larger than a pixel, the pixel shows
    // that texel: a bin taller than a pixel is a
    // block as tall as its band, a column wider than one a block as wide as
    // its hop. A curve or a ramp between two texels would draw magnitudes
    // nothing measured, and the block's edges are where the analysis's own
    // resolution ends. A view that asks to be drawn smooth (`shape.y`) is
    // drawn so along an axis whose texels are larger than a pixel, and still
    // as the largest of them along one whose texels are smaller.
    let cols_per_px = u.time.y / u.size.x;
    // the pixel's two edges
    let half_px = 0.5 / u.size.y;
    let r0 = clamp(bin_at(screen_y - half_px) * bins + 0.5, 0.0, bins);
    let r1 = clamp(bin_at(screen_y + half_px) * bins + 0.5, 0.0, bins);
    let rows_per_px = r1 - r0;
    let wants_smooth = u.shape.y > 0.5;
    let along_t = wants_smooth && cols_per_px <= 1.0;
    let along_v = wants_smooth && rows_per_px <= 1.0;
    var mag = -1.0;
    if cols_per_px > 1.0 || rows_per_px > 1.0 {
        // The texels under the pixel, a few dozen at most: past that a
        // stride, which the level the view holds keeps from being needed in
        // time.
        let half_c = cols_per_px * 0.5;
        let x0 = clamp(floor(c - half_c), u.cover.z, u.cover.w - 1.0);
        let x1 = clamp(floor(c + half_c), x0, u.cover.w - 1.0);
        let y0 = clamp(floor(r0), 0.0, bins - 1.0);
        let y1 = clamp(floor(r1), y0, bins - 1.0);
        var nx = 1u;
        if cols_per_px > 1.0 {
            nx = min(u32(x1 - x0) + 1u, 8u);
        }
        var ny = 1u;
        if rows_per_px > 1.0 {
            ny = min(u32(y1 - y0) + 1u, 64u);
        }
        // The columns under the pixel by their mean power, as a level of
        // the pyramid folds them (`PowerMean`), and in each the largest of
        // the bins under it, so a tone narrower than a pixel stays lit.
        var power = 0.0;
        var here = 0.0;
        for (var i = 0u; i < nx; i++) {
            // A column's middle, or the pixel's own place where a column is
            // wider than it.
            var x = c;
            if nx > 1u {
                x = x0 + floor(f32(i) * (x1 - x0 + 1.0) / f32(nx)) + 0.5;
            }
            var column = -1.0;
            for (var j = 0u; j < ny; j++) {
                var y = r;
                if ny > 1u {
                    y = y0 + floor(f32(j) * (y1 - y0 + 1.0) / f32(ny)) + 0.5;
                }
                column = max(column, smoothed(x, y, along_t, along_v));
            }
            if column >= 0.0 {
                power += exp2(REF_FLOOR * (1.0 - column) / 10.0 * LOG2_10);
                here += 1.0;
            }
        }
        if here > 0.0 {
            let db = 10.0 * log2(max(power / here, 1e-30)) / LOG2_10;
            mag = clamp((db - REF_FLOOR) / -REF_FLOOR, 0.0, 1.0);
        }
    } else {
        mag = smoothed(c, r, along_t, along_v);
    }
    // nothing of the take is here yet under this pixel
    let dark = mag < 0.0;

    if past {
        mag = 0.0;
    }
    // Remap the stored magnitude into the display dB window for contrast.
    let shade = clamp((mag - u.db.x) / max(u.db.y - u.db.x, 1e-5), 0.0, 1.0);
    if dark || across < u.cover.x || across > u.cover.y {
        discard;
    }
    return vec4<f32>(colormap(shade, u.db.z), u.db.w);
}
