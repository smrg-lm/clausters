//! **The command line**: the flags the audio server and the GUI host share,
//! declared once, and the one way both programs read a line.
//!
//! Both programs listen on fronts around one base port -- UDP binds it, TCP
//! follows it, a WebSocket sits [`WS_PORT_OFFSET`] above -- keep their data in
//! a directory, are in a project or in none, and map the server's shared
//! segment. [`Fronts`] is those flags; each binary flattens it into its own
//! `clap` parser beside the flags that are its alone, and reads the line with
//! [`parse`]. The values feed the settings of this module's parent: a flag
//! wins over the config file, which wins over the program's compiled default.
//!
//! What a flag *means* to each program (which port is the base, what the data
//! directory holds) is the program's, and so is its usage text, which [`parse`]
//! prints as it was written.

use std::net::SocketAddr;
use std::path::PathBuf;

use clap::error::{ContextKind, ContextValue, ErrorKind};
use clap::{Args, CommandFactory, FromArgMatches};

use super::{PortChoice, PortSetting, WS_PORT_OFFSET};
use crate::formats::project::Choice;

/// **Where a program listens**, as its command line asked: the base port, a
/// bind per carrier, the largest stream frame, the shared segment and the data
/// directory. Every value is the line's alone -- `None` where it said nothing
/// -- so the config file and the default still answer for what it left out.
#[derive(Args, Debug, Clone, Default)]
pub struct Fronts {
    /// The base port: UDP binds it, TCP follows it.
    #[arg(long, value_name = "n")]
    port: Option<u16>,
    /// The UDP front alone, off the base port.
    #[arg(long, value_name = "[addr:]port", num_args = 0..=1, value_parser = PortChoice::parse)]
    udp: Option<Option<PortChoice>>,
    /// The TCP front; bare, it follows the base port.
    #[arg(
        long,
        value_name = "[addr:]port",
        num_args = 0..=1,
        value_parser = PortChoice::parse,
        overrides_with = "no_tcp"
    )]
    tcp: Option<Option<PortChoice>>,
    /// No TCP front.
    #[arg(long, overrides_with = "tcp")]
    no_tcp: bool,
    /// The WebSocket front; bare, it sits above the base port.
    #[arg(long, value_name = "[addr:]port", num_args = 0..=1, value_parser = PortChoice::parse)]
    ws: Option<Option<PortChoice>>,
    /// The largest OSC frame on the stream fronts, in bytes.
    #[arg(long, value_name = "bytes")]
    max_frame: Option<usize>,
    /// The shared-memory segment.
    #[arg(long, value_name = "path")]
    shm: Option<String>,
    /// The data directory.
    #[arg(long, value_name = "dir")]
    data_dir: Option<String>,
    /// The project this program is in.
    #[command(flatten)]
    project: ProjectFlags,
}

/// **The project a program's line names** (`--project <dir>`) or refuses
/// (`--no-project`), of which the later holds; neither leaves the nearest one
/// ([`crate::formats::project::Place`]). Apart from [`Fronts`] for the
/// program that listens on none, the code editor.
#[derive(Args, Debug, Clone, Default)]
pub struct ProjectFlags {
    /// The project's folder.
    #[arg(long = "project", value_name = "dir", overrides_with = "no_project")]
    project: Option<PathBuf>,
    /// No project.
    #[arg(long, overrides_with = "project")]
    no_project: bool,
}

impl ProjectFlags {
    /// What the line said.
    pub fn choice(&self) -> Choice {
        match &self.project {
            _ if self.no_project => Choice::None,
            Some(folder) => Choice::Folder(folder.clone()),
            None => Choice::Nearest,
        }
    }
}

/// **The addresses a program's fronts bind**, settled once the whole line and
/// the config beneath it are in: UDP always, TCP and the WebSocket where they
/// are on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Binds {
    pub udp: SocketAddr,
    pub tcp: Option<SocketAddr>,
    pub ws: Option<SocketAddr>,
}

impl Fronts {
    /// The base port the line named.
    pub fn port(&self) -> Option<u16> {
        self.port
    }

