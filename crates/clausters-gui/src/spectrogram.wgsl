// The decibels a stored magnitude of 0 stands for: the core's REF_FLOOR,
// written in where the shader is made (`spectrogram::shader_source`).
const REF_FLOOR: f32 = REF_FLOOR_DB;
// log2(10): a power of ten as one of two, which WGSL has.
const LOG2_10: f32 = 3.3219281;

// Spectrogram shader. A single full-screen triangle samples the magnitude
// texture (x = time/frame, y = frequency bin); `u.time` is the visible time
// window over **what the texture holds** -- the whole ring of a live view, or
// the stretch of a stored transform its view put on the card, at the level of
// its time pyramid the zoom asks for -- so panning/zooming only reshapes the
// sampled slice and rendering cost is constant regardless of zoom. Magnitude is mapped to colour with a viridis
// approximation. The same WGSL runs unchanged under WebGPU.

struct Uniforms {
    // x = start_frac, y = len_frac of the visible time window; z = Nyquist Hz
    // (the mel/bark mappings need the absolute frequency axis).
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
    // **Where this picture is drawn**, across the element (0 left .. 1
    // right): x..y is what its columns cover, z..w a hole where a finer
    // picture of the same take is drawn over it (empty when z > w). A
    // transform of a span draws nothing past its columns, where it used to
    // stretch the first and the last over the rest of the view.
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
};

@group(0) @binding(0) var<uniform> u: Uniforms;
@group(0) @binding(1) var tex: texture_2d<f32>;
@group(0) @binding(2) var samp: sampler;
@group(0) @binding(3) var rows: texture_2d<f32>;

// **The stored magnitude at texture place (x, y)**, a band lifted to its own
// scale where the view asks for it. A row nothing has measured (a live ring)
// is left as it is.
fn level(x: f32, y: f32) -> f32 {
    var m = textureSampleLevel(tex, samp, vec2<f32>(x, y), 0.0).r;
    if u.shape.x > 0.5 {
        let top = textureSampleLevel(rows, samp, vec2<f32>(0.5, y), 0.0).r;
        if top > 0.0 {
            m = min(1.0, m + 1.0 - top);
        }
    }
    return m;
}

// **The magnitude at (x, y), drawn smooth** along the axes where a texel is
// larger than a pixel (`along_t`, `along_v`): a line between the two columns
// whose middles the pixel lies between, and a Catmull-Rom through the four
// rows around it, which goes through every bin's own magnitude with no
// crease. What it draws between two bins or two columns nothing measured: a
// look the view asks for, never the default.
fn smoothed(x: f32, y: f32, along_t: bool, along_v: bool) -> f32 {
    if !along_t {
        return rows_at(x, y, along_v);
    }
    let cols = f32(textureDimensions(tex).x);
    let c = x * cols - 0.5;
    let k = floor(c);
    let x0 = (clamp(k, 0.0, cols - 1.0) + 0.5) / cols;
    let x1 = (clamp(k + 1.0, 0.0, cols - 1.0) + 0.5) / cols;
    return mix(rows_at(x0, y, along_v), rows_at(x1, y, along_v), c - k);
}

