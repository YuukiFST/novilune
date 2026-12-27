//! Finds the caches of every Chromium, Electron and WebView2 app.
//!
//! Only the user-data folder of Chromium holds a `Local State` file, so no
//! list of apps is needed. A profile is a folder with a `Preferences` file.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};

use rayon::prelude::*;

use super::{Machine, file_name};
use crate::folder::is_one_of;
use crate::handle::{Opened, Purpose};
use crate::paths::fold;
use crate::walk;

const MAX_DEPTH: u32 = 5;
const NEVER_ENTERED: &[&str] = &["node_modules", ".git", "temp", "__pycache__", "site-packages"];

/// Cookies, Local Storage, IndexedDB, Session Storage, Extensions, Network and
/// blob_storage hold what the user would miss and are never listed here.
pub(super) const CACHES: &[&str] = &[
    "Cache",
    "Code Cache",
    "GPUCache",
    "GPUPersistentCache",
    "ShaderCache",
    "GrShaderCache",
    "DawnCache",
    "GraphiteDawnCache",
    "DawnWebGPUCache",
    "DawnGraphiteCache",
    "Media Cache",
    "optimization_guide_hint_cache_store",
    "image_cache",
    "component_crx_cache",
    "extensions_crx_cache",
    "Service Worker\\CacheStorage",
    "Service Worker\\ScriptCache",
    "CachedData",
    "CachedExtensionVSIXs",
    "image-cache",
    "Crashpad\\reports",
];

/// Path below AppData in lowercase, and the name people know.
const KNOWN_APPS: &[(&str, &str)] = &[
    ("google\\chrome sxs", "Chrome Canary"),
    ("google\\chrome beta", "Chrome Beta"),
    ("google\\chrome dev", "Chrome Dev"),
    ("google\\chrome", "Chrome"),
    ("microsoft\\edge beta", "Edge Beta"),
    ("microsoft\\edge dev", "Edge Dev"),
    ("microsoft\\edge sxs", "Edge Canary"),
    ("microsoft\\edge", "Edge"),
    ("microsoft\\olk", "Outlook"),
    ("microsoft\\teams", "Teams"),
    ("bravesoftware\\brave-browser", "Brave"),
    ("opera software\\opera gx stable", "Opera GX"),
    ("opera software", "Opera"),
    ("vivaldi", "Vivaldi"),
    ("yandex\\yandexbrowser", "Yandex Browser"),
    ("code - insiders", "VS Code Insiders"),
    ("code", "VS Code"),
    ("vscodium", "VSCodium"),
    ("cursor", "Cursor"),
    ("windsurf", "Windsurf"),
    ("discordcanary", "Discord Canary"),
    ("discordptb", "Discord PTB"),
    ("discord", "Discord"),
    ("slack", "Slack"),
    ("spotify", "Spotify"),
    ("obsidian", "Obsidian"),
    ("notion", "Notion"),
    ("figma", "Figma"),
    ("signal", "Signal"),
    ("postman", "Postman"),
    ("github desktop", "GitHub Desktop"),
    ("1password", "1Password"),
    ("claude", "Claude"),
    ("epic games\\eosoverlay", "Epic Games Overlay"),
    ("hydralauncher", "Hydra Launcher"),
    ("vesktop", "Vesktop"),
];

/// Same, for the folder names of Microsoft Store packages.
const KNOWN_PACKAGES: &[(&str, &str)] = &[
    ("whatsappdesktop", "WhatsApp"),
    ("msteams", "Teams"),
    ("outlookforwindows", "Outlook"),
    ("spotifymusic", "Spotify"),
    ("microsoftwindows.client", "Windows Shell"),
];

/// Folders that say nothing about the app they belong to.
const GENERIC_FOLDERS: &[&str] = &[
    "ebwebview",
    "webview",
    "webview2",
    "user data",
    "userdata",
    "user_data",
    "sessiondata",
    "browsercache",
    "browser",
    "cache",
    "cef",
    "data",
    "default",
    "electron",
    "localcache",
    "localstate",
    "local",
    "roaming",
];

/// Files that Chromium keeps open in the user-data folder, or in each profile,
/// for as long as the app runs.
const OPEN_WHILE_RUNNING: &[&str] =
    &["Local Storage\\leveldb\\LOCK", "Cache\\Cache_Data\\index", "GPUCache\\index"];

#[derive(Default)]
pub(super) struct App {
    /// They may not exist.
    pub caches: Vec<PathBuf>,
    pub is_open: bool,
}

/// By the name of the app.
pub(super) fn apps(machine: &Machine) -> BTreeMap<String, App> {
    let paths = machine.paths;
    let mut apps: BTreeMap<String, App> = BTreeMap::new();
    let bases = [&paths.roaming, &paths.local];
    let found: Vec<Vec<UserData>> = bases
        .par_iter()
        .map(|base| {
            let folder = Opened::open_target(base);
            folder
                .map_or_else(|_| Vec::new(), |folder| user_data_folders(machine, base, &folder, 0))
        })
        .collect();
    for (base, found) in bases.into_iter().zip(found) {
        for data in found {
            let app = apps.entry(app_name(base, &data.dir)).or_default();
            app.caches.extend(data.caches());
            app.is_open |= data.is_open();
            // Opera keeps its profile in Roaming and the caches of that
            // profile in the same place under Local.
            let relative = data.dir.strip_prefix(&paths.roaming);
            if let Ok(relative) = relative
                && fold(relative).starts_with("opera software\\")
            {
                let mirror = data.moved(&paths.roaming, &paths.local);
                app.caches.extend(mirror.caches());
            }
        }
    }
    apps
}

