//! **The code editor, drawn by the GUI host**: one program holding the host,
//! its dock and the editor's application (`clausters_editor::app`), which is
//! a client of the host in its process.
//!
//! The host draws every panel -- the code, the post window, the
//! documentation -- as a pane of one dock, the preferences as a dialog
//! over it, and the application (`app`) decides what they show and what a
//! verb does, through the protocol any script speaks. The Python session is a process of its
//! own, and so are the environments' operations.

use std::net::{Ipv4Addr, SocketAddr, UdpSocket};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use clap::Parser;
use clausters_core::formats::config::cli::ProjectFlags;
use clausters_core::formats::project::{Choice, Place, Project};
use clausters_gui::host::Host;
use clausters_gui::host::gui::LocalReplies;

use clausters_editor::app::{App, Msg};
use clausters_editor::native::Native;
use clausters_editor::platform::Platform;
use clausters_editor::settings::{Settings, ThemePref};
use clausters_editor::theme;
use clausters_editor::wire::{Link, Said};

/// A Python editor with an interactive session.
#[derive(Parser, Debug)]
#[command(
    name = "clausters-editor",
    version,
    after_help = "Log verbosity: -v, -vv, -vvv go from warn (the default) to info, \
                  debug and trace; -q logs errors only. RUST_LOG overrides it. \
                  Logs go to stderr."
)]
struct Cli {
    /// Files to open, each in a tab of its own, and at most one folder, the
    /// project to open. A file that does not exist yet opens empty and is made
    /// when it is saved; a folder that is no project yet is asked about.
    #[arg(value_name = "FILE", value_parser = file_arg)]
    files: Vec<PathBuf>,
    #[command(flatten)]
    project: ProjectFlags,
    /// Draw nothing on the screen: the dock is drawn offscreen, and a script
    /// drives and captures it over UDP on `--port`. For checking the editor
    /// with nobody at the screen.
    #[arg(long, hide = true)]
    headless: bool,
    /// DSP threads the applications' engine runs its parallel groups on (a
    /// multitrack's tracks), 0 for none; by default half the machine's
    /// threads, at most four. They are woken only while a callback's load
    /// asks for them.
    #[arg(long, value_name = "N")]
    workers: Option<usize>,
    /// The UDP port a script reaches the host on (any free one by default).
    #[arg(long, hide = true)]
    port: Option<u16>,
    /// The device pixels to a logical one the headless dock is drawn at
    /// (`2` draws what a display at twice the density shows).
    #[arg(long, hide = true, default_value_t = 1.0)]
    scale: f32,
}

/// A `FILE` argument, made absolute against the directory the command runs
/// in.
fn file_arg(arg: &str) -> Result<PathBuf, String> {
    std::path::absolute(Path::new(arg)).map_err(|e| e.to_string())
}

/// **Where the editor starts**: what it opens in tabs, the project it is in,
/// and a folder named that is no project yet, which it asks about.
#[derive(Debug, Default, PartialEq)]
struct Start {
    files: Vec<PathBuf>,
    project: Option<Project>,
    asked: Option<PathBuf>,
    /// The project is the last run's, which nothing on the line named.
    again: bool,
}

impl Start {
    /// A folder on the line is the project. With none, the editor is in the
    /// project of the first file, else of the directory it is run in, as the
    /// server and the host are; and run over nothing and in none, in `last`,
    /// the one it was in, unless it was told otherwise.
    fn of(args: Vec<PathBuf>, choice: &Choice, last: Option<&Path>) -> Result<Start, String> {
        let (mut folders, files): (Vec<PathBuf>, Vec<PathBuf>) =
            args.into_iter().partition(|path| path.is_dir());
        let Some(folder) = folders.pop() else {
            let place = Place::over(choice, files.first().map(PathBuf::as_path))?;
            let again = files.is_empty() && *choice == Choice::default();
            let last = last.filter(|_| again).and_then(Project::at);
            let again = place.project.is_none() && last.is_some();
            return Ok(Start {
                files,
                project: place.project.or(last),
                asked: None,
                again,
            });
        };
        if !folders.is_empty() || *choice != Choice::default() {
            return Err("the editor opens one project: name one folder".into());
        }
        let project = Project::at(&folder);
        Ok(Start {
            files,
            asked: project.is_none().then_some(folder),
            project,
            again: false,
        })
    }
}

