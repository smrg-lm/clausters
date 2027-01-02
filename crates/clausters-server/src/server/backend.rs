//! Real-time audio backend on top of cpal.
//!
//! cpal delivers interleaved buffers of variable size, not necessarily a
//! multiple of [`BLOCK_SIZE`]; `BlockAdapter` slices them up by requesting
//! blocks from the engine and keeping the leftover across callbacks.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, Sample, SizedSample};
use rtrb::Producer;

use crate::dsp::Limits;
use crate::osc::server::HoldsDevice;
use crate::server::device_epoch::{EpochFilter, Published};
use crate::server::device_rate::RateMeter;
use crate::server::engine::{
    After, BLOCK_SIZE, Counters, DEFAULT_AUDIO_BUSES, DEFAULT_CONTROL_BUSES, Engine, EngineHandle,
    EngineSpec, engine_pair_of,
};
use crate::server::latency::{Capture, Latency};
use crate::server::workers::Dispatch;

/// How many frames of input the ring between the cpal input callback and the
/// engine can hold before overflowing (the callback drops the excess; the
/// engine reads silence on an underrun). It holds several of the longest
/// callbacks a desktop's device makes, since one brings its frames all at
/// once; what stands in it for good is trimmed by the engine, so its length is
/// no latency.
const INPUT_RING_FRAMES: usize = 16_384;

/// **Which devices this server holds, and under what name.**
///
/// An audio application is expected to say where its sound comes from and
/// where it goes, and to come back under the same name when it is restarted --
/// a patchbay reconnects by name, and a server whose ports are called
/// something new every run drops the user's routing every time. This is that
/// surface: `--host`, `--device`, `--input-device` and `--client-name`.
///
/// Every field is a *preference*: a name nothing matches is a warning and the
/// default device, never a refusal to start. Losing a device should not cost
/// the session.
#[derive(Debug, Default, Clone)]
pub struct Devices {
    /// The audio host (backend) to use, by name -- `jack`, `alsa`, `pipewire`,
    /// `coreaudio`, `wasapi`, whatever this build has. `None` takes cpal's
    /// default, which prefers PipeWire on Linux where it is compiled in.
    pub host: Option<String>,
    /// The output device, by name as [`Self::list`] prints it.
    pub output: Option<String>,
    /// The input device, by name. Only opened when `--inputs` asks for
    /// channels: capture belongs to whoever holds the input device, and this
    /// is the process that does.
    pub input: Option<String>,
    /// What this server calls itself to the audio graph.
    ///
    /// PipeWire reads its properties from the environment, which is the only
    /// door cpal leaves open -- without one its nodes are named
    /// `cpal-playback-<pid>`, so a restarted server never gets its ports back
    /// and every connection a person made is lost. Under JACK the client name
    /// comes from the *device* instead, so `--device` is what names it there.
    pub client_name: Option<String>,
}

impl Devices {
    /// Applies what has to be in place **before** the host is created: the
    /// PipeWire node name, which is read from the environment at connect time.
    ///
    /// An environment that already names the application is left alone -- the
    /// person who set `PIPEWIRE_PROPS` meant it.
    pub fn arm(&self) {
        let Some(name) = &self.client_name else {
            return;
        };
        if std::env::var_os("PIPEWIRE_PROPS").is_some() {
            return;
        }
        // SAFETY: called before any audio host exists and before any thread
        // that could be reading the environment is spawned.
        unsafe {
            std::env::set_var(
                "PIPEWIRE_PROPS",
                format!("{{ application.name = {name} node.name = {name} }}"),
            );
        }
    }

    /// Every host and device this build can see, as lines to print -- what
    /// `--list-devices` answers, and where the names the other flags take come
    /// from.
    pub fn list() -> Vec<String> {
        let mut out = Vec::new();
        for id in cpal::available_hosts() {
            let Ok(host) = cpal::host_from_id(id) else {
                out.push(format!("{} (unavailable)", id.name()));
                continue;
            };
            out.push(format!("{}:", id.name()));
            let found = HostDevices::of(&host);
            for (role, names, default) in [
                ("out", found.outputs, found.default_output),
                ("in ", found.inputs, found.default_input),
            ] {
                for name in names {
                    let mark = match Some(&name) == default.as_ref() {
                        true => " (default)",
                        false => "",
                    };
                    out.push(format!("  {role}  {name}{mark}"));
                }
            }
        }
        out
    }