    /// The largest stream frame the line named, in bytes.
    pub fn max_frame(&self) -> Option<usize> {
        self.max_frame
    }

    /// The shared segment the line named.
    pub fn shm(&self) -> Option<&str> {
        self.shm.as_deref()
    }

    /// The data directory the line named.
    pub fn data_dir(&self) -> Option<&str> {
        self.data_dir.as_deref()
    }

    /// What the line said of the project.
    pub fn project(&self) -> Choice {
        self.project.choice()
    }

    /// **Where each front binds**, around `base`, the port the line, the config
    /// and the program's default settled on. The line's answer for a carrier
    /// wins, else the config's (`tcp`, `ws`, from the section named `section`,
    /// which a refusal of one names), else the default: UDP and TCP follow the
    /// base, the WebSocket is off. A carrier that names no interface binds
    /// loopback ([`super::DEFAULT_BIND`]).
    pub fn binds(
        &self,
        base: u16,
        tcp: Option<PortSetting>,
        ws: Option<PortSetting>,
        section: &str,
    ) -> Result<Binds, String> {
        let follow = PortChoice::Follow(None);
        let udp = self
            .udp
            .map(|bind| bind.unwrap_or(follow))
            .unwrap_or(follow)
            .resolve(base)
            .expect("a UDP bind is never off");
        let tcp_flag = if self.no_tcp {
            Some(PortChoice::Off)
        } else {
            self.tcp.map(|bind| bind.unwrap_or(follow))
        };
        let tcp = PortChoice::pick(tcp_flag, tcp, follow)
            .map_err(|e| format!("[{section}].tcp: {e}"))?
            .resolve(base);
        let ws_flag = self.ws.map(|bind| bind.unwrap_or(follow));
        let ws = PortChoice::pick(ws_flag, ws, PortChoice::Off)
            .map_err(|e| format!("[{section}].ws: {e}"))?
            .resolve(base.saturating_add(WS_PORT_OFFSET));
        Ok(Binds { udp, tcp, ws })
    }
}

/// **The log's verbosity, read off a line wherever it stands**, and the rest
/// of the line: `-v`, `-vv` and `-vvv` (`--verbose` counts one each time) above
/// the default, `-q` (`--quiet`) below it. It is read before the line is
/// parsed, because the log has to exist to say what the parse refused, and
/// before a program picks what the line asks it to run.
pub fn verbosity(args: impl IntoIterator<Item = String>) -> (i8, Vec<String>) {
    let mut level: i8 = 0;
    let mut rest = Vec::new();
    for arg in args {
        match arg.as_str() {
            "-v" | "--verbose" => level += 1,
            "-vv" => level += 2,
            "-vvv" => level += 3,
            "-q" | "--quiet" => level -= 1,
            _ => rest.push(arg),
        }
    }
    (level, rest)
}

/// **Reads a command line** (without the program's name) into the parser `P`
/// a binary declares, with the conventions both programs' lines keep:
///
/// - a flag that takes a value takes the next token, whatever it is (`--shm
///   -x`, `--follow-block -1`); a flag whose value is optional takes the next
///   token unless that is another flag;
/// - a flag given twice keeps the later value, and of `--tcp` and `--no-tcp`
///   the later one holds;
/// - `--help` or `-h`, anywhere, prints `usage` as it was written, and the
///   answer is `None`;
/// - a refusal says what was wrong and then `usage`.
pub fn parse<P: CommandFactory + FromArgMatches>(
    args: &[String],
    usage: &str,
) -> Result<Option<P>, String> {
    let command = P::command()
        .no_binary_name(true)
        .args_override_self(true)
        .mut_args(|arg| {
            let takes_one = !arg.is_positional()
                && arg.get_action().takes_values()
                && arg.get_num_args().is_none_or(|n| n.min_values() > 0);
            if takes_one {
                arg.allow_hyphen_values(true)
            } else {
                arg
            }
        });
    match command.try_get_matches_from(args) {
        Ok(matches) => P::from_arg_matches(&matches)
            .map(Some)
            .map_err(|e| refusal(&e, usage)),
        Err(e) if e.kind() == ErrorKind::DisplayHelp => {
            println!("{usage}");
            Ok(None)
        }
        Err(e) => Err(refusal(&e, usage)),
    }
}

