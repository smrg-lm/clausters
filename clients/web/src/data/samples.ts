// Bulk samples: fetching a sound file the page decodes, and de-interleaving.
//
// A file in the page's own storage is read by path, as natively
// (`Buffer.read`, `/buffer_allocRead`); this is the other half, a file reached
// over the network by URL. Either way the samples are the server's decoder's
// (`engine/codec.ts`, the server crate's reader bound in `clausters-nrt-web`),
// never the browser's: the browser's decoder resamples to a context's rate and
// is not the server's, so one file would become two takes in a tab and in a
// window.
//
// Nothing here knows a server or a carrier. `Buffer.load` is what puts the
// result into a buffer, and the reverse direction (reading a server buffer back
// out) is `Server.getSamples` -- one is `fetch`, the other `/buffer_getRange`,
// and a waveform view does not care which fed it.

import { decodeSoundfile } from "../engine/codec.ts";

/**
 * De-interleaves `samples` into one array per channel -- what a per-channel
 * view (a waveform lane, a correlation of a stereo pair) reads.
 */
export function deinterleave(
    samples: ArrayLike<number>,
    channels: number,
): Float32Array[] {
    const n = Math.max(1, Math.trunc(channels));
    const frames = Math.floor(samples.length / n);
    const out = Array.from({ length: n }, () => new Float32Array(frames));
    for (let f = 0; f < frames; f++) {
        for (let ch = 0; ch < n; ch++) out[ch][f] = samples[f * n + ch];
    }
    return out;
}

/**
 * Fetches the sound file at `url` and decodes it with the server's own
 * decoder: its interleaved samples at the file's own rate, which the engine
 * never resamples, as a native read of the same file gives them. The format
 * is probed from the URL's extension and then from the bytes.
 */
export async function fetchSoundfile(
    url: string,
): Promise<{ samples: Float32Array; channels: number; frames: number; sampleRate: number }> {
    const response = await fetch(url);
    if (!response.ok) throw new Error(`${url}: HTTP ${response.status}`);
    const bytes = new Uint8Array(await response.arrayBuffer());
    return decodeSoundfile(bytes, url.split(/[?#]/)[0], 0, 0);
}
