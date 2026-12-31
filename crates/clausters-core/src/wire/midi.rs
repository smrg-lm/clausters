//! A MIDI 1.0 channel-voice message: taken apart once, and widened to the
//! resolution MIDI 2.0 carries.
//!
//! [`Message::parse`] is the one reader of a message's bytes, for the
//! server's live input and its plugins, the MPE decoder, the MIDI files and
//! the event sequences read from them: each reads a data byte as its seven
//! bits and a status byte's channel the same way, and a note-on of velocity
//! 0 means a note-off wherever [`Message::played`] is asked.
//!
//! The server's live MIDI input and the clip file reader both widen a 7-bit
//! velocity or controller (and a 14-bit bend) the same way: **bit-repeat
//! fill**, so 0 stays 0 and the 7-bit maximum reaches the wide maximum, which
//! a plain shift would miss by the width of the fill. One copy here, so a note
//! played live and the same note read from a file carry the same velocity.

/// The number of data bytes a channel-voice status byte carries: 1 for a
/// program change (`0xC`) and channel pressure (`0xD`), else 2; `None` for a
/// status byte that is not a channel voice's.
#[must_use]
pub fn data_len(status: u8) -> Option<usize> {
    match status & 0xF0 {
        0x80 | 0x90 | 0xA0 | 0xB0 | 0xE0 => Some(2),
        0xC0 | 0xD0 => Some(1),
        _ => None,
    }
}

/// What the def of a MIDI output begins with, before its port's name.
const OUT: &str = "midi_out:";

/// **The def that plays the MIDI output `port`**: what an application asks its
/// engine for in an instrument's place.
#[must_use]
pub fn out_def(port: &str) -> String {
    format!("{OUT}{port}")
}

/// The port the def `def` sends to, when it is a MIDI output's.
#[must_use]
pub fn out_port(def: &str) -> Option<&str> {
    def.strip_prefix(OUT).filter(|port| !port.is_empty())
}

/// A MIDI 1.0 channel-voice message, at the resolution it was sent in: a
/// channel of 0 to 15, 7-bit data and a 14-bit bend (8192 is its centre).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Message {
    NoteOff {
        channel: u8,
        key: u8,
        velocity: u8,
    },
    NoteOn {
        channel: u8,
        key: u8,
        velocity: u8,
    },
    /// Per-note (polyphonic) pressure.
    PolyPressure {
        channel: u8,
        key: u8,
        pressure: u8,
    },
    Control {
        channel: u8,
        controller: u8,
        value: u8,
    },
    Program {
        channel: u8,
        program: u8,
    },
    /// Channel pressure.
    Pressure {
        channel: u8,
        pressure: u8,
    },
    Bend {
        channel: u8,
        value: u16,
    },
}

impl Message {
    /// The message `bytes` begin with: a channel-voice status byte and the
    /// data bytes it carries ([`data_len`]), each read as its seven bits;
    /// what follows them is not read. `None` for a status byte of another
    /// kind (a system message, a data byte) or for a message cut short.
    ///
    /// A note-on is read as written, its velocity 0 included; what it means
    /// is [`Message::played`].
    #[must_use]
    pub fn parse(bytes: &[u8]) -> Option<Self> {
        let status = *bytes.first()?;
        let len = data_len(status)?;
        let data = bytes.get(1..=len)?;
        let channel = status & 0x0F;
        let d1 = data[0] & 0x7F;
        let d2 = data.get(1).map_or(0, |d| d & 0x7F);
        Some(match status & 0xF0 {
            0x80 => Self::NoteOff {
                channel,
                key: d1,
                velocity: d2,
            },
            0x90 => Self::NoteOn {
                channel,
                key: d1,
                velocity: d2,
            },
            0xA0 => Self::PolyPressure {
                channel,
                key: d1,
                pressure: d2,
            },
            0xB0 => Self::Control {
                channel,
                controller: d1,
                value: d2,
            },
            0xC0 => Self::Program {
                channel,
                program: d1,
            },
            0xD0 => Self::Pressure {
                channel,
                pressure: d1,
            },
            _ => Self::Bend {
                channel,
                value: (u16::from(d2) << 7) | u16::from(d1),
            },
        })
    }

    /// The message as it is played: a note-on of velocity 0 is the note-off
    /// it stands for (the MIDI 1.0 convention, which lets running status
    /// carry a release), and anything else is itself.
    #[must_use]
    pub fn played(self) -> Self {
        match self {
            Self::NoteOn {
                channel,
                key,
                velocity: 0,
            } => Self::NoteOff {
                channel,
                key,
                velocity: 0,
            },
            other => other,
        }
    }