/// What a refused line says: the token it did not know, or the first line of
/// the parser's own account, then the usage.
fn refusal(e: &clap::Error, usage: &str) -> String {
    let what = match (e.kind(), e.get(ContextKind::InvalidArg)) {
        (ErrorKind::UnknownArgument, Some(ContextValue::String(arg))) if arg.starts_with('-') => {
            format!("unknown option {arg}")
        }
        (ErrorKind::UnknownArgument, Some(ContextValue::String(arg))) => {
            format!("unexpected argument {arg}")
        }
        _ => {
            let text = e.to_string();
            let first = text.lines().next().unwrap_or_default();
            first.strip_prefix("error: ").unwrap_or(first).to_string()
        }
    };
    format!("{what}\n{usage}")
}

/// **A size asked for at launch, held to what the program can run with**: what
/// it runs with, and what is said when that is not what was asked for. `asked`
/// for the option `name` (its flag, or the same field of a configuration
/// file), from `least` to `most`; what is no number runs with the least.
pub fn held<N: PartialOrd + Copy + std::fmt::Display>(
    name: &str,
    asked: N,
    least: N,
    most: N,
) -> (N, Option<String>) {
    let runs = if asked > most {
        most
    } else if asked >= least {
        return (asked, None);
    } else {
        least
    };
    let said = format!("{name} {asked} is not from {least} to {most}: running with {runs}");
    (runs, Some(said))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{IpAddr, Ipv4Addr};

    /// A size out of range runs with the nearest one there is, and says so.
    #[test]
    fn a_size_is_held_to_its_range() {
        use super::held;
        assert_eq!(held("--max-nodes", 1000, 1, 1 << 18), (1000, None));
        let (runs, said) = held("--max-nodes", 1_usize << 33, 1, 1 << 18);
        assert_eq!(runs, 1 << 18);
        assert_eq!(
            said.as_deref(),
            Some("--max-nodes 8589934592 is not from 1 to 262144: running with 262144")
        );
        assert_eq!(held("--max-nodes", 0, 1, 1 << 18).0, 1);
        assert_eq!(held("--follow-block", f64::NAN, 0.0, 60.0).0, 0.0);
    }

    #[derive(clap::Parser, Debug)]
    struct Line {
        #[command(flatten)]
        fronts: Fronts,
        #[arg(long)]
        level: Option<f64>,
        #[arg(long, num_args = 0..=1)]
        name: Option<Option<String>>,
        #[arg(long)]
        on: bool,
    }

    const USAGE: &str = "usage: line";

    fn line(tokens: &[&str]) -> Result<Option<Line>, String> {
        let args: Vec<String> = tokens.iter().map(|t| t.to_string()).collect();
        parse::<Line>(&args, USAGE)
    }

    fn binds(tokens: &[&str]) -> Binds {
        let parsed = line(tokens).unwrap().unwrap();
        let base = parsed.fronts.port().unwrap_or(57110);
        parsed.fronts.binds(base, None, None, "server").unwrap()
    }

    fn local(port: u16) -> SocketAddr {
        SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port)
    }

    /// Bare, UDP and TCP follow the base on loopback and the WebSocket is
    /// off; a later `--port` moves a carrier asked for before it.
    #[test]
    fn the_carriers_follow_the_base_the_line_ends_with() {
        let at = binds(&[]);
        assert_eq!(
            at,
            Binds {
                udp: local(57110),
                tcp: Some(local(57110)),
                ws: None
            }
        );
        let at = binds(&["--ws", "--tcp", "--port", "57130"]);
        assert_eq!(at.tcp, Some(local(57130)));
        assert_eq!(at.ws, Some(local(57140)));
        let at = binds(&["--tcp", "0.0.0.0", "--udp", "57199"]);
        assert_eq!(at.tcp, Some("0.0.0.0:57110".parse().unwrap()));
        assert_eq!(at.udp, local(57199));
    }

    /// Of `--tcp` and `--no-tcp` the later holds, and a flag given twice
    /// keeps its later value.
    #[test]
    fn the_later_flag_holds() {
        assert_eq!(binds(&["--tcp", "57150", "--no-tcp"]).tcp, None);
        assert_eq!(binds(&["--no-tcp", "--tcp"]).tcp, Some(local(57110)));
        assert_eq!(binds(&["--port", "1", "--port", "57160"]).udp, local(57160));
    }

    /// Of `--project` and `--no-project` the later holds, and a line that says
    /// neither leaves the nearest one.
    #[test]
    fn the_line_names_the_project_or_says_there_is_none() {
        let choice = |tokens: &[&str]| line(tokens).unwrap().unwrap().fronts.project();
        assert_eq!(choice(&[]), Choice::Nearest);
        assert_eq!(choice(&["--project", "/p"]), Choice::Folder("/p".into()));
        assert_eq!(choice(&["--project", "/p", "--no-project"]), Choice::None);
        assert_eq!(
            choice(&["--no-project", "--project", "/p"]),
            Choice::Folder("/p".into())
        );
    }

    /// The config answers where the line says nothing, and its refusal names
    /// the key.
    #[test]
    fn the_config_answers_what_the_line_left_out() {
        let fronts = line(&[]).unwrap().unwrap().fronts;
        let at = fronts
            .binds(
                57210,
                Some(PortSetting::Enabled(false)),
                Some(PortSetting::Port(57299)),
                "gui",
            )
            .unwrap();
        assert_eq!((at.tcp, at.ws), (None, Some(local(57299))));
        let bad = Some(PortSetting::Bind("nowhere".into()));
        let err = fronts.binds(57210, bad, None, "gui").unwrap_err();
        assert!(err.starts_with("[gui].tcp: "), "{err}");
    }

    /// A value is the next token whatever it is; an optional one is not
    /// another flag.
    #[test]
    fn a_value_is_the_next_token() {
        let parsed = line(&["--shm", "-x", "--level", "-1", "--name", "--on"])
            .unwrap()
            .unwrap();
        assert_eq!(parsed.fronts.shm(), Some("-x"));
        assert_eq!(parsed.level, Some(-1.0));
        assert_eq!(parsed.name, Some(None));
        assert!(parsed.on);
        let parsed = line(&["--name", "port", "--data-dir", "/d"])
            .unwrap()
            .unwrap();
        assert_eq!(parsed.name, Some(Some("port".into())));
        assert_eq!(parsed.fronts.data_dir(), Some("/d"));
    }

    /// `--help` anywhere is the usage; a refusal names what was wrong and
    /// ends in the usage.
    #[test]
    fn help_is_the_usage_and_a_refusal_ends_in_it() {
        assert!(line(&["--on", "--help"]).unwrap().is_none());
        assert!(line(&["-h"]).unwrap().is_none());
        assert_eq!(
            line(&["--rte"]).unwrap_err(),
            "unknown option --rte\nusage: line"
        );
        assert_eq!(
            line(&["stray"]).unwrap_err(),
            "unexpected argument stray\nusage: line"
        );
        let err = line(&["--tcp", "nowhere"]).unwrap_err();
        assert!(
            err.contains("--tcp") && err.contains("is not [addr:]port"),
            "{err}"
        );
        assert!(err.ends_with("\nusage: line"), "{err}");
        let err = line(&["--port"]).unwrap_err();
        assert!(err.contains("--port"), "{err}");
    }

    /// The verbosity is read wherever it stands, and the rest is left in
    /// order.
    #[test]
    fn the_verbosity_is_read_off_the_line() {
        let tokens = ["-vv", "--port", "-q", "1", "--verbose"].map(String::from);
        let (level, rest) = verbosity(tokens);
        assert_eq!(level, 2);
        assert_eq!(rest, ["--port", "1"]);
    }
}
