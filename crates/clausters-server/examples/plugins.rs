//! Native plugins over OSC: what is installed, an effect and its state.
//!
//! The example boots a server with no audio device, drives its engine at the
//! pace of one, and talks to it over TCP as any client does:
//!
//! 1. `/plugin_scan` reads the CLAP and VST3 plugins of the folders given, or
//!    of the usual ones, each in a process of its own;
//! 2. one effect is made a def (`/def_send plugin`) and a node, over a tone;
//! 3. a parameter is moved, the plugin's state saved (`/plugin_saveState`),
//!    the parameter moved again, the state loaded back (`/plugin_loadState`)
//!    and the plugin's process started again (`/plugin_restart`).
//!
//! What sounded goes to `examples/out/plugins.wav`, and the level of each part
//! is printed: after the load it is the saved part's again, for an effect whose
//! parameter is heard in its level. A load and a restart are silent while they
//! are prepared.
//!
//! Build the helper the plugins run in, then run it with part of a name:
//!
//! ```sh
//! cargo build -p clausters-plugin-host
//! cargo run --example plugins --features plugin-clap -- "part of a name"
//! ```
//!
//! An argument that is a folder is scanned in place of the usual ones, and
//! with no name every plugin found is listed. For VST3 the features are
//! `plugin-vst3` here and `vst3` in the helper. Clients search the catalogue and
//! write the def for you (`clients/python/examples/plugins/plugins.py`).

#[cfg(all(
    any(feature = "plugin-clap", feature = "plugin-vst3"),
    target_os = "linux"
))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    linux::main()
}

#[cfg(not(all(
    any(feature = "plugin-clap", feature = "plugin-vst3"),
    target_os = "linux"
)))]
fn main() {
    eprintln!("build it on Linux with --features plugin-clap or plugin-vst3");
}

#[cfg(all(
    any(feature = "plugin-clap", feature = "plugin-vst3"),
    target_os = "linux"
))]
mod linux {
    use clausters::dsp::{ProcessCtx, StageMask};
    use clausters::node::{AddAction, SynthNode};
    use clausters::osc::server::OscServer;
    use clausters::rosc::{OscMessage, OscPacket, OscType, encoder};
    use clausters::server::defstore::DefStore;
    use clausters::server::engine::{Cmd, Engine, engine_pair};
    use clausters_core::graphs::plugin_catalog::{
        Kind, Parameter, PluginInfo, Query, Route, ScanEntry, find, reference,
    };
    use std::collections::BTreeMap;
    use std::io::{Read, Write};
    use std::net::TcpStream;
    use std::path::Path;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    type Fallible<T> = Result<T, Box<dyn std::error::Error>>;

    const RATE: f64 = 48_000.0;
    /// The first of the buses the tone is written to, where the effect reads.
    const TONE: usize = 4;
    const EFFECT: i32 = 11;

    /// A quiet tone on every bus an effect may read.
    struct Tone {
        phase: f32,
    }

    impl SynthNode for Tone {
        fn process(&mut self, ctx: &mut ProcessCtx) {
            for i in ctx.offset..ctx.offset + ctx.frames {
                let value = self.phase.sin() * 0.05;
                self.phase = (self.phase + std::f32::consts::TAU * 440.0 / RATE as f32)
                    % std::f32::consts::TAU;
                // SAFETY: the tone is at the head, so it runs before the effect.
                for bus in TONE..TONE + 32 {
                    (unsafe { ctx.buses.audio_mut(bus) })[i] = value;
                }
            }
        }
        fn set_control(&mut self, _: u32, _: f32) {}
        fn map_control(&mut self, _: u32, _: i32, _: bool) {}
        fn ugen_count(&self) -> usize {
            1
        }
    }

    /// A client over TCP: each packet is its length in four bytes and itself.
    struct Client(TcpStream);

    impl Client {
        fn send(&mut self, addr: &str, args: Vec<OscType>) -> Fallible<()> {
            let bytes = encoder::encode(&OscPacket::Message(OscMessage {
                addr: addr.into(),
                args,
            }))?;
            self.0.write_all(&(bytes.len() as u32).to_be_bytes())?;
            self.0.write_all(&bytes)?;
            Ok(())
        }