    /// **The devices of the host these name**, by the names
    /// [`Self::output`] and [`Self::input`] take. It asks the system, which
    /// may take a while: never on a thread somebody waits for.
    pub fn found(&self) -> HostDevices {
        HostDevices::of(&pick_host(self.host.as_ref()))
    }
}

/// The devices one audio host has, by name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HostDevices {
    pub outputs: Vec<String>,
    pub inputs: Vec<String>,
    pub default_output: Option<String>,
    pub default_input: Option<String>,
}

impl HostDevices {
    fn of(host: &cpal::Host) -> Self {
        let name = |d: cpal::Device| d.description().ok().map(|d| d.name().to_string());
        let outputs = host.output_devices().map(|d| d.filter_map(name).collect());
        let inputs = host.input_devices().map(|d| d.filter_map(name).collect());
        Self {
            outputs: outputs.unwrap_or_default(),
            inputs: inputs.unwrap_or_default(),
            default_output: host.default_output_device().and_then(name),
            default_input: host.default_input_device().and_then(name),
        }
    }
}

/// Picks the host `want` names, or cpal's default when it names nothing this
/// build has.
fn pick_host(want: Option<&String>) -> cpal::Host {
    let Some(want) = want else {
        return cpal::default_host();
    };
    for id in cpal::available_hosts() {
        if id.name().eq_ignore_ascii_case(want)
            && let Ok(host) = cpal::host_from_id(id)
        {
            return host;
        }
    }
    tracing::warn!("no audio host called {want:?} in this build; using the default");
    cpal::default_host()
}

/// Finds a device by name among `devices`, exactly first and then by a
/// case-insensitive substring -- device names are long and a person types the
/// part that identifies theirs.
fn pick_device(
    devices: impl Iterator<Item = cpal::Device>,
    want: &str,
    role: &str,
) -> Option<cpal::Device> {
    let (names, mut found): (Vec<String>, Vec<cpal::Device>) = devices
        .filter_map(|d| {
            let name = d.description().ok()?.name().to_string();
            Some((name, d))
        })
        .unzip();
    let Some(at) = matching(&names, want) else {
        tracing::warn!("no {role} device matching {want:?}; using the default");
        return None;
    };
    if names[at] != want {
        tracing::info!("{role} device {want:?} matched {:?}", names[at]);
    }
    Some(found.swap_remove(at))
}

/// Which of `names` the name `want` is.
fn matching(names: &[String], want: &str) -> Option<usize> {
    let lower = want.to_lowercase();
    (names.iter().position(|n| n == want))
        .or_else(|| names.iter().position(|n| n.to_lowercase().contains(&lower)))
}

pub struct AudioBackend {
    /// The output device opened, by name.
    pub device: String,
    pub sample_rate: f32,
    pub channels: usize,
    /// Live hardware input channels actually opened (0 if none / unavailable).
    pub input_channels: usize,
    // The streams stop when dropped: the backend must be kept alive.
    _stream: cpal::Stream,
    _input_stream: Option<cpal::Stream>,
    /// Why there is no input where one was asked for.
    pub input_refused: Option<String>,
}

/// **The machine's devices, as a server holds them** ([`HoldsDevice`]): what it
/// was opened with, and what is open.
pub struct Held {
    opening: Opening,
    backend: Option<AudioBackend>,
}

impl Held {
    /// The devices of `opening`, open.
    ///
    /// # Errors
    ///
    /// What [`start`] refuses.
    pub fn start(mut opening: Opening) -> Result<(Held, EngineHandle), Box<dyn std::error::Error>> {
        let (backend, handle) = start(&opening)?;
        opening.after = None;
        let backend = Some(backend);
        Ok((Held { opening, backend }, handle))
    }

    /// What is open, unless there was no device to go on with.
    pub fn backend(&self) -> Option<&AudioBackend> {
        self.backend.as_ref()
    }
}

impl HoldsDevice for Held {
    fn close(&mut self) {
        self.backend = None;
    }

