//! **What the applications' engine runs on**: an output and an input, opened
//! with a configuration and opened again with another.
//!
//! The engine an application holds outlives its device. Its server -- the
//! clients on its ring, the defs, the buffers -- stays when the device
//! changes ([`AppEngine::reopen`]), and only what processes the blocks is made
//! again. Who that is differs: the machine's audio device natively
//! ([`Machine`]), the page's `AudioContext` in a tab, a test's own hand. Each
//! is an [`EngineDevice`], and the rules of a change (what is tried, what is
//! gone back to, what is kept) are written once, over it.
//!
//! [`AppEngine::reopen`]: crate::AppEngine::reopen

use std::sync::Arc;

#[cfg(feature = "realtime")]
use clausters::server::backend::AudioBackend;
use clausters::server::engine::{
    After, BLOCK_SIZE, DEFAULT_AUDIO_BUSES, DEFAULT_CONTROL_BUSES, Engine, EngineHandle,
    EngineSpec, Producer, engine_pair_of,
};
use clausters::server::ipc::Segment;
use clausters_apps::preferences::{ENGINE, Preferences, engine};

/// **What the engine is booted with.** `None` is the machine's own: its
/// default device, that device's rate, its period and its width.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EngineConfig {
    /// The output device, by name.
    pub output: Option<String>,
    /// The input device, by name.
    pub input: Option<String>,
    /// The rate, in Hz.
    pub sample_rate: Option<u32>,
    /// How many frames the device asks for at a time.
    pub period: Option<u32>,
    /// How many outputs.
    pub channels: Option<usize>,
    /// The threads the parallel groups run over, none included;
    /// [`crate::workers`] where it is not said.
    pub workers: Option<usize>,
    /// How many buffers and how many nodes it has room for; the server's
    /// defaults where it is not said. They are an engine's for as long as its
    /// server is: [`crate::AppEngine::reopen`] keeps the ones it has, since
    /// its clients hold ids handed out of them.
    pub max_buffers: Option<usize>,
    pub max_nodes: Option<usize>,
}

impl EngineConfig {
    /// **The configuration the reader's preferences say** (`engine`): an
    /// empty name and a zero are the machine's own, and `-1` workers the
    /// default count.
    pub fn of(preferences: &Preferences) -> EngineConfig {
        let name = |key| Some(preferences.word(ENGINE, key)).filter(|name| !name.is_empty());
        let count = |key| {
            let value = preferences.number(ENGINE, key);
            (value > 0.0).then_some(value as u32)
        };
        let workers = preferences.number(ENGINE, engine::WORKERS);
        EngineConfig {
            output: name(engine::OUTPUT),
            input: name(engine::INPUT),
            sample_rate: count(engine::RATE),
            period: count(engine::PERIOD),
            channels: count(engine::CHANNELS).map(|n| n as usize),
            workers: (workers >= 0.0).then_some(workers as usize),
            max_buffers: count(engine::BUFFERS).map(|n| n as usize),
            max_nodes: count(engine::NODES).map(|n| n as usize),
        }
    }

    /// This configuration with the sizes of `running`, which an engine keeps
    /// however it is opened again.
    #[must_use]
    pub fn sized_as(self, running: &EngineConfig) -> EngineConfig {
        EngineConfig {
            max_buffers: running.max_buffers,
            max_nodes: running.max_nodes,
            ..self
        }
    }

    /// The engine's limits: a server's, with the applications' transports and
    /// the sizes this says.
    fn limits(&self) -> clausters::dsp::Limits {
        let server = clausters::dsp::Limits::default();
        clausters::dsp::Limits {
            transports: crate::TRANSPORTS,
            max_buffers: self.max_buffers.unwrap_or(server.max_buffers),
            max_nodes: self.max_nodes.unwrap_or(server.max_nodes),
            ..server
        }
    }

    /// The threads the parallel groups run over.
    pub fn workers(&self) -> usize {
        self.workers.unwrap_or_else(crate::workers)
    }
}

/// One opening of a device.
pub struct Opening<'a> {
    pub config: &'a EngineConfig,
    /// What the configuration says or nothing: a reader changing it is told
    /// what the device does not take. Otherwise what the device has instead is
    /// taken, so an application starts on a machine whose interface is
    /// unplugged.
    pub exact: bool,
    /// The segment the engine publishes in.
    pub segment: Option<Arc<Segment>>,
    /// The engine this one takes the place of.
    pub after: Option<After>,
}

