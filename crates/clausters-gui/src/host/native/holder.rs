//! **Projects held on the disk**: the native [`Holders`].
//!
//! A project is held by a file of `held/` in the data directory, named after
//! its folder, which the program keeps open and locked for as long as it is in
//! the project. The operating system lets go of the lock when the process ends,
//! however it ends, so a lock that can be taken is a holder that is gone, as
//! the working folders' are (`host::workspace`). Beside it, a file says who
//! holds it: the program, its process and the port it listens on, on this
//! machine's loopback only, for a program that would open the project to ask
//! it to the front. The listening thread waits on its socket and costs nothing
//! at rest.
//!
//! The files stay when a project is let go of: removing one a second program
//! is about to lock would let a third make another, and two would hold the
//! project. They are small, one pair per project ever held.

use std::collections::HashMap;
use std::fs::{File, OpenOptions, TryLockError};
use std::net::{Ipv4Addr, UdpSocket};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use crate::host::holder::{Answer, FORWARD, Holders, Wake, elsewhere};

/// The folder of the data directory the holds are kept in.
pub const FOLDER: &str = "held";

/// **The holds of this program**, under a data directory.
pub struct DiskHolders {
    dir: PathBuf,
    /// The lock of each project held, open for as long as it is.
    held: HashMap<String, File>,
    /// Another program asked this one to the front.
    asked: Arc<AtomicBool>,
    wake: Arc<Mutex<Option<Wake>>>,
    /// The port asked on, once the first project is held.
    port: Option<u16>,
}

impl DiskHolders {
    /// The holds kept under the data directory `data`.
    #[must_use]
    pub fn under(data: &Path) -> DiskHolders {
        DiskHolders {
            dir: data.join(FOLDER),
            held: HashMap::new(),
            asked: Arc::default(),
            wake: Arc::default(),
            port: None,
        }
    }

    /// **The port this program is asked to the front on**, its thread
    /// started the first time.
    fn listen(&mut self) -> Option<u16> {
        if self.port.is_some() {
            return self.port;
        }
        let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).ok()?;
        let port = socket.local_addr().ok()?.port();
        let (asked, wake) = (self.asked.clone(), self.wake.clone());
        std::thread::Builder::new()
            .name("clausters-forward".into())
            .spawn(move || {
                let mut buf = [0u8; 64];
                while let Ok((n, _)) = socket.recv_from(&mut buf) {
                    if &buf[..n] != FORWARD {
                        continue;
                    }
                    asked.store(true, Ordering::Release);
                    if let Some(wake) = wake.lock().ok().and_then(|w| w.clone()) {
                        wake();
                    }
                }
            })
            .ok()?;
        self.port = Some(port);
        self.port
    }

    /// The lock's path and the path of who holds it, for `folder`.
    fn paths(&self, folder: &str) -> (PathBuf, PathBuf) {
        let name = format!("{:016x}", fnv1a(folder.as_bytes()));
        let base = self.dir.join(name);
        (base.with_extension("lock"), base.with_extension("json"))
    }
}

/// FNV-1a over `bytes`: a name that stays the same across builds, which the
/// standard library's hasher does not promise.
fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, &b| {
        (hash ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

/// This program's name, as a holder is called.
fn program() -> String {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.file_stem().map(|s| s.to_string_lossy().into_owned()))
        .unwrap_or_else(|| "another program".into())
}

impl Holders for DiskHolders {
    fn hold(&mut self, folder: &str) -> Answer {
        if self.held.contains_key(folder) {
            return Answer::Held;
        }
        let (lock_path, who_path) = self.paths(folder);
        let lock = std::fs::create_dir_all(&self.dir).and_then(|()| {
            OpenOptions::new()
                .create(true)
                .truncate(false)
                .write(true)
                .open(&lock_path)
        });
        // a disk that cannot say holds nothing, and refuses nothing
        let lock = match lock {
            Ok(lock) => lock,
            Err(e) => {
                tracing::warn!("{}: the project is not held: {e}", lock_path.display());
                return Answer::Held;
            }
        };
        match lock.try_lock() {
            Ok(()) => {
                let who = json!({
                    "folder": folder,
                    "program": program(),
                    "process": std::process::id(),
                    "port": self.listen(),
                });
                let bytes = serde_json::to_vec_pretty(&who).unwrap_or_default();
                if let Err(e) = clausters_core::platform::records::atomic_write(&who_path, &bytes) {
                    tracing::warn!("{}: {e}", who_path.display());
                }
                self.held.insert(folder.to_string(), lock);
                Answer::Held
            }
            Err(TryLockError::WouldBlock) => {
                let who: Value = std::fs::read(&who_path)
                    .ok()
                    .and_then(|bytes| serde_json::from_slice(&bytes).ok())
                    .unwrap_or_default();
                if let Some(port) = who["port"].as_u64().and_then(|p| u16::try_from(p).ok())
                    && let Ok(socket) = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0))
                {
                    let _ = socket.send_to(FORWARD, (Ipv4Addr::LOCALHOST, port));
                }
                let holder = match (who["program"].as_str(), who["process"].as_u64()) {
                    (Some(name), Some(pid)) => format!("{name} (process {pid})"),
                    _ => "another program".into(),
                };
                Answer::Elsewhere(elsewhere(folder, &holder))
            }
            Err(TryLockError::Error(e)) => {
                tracing::warn!("{}: the project is not held: {e}", lock_path.display());
                Answer::Held
            }
        }
    }

    fn release(&mut self, folder: &str) {
        // closing the file lets go of its lock
        self.held.remove(folder);
    }

    fn asked_forward(&mut self) -> bool {
        self.asked.swap(false, Ordering::AcqRel)
    }

    fn wake_with(&mut self, wake: Wake) {
        if let Ok(mut slot) = self.wake.lock() {
            *slot = Some(wake);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("clausters-held-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// **A project is held by one program at a time**: a second is told who
    /// holds it, and the first is asked to the front; let go of, it can be
    /// held again.
    #[test]
    fn a_project_is_held_by_one_program() {
        let data = scratch("one");
        let mut first = DiskHolders::under(&data);
        let mut second = DiskHolders::under(&data);
        assert_eq!(first.hold("/work/piece"), Answer::Held);
        assert_eq!(
            first.hold("/work/piece"),
            Answer::Held,
            "held again by its holder"
        );
        let Answer::Elsewhere(why) = second.hold("/work/piece") else {
            panic!("held twice");
        };
        assert!(why.contains("/work/piece"), "{why}");
        assert!(
            why.contains(&format!("process {}", std::process::id())),
            "{why}"
        );
        // the datagram crosses the loopback
        let asked = (0..200).any(|_| {
            std::thread::sleep(std::time::Duration::from_millis(5));
            first.asked_forward()
        });
        assert!(asked, "the holder is asked to the front");
        assert_eq!(second.hold("/work/other"), Answer::Held);
        first.release("/work/piece");
        assert_eq!(second.hold("/work/piece"), Answer::Held);
        drop((first, second));
        assert!(data.join(FOLDER).is_dir());
        let _ = std::fs::remove_dir_all(&data);
    }
}