    /// The device it was opened on where it is there again, and the host's
    /// default otherwise ([`Opening::exact`] is never asked of a loss).
    fn open_another(&mut self, after: After) -> Result<(String, EngineHandle), String> {
        let (backend, handle) = start(&Opening {
            exact: false,
            after: Some(after),
            ..self.opening.clone()
        })
        .map_err(|e| e.to_string())?;
        let name = backend.device.clone();
        self.backend = Some(backend);
        Ok((name, handle))
    }
}

/// How many channels the input device has, without opening it: none where
/// there is no device.
fn input_width(host: &cpal::Host, want: Option<&str>) -> usize {
    input_device(host, want)
        .and_then(|device| device.default_input_config().ok())
        .map_or(0, |config| usize::from(config.channels()))
}

/// The input device named, or the default one.
fn input_device(host: &cpal::Host, want: Option<&str>) -> Option<cpal::Device> {
    want.and_then(|want| {
        host.input_devices()
            .ok()
            .and_then(|d| pick_device(d, want, "input"))
    })
    .or_else(|| host.default_input_device())
}

/// The wall clock as a device callback stamps with it, in seconds since the
/// Unix epoch; `None` for one set before it.
fn wall_now() -> Option<f64> {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).ok()?;
    Some(now.as_secs_f64())
}

struct BlockAdapter {
    engine: Engine,
    buf: Vec<f32>,
    pos: usize,
    /// The device's sample axis on the wall clock, stamped once per callback
    /// and published to the network thread (see `server::device_epoch`).
    epoch_filter: EpochFilter,
    epoch: Published,
    /// The same axis as it is heard: each stamp later by what the device says
    /// is between the callback and the sound (`server::latency`).
    heard_filter: EpochFilter,
    latency: Latency,
    /// How fast the device takes the samples (`server::device_rate`).
    rate: RateMeter,
    /// One-shot pin + scheduling diagnostic of the callback thread, run from
    /// the callback itself (`rtprio` builds only; see `server::rt`).
    #[cfg(feature = "rtprio")]
    rt_setup: crate::server::rt::RtSetup,
}

impl BlockAdapter {
    fn new(engine: Engine, epoch: Published, latency: Latency, rate: RateMeter) -> Self {
        let len = BLOCK_SIZE * engine.channels();
        Self {
            engine,
            buf: vec![0.0; len],
            pos: len, // forces a process_block on the first sample
            epoch_filter: EpochFilter::new(),
            epoch,
            heard_filter: EpochFilter::new(),
            latency,
            rate,
            #[cfg(feature = "rtprio")]
            rt_setup: crate::server::rt::RtSetup::new(),
        }
    }

    #[inline]
    fn next_sample(&mut self) -> f32 {
        if self.pos == self.buf.len() {
            self.engine.process_block(&mut self.buf);
            self.pos = 0;
        }
        let s = self.buf[self.pos];
        self.pos += 1;
        s
    }

    /// Stamps the callback about to fill `frames` frames: the next frame it
    /// hands out is the engine's counter minus what is still waiting in the
    /// block buffer, and it is being handed out now. A clock read and some
    /// arithmetic -- no allocation, no lock.
    ///
    /// `ahead` is how long the device says the first of them waits to be
    /// heard.
    fn stamp(&mut self, frames: usize, ahead: f64) {
        let Some(now) = wall_now() else { return };
        let channels = self.engine.channels().max(1);
        let pending = ((self.buf.len() - self.pos) / channels) as u64;
        let frame = self.engine.processed_samples().saturating_sub(pending);
        let rate = self.engine.sample_rate() as f64;
        let period = frames as f64 / rate;
        let epoch = self.epoch_filter.observe(now, frame, rate, period);
        self.epoch.publish(epoch);
        self.rate.observe(now, frame);
        let heard = self.heard_filter.observe(now + ahead, frame, rate, period);
        self.latency.heard().publish(heard);
    }
}