    /// **The message as four integers**, the flat shape a client's binding
    /// reads it in: its kind (0 a note-off, 1 a note-on, 2 polyphonic
    /// pressure, 3 a control change, 4 a program change, 5 channel pressure,
    /// 6 a bend), its channel and its data -- the key and the velocity, the
    /// key and the pressure, the controller and the value, the program, the
    /// pressure, the bend's 14 bits -- with `0` where it has no second.
    #[must_use]
    pub fn flat(self) -> [i32; 4] {
        let (kind, a, b) = match self {
            Self::NoteOff { key, velocity, .. } => (0, key.into(), velocity),
            Self::NoteOn { key, velocity, .. } => (1, key.into(), velocity),
            Self::PolyPressure { key, pressure, .. } => (2, key.into(), pressure),
            Self::Control {
                controller, value, ..
            } => (3, controller.into(), value),
            Self::Program { program, .. } => (4, program.into(), 0),
            Self::Pressure { pressure, .. } => (5, pressure.into(), 0),
            Self::Bend { value, .. } => (6, value, 0),
        };
        [kind, self.channel().into(), a.into(), b.into()]
    }

    /// **The message's bytes**, as [`Message::parse`] reads them; the third is
    /// 0 for one that carries a single data byte.
    #[must_use]
    pub fn bytes(self) -> [u8; 3] {
        let (status, first, second) = match self {
            Self::NoteOff { key, velocity, .. } => (0x80, key, velocity),
            Self::NoteOn { key, velocity, .. } => (0x90, key, velocity),
            Self::PolyPressure { key, pressure, .. } => (0xA0, key, pressure),
            Self::Control {
                controller, value, ..
            } => (0xB0, controller, value),
            Self::Program { program, .. } => (0xC0, program, 0),
            Self::Pressure { pressure, .. } => (0xD0, pressure, 0),
            Self::Bend { value, .. } => (0xE0, (value & 0x7F) as u8, (value >> 7) as u8),
        };
        [status | (self.channel() & 15), first & 0x7F, second & 0x7F]
    }

    /// The channel the message is sent on, 0 to 15.
    #[must_use]
    pub fn channel(self) -> u8 {
        match self {
            Self::NoteOff { channel, .. }
            | Self::NoteOn { channel, .. }
            | Self::PolyPressure { channel, .. }
            | Self::Control { channel, .. }
            | Self::Program { channel, .. }
            | Self::Pressure { channel, .. }
            | Self::Bend { channel, .. } => channel,
        }
    }
}

/// Widen a 7-bit MIDI 1.0 value to 16 bits (0->0 and 127->65535).
#[inline]
pub fn widen_7_to_16(v: u8) -> u16 {
    let v = (v & 0x7f) as u16;
    (v << 9) | (v << 2) | (v >> 5)
}

/// Widen a 7-bit MIDI 1.0 value to 32 bits.
#[inline]
pub fn widen_7_to_32(v: u8) -> u32 {
    let v = (v & 0x7f) as u32;
    (v << 25) | (v << 18) | (v << 11) | (v << 4) | (v >> 3)
}

/// Widen a 14-bit MIDI 1.0 value (e.g. pitch bend) to 32 bits.
#[inline]
pub fn widen_14_to_32(v: u16) -> u32 {
    let v = (v & 0x3fff) as u32;
    (v << 18) | (v << 4) | (v >> 10)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_s_bytes_are_read_back_as_it() {
        for bytes in [
            [0x83, 60, 7],
            [0x90, 60, 0],
            [0xA1, 61, 9],
            [0xB2, 74, 127],
            [0xCF, 5, 0],
            [0xD0, 99, 0],
            [0xE4, 0x7F, 0x3F],
        ] {
            assert_eq!(Message::parse(&bytes).unwrap().bytes(), bytes);
        }
    }

    #[test]
    fn a_message_is_read_by_its_status_and_its_seven_bit_data() {
        assert_eq!(
            Message::parse(&[0x93, 60, 100]),
            Some(Message::NoteOn {
                channel: 3,
                key: 60,
                velocity: 100
            })
        );
        assert_eq!(
            Message::parse(&[0x90, 0xBC, 0]).map(Message::played),
            Some(Message::NoteOff {
                channel: 0,
                key: 60,
                velocity: 0
            })
        );
        assert_eq!(
            Message::parse(&[0xC2, 5, 99]),
            Some(Message::Program {
                channel: 2,
                program: 5
            })
        );
        assert_eq!(
            Message::parse(&[0xE0, 0x00, 0x40]),
            Some(Message::Bend {
                channel: 0,
                value: 8192
            })
        );
        assert_eq!(Message::parse(&[0x90, 60]), None);
        assert_eq!(Message::parse(&[0xF8]), None);
        assert_eq!(Message::parse(&[0x40, 1, 2]), None);
        assert_eq!(Message::parse(&[]), None);
    }

    #[test]
    fn widening_hits_full_scale() {
        assert_eq!(widen_7_to_16(0), 0);
        assert_eq!(widen_7_to_16(127), u16::MAX);
        assert_eq!(widen_7_to_32(0), 0);
        assert_eq!(widen_7_to_32(127), u32::MAX);
        assert_eq!(widen_14_to_32(0x3fff), u32::MAX);
    }
}