struct UserData {
    dir: PathBuf,
    profiles: Vec<PathBuf>,
    /// An Electron app keeps `Preferences` in the user-data folder itself.
    is_electron: bool,
}

impl UserData {
    /// Each of `files` in the user-data folder and in every profile.
    fn everywhere(&self, files: &'static [&str]) -> impl Iterator<Item = PathBuf> {
        let folders = std::iter::once(&self.dir).chain(&self.profiles);
        folders.flat_map(|dir| files.iter().map(move |file| dir.join(file)))
    }

    fn is_open(&self) -> bool {
        self.everywhere(OPEN_WHILE_RUNNING).any(|file| Opened::is_locked(&file))
    }

    fn caches(&self) -> Vec<PathBuf> {
        let mut caches: Vec<PathBuf> = self.everywhere(CACHES).collect();
        if self.is_electron {
            caches.push(self.dir.join("logs"));
        }
        caches
    }

    fn moved(&self, from: &Path, to: &Path) -> Self {
        let moved = |path: &PathBuf| {
            path.strip_prefix(from).map_or_else(|_| path.clone(), |rest| to.join(rest))
        };
        Self {
            dir: moved(&self.dir),
            profiles: self.profiles.iter().map(moved).collect(),
            is_electron: false,
        }
    }
}

/// `folder` is `dir`, open.
fn user_data_folders(machine: &Machine, dir: &Path, folder: &Opened, depth: u32) -> Vec<UserData> {
    if machine.cancel.is_cancelled() {
        return Vec::new();
    }
    // One listing answers both questions: AppData has tens of thousands of folders.
    let (mut has_local_state, mut has_preferences) = (false, false);
    let mut inner: Vec<Box<[u16]>> = Vec::new();
    // What was listed before an error still counts.
    let _ = folder.visit(|name, facts| {
        if !facts.is_dir() {
            has_local_state |= is_one_of(name, &["local state"]);
            has_preferences |= is_one_of(name, &["preferences"]);
        } else if !facts.is_link() && !is_one_of(name, NEVER_ENTERED) {
            inner.push(name.into());
        }
    });
    if has_local_state {
        return vec![UserData {
            dir: dir.to_path_buf(),
            profiles: profiles(dir),
            is_electron: has_preferences,
        }];
    }
    if depth >= MAX_DEPTH {
        return Vec::new();
    }
    inner
        .par_iter()
        .flat_map_iter(|name| {
            let Ok(subfolder) = folder.entry(name, Purpose::ListFolder) else {
                return Vec::new();
            };
            let path = dir.join(OsString::from_wide(name));
            user_data_folders(machine, &path, &subfolder, depth + 1)
        })
        .collect()
}

fn is_profile(dir: &Path) -> bool {
    dir.join("Preferences").is_file()
}

fn profiles(user_data: &Path) -> Vec<PathBuf> {
    let mut profiles = Vec::new();
    for folder in walk::subfolders(user_data) {
        if is_profile(&folder) {
            profiles.push(folder);
        } else if file_name(&folder).eq_ignore_ascii_case("Partitions") {
            let partitions = walk::subfolders(&folder);
            profiles.extend(partitions.into_iter().filter(|folder| is_profile(folder)));
        }
    }
    profiles
}

fn app_name(base: &Path, user_data: &Path) -> String {
    let relative = user_data.strip_prefix(base).unwrap_or(user_data);
    let folded = fold(relative);
    let known = KNOWN_APPS.iter().find(|(prefix, _)| {
        folded.strip_prefix(prefix).is_some_and(|rest| rest.is_empty() || rest.starts_with('\\'))
    });
    if let Some((_, name)) = known {
        return (*name).to_owned();
    }
    let parts: Vec<String> =
        relative.iter().map(|part| part.to_string_lossy().into_owned()).collect();
    if folded.starts_with("packages\\")
        && let Some(package) = parts.get(1)
    {
        return package_name(package);
    }
    let owner = parts.iter().rev().find(|part| !is_generic(part)).or(parts.first());
    let owner = owner.map(String::as_str).unwrap_or_default();
    let owner = strip_suffix_ignoring_case(owner, ".WebView2");
    strip_suffix_ignoring_case(owner, ".exe").to_owned()
}

fn is_generic(folder: &str) -> bool {
    GENERIC_FOLDERS.contains(&folder.to_lowercase().as_str())
        || folder.bytes().all(|byte| byte.is_ascii_digit())
}

/// `5319275A.WhatsAppDesktop_cv1g1gvanyjgm` to `WhatsApp`.
fn package_name(package: &str) -> String {
    let lowercase = package.to_lowercase();
    let known = KNOWN_PACKAGES.iter().find(|(part, _)| lowercase.contains(part));
    if let Some((_, name)) = known {
        return (*name).to_owned();
    }
    let without_publisher_id = package.split('_').next().unwrap_or(package);
    without_publisher_id.rsplit('.').next().unwrap_or(without_publisher_id).to_owned()
}

fn strip_suffix_ignoring_case<'a>(text: &'a str, suffix: &str) -> &'a str {
    let Some(start) = text.len().checked_sub(suffix.len()) else {
        return text;
    };
    match text.get(start..) {
        Some(ending) if ending.eq_ignore_ascii_case(suffix) => &text[..start],
        _ => text,
    }
}
