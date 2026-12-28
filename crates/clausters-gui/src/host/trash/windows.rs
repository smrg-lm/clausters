//! **The Recycle Bin**, through the shell's own operation (`IFileOperation`).
//!
//! **The shell deletes for good what it cannot recycle**: a network drive, one
//! whose bin is turned off, an item larger than its bin. Its flags ask for the
//! bin "if possible" and do not promise it, and the `trash` crate, which the
//! other platforms go through, leaves it to them. So the operation is made
//! here with a listener that is asked about each item before it goes
//! ([`Listener`]) and refuses the ones the shell says will not be recycled.
//! Of a file larger than its bin the shell says that it will, and deletes it
//! for good, so what goes has a second name until it is in the bin
//! ([`Guard`]), and is put back from it.
//! Nothing is asked of the reader in a window of the shell's, where one key
//! would accept a delete for good.

use std::cell::Cell;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Component, Path, PathBuf, Prefix};

use super::guard::Guard;
use windows::Win32::Foundation::E_ABORT;
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
    CoUninitialize,
};
use windows::Win32::UI::Shell::{
    FOF_NO_UI, FOFX_ADDUNDORECORD, FOFX_EARLYFAILURE, FOFX_RECYCLEONDELETE, FileOperation,
    IFileOperation, IFileOperationProgressSink, IFileOperationProgressSink_Impl, IShellItem,
    SHCreateItemFromParsingName, SIGDN_FILESYSPATH, TSF_DELETE_RECYCLE_IF_POSSIBLE,
};
use windows::core::{ComObject, HRESULT, PCWSTR, Ref, Result as Com, implement};

pub fn move_there(entry: &Path) -> Result<(), String> {
    // what the shell does with a link to a folder has changed between its
    // versions, and one of them emptied the folder it leads to
    if std::fs::symlink_metadata(entry)
        .map_err(|e| e.to_string())?
        .is_symlink()
    {
        return Err("it is a link".into());
    }
    let path = shell_path(entry)?;
    let guard = Guard::over(entry)?;
    let done = asked(&path);
    if let Err(why) = &done {
        // with something not put back, its second name is the only one
        guard.put_back().map_err(|kept| format!("{why}; {kept}"))?;
    }
    guard.let_go()?;
    done
}

/// [`recycle`], with the apartment it is called in.
fn asked(path: &Path) -> Result<(), String> {
    // SAFETY: this thread is the operation's own (`super::to_trash`), and
    // every interface made in `recycle` is gone by the end of it
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED)
            .ok()
            .map_err(|e| e.message())?;
        let done = recycle(path);
        CoUninitialize();
        done
    }
}

/// **The path as the shell reads it**: the `\\?\` form a resolved path has is
/// none it takes. Only a drive's is given one: a share has no bin.
fn shell_path(entry: &Path) -> Result<PathBuf, String> {
    let mut parts = entry.components();
    let drive = match parts.next() {
        Some(Component::Prefix(p)) => match p.kind() {
            Prefix::VerbatimDisk(letter) | Prefix::Disk(letter) => letter as char,
            _ => return Err("it is on no drive of this machine, and has no Recycle Bin".into()),
        },
        _ => return Err("it is on no drive".into()),
    };
    let mut path = PathBuf::from(format!("{drive}:\\"));
    path.extend(parts.filter(|part| !matches!(part, Component::RootDir)));
    Ok(path)
}

/// SAFETY: called on a thread whose COM apartment is open.
unsafe fn recycle(path: &Path) -> Result<(), String> {
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    let said = |e: windows::core::Error| format!("{} ({:#010x})", e.message(), e.code().0);
    // SAFETY: the caller's; `wide` ends in a zero and outlives the call
    unsafe {
        let item: IShellItem =
            SHCreateItemFromParsingName(PCWSTR(wide.as_ptr()), None).map_err(said)?;
        // a name that ends in a dot or a space is read without it, which is
        // the name of another file
        let read = item.GetDisplayName(SIGDN_FILESYSPATH).map_err(said)?;
        let found = std::ffi::OsString::from_wide(read.as_wide());
        CoTaskMemFree(Some(read.0.cast()));
        let same = |path: &std::ffi::OsStr| path.to_string_lossy().to_lowercase();
        if same(&found) != same(path.as_os_str()) {
            return Err(format!("Windows reads it as {}", found.to_string_lossy()));
        }
        let operation: IFileOperation =
            CoCreateInstance(&FileOperation, None, CLSCTX_ALL).map_err(said)?;
        operation
            .SetOperationFlags(
                FOF_NO_UI | FOFX_ADDUNDORECORD | FOFX_RECYCLEONDELETE | FOFX_EARLYFAILURE,
            )
            .map_err(said)?;
        let listener = ComObject::new(Listener::default());
        let sink: IFileOperationProgressSink = listener.to_interface();
        operation.DeleteItem(&item, &sink).map_err(said)?;
        let performed = operation.PerformOperations();
        let stopped = operation.GetAnyOperationsAborted();
        if listener.refused.get() {
            return Err("its drive has no Recycle Bin that takes it".into());
        }
        if listener.lost.get() {
            return Err("Windows would delete it without keeping it in the Recycle Bin".into());
        }
        performed.map_err(said)?;
        if stopped.map_err(said)?.as_bool() {
            return Err("Windows stopped before it was done".into());
        }
        if !listener.kept.get() {
            return Err("Windows does not say it is in the Recycle Bin".into());
        }
        Ok(())
    }
}

