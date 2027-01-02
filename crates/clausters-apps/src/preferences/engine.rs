//! **What may be chosen for the engine the applications play on**: the
//! device, how it runs and what is computed on it. It is read as the engine
//! is booted, and a choice boots it again.

use super::{Group, Row, Section};

/// The device what plays is heard on, by name; empty for the machine's
/// default.
pub const OUTPUT: &str = "output";
/// The device what is recorded comes from, by name; empty for the machine's
/// default.
pub const INPUT: &str = "input";
/// The rate, in Hz; 0 for the device's own.
pub const RATE: &str = "rate";
/// How many frames the device asks for at a time; 0 for its own.
pub const PERIOD: &str = "period";
/// How many outputs; 0 for the device's own.
pub const CHANNELS: &str = "channels";
/// The threads the tracks are computed on; -1 for as many as suit the
/// machine.
pub const WORKERS: &str = "workers";

/// How many buffers the engine has, half of them the applications'; 0 for
/// its default.
pub const BUFFERS: &str = "buffers";
/// How many nodes it has room for; 0 for its default.
pub const NODES: &str = "nodes";

/// The sizes offered, each from the server's own default on.
const BUFFER_COUNTS: &[(u32, &str)] = &[
    (0, "4096 (default)"),
    (8192, "8192"),
    (16_384, "16384"),
    (32_768, "32768"),
];
const NODE_COUNTS: &[(u32, &str)] = &[
    (0, "8192 (default)"),
    (16_384, "16384"),
    (32_768, "32768"),
    (65_536, "65536"),
];

/// The rates offered.
const RATES: &[(u32, &str)] = &[
    (0, "Device default"),
    (44_100, "44.1 kHz"),
    (48_000, "48 kHz"),
    (88_200, "88.2 kHz"),
    (96_000, "96 kHz"),
    (176_400, "176.4 kHz"),
    (192_000, "192 kHz"),
];

/// The periods offered, in frames.
const PERIODS: &[(u32, &str)] = &[
    (0, "Device default"),
    (64, "64 frames"),
    (128, "128 frames"),
    (256, "256 frames"),
    (512, "512 frames"),
    (1024, "1024 frames"),
    (2048, "2048 frames"),
    (4096, "4096 frames"),
];

/// The most outputs and the most threads that may be asked for.
const MOST: f64 = 64.0;

/// What the engine declares ([`crate::preferences`]).
#[must_use]
pub fn sections() -> Vec<Section> {
    let device = vec![
        Row::found(OUTPUT, "Output").helped("Where everything plays."),
        Row::found(INPUT, "Input").helped("What a track records from."),
        Row::choice(RATE, "Sample rate", RATES, 0),
        Row::choice(PERIOD, "Period", PERIODS, 0).helped(
            "How much is computed at a time. A shorter one is heard sooner and may crackle.",
        ),
        Row::number(CHANNELS, "Outputs", (0.0, MOST), 1.0, 0.0)
            .helped("How many channels are played. 0 is the device's own."),
    ];
    let threads = vec![
        Row::number(WORKERS, "Threads", (-1.0, MOST), 1.0, -1.0).helped(
            "How many threads compute the tracks beside the device's own. \
             -1 is as many as suit the machine.",
        ),
    ];
    let sizes = vec![
        Row::choice(BUFFERS, "Buffers", BUFFER_COUNTS, 0).helped(
            "What the tracks and the open files are read into, one a channel. \
             Taken the next time the program starts.",
        ),
        Row::choice(NODES, "Nodes", NODE_COUNTS, 0).helped(
            "How many effects, instruments and groups may play at once. \
             Taken the next time the program starts.",
        ),
    ];
    vec![
        Section::new(
            "engine",
            "Audio engine",
            vec![
                Group::new("Device", device),
                Group::new("Processing", threads),
                Group::new("Limits", sizes),
            ],
        )
        .about("What every application plays on. A change pauses what is playing."),
    ]
}
