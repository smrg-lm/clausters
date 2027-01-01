# Getting started

This chapter takes you from a checkout to a sound: build the server, run it, play a note over OSC, and render a score offline. (For a feature-by-feature tour, the runnable programs in `crates/clausters-server/examples/` walk every part of the server.)

## Requirements

- A recent stable Rust toolchain (`rustup`, edition 2024).
- On Linux, the default build targets PipeWire (the standard on current systems): `libasound2-dev`, `libpipewire-0.3-dev`, `libdbus-1-dev` and `clang`. The default binary hard-links `libpipewire`, so it expects PipeWire present at runtime.
- `faust` (the FaustDef family, **on by default**): `libfaust` built with the LLVM backend — a one-time from-source build, since distro packages ship without it; the recipe is in [Contributing](contributing.md). To build with nothing installed, drop the feature: `cargo build --no-default-features --features synth,realtime,midi,pipewire,rtprio`.
- Optional, only for the matching feature:
  - `midi-jack` (route live MIDI through JACK for PipeWire-native MIDI): `libjack-jackd2-dev`.

  On Ubuntu 26.04:

  ```sh
  # default build (PipeWire audio + ALSA-seq MIDI)
  sudo apt install build-essential pkg-config libasound2-dev libpipewire-0.3-dev libdbus-1-dev clang
  # optional features
  sudo apt install libjack-jackd2-dev          # --features midi-jack
  ```

  For a build with no PipeWire dependency, use plain ALSA: `cargo build --no-default-features --features synth,realtime,midi`. The engine core builds and runs with no feature at all (though without a def family — `synth` and/or `faust` — there is nothing to instantiate).

## Build

```sh
cargo build --release
```

The default features `realtime` + `pipewire` pull in the [cpal](https://crates.io/crates/cpal) audio backend with its native PipeWire host (it falls back to ALSA at runtime if PipeWire is absent). To build the engine without an audio device (CI, tests, offline rendering only), disable them: `cargo build --no-default-features`.

## Run the server

```sh
cargo run --release
```

It opens the audio device and listens for OSC on UDP `127.0.0.1:57110`, printing a one-line banner. It is **silent until you create a synth**. Stop it with `/server_quit` or Ctrl-C. Useful flags:

```sh
cargo run --release -- --workers 3        # DSP threads for /group_parallel groups
cargo run --release -- --shm /dev/shm/clausters   # shared-memory transport
cargo run --release -- --port 57130       # a second server, beside the first
```

Every flag is in the [command-line reference](cli.md).

## Play a sound

The server speaks OSC, so any OSC client works. The bundled [`osc_ping`](examples.md) example is the quickest — in a **second terminal**, with the server running:

```sh
cargo run --example osc_ping -- beep      # default synth at 440 Hz, retuned, freed
cargo run --example osc_ping -- map       # /node_map + /node_mapAudio demo (control & audio buses)
cargo run --example osc_ping -- status quit
```

By hand with [`oscsend`](https://man.archlinux.org/man/oscsend.1) (from `liblo`):

```sh
oscsend localhost 57110 /synth_new siii default 1000 1 0   # play "default" at the root
oscsend localhost 57110 /node_set isf 1000 freq 330       # retune it
oscsend localhost 57110 /node_free i 1000                 # stop it
```

`default` is a built-in def — a subtractive voice with `freq`, `amp`, `gate`, `pan`, `press`, `slide` and `out` controls — `press` and `slide` the pressure and the timbre an MPE zone plays, `out` the first of the two buses it writes (the hardware's, unless set); define your own with `/def_send synth` (see [Defs, UGens & the OSC protocol](schemas.md)).

> Sandbox note for the test harness: some environments isolate the network between shell invocations, so a server started in one invocation is unreachable from the next. Run the server and client in the **same** invocation there (server in the background with `&`, then the client). See [Contributing](contributing.md).

## Render a score offline (NRT)

No audio device needed — the same engine renders a score to WAV:

```sh
python3 crates/clausters-server/examples/json_client.py score    # writes its examples/out/score.osc
cargo run --release -- --nrt crates/clausters-server/examples/out/score.osc /tmp/out.wav
```

A score is the scsynth binary format: length-prefixed OSC bundles whose timetags count seconds from the start of the render. Options: `--rate`, `--channels`, `--format int8|int16|int24|int32|float|double`, `--seed`, `--workers` (all in the [command-line reference](cli.md)). See the *NRT mode* section of [Defs, UGens & the OSC protocol](schemas.md) for what a score is.

## Where to go next

- Control the server in depth: [Defs, UGens & the OSC protocol](schemas.md).
- Timing: [timed bundles & the sample clock](sample-clock.md).
- Ordering and cores: [auto-sorted](auto-order.md) and [parallel](parallel.md) groups.
- Embed it in your own program: [Using Clausters as a library](using-as-a-library.md).
- Browse runnable demos: [Examples](examples.md).