/// Reads a line (without the program's name): the log's verbosity first, as
/// the server and the host read it, then the editor's own flags.
fn read_line(args: impl IntoIterator<Item = String>) -> Result<(i8, Cli), clap::Error> {
    let (verbosity, rest) = clausters_core::formats::config::cli::verbosity(args);
    let cli = Cli::try_parse_from(std::iter::once("clausters-editor".to_string()).chain(rest))?;
    Ok((verbosity, cli))
}

fn main() -> ExitCode {
    let (verbosity, cli) = read_line(std::env::args().skip(1)).unwrap_or_else(|e| e.exit());
    clausters_gui::logging::init("clausters_editor", verbosity);
    match run(cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("clausters-editor: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run(cli: Cli) -> Result<(), String> {
    // the webview application's folders, under the program's name now
    clausters_editor::native::paths::migrate();
    let settings = Settings::load();
    let last = settings.last_project().map(Path::new);
    let start = Start::of(cli.files, &cli.project.choice(), last)?;
    if let Some(problem) = start.project.as_ref().and_then(|p| p.problem()) {
        tracing::warn!("{problem}");
    }
    let mut host = Host::new();
    host.engine_workers = cli.workers;
    // **a project is open in one program at a time**: one another holds is
    // not started in, and that one comes to the front -- this one ends,
    // unless the project was only the last run's, and it starts in none
    if !cli.headless
        && let Some(dir) = clausters_core::platform::folders::data_dir(None)
    {
        host.hold_projects(Box::new(
            clausters_gui::host::native::holder::DiskHolders::under(&dir),
        ));
    }
    if let Err(why) = host.set_project(start.project) {
        if !start.again {
            eprintln!("clausters-editor: {why}");
            return Ok(());
        }
        tracing::warn!("{why}: the editor starts in no project");
    }
    let root = host.project().map(|p| p.root().to_path_buf());
    // the defs kept in the project and in the user's folder, which the session
    // and every application play
    host.keep_defs(
        clausters_core::formats::project::Data::default(),
        Box::new(clausters_gui::host::native::store::open),
    );
    host.dock = true;
    let size = settings.window.unwrap_or((1280, 800));
    host.dock_opens = Some(("clausters-editor".into(), size));
    host.dock_at = settings.position;
    // the look the editor opens in, so the first frame is not the host's;
    // the one the reader chose, which the host keeps, is laid over it as
    // the host is handed its memory
    let table = match settings.theme {
        Some(ThemePref::Dark) => theme::dark(),
        _ => theme::light(),
    };
    if let Some(table) = table.as_object() {
        host.lay_theme(clausters_gui::host::style::Layer::Config, table);
    }
    host.load_default_face();
    host.headless_scale = cli.scale;
    // a window taken out of the dock opens at the size it was left at
    if !cli.headless
        && let Some(path) = clausters_gui::host::remember::default_path()
    {
        host.keep_memory(clausters_gui::host::remember::Remembered::at(path));
    }
    // the themes the reader keeps are listed beside the looks
    if let Some(folder) = clausters_core::formats::theme::folder() {
        host.keep_themes(Box::new(clausters_gui::host::themes::Folder(folder)));
    }
    // and an application starts as its reader chose
    if !cli.headless
        && let Some(path) = clausters_gui::host::preferences::default_path()
    {
        host.keep_preferences(Box::new(clausters_gui::host::remember::FileRecord(path)));
    }
    // what is unsaved is kept while the editor runs, and what one that ended
    // without its end left is opened again
    if !cli.headless {
        let root = clausters_gui::host::workspace::root();
        host.keep_unsaved(Box::new(
            clausters_gui::host::recovery::DiskRecovery::under(root),
        ));
    }
    // what each project was left as, among the user's data: the
    // applications' windows open over the one it starts in open again where
    // the files of the last run do
    if !cli.headless
        && let Some(path) = clausters_gui::host::remember::projects_path()
    {
        let projects = clausters_gui::host::remember::Projects::at(path);
        host.keep_projects(projects, settings.reopen_files);
    }
    // what a hand used is the host's list, kept where every program of the
    // project keeps it, and a headless editor's hand is a script's
    if !cli.headless
        && let Some(dir) = clausters_core::platform::folders::data_dir(None)
    {
        host.keep_recent(Box::new(clausters_gui::host::recent::DiskKeep::under(&dir)));
    }
    let bind = SocketAddr::from((Ipv4Addr::LOCALHOST, cli.port.unwrap_or(0)));
    let socket = UdpSocket::bind(bind).map_err(|e| format!("cannot bind {bind}: {e}"))?;
    if cli.headless {
        eprintln!(
            "clausters-editor: headless, udp://{}",
            socket.local_addr().map_err(|e| e.to_string())?
        );
    }
    let (files, asked) = (start.files, start.asked);
    // a session's client reaches this host over TCP as it reaches any, on
    // the same port, so a large tree is not bounded by a datagram
    let frame = clausters_core::wire::osc::DEFAULT_MAX_FRAME;
    let tcp = socket.local_addr().ok().map(|addr| (addr, frame));
    // and a client that speaks only WebSocket, on a port of its own
    let ws = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .and_then(|l| l.local_addr())
        .ok()
        .map(|addr| (addr, frame));
    // the sessions are told where, in each carrier
    let mut named = Vec::new();
    if let Some((addr, _)) = tcp {
        named.push(format!("udp://{addr}"));
    }
    if let Some((addr, _)) = ws {
        named.push(format!("ws://{addr}"));
    }
    clausters_editor::native::session::set_gui_host(named.join(" "));
    if let Some((shm, (index, of))) = clausters_gui::host::engine_for_clients() {
        clausters_editor::native::session::set_engine(
            shm.to_string_lossy().into_owned(),
            format!("{index}/{of}"),
        );
    }
    clausters_gui::host::gui::run_local(
        host,
        Arc::new(socket),
        cli.headless,
        tcp,
        ws,
        move |local| {
            let (tx, rx) = std::sync::mpsc::channel::<Msg>();
            let replies_tx = tx.clone();
            let replies: LocalReplies = Box::new(move |packet| {
                for said in Said::read(packet) {
                    let _ = replies_tx.send(Msg::Host(said));
                }
            });
            std::thread::Builder::new()
                .name("clausters-editor".into())
                .spawn(move || {
                    let local = std::sync::Arc::new(local);
                    let ends = local.clone();
                    let link = Link::new(
                        Box::new(move |msg| local.send(msg)),
                        Box::new(move || {
                            ends.quit();
                        }),
                    );
                    let native = Native::new(tx);
                    native.run_in(root.as_deref());
                    App::new(link, Box::new(native), settings)
                        .in_project(root)
                        .run(rx, files, asked)
                })
                .expect("the application's thread starts");
            replies
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(args: &[&str]) -> Result<(i8, Cli), clap::Error> {
        read_line(args.iter().map(|a| a.to_string()))
    }

    #[test]
    fn the_log_verbosity_is_read_as_the_server_and_the_host_read_it() {
        let (verbosity, cli) = line(&["-vv", "--headless", "-q", "-v"]).unwrap();
        assert_eq!(verbosity, 2);
        assert!(cli.headless);
        assert_eq!(line(&[]).unwrap().0, 0);
        assert!(line(&["--bogus"]).is_err());
    }

    /// **A folder on the line is the project**, asked about when it is none
    /// yet, and the one of the last run is opened again only over nothing.
    #[test]
    fn a_folder_is_the_project() {
        let dir = std::env::temp_dir().join(format!("editor-start-{}", std::process::id()));
        let (piece, plain) = (dir.join("piece"), dir.join("plain"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&plain).unwrap();
        let project = Project::create(&piece).unwrap();
        let start = |args: &[&Path], choice: Choice, last: Option<&Path>| {
            Start::of(
                args.iter().map(|p| p.to_path_buf()).collect(),
                &choice,
                last,
            )
        };
        let root = |s: &Start| s.project.as_ref().map(|p| p.root().to_path_buf());
        let file = piece.join("main.py");
        let opened = start(&[&piece, &file], Choice::default(), None).unwrap();
        assert_eq!(root(&opened).as_deref(), Some(project.root()));
        assert_eq!((opened.files, opened.asked), (vec![file.clone()], None));
        let asked = start(&[&plain], Choice::default(), Some(&piece)).unwrap();
        assert_eq!((root(&asked), asked.asked), (None, Some(plain.clone())));
        assert!(start(&[&plain, &piece], Choice::default(), None).is_err());
        assert!(start(&[&piece], Choice::None, None).is_err());
        // a file is in its own folder's project, whatever the last run was in
        let loose = start(&[&plain.join("a.py")], Choice::None, Some(&piece)).unwrap();
        assert_eq!(root(&loose), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