/// **What a device is opened with, and the engine on it.**
#[derive(Clone)]
pub struct Opening {
    /// DSP threads for `/group_parallel` groups; `0` is sequential.
    pub workers: usize,
    /// The IPC segment the engine's clock and control buses live in.
    pub ipc: Option<std::sync::Arc<crate::server::ipc::Segment>>,
    /// The rate; `None` follows the device's.
    pub sample_rate: Option<u32>,
    /// How many frames the device asks for at a time; `None` leaves it to
    /// the device.
    pub period: Option<u32>,
    pub audio_buses: usize,
    pub control_buses: usize,
    pub limits: Limits,
    /// How many hardware outputs (scsynth `-o`); `None` follows the device.
    pub outputs: Option<usize>,
    /// How many hardware inputs (scsynth `-i`), read on audio buses
    /// `outputs..outputs + inputs`; `0` opens none, and `None` follows the
    /// device.
    pub inputs: Option<usize>,
    pub devices: Devices,
    /// **What is asked for or nothing**: a device nothing matches, or a rate,
    /// a period or a width the device refuses, is an error that says so.
    /// Without it each is a preference, and what the device has instead is
    /// taken: a server started by a script should run.
    pub exact: bool,
    /// The engine this one takes the place of.
    pub after: Option<After>,
}

impl Default for Opening {
    /// The machine's default devices as they are, output only.
    fn default() -> Self {
        Self {
            workers: 0,
            ipc: None,
            sample_rate: None,
            period: None,
            audio_buses: DEFAULT_AUDIO_BUSES,
            control_buses: DEFAULT_CONTROL_BUSES,
            limits: Limits::default(),
            outputs: None,
            inputs: Some(0),
            devices: Devices::default(),
            exact: false,
            after: None,
        }
    }
}

impl Opening {
    /// Refuses a named device the host has not, where only what is asked for
    /// will do.
    fn check_names(&self, host: &cpal::Host) -> Result<(), String> {
        let found = HostDevices::of(host);
        for (role, want, names) in [
            ("output", &self.devices.output, &found.outputs),
            ("input", &self.devices.input, &found.inputs),
        ] {
            if let Some(want) = want
                && matching(names, want).is_none()
            {
                return Err(format!("there is no {role} device called {want:?}"));
            }
        }
        Ok(())
    }

    /// What was asked for, in the words of a refusal.
    fn asked(&self) -> String {
        let mut asked = Vec::new();
        asked.extend(self.sample_rate.map(|rate| format!("{rate} Hz")));
        asked.extend(self.outputs.map(|n| format!("{n} channels")));
        asked.extend(self.period.map(|n| format!("a period of {n} frames")));
        match asked.is_empty() {
            true => "its own settings".into(),
            false => asked.join(", "),
        }
    }
}