        /// The next message; a `/fail` is an error.
        fn recv(&mut self) -> Fallible<OscMessage> {
            let mut length = [0; 4];
            self.0.read_exact(&mut length)?;
            let mut bytes = vec![0; u32::from_be_bytes(length) as usize];
            self.0.read_exact(&mut bytes)?;
            match clausters::osc::decode_packet(&bytes)? {
                OscPacket::Message(m) if m.addr == "/fail" => Err(format!("{:?}", m.args).into()),
                OscPacket::Message(m) => Ok(m),
                OscPacket::Bundle(_) => Err("expected a message".into()),
            }
        }

        /// Sends a command and reads up to its `/done`: what came before it.
        fn ask(&mut self, addr: &str, args: Vec<OscType>) -> Fallible<Vec<OscMessage>> {
            self.send(addr, args)?;
            let mut before = Vec::new();
            loop {
                let message = self.recv()?;
                if message.addr == "/done" {
                    return Ok(before);
                }
                before.push(message);
            }
        }
    }

    /// Runs the engine at a device's pace until told to stop, keeping what it
    /// computes.
    fn drive(mut engine: Engine, take: &Mutex<Vec<f32>>, stop: &AtomicBool) {
        let mut next = Instant::now();
        while !stop.load(Ordering::Relaxed) {
            let mut block = [0.0; 128];
            engine.process_block(&mut block);
            take.lock().unwrap().extend_from_slice(&block);
            next += Duration::from_secs_f64(64.0 / RATE);
            std::thread::sleep(next.saturating_duration_since(Instant::now()));
        }
    }

    /// The plugins `/plugin_scan` reports, each row in pieces.
    fn scan(client: &mut Client, folders: Vec<OscType>) -> Fallible<Vec<PluginInfo>> {
        let mut rows = BTreeMap::<i32, Vec<u8>>::new();
        for message in client.ask("/plugin_scan", folders)? {
            if let [OscType::Int(row @ 0..), _, _, _, OscType::Blob(piece)] =
                message.args.as_slice()
            {
                rows.entry(*row).or_default().extend_from_slice(piece);
            }
        }
        let mut found = Vec::new();
        for row in rows.into_values() {
            match serde_json::from_slice(&row)? {
                ScanEntry::Plugin { plugin } => found.push(*plugin),
                ScanEntry::Error { path, error } => eprintln!("{path}: {error}"),
            }
        }
        Ok(found)
    }

    /// The first parameter a hand would move: a continuous one, free to write.
    fn movable(plugin: &PluginInfo) -> Option<&Parameter> {
        plugin.parameters.iter().find(|p| {
            p.flags & (Parameter::STEPPED | Parameter::HIDDEN | Parameter::READ_ONLY) == 0
                && p.flags & Parameter::AUTOMATABLE != 0
                && p.max > p.min
        })
    }

    pub fn main() -> Fallible<()> {
        let (folders, names): (Vec<String>, Vec<String>) = std::env::args()
            .skip(1)
            .partition(|a| Path::new(a).is_dir());
        let out = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/out");

        let (mut engine, mut handle) = engine_pair(RATE as f32, 2);
        handle
            .send(Cmd::AddSynth {
                id: 10,
                target: 0,
                action: AddAction::Head,
                synth: Box::new(Tone { phase: 0.0 }),
                usage: StageMask::default(),
            })
            .map_err(|_| "the engine's queue is full")?;
        engine.process_block(&mut [0.0; 128]);
        let mut server = OscServer::bind(("127.0.0.1", 0), handle)?;
        // What a scan read is kept here, so the next one is quick.
        server.attach_store(DefStore::open(&out.join("plugins"))?);
        let address = server.listen_tcp(("127.0.0.1", 0))?;
        let serving = std::thread::spawn(move || server.run());
        let mut client = Client(TcpStream::connect(address)?);
        client.0.set_read_timeout(Some(Duration::from_secs(60)))?;

        let folders = folders.into_iter().map(OscType::String).collect();
        let found = scan(&mut client, folders)?;
        println!("{} plugins", found.len());
        if let Some(name) = names.first() {
            let effect = &found[find(
                &found,
                &Query {
                    name: Some(name.clone()),
                    kind: Some(Kind::Effect),
                    ..Query::default()
                },
            )?];
            record(&mut client, engine, effect, &out.join("plugins.wav"))?;
        } else {
            for plugin in &found {
                let (name, vendor) = (&plugin.name, &plugin.vendor);
                println!(
                    "  {name} ({}, {vendor}): {:?}",
                    plugin.format,
                    plugin.kind()
                );
            }
        }
        client.ask("/server_quit", Vec::new())?;
        serving.join().map_err(|_| "the server panicked")??;
        Ok(())
    }

