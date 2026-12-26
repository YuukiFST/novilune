use std::ffi::OsString;
use std::path::{Component, Path, PathBuf, Prefix};

use anyhow::{Context, bail};

use crate::win;

pub(crate) const SANDBOX_VARIABLE: &str = "NOVILUNE_SANDBOX";

/// Where Windows keeps things on this machine.
#[derive(Clone, Debug)]
pub struct SystemPaths {
    pub user: PathBuf,
    pub local: PathBuf,
    pub local_low: PathBuf,
    pub roaming: PathBuf,
    pub temp: PathBuf,
    /// Desktop, Documents, Downloads, Pictures, Music, Videos and OneDrive.
    pub personal: Vec<PathBuf>,
    pub program_data: PathBuf,
    pub program_files: PathBuf,
    pub program_files_x86: PathBuf,
    pub windows: PathBuf,
    /// Root of the drive Windows lives on, e.g. `C:\`.
    pub system_drive: PathBuf,
    /// Roots of every fixed drive.
    pub drives: Vec<PathBuf>,
    /// True when every path above lives under a fake root. No registry read,
    /// no process probe and no external tool runs in this mode.
    pub sandboxed: bool,
}

impl SystemPaths {
    /// The real machine, or the sandbox named by `NOVILUNE_SANDBOX`.
    pub fn detect() -> anyhow::Result<Self> {
        let Some(root) = std::env::var_os(SANDBOX_VARIABLE) else {
            return Self::real();
        };
        let root = PathBuf::from(root);
        if !root.is_dir() {
            bail!(
                "{SANDBOX_VARIABLE} points to \"{}\", which is not a folder. Create it or unset the variable",
                root.display()
            );
        }
        Ok(Self::sandbox(&root))
    }

    fn real() -> anyhow::Result<Self> {
        let user = folder_from_env("USERPROFILE")?;
        let local = folder_from_env("LOCALAPPDATA")?;
        let win::MachineFolders { windows, program_data, program_files, program_files_x86 } =
            win::machine_folders()
                .context("Windows did not say where its folders are. Restart it and try again")?;
        let system_drive = drive_of(&windows).context("The Windows folder has no drive letter")?;
        let mut personal = win::personal_folders();
        personal.extend(
            ["OneDrive", "OneDriveConsumer", "OneDriveCommercial"]
                .iter()
                .filter_map(|name| std::env::var_os(name).map(PathBuf::from))
                .filter(|path| path.is_absolute()),
        );
        Ok(Self {
            local_low: user.join("AppData").join("LocalLow"),
            roaming: folder_from_env("APPDATA")?,
            temp: temp_folder(&local),
            personal,
            program_data,
            program_files,
            program_files_x86,
            drives: win::fixed_drives(),
            sandboxed: false,
            user,
            local,
            windows,
            system_drive,
        })
    }

    /// A fake machine under `root`: `root\C\Users\me\AppData\Local`, ...
    pub fn sandbox(root: &Path) -> Self {
        let root = resolved(root).unwrap_or_else(|| root.to_path_buf());
        let system_drive = root.join("C");
        let user = system_drive.join("Users").join("me");
        let app_data = user.join("AppData");
        let personal =
            ["Desktop", "Documents", "Downloads", "Pictures", "Music", "Videos", "OneDrive"];
        Self {
            local: app_data.join("Local"),
            local_low: app_data.join("LocalLow"),
            roaming: app_data.join("Roaming"),
            temp: app_data.join("Local").join("Temp"),
            personal: personal.iter().map(|name| user.join(name)).collect(),
            program_data: system_drive.join("ProgramData"),
            program_files: system_drive.join("Program Files"),
            program_files_x86: system_drive.join("Program Files (x86)"),
            windows: system_drive.join("Windows"),
            drives: vec![system_drive.clone(), root.join("D")],
            sandboxed: true,
            user,
            system_drive,
        }
    }

    /// Novilune's own settings and history.
    pub fn data_dir(&self) -> PathBuf {
        self.local.join("Novilune")
    }
}

fn folder_from_env(name: &str) -> anyhow::Result<PathBuf> {
    let path = std::env::var_os(name).map(PathBuf::from).with_context(|| {
        format!("The environment variable {name} is not set. Sign out and back in")
    })?;
    if !path.is_absolute() {
        bail!("The environment variable {name} is \"{}\". Set it to a full path", path.display());
    }
    Ok(path)
}

/// `%TEMP%`, unless it points at a folder that does not look disposable.
fn temp_folder(local: &Path) -> PathBuf {
    let fallback = local.join("Temp");
    // %TEMP% is often an 8.3 name, or a junction to another drive.
    let configured = std::env::var_os("TEMP")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .and_then(|path| resolved(&path));
    configured
        .filter(|temp| {
            temp.components().any(|component| {
                let Component::Normal(name) = component else {
                    return false;
                };
                name.eq_ignore_ascii_case("temp") || name.eq_ignore_ascii_case("tmp")
            })
        })
        .unwrap_or(fallback)
}

pub(crate) fn drive_of(path: &Path) -> Option<PathBuf> {
    let Some(Component::Prefix(prefix)) = path.components().next() else {
        return None;
    };
    let mut root = prefix.as_os_str().to_os_string();
    root.push("\\");
    Some(PathBuf::from(root))
}

/// The path with links and 8.3 names resolved, without the `\\?\` prefix.
pub(crate) fn resolved(path: &Path) -> Option<PathBuf> {
    let path = std::fs::canonicalize(path).ok()?;
    let Some(text) = path.to_str() else {
        return Some(path);
    };
    if let Some(share) = text.strip_prefix(r"\\?\UNC\") {
        return Some(PathBuf::from(format!(r"\\{share}")));
    }
    Some(PathBuf::from(text.strip_prefix(r"\\?\").unwrap_or(text)))
}

/// Skips the 260 character limit and the special meaning of names such as
/// `nul` or a trailing dot.
pub(crate) fn verbatim(path: &Path) -> PathBuf {
    let on_drive_letter = matches!(
        path.components().next(),
        Some(Component::Prefix(prefix)) if matches!(prefix.kind(), Prefix::Disk(_))
    );
    if !on_drive_letter || !path.is_absolute() {
        return path.to_path_buf();
    }
    let mut long = OsString::from(r"\\?\");
    // Verbatim paths take no forward slash; rebuilding from components drops them.
    long.push(path.components().collect::<PathBuf>());
    PathBuf::from(long)
}

/// Comparable form of a path: lowercase, backslashes, no verbatim prefix, no
/// trailing separator.
pub(crate) fn fold(path: &Path) -> String {
    let text = path.to_string_lossy();
    let text = text.strip_prefix(r"\\?\").unwrap_or(&text);
    text.replace('/', "\\").trim_end_matches('\\').to_lowercase()
}

/// Whether folded `path` is strictly below folded `parent`.
pub(crate) fn is_below(path: &str, parent: &str) -> bool {
    path.strip_prefix(parent).is_some_and(|rest| rest.starts_with('\\'))
}