/// Opens the output device and starts the engine on its callback, as
/// `opening` says, and with [`Opening::inputs`] the **input** device, so
/// `In`/`In.ar` read live samples. Unless [`Opening::exact`], what a host does
/// not take degrades (one that fixes the channel count keeps its own; an
/// unavailable input leaves the server output-only). Returns the handle the
/// network thread uses to talk to the engine.
pub fn start(
    opening: &Opening,
) -> Result<(AudioBackend, EngineHandle), Box<dyn std::error::Error>> {
    let devices = &opening.devices;
    devices.arm();
    let host = pick_host(devices.host.as_ref());
    if opening.exact {
        opening.check_names(&host)?;
    }
    let inputs = (opening.inputs).unwrap_or_else(|| input_width(&host, devices.input.as_deref()));
    let device = devices
        .output
        .as_deref()
        .and_then(|want| {
            host.output_devices()
                .ok()
                .and_then(|d| pick_device(d, want, "output"))
        })
        .or_else(|| host.default_output_device())
        .ok_or("no audio device: the system has no output")?;
    let name = (device.description()).map_or_else(|_| "?".into(), |d| d.name().to_string());
    let default = device.default_output_config()?;
    let format = default.sample_format();
    let default_channels = default.channels();
    let device_rate = default.sample_rate();

    // Requested output channels (scsynth `-o`), falling back to the device
    // default when a host fixes the count. Try the requested count first, then
    // the default, exactly like the rate fallback below.
    let want_channels = opening
        .outputs
        .map(|o| o.max(1).min(u16::MAX as usize) as u16)
        .unwrap_or(default_channels);
    let channel_opts: &[u16] = if want_channels != default_channels && !opening.exact {
        &[want_channels, default_channels]
    } else {
        std::slice::from_ref(&want_channels)
    };

    // Impose the requested rate by building the stream at it directly: PipeWire
    // honors arbitrary per-application rates (resampling to the graph rate
    // transparently), so we do not gate on `supported_output_configs`, which
    // under-reports there. Hosts that reject the rate (CoreAudio, WASAPI, plain
    // ALSA) make `build_*_stream` fail, and we fall back to the device's own
    // rate -- which is then the rate the server starts at, and says it does.
    let rates = match opening.sample_rate {
        Some(hz) if opening.exact => [Some(hz), None],
        Some(hz) if hz != device_rate => [Some(hz), Some(device_rate)],
        _ => [Some(device_rate), None],
    };
    let periods = match opening.period {
        Some(frames) if opening.exact => vec![cpal::BufferSize::Fixed(frames)],
        Some(frames) => vec![cpal::BufferSize::Fixed(frames), cpal::BufferSize::Default],
        None => vec![cpal::BufferSize::Default],
    };
    let shapes = channel_opts.iter().flat_map(|&channels| {
        let periods = &periods;
        (rates.into_iter().flatten())
            .flat_map(move |rate| periods.iter().map(move |&period| (channels, rate, period)))
    });
    let mut last_err: Option<cpal::Error> = None;
    for (channels, rate, buffer_size) in shapes {
        let cfg = cpal::StreamConfig {
            channels,
            sample_rate: rate,
            buffer_size,
        };
        // The input buses live above the outputs, so the audio-bus space
        // must cover both; the engine clamps to the 128 ceiling.
        let audio_buses = opening.audio_buses.max(channels as usize + inputs);
        let (mut engine, mut handle) = engine_pair_of(EngineSpec {
            sample_rate: rate as f32,
            channels: channels as usize,
            workers: opening.workers,
            ipc: opening.ipc.clone(),
            audio_buses,
            control_buses: opening.control_buses,
            limits: opening.limits,
            after: opening.after.clone(),
        });
        engine.set_dispatch(Dispatch::Deadline);
        // Real-time scheduling comes with a watchdog, so its guard is armed
        // before any thread is promoted, whoever's program this is.
        #[cfg(feature = "rtprio")]
        crate::server::rt::adopt_sigxcpu_guard();
        #[cfg(all(feature = "rtprio", target_os = "linux"))]
        crate::server::rt::arrange(&engine.workers().dsp_threads());
        #[cfg(all(feature = "rtprio", not(target_os = "linux")))]
        crate::server::rt::arrange();
        // Wire the input ring before the engine is moved into the adapter;
        // the producer is kept to feed the input stream once the output
        // stream is committed (a failed attempt just drops it).
        let input_producer =
            (inputs > 0).then(|| engine.input_ring(inputs, inputs * INPUT_RING_FRAMES));
        let adapter = BlockAdapter::new(
            engine,
            handle.device_epoch().clone(),
            handle.latency().clone(),
            handle.rate_meter(),
        );
        let counters = handle.shared_counters();
        let built = match format {
            cpal::SampleFormat::F32 => build_stream::<f32>(&device, cfg, adapter, counters),
            cpal::SampleFormat::I16 => build_stream::<i16>(&device, cfg, adapter, counters),
            cpal::SampleFormat::U16 => build_stream::<u16>(&device, cfg, adapter, counters),
            fmt => return Err(format!("unsupported sample format: {fmt}").into()),
        };
        match built {
            Ok(stream) => {
                stream.play()?;
                // Now open the matching input stream. If it fails, the
                // server runs output-only (the engine reads silence).
                let mut input_refused = None;
                let input_stream = match input_producer {
                    Some(tx) => {
                        match open_input(
                            &host,
                            inputs,
                            rate,
                            tx,
                            devices.input.as_deref(),
                            handle.latency().clone(),
                            handle.shared_counters(),
                        ) {
                            Ok(s) => {
                                handle.input_channels = inputs;
                                Some(s)
                            }
                            Err(e) => {
                                tracing::warn!("no audio input ({inputs} ch): {e}");
                                handle.input_channels = 0;
                                input_refused = Some(e.to_string());
                                None
                            }
                        }
                    }
                    None => None,
                };
                wait_until_sounding(&handle);
                // Says the scheduling the callback got, once it has run.
                #[cfg(feature = "rtprio")]
                crate::server::rt::spawn_diag_report();
                return Ok((
                    AudioBackend {
                        device: name,
                        sample_rate: rate as f32,
                        channels: channels as usize,
                        input_channels: handle.input_channels,
                        _stream: stream,
                        _input_stream: input_stream,
                        input_refused,
                    },
                    handle,
                ));
            }
            Err(e) => last_err = Some(e),
        }
    }
    let why = last_err.map(|e| e.to_string());
    let why = why.unwrap_or_else(|| "it opened no stream".to_string());
    Err(match opening.exact {
        true => format!("the output device did not take {}: {why}", opening.asked()),
        false => why,
    }
    .into())
}