    /// The effect over the tone, part by part, kept in `path`.
    fn record(
        client: &mut Client,
        engine: Engine,
        effect: &PluginInfo,
        path: &Path,
    ) -> Fallible<()> {
        // Its inputs read where the tone is, and its outputs are the server's.
        let route = reference(
            effect,
            &Route::From(TONE as i32),
            &Route::From(0),
            Vec::new(),
        )?;
        let def = route.def_send("fx");
        client.ask(&def.addr, def.args)?;
        client.send(
            "/synth_new",
            vec![
                OscType::String("fx".into()),
                OscType::Int(EFFECT),
                OscType::Int(1),
                OscType::Int(0),
            ],
        )?;

        let take = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let device = {
            let (take, stop) = (Arc::clone(&take), Arc::clone(&stop));
            std::thread::spawn(move || drive(engine, &take, &stop))
        };
        // Half a second of what sounds now, and its level past what the change
        // itself does.
        let part = |label: &str| {
            std::thread::sleep(Duration::from_millis(200));
            let from = take.lock().unwrap().len();
            std::thread::sleep(Duration::from_millis(500));
            let take = take.lock().unwrap();
            let heard = &take[from..];
            let power = heard.iter().map(|v| v * v).sum::<f32>() / heard.len().max(1) as f32;
            println!("  {label}: {:.1} dB", 10.0 * power.max(1e-12).log10());
        };

        println!("{} ({}) over a tone", effect.name, effect.format);
        part("as it comes");
        if let Some(parameter) = movable(effect) {
            let move_to = |client: &mut Client, share: f64| {
                let value = parameter.min + (parameter.max - parameter.min) * share;
                client.send(
                    "/node_set",
                    vec![
                        OscType::Int(EFFECT),
                        OscType::String(format!("param:{}", parameter.id)),
                        OscType::Float(value as f32),
                    ],
                )?;
                Ok::<f64, Box<dyn std::error::Error>>(value)
            };
            let value = move_to(client, 0.75)?;
            part(&format!("{} at {value:.3}", parameter.name));
            if effect.state {
                let mut state = Vec::new();
                for message in client.ask("/plugin_saveState", vec![OscType::Int(EFFECT)])? {
                    if let Some(OscType::Blob(piece)) = message.args.get(3) {
                        state.extend_from_slice(piece);
                    }
                }
                println!("  its state saved: {} bytes", state.len());
                let value = move_to(client, 0.2)?;
                part(&format!("{} at {value:.3}", parameter.name));
                client.ask(
                    "/plugin_loadState",
                    vec![OscType::Int(EFFECT), OscType::Blob(state)],
                )?;
                part("the state loaded back");
            }
            client.ask("/plugin_restart", vec![OscType::Int(EFFECT)])?;
            part("started again");
        }
        stop.store(true, Ordering::Relaxed);
        device.join().map_err(|_| "the engine's thread panicked")?;

        let mut file = hound::WavWriter::create(
            path,
            hound::WavSpec {
                channels: 2,
                sample_rate: RATE as u32,
                bits_per_sample: 32,
                sample_format: hound::SampleFormat::Float,
            },
        )?;
        for sample in take.lock().unwrap().iter() {
            file.write_sample(*sample)?;
        }
        file.finalize()?;
        println!("  recorded in {}", path.display());
        Ok(())
    }
}
