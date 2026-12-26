//! Maintenance done by the program that owns the files.

use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use anyhow::{Context, bail};

use crate::elevation::is_elevated;
use crate::model::{Cancel, Tally, Tool};
use crate::paths::{SystemPaths, verbatim};
use crate::walk::{Mode, Walker};
use crate::{drivers, pool, win};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const SUCCESS_REBOOT_REQUIRED: i32 = 3010;

pub(crate) enum Estimate {
    /// There is nothing to remove, so there is nothing to offer.
    Nothing,
    Unknown,
    Known(Tally),
}

/// A program of `System32` by full path: an elevated process must not look
/// for it in folders other programs can write to.
pub(crate) fn system_command(paths: &SystemPaths, program: &str) -> Command {
    hidden_command(paths, &paths.windows.join("System32").join(program))
}

/// Runs in `System32`: programs look for libraries and settings in the current
/// folder, and only administrators can write to that one.
pub(crate) fn hidden_command(paths: &SystemPaths, program: &Path) -> Command {
    let mut command = Command::new(program);
    command
        .current_dir(paths.windows.join("System32"))
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null());
    command
}

pub(crate) fn pnpm_store(paths: &SystemPaths) -> PathBuf {
    paths.local.join("pnpm").join("store")
}

/// `None` for an administrator: any program of the user can replace this one.
pub(crate) fn pnpm_program() -> Option<PathBuf> {
    if is_elevated() {
        return None;
    }
    let folders = std::env::var_os("PATH")?;
    std::env::split_paths(&folders)
        .filter(|folder| folder.is_absolute())
        .flat_map(|folder| [folder.join("pnpm.exe"), folder.join("pnpm.cmd")])
        .find(|program| program.is_file())
}

pub(crate) fn estimate(paths: &SystemPaths, tool: &Tool, cancel: &Cancel) -> Estimate {
    if paths.sandboxed {
        return Estimate::Nothing;
    }
    match tool {
        Tool::PnpmStorePrune | Tool::ComponentStoreCleanup => Estimate::Unknown,
        Tool::RemoveDriver { inf } => match drivers::package_folder(paths, inf) {
            Some(folder) => Estimate::Known(folder_tally(&folder, cancel)),
            None => Estimate::Unknown,
        },
        Tool::EmptyRecycleBin { drive } => match win::recycle_bin(drive) {
            Ok((bytes, files)) if files > 0 => Estimate::Known(Tally { bytes, files, skipped: 0 }),
            _ => Estimate::Nothing,
        },
    }
}

pub(crate) fn run(paths: &SystemPaths, tool: &Tool) -> anyhow::Result<Tally> {
    if paths.sandboxed {
        bail!("External tools do not run in a sandbox. Unset NOVILUNE_SANDBOX");
    }
    match tool {
        Tool::PnpmStorePrune => prune_pnpm_store(paths),
        Tool::ComponentStoreCleanup => clean_component_store(paths),
        Tool::RemoveDriver { inf } => remove_driver(paths, inf),
        Tool::EmptyRecycleBin { drive } => {
            let (bytes, files) = win::recycle_bin(drive).unwrap_or_default();
            win::empty_recycle_bin(drive).with_context(|| {
                format!(
                    "Windows could not empty the Recycle Bin of {}. Empty it from the desktop",
                    drive.display()
                )
            })?;
            let (bytes_left, files_left) = win::recycle_bin(drive).with_context(|| {
                format!(
                    "Windows did not say what is left in the Recycle Bin of {}. Look at it from the desktop",
                    drive.display()
                )
            })?;
            Ok(Tally {
                bytes: bytes.saturating_sub(bytes_left),
                files: files.saturating_sub(files_left),
                skipped: files_left,
            })
        }
    }
}

fn prune_pnpm_store(paths: &SystemPaths) -> anyhow::Result<Tally> {
    let program = pnpm_program().context(
        "pnpm was not found in PATH, or Novilune runs as administrator. Install it, open Novilune normally or skip this item",
    )?;
    let store = pnpm_store(paths);
    let before = folder_tally(&store, &Cancel::default());
    let output = hidden_command(paths, &program)
        .args(["store", "prune", "--store-dir"])
        .arg(&store)
        .output()
        .context("pnpm did not start. Reinstall pnpm or skip this item")?;
    ensure_success(&output, "pnpm store prune", "Run it in a terminal to see why")?;
    let after = folder_tally(&store, &Cancel::default());
    Ok(Tally {
        bytes: before.bytes.saturating_sub(after.bytes),
        files: before.files.saturating_sub(after.files),
        skipped: 0,
    })
}

fn clean_component_store(paths: &SystemPaths) -> anyhow::Result<Tally> {
    let free = || win::disk_space(&paths.system_drive).map_or(0, |(free, _)| free);
    let before = free();
    let output = system_command(paths, "Dism.exe")
        .args(["/Online", "/Cleanup-Image", "/StartComponentCleanup", "/ResetBase", "/Quiet"])
        .output()
        .context("DISM did not start. Run Novilune as administrator")?;
    ensure_success(&output, "DISM", "Restart Windows and try again")?;
    Ok(Tally { bytes: free().saturating_sub(before), files: 0, skipped: 0 })
}

fn remove_driver(paths: &SystemPaths, inf: &str) -> anyhow::Result<Tally> {
    let size = drivers::package_folder(paths, inf)
        .map(|folder| folder_tally(&folder, &Cancel::default()))
        .unwrap_or_default();
    // Without /force, Windows itself refuses a package that is still in use.
    let output = system_command(paths, "pnputil.exe")
        .args(["/delete-driver", inf])
        .output()
        .context("pnputil did not start. Run Novilune as administrator")?;
    ensure_success(
        &output,
        &format!("pnputil /delete-driver {inf}"),
        "Windows still uses this driver, so it was left alone",
    )?;
    Ok(size)
}

fn ensure_success(output: &Output, program: &str, fix: &str) -> anyhow::Result<()> {
    let code = output.status.code();
    if output.status.success() || code == Some(SUCCESS_REBOOT_REQUIRED) {
        return Ok(());
    }
    let code = code.map_or_else(|| "no exit code".to_owned(), |code| format!("exit code {code}"));
    bail!("{program} failed with {code}. {fix}");
}

fn folder_tally(folder: &Path, cancel: &Cancel) -> Tally {
    pool::run(|| Walker::new(cancel, Mode::Measure).contents(&verbatim(folder)))
}

pub(crate) fn folder_bytes(folder: &Path) -> u64 {
    folder_tally(folder, &Cancel::default()).bytes
}