/// Opens the default input device with `channels` channels at `rate` and
/// starts a callback that pushes interleaved f32 frames into `tx` for the
/// engine. Runs on the input callback thread (also real-time): only ring
/// pushes, in flush-to-zero mode. Returns the playing stream to keep alive.
fn open_input(
    host: &cpal::Host,
    channels: usize,
    rate: cpal::SampleRate,
    tx: Producer<f32>,
    want: Option<&str>,
    latency: Latency,
    counters: Arc<Counters>,
) -> Result<cpal::Stream, Box<dyn std::error::Error>> {
    let device = input_device(host, want).ok_or("no input device available")?;
    let format = device.default_input_config()?.sample_format();
    let cfg = cpal::StreamConfig {
        channels: channels as u16,
        sample_rate: rate,
        buffer_size: cpal::BufferSize::Default,
    };
    let stream = match format {
        cpal::SampleFormat::F32 => build_input_stream::<f32>(&device, cfg, tx, latency, counters),
        cpal::SampleFormat::I16 => build_input_stream::<i16>(&device, cfg, tx, latency, counters),
        cpal::SampleFormat::U16 => build_input_stream::<u16>(&device, cfg, tx, latency, counters),
        fmt => return Err(format!("unsupported input sample format: {fmt}").into()),
    }?;
    stream.play()?;
    Ok(stream)
}

/// How long [`start`] waits for the device to call back before serving anyway.
const FIRST_CALLBACK_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(2);