impl Opening<'_> {
    /// **The engine of this opening**, for a device that processes it itself:
    /// at `sample_rate`, `channels` wide, computed on the thread that
    /// processes it, with `inputs` inputs and where the device puts what comes
    /// in, interleaved, a block at a time.
    pub fn engine(
        self,
        sample_rate: f32,
        channels: usize,
        inputs: usize,
    ) -> (Engine, EngineHandle, Producer<f32>) {
        let (mut engine, mut handle) = engine_pair_of(EngineSpec {
            sample_rate,
            channels,
            workers: 0,
            ipc: self.segment,
            audio_buses: DEFAULT_AUDIO_BUSES,
            control_buses: DEFAULT_CONTROL_BUSES,
            limits: self.config.limits(),
            after: self.after,
        });
        let ring = engine.input_ring(inputs, 16 * BLOCK_SIZE * inputs);
        handle.input_channels = inputs;
        (engine, handle, ring)
    }
}

/// **What processes the engine's blocks.**
pub trait EngineDevice: Send {
    /// Makes the engine `opening` describes and has it processed from here
    /// on, answering its handle. The one before, if any, was closed
    /// ([`Self::close`]).
    fn open(&mut self, opening: Opening<'_>) -> Result<EngineHandle, String>;
    /// Stops processing the engine and lets go of the device: once it
    /// answers, no block of it is processed any more.
    fn close(&mut self);
    /// How many inputs are open, or why there is none. A machine's are open as
    /// long as its output is; a page asks a person for them here, and that it
    /// is asking is among the reasons.
    fn open_input(&mut self) -> Result<usize, String>;
    /// How many inputs are open.
    fn inputs(&self) -> usize;
    /// The output's name, where it is one of several a machine has.
    fn name(&self) -> Option<String> {
        None
    }
    /// How late what is played along with the engine is read, in seconds,
    /// where the device says it itself; `None` where the engine's own two
    /// callbacks do (`EngineHandle::latency`).
    fn round_trip(&self) -> Option<f64> {
        None
    }
}

/// **The machine's audio devices.**
#[cfg(feature = "realtime")]
#[derive(Default)]
pub struct Machine {
    backend: Option<AudioBackend>,
}

#[cfg(feature = "realtime")]
impl EngineDevice for Machine {
    fn open(&mut self, opening: Opening<'_>) -> Result<EngineHandle, String> {
        use clausters::server::backend::{self, Devices};
        let config = opening.config;
        let (backend, handle) = backend::start(&backend::Opening {
            workers: config.workers(),
            ipc: opening.segment,
            sample_rate: config.sample_rate,
            period: config.period,
            limits: config.limits(),
            outputs: config.channels,
            inputs: None,
            devices: Devices {
                output: config.output.clone(),
                input: config.input.clone(),
                ..Default::default()
            },
            exact: opening.exact,
            after: opening.after,
            ..Default::default()
        })
        .map_err(|e| e.to_string())?;
        self.backend = Some(backend);
        Ok(handle)
    }

    fn close(&mut self) {
        // the streams stop as they drop
        self.backend = None;
    }

    fn open_input(&mut self) -> Result<usize, String> {
        match self.backend.as_ref() {
            Some(backend) if backend.input_channels > 0 => Ok(backend.input_channels),
            Some(AudioBackend {
                input_refused: Some(why),
                ..
            }) => Err(format!("the input device did not open: {why}")),
            _ => Err("no input device is available".into()),
        }
    }

    fn inputs(&self) -> usize {
        self.backend.as_ref().map_or(0, |b| b.input_channels)
    }

    fn name(&self) -> Option<String> {
        self.backend.as_ref().map(|b| b.device.clone())
    }
}

/// **The names the output and the input of a configuration may have on this
/// machine**, as the system lists them. It asks the system, which may take a
/// while: never on a thread somebody waits for.
#[cfg(feature = "realtime")]
pub fn found() -> (Vec<String>, Vec<String>) {
    let found = clausters::server::backend::Devices::default().found();
    (found.outputs, found.inputs)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// **What is not chosen is the machine's own**, and threads of none are a
    /// choice.
    #[test]
    fn a_configuration_is_what_the_preferences_say() {
        let mut chosen = Preferences::default();
        assert_eq!(EngineConfig::of(&chosen), EngineConfig::default());
        let engine = json!({"output": "Desk", "rate": 96_000, "period": 256,
            "channels": 4, "workers": 0, "buffers": 16_384});
        chosen.set(&json!({ "engine": engine })).unwrap();
        let config = EngineConfig::of(&chosen);
        assert_eq!(
            config,
            EngineConfig {
                output: Some("Desk".into()),
                input: None,
                sample_rate: Some(96_000),
                period: Some(256),
                channels: Some(4),
                workers: Some(0),
                max_buffers: Some(16_384),
                max_nodes: None,
            }
        );
        assert_eq!(config.workers(), 0);
        assert_eq!(config.limits().max_buffers, 16_384);
        assert_eq!(
            EngineConfig::default().sized_as(&config).limits(),
            config.limits()
        );
    }
}