// The magnitude of column `x` at `y`, through the rows around it where
// `curve` asks for it: row centres are at (k + 0.5) / rows, and the curve is
// clamped, since it may overshoot a peak and a magnitude may not.
fn rows_at(x: f32, y: f32, curve: bool) -> f32 {
    if !curve {
        return level(x, y);
    }
    let rows = f32(textureDimensions(tex).y);
    let r = y * rows - 0.5;
    let k = floor(r);
    let g = r - k;
    let row = vec4<f32>(k - 1.0, k, k + 1.0, k + 2.0);
    let at = (clamp(row, vec4<f32>(0.0), vec4<f32>(rows - 1.0)) + 0.5) / rows;
    let m0 = level(x, at.x);
    let m1 = level(x, at.y);
    let m2 = level(x, at.z);
    let m3 = level(x, at.w);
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
    let t = clamp(u.time.x + across * u.time.y, 0.0, 1.0);
    let screen_y = 1.0 - at.y;
    let bin_norm = bin_at(screen_y);
    // Texture row 0 is bin 0 (low frequency), so the bottom shows the lowest.
    // Row k is centred on (k + 0.5) / rows and bin k measures k / rows of
    // Nyquist, so a frequency is read half a row up: each bin is drawn
    // centred on its own frequency, not from it up to the next one's. A row
    // over Nyquist (a note axis at a low rate) measured nothing.
    let past = bin_norm > 1.0;
    let rows_n = f32(textureDimensions(tex).y);
    let v = clamp(bin_norm + 0.5 / rows_n, 0.0, 1.0);
    // **Every pixel shows a magnitude the analysis measured.** Where a pixel
    // covers more than one texel, along either axis, it shows the largest of
    // them: the bins a pixel row spans on a log axis's upper octaves or in a
    // short row, and the columns a pixel spans when the texture is finer in
    // time than the screen. A sampler would draw the two texels nearest the
    // pixel's middle, and a narrow line between them would not be there at
    // all. It is the reading a waveform's pixel makes of its samples, made of
    // the magnitudes. Where a texel is larger than a pixel, the pixel shows
    // that texel (the sampler is nearest): a bin taller than a pixel is a
    // block as tall as its band, a column wider than one a block as wide as
    // its hop. A curve or a ramp between two texels would draw magnitudes
    // nothing measured, and the block's edges are where the analysis's own
    // resolution ends. A view that asks to be drawn smooth (`shape.y`) is
    // drawn so along an axis whose texels are larger than a pixel, and still
    // as the largest of them along one whose texels are smaller.
    let dims = vec2<f32>(textureDimensions(tex));
    let bins = dims.y;
    let half_t = u.time.y / u.size.x * 0.5;
    // the pixel's two edges
    let half_px = 0.5 / u.size.y;
    let v0 = clamp(bin_at(screen_y - half_px) + 0.5 / rows_n, 0.0, 1.0);
    let v1 = clamp(bin_at(screen_y + half_px) + 0.5 / rows_n, 0.0, 1.0);
    let cols_per_px = 2.0 * half_t * dims.x;
    let rows_per_px = (v1 - v0) * bins;
    let wants_smooth = u.shape.y > 0.5;
    let along_t = wants_smooth && cols_per_px <= 1.0;
    let along_v = wants_smooth && rows_per_px <= 1.0;
    var mag: f32;
    if cols_per_px > 1.0 || rows_per_px > 1.0 {
        // The texels under the pixel, a few dozen at most: past that a
        // stride, which the level the view holds keeps from being needed in
        // time.
        let x0 = clamp(floor((t - half_t) * dims.x), 0.0, dims.x - 1.0);
        let x1 = clamp(floor((t + half_t) * dims.x), x0, dims.x - 1.0);
        let y0 = clamp(floor(v0 * bins), 0.0, bins - 1.0);
        let y1 = clamp(floor(v1 * bins), y0, bins - 1.0);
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
        for (var i = 0u; i < nx; i++) {
            // A column's middle, or the pixel's own place where a column is
            // wider than it, which the sampler reads as that column.
            var x = t;
            if nx > 1u {
                x = (x0 + floor(f32(i) * (x1 - x0 + 1.0) / f32(nx)) + 0.5) / dims.x;
            }
            var column = 0.0;
            for (var j = 0u; j < ny; j++) {
                var y = v;
                if ny > 1u {
                    y = (y0 + floor(f32(j) * (y1 - y0 + 1.0) / f32(ny)) + 0.5) / bins;
                }
                column = max(column, smoothed(x, y, along_t, along_v));
            }
            power += exp2(REF_FLOOR * (1.0 - column) / 10.0 * LOG2_10);
        }
        let db = 10.0 * log2(max(power / f32(nx), 1e-30)) / LOG2_10;
        mag = clamp((db - REF_FLOOR) / -REF_FLOOR, 0.0, 1.0);
    } else {
        mag = smoothed(t, v, along_t, along_v);
    }

    if past {
        mag = 0.0;
    }
    // Remap the stored magnitude into the display dB window for contrast.
    let c = clamp((mag - u.db.x) / max(u.db.y - u.db.x, 1e-5), 0.0, 1.0);
    if across < u.cover.x || across > u.cover.y
        || (across >= u.cover.z && across < u.cover.w) {
        discard;
    }
    return vec4<f32>(colormap(c, u.db.z), u.db.w);
}