/// Blocks until the output stream is actually sounding: past its first
/// callback, and past the one after it.
///
/// `stream.play()` returns when the stream is *started*, and a device takes
/// its time to ask for the first buffer -- about a tenth of a second on a
/// PipeWire desktop. A server that answered on its socket in that window was
/// "ready" to a launcher whose caller then played a note against a counter
/// that was not moving yet. Waiting here puts readiness where a caller reads
/// it: the socket is bound after this returns, so a server that answers is
/// one that sounds. The second callback is waited for too because the first
/// is late on the stream's own start, and the device epoch it seeds settles
/// on the next.
///
/// A device that never calls back is not a reason to refuse to serve: after
/// [`FIRST_CALLBACK_TIMEOUT`] this warns and returns.
fn wait_until_sounding(handle: &EngineHandle) {
    let deadline = std::time::Instant::now() + FIRST_CALLBACK_TIMEOUT;
    let mut first = None;
    while std::time::Instant::now() < deadline {
        if handle.device_epoch().get().is_some() {
            let counter = handle.current_samples();
            match first {
                None => first = Some(counter),
                Some(seen) if counter > seen => return,
                Some(_) => {}
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    tracing::warn!(
        "the audio device has not started calling back after {FIRST_CALLBACK_TIMEOUT:?}; serving anyway"
    );
}

/// **What a running stream says went wrong.** An underrun or an overrun is a
/// gap in the sound and not the stream's end: the device is made ready again
/// and calls back from the next block on, so it is counted in `xruns`, and the
/// server's own thread says it (`OscServer::tell_xruns`). This one is the
/// audio's, which a line written to a terminal would hold past its next
/// deadline too. A device that is gone is marked `lost`, for the server to open
/// another and say so. Anything else says the stream is not what was asked for,
/// and is said here.
fn stream_said(which: &str, err: &cpal::Error, xruns: &AtomicU32, lost: &AtomicBool) {
    match err.kind() {
        cpal::ErrorKind::Xrun => {
            xruns.fetch_add(1, Ordering::Relaxed);
        }
        cpal::ErrorKind::DeviceNotAvailable
        | cpal::ErrorKind::StreamInvalidated
        | cpal::ErrorKind::HostUnavailable => {
            // a stream being closed says so too: whoever opens another tells it
            tracing::debug!("audio {which} lost: {err}");
            lost.store(true, Ordering::Relaxed);
        }
        cpal::ErrorKind::DeviceChanged | cpal::ErrorKind::RealtimeDenied => {
            tracing::warn!("audio {which}: {err}");
        }
        _ => tracing::error!("audio {which} stopped: {err}"),
    }
}

fn build_input_stream<T>(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    mut tx: Producer<f32>,
    latency: Latency,
    counters: Arc<Counters>,
) -> Result<cpal::Stream, cpal::Error>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let channels = usize::from(config.channels).max(1);
    let rate = f64::from(config.sample_rate);
    let mut capture = Capture::default();
    device.build_input_stream(
        config,
        move |data: &[T], info| {
            crate::dsp::denormals::flush_to_zero();
            let frames = data.len() / channels;
            let at = info.timestamp();
            let ago = at.callback.duration_since(at.capture).as_secs_f64();
            if let Some(now) = wall_now() {
                capture.stamp(&latency, now - ago, frames, rate);
            }
            // Full ring = the engine is behind: drop the excess rather than
            // block on the RT callback thread, and whole frames of it, since
            // half of one would cross the channels of all that follow.
            let taken = frames.min(tx.slots() / channels);
            for &s in &data[..taken * channels] {
                let _ = tx.push(f32::from_sample(s));
            }
            capture.pushed(taken, frames);
        },
        move |err| stream_said("input", &err, &counters.input_xruns, &counters.input_lost),
        None,
    )
}

fn build_stream<T>(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    mut adapter: BlockAdapter,
    counters: Arc<Counters>,
) -> Result<cpal::Stream, cpal::Error>
where
    T: SizedSample + FromSample<f32>,
{
    device.build_output_stream(
        config,
        move |data: &mut [T], info| {
            // One-shot pinning/diagnostic of this thread (cold after boot).
            let frames = data.len() / adapter.engine.channels().max(1);
            #[cfg(feature = "rtprio")]
            adapter.rt_setup.on_callback(frames);
            // Subnormals in decaying DSP state are 10-100x slower: keep the
            // callback thread in flush-to-zero mode (see dsp::denormals).
            crate::dsp::denormals::flush_to_zero();
            adapter.engine.note_device_callback(frames);
            let at = info.timestamp();
            let ahead = at.playback.duration_since(at.callback).as_secs_f64();
            adapter.stamp(frames, ahead);
            for s in data.iter_mut() {
                *s = T::from_sample(adapter.next_sample());
            }
            adapter.engine.end_device_callback();
        },
        move |err| {
            stream_said(
                "output",
                &err,
                &counters.output_xruns,
                &counters.output_lost,
            )
        },
        None,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// **An underrun is a gap counted, a device gone is lost**, and the rest a
    /// stream says is neither.
    #[test]
    fn what_a_stream_says_is_a_gap_a_loss_or_a_word() {
        let counters = Counters::default();
        let output = |kind: cpal::ErrorKind| {
            stream_said(
                "output",
                &kind.into(),
                &counters.output_xruns,
                &counters.output_lost,
            );
        };
        let input = |kind: cpal::ErrorKind| {
            stream_said(
                "input",
                &kind.into(),
                &counters.input_xruns,
                &counters.input_lost,
            );
        };
        output(cpal::ErrorKind::Xrun);
        input(cpal::ErrorKind::Xrun);
        input(cpal::ErrorKind::Xrun);
        output(cpal::ErrorKind::DeviceChanged);
        assert_eq!(counters.xruns(), [1, 2]);
        assert_eq!(counters.take_lost(), [false, false]);
        output(cpal::ErrorKind::DeviceNotAvailable);
        assert_eq!(counters.take_lost(), [true, false]);
        assert_eq!(counters.take_lost(), [false, false], "said once");
        assert_eq!(counters.xruns(), [1, 2]);
    }
}
