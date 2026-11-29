//! The log subscriber of a program that opens the host's windows: the
//! host's own binary and every application binary over it.
//!
//! `RUST_LOG` wins when it is set; otherwise the program's own target logs
//! at the level it asks and everything else at `warn`. What a windowed
//! program mutes is written here once, so two programs over the same
//! windows never print different noise. The server's subscriber is its own
//! (`clausters::logging`): it is reloaded live by `/server_verbosity`,
//! which no window has.
#![cfg(not(target_arch = "wasm32"))]

use tracing_subscriber::{EnvFilter, fmt};

/// The targets a windowed program mutes, with why.
///
/// - `sctk_adwaita`, the window decorations winit draws under Wayland: it
///   logs an error when the settings portal misses its 100 ms color-scheme
///   query (it then draws the default theme), and a warning for every empty
///   side of the desktop's button layout (`:minimize,maximize,close` is a
///   desktop's default), neither of which a program can act on.
pub const MUTED: &[&str] = &["sctk_adwaita"];

/// The filter's directives when `RUST_LOG` is not set: `own` at `level`,
/// the [`MUTED`] targets off, and `warn` for the rest.
pub fn directives(own: &str, level: &str) -> String {
    let mut out = format!("{own}={level}");
    for target in MUTED {
        out.push_str(&format!(",{target}=off"));
    }
    out.push_str(",warn");
    out
}

/// The level a line's verbosity asks for: `-q` and below `error`, none
/// `warn`, then `info`, `debug` and `trace` for each `-v`
/// (`clausters_core::formats::config::cli::verbosity` reads the count).
pub fn level(verbosity: i8) -> &'static str {
    match verbosity {
        i if i <= -1 => "error",
        0 => "warn",
        1 => "info",
        2 => "debug",
        _ => "trace",
    }
}

/// Installs the subscriber for `own` at the [`level`] of `verbosity`,
/// writing to stderr; a second call does nothing.
pub fn init(own: &str, verbosity: i8) {
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new(directives(own, level(verbosity))));
    let _ = fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .try_init();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_windowed_program_mutes_the_decorations_and_keeps_its_own_level() {
        assert_eq!(
            directives("clausters_editor", "warn"),
            "clausters_editor=warn,sctk_adwaita=off,warn"
        );
        assert_eq!(
            directives("clausters_gui", "debug"),
            "clausters_gui=debug,sctk_adwaita=off,warn"
        );
    }
}