/// **What is asked of each item before the shell deletes it, and heard
/// after**.
#[derive(Default)]
#[implement(IFileOperationProgressSink)]
struct Listener {
    /// One would have been deleted for good, so the operation was stopped.
    refused: Cell<bool>,
    /// One is in the Recycle Bin.
    kept: Cell<bool>,
    /// One was deleted and is not in it.
    lost: Cell<bool>,
}

#[allow(non_snake_case, reason = "the names are COM's")]
impl IFileOperationProgressSink_Impl for Listener_Impl {
    /// The flag is there for an item that will be recycled; an error from
    /// here stops the operation with the item where it is.
    fn PreDeleteItem(&self, flags: u32, _: Ref<'_, IShellItem>) -> Com<()> {
        if flags & TSF_DELETE_RECYCLE_IF_POSSIBLE.0 as u32 == 0 {
            self.refused.set(true);
            return Err(E_ABORT.into());
        }
        Ok(())
    }

    /// The item it is in the bin, or none where it was deleted for good.
    fn PostDeleteItem(
        &self,
        _: u32,
        _: Ref<'_, IShellItem>,
        done: HRESULT,
        kept: Ref<'_, IShellItem>,
    ) -> Com<()> {
        if done.is_ok() {
            let heard = if kept.is_some() {
                &self.kept
            } else {
                &self.lost
            };
            heard.set(true);
        }
        Ok(())
    }

    // only a delete is ever asked for: any other change of a file is refused
    fn PreRenameItem(&self, _: u32, _: Ref<'_, IShellItem>, _: &PCWSTR) -> Com<()> {
        Err(E_ABORT.into())
    }
    fn PreMoveItem(
        &self,
        _: u32,
        _: Ref<'_, IShellItem>,
        _: Ref<'_, IShellItem>,
        _: &PCWSTR,
    ) -> Com<()> {
        Err(E_ABORT.into())
    }
    fn PreCopyItem(
        &self,
        _: u32,
        _: Ref<'_, IShellItem>,
        _: Ref<'_, IShellItem>,
        _: &PCWSTR,
    ) -> Com<()> {
        Err(E_ABORT.into())
    }
    fn PreNewItem(&self, _: u32, _: Ref<'_, IShellItem>, _: &PCWSTR) -> Com<()> {
        Err(E_ABORT.into())
    }

    fn StartOperations(&self) -> Com<()> {
        Ok(())
    }
    fn FinishOperations(&self, _: HRESULT) -> Com<()> {
        Ok(())
    }
    fn PostRenameItem(
        &self,
        _: u32,
        _: Ref<'_, IShellItem>,
        _: &PCWSTR,
        _: HRESULT,
        _: Ref<'_, IShellItem>,
    ) -> Com<()> {
        Ok(())
    }
    fn PostMoveItem(
        &self,
        _: u32,
        _: Ref<'_, IShellItem>,
        _: Ref<'_, IShellItem>,
        _: &PCWSTR,
        _: HRESULT,
        _: Ref<'_, IShellItem>,
    ) -> Com<()> {
        Ok(())
    }
    fn PostCopyItem(
        &self,
        _: u32,
        _: Ref<'_, IShellItem>,
        _: Ref<'_, IShellItem>,
        _: &PCWSTR,
        _: HRESULT,
        _: Ref<'_, IShellItem>,
    ) -> Com<()> {
        Ok(())
    }
    fn PostNewItem(
        &self,
        _: u32,
        _: Ref<'_, IShellItem>,
        _: &PCWSTR,
        _: &PCWSTR,
        _: u32,
        _: HRESULT,
        _: Ref<'_, IShellItem>,
    ) -> Com<()> {
        Ok(())
    }
    fn UpdateProgress(&self, _: u32, _: u32) -> Com<()> {
        Ok(())
    }
    fn ResetTimer(&self) -> Com<()> {
        Ok(())
    }
    fn PauseTimer(&self) -> Com<()> {
        Ok(())
    }
    fn ResumeTimer(&self) -> Com<()> {
        Ok(())
    }
}
