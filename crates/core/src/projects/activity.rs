//! When a project was last worked on or run.

use std::collections::VecDeque;
use std::path::Path;
use std::time::SystemTime;

use rayon::prelude::*;

use super::NEVER_ENTERED;
use super::rules::is_output_name;
use crate::model::Cancel;
use crate::paths::verbatim;
use crate::walk;

const COMPILED: &[&str] = &[
    "exe", "dll", "pdb", "obj", "o", "a", "lib", "rlib", "rmeta", "so", "class", "jar", "beam",
    "wasm",
];
const USER_DATA: &[&str] = &["db", "db3", "sqlite", "sqlite3", "mdb", "accdb", "sav", "save"];
const SAVE_FOLDERS: &[&str] = &["save", "saves", "savegames", "saved games"];

pub(super) struct Activity {
    pub idle_days: Option<u32>,
    /// A program ran from the output and left something of the user's there.
    pub output_holds_user_data: bool,
}

pub(super) fn of<'a>(
    project: &Path,
    outputs: impl Iterator<Item = &'a Path>,
    cancel: &Cancel,
) -> Activity {
    let mut newest = newest_source(project);
    let mut output_holds_user_data = false;
    for output in outputs {
        let found = Newest::inside(&verbatim(output), false, cancel);
        newest = newest.max(found.file);
        output_holds_user_data |= found.compiled.is_some() && found.user_data > found.compiled;
    }
    Activity { idle_days: newest.and_then(days_since), output_holds_user_data }
}

fn days_since(time: SystemTime) -> Option<u32> {
    // A date in the future counts as today.
    let idle = SystemTime::now().duration_since(time).unwrap_or_default();
    u32::try_from(idle.as_secs() / 86_400).ok()
}

/// Modification times. The whole output is read: missing one recent file would
/// delete the output of a program in daily use.
#[derive(Clone, Copy, Default)]
struct Newest {
    file: Option<SystemTime>,
    compiled: Option<SystemTime>,
    user_data: Option<SystemTime>,
}

impl Newest {
    fn inside(dir: &Path, is_save_folder: bool, cancel: &Cancel) -> Self {
        let mut newest = Self::default();
        if cancel.is_cancelled() {
            return newest;
        }
        let mut folders = Vec::new();
        for entry in walk::list(dir).unwrap_or_default() {
            if entry.is_link() {
                continue;
            }
            let name = entry.path.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
            if entry.is_dir() {
                let is_save_folder = is_save_folder || SAVE_FOLDERS.contains(&name.as_str());
                folders.push((entry.path, is_save_folder));
                continue;
            }
            let modified = entry.metadata.modified().ok();
            let extension = name.rsplit_once('.').map_or("", |(_, extension)| extension);
            newest.file = newest.file.max(modified);
            if COMPILED.contains(&extension) {
                newest.compiled = newest.compiled.max(modified);
            } else if is_save_folder || (USER_DATA.contains(&extension) && name != "thumbs.db") {
                newest.user_data = newest.user_data.max(modified);
            }
        }
        folders
            .par_iter()
            .map(|(folder, is_save_folder)| Self::inside(folder, *is_save_folder, cancel))
            .reduce(Self::default, Self::newer_of)
            .newer_of(newest)
    }

    fn newer_of(self, other: Self) -> Self {
        Self {
            file: self.file.max(other.file),
            compiled: self.compiled.max(other.compiled),
            user_data: self.user_data.max(other.user_data),
        }
    }
}

/// Looks at a bounded part of the tree, breadth first, plus the two files Git
/// touches on commit and checkout.
fn newest_source(project: &Path) -> Option<SystemTime> {
    const MAX_ENTRIES: usize = 2000;
    const MAX_LEVELS: u32 = 4;
    let git = project.join(".git");
    let mut newest: Option<SystemTime> = [git.join("index"), git.join("HEAD")]
        .iter()
        .filter_map(|file| std::fs::metadata(file).ok()?.modified().ok())
        .max();
    let mut queue = VecDeque::from([(verbatim(project), 0)]);
    let mut seen = 0;
    while let Some((dir, level)) = queue.pop_front() {
        for entry in walk::list(&dir).unwrap_or_default() {
            seen += 1;
            if seen > MAX_ENTRIES {
                queue.clear();
                break;
            }
            if entry.is_link() {
                continue;
            }
            if !entry.is_dir() {
                newest = newest.max(entry.metadata.modified().ok());
                continue;
            }
            let name = entry.path.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
            let is_source = !NEVER_ENTERED.contains(&name.as_str()) && !is_output_name(&name);
            if is_source && level < MAX_LEVELS {
                queue.push_back((entry.path, level + 1));
            }
        }
    }
    newest
}
