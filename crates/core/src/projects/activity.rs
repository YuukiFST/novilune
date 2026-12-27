//! When a project was last worked on or run.

use std::collections::VecDeque;
use std::os::windows::fs::MetadataExt;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

use super::NEVER_ENTERED;
use super::rules::is_output_name;
use crate::folder::is_one_of;
use crate::model::{Cancel, Tally};
use crate::paths::verbatim;
use crate::walk::{self, Mode, Walker, file_time};

const COMPILED: &[&str] = &[
    "exe", "dll", "pdb", "obj", "o", "a", "lib", "rlib", "rmeta", "so", "class", "jar", "beam",
    "wasm",
];
const USER_DATA: &[&str] = &["db", "db3", "sqlite", "sqlite3", "mdb", "accdb", "sav", "save"];
const SAVE_FOLDERS: &[&str] = &["save", "saves", "savegames", "saved games"];

/// What one walk of an output tells.
pub(super) struct Holdings {
    pub tally: Tally,
    /// Newest modification time in it, in the units of `Facts`, zero for none.
    pub newest: u64,
    /// A program ran from the output and left something of the user's there.
    pub has_user_data: bool,
}

pub(super) fn holdings(output: &Path, cancel: &Cancel) -> Holdings {
    let witness = Witness::default();
    let mut walker = Walker::new(cancel, Mode::Measure);
    walker.witness = Some(&witness);
    let tally = walker.tree(&verbatim(output));
    let compiled = witness.compiled.into_inner();
    let has_user_data = compiled > 0 && witness.user_data.into_inner() > compiled;
    Holdings { tally, newest: witness.file.into_inner(), has_user_data }
}

/// Days since `project` or its output, last touched at `newest_output`, changed.
pub(super) fn idle_days(project: &Path, newest_output: u64) -> Option<u32> {
    days_since(newest_source(project).max(newest_output))
}

fn days_since(time: u64) -> Option<u32> {
    const DAY: u64 = 86_400 * 10_000_000;
    let now = file_time(SystemTime::now()).filter(|_| time > 0)?;
    // A date in the future counts as today.
    u32::try_from(now.saturating_sub(time) / DAY).ok()
}

/// Newest modification times met on a walk, in the units of `Facts`, zero for
/// none. The whole output is read: missing one recent file would delete the
/// output of a program in daily use.
#[derive(Default)]
pub(crate) struct Witness {
    file: AtomicU64,
    compiled: AtomicU64,
    user_data: AtomicU64,
}

impl Witness {
    pub(crate) fn saw(&self, name: &[u16], modified: u64, is_in_save_folder: bool) {
        raise(&self.file, modified);
        let dot = name.iter().rposition(|unit| *unit == u16::from(b'.'));
        let extension = dot.map_or(&[][..], |dot| &name[dot + 1..]);
        if is_one_of(extension, COMPILED) {
            raise(&self.compiled, modified);
        } else if is_in_save_folder
            || (is_one_of(extension, USER_DATA) && !is_one_of(name, &["thumbs.db"]))
        {
            raise(&self.user_data, modified);
        }
    }
}

/// Reads first: most files are older, and the threads share the number.
fn raise(newest: &AtomicU64, time: u64) {
    // Some archives unpack files dated zero, which here means no file.
    let time = time.max(1);
    if newest.load(Ordering::Relaxed) < time {
        newest.fetch_max(time, Ordering::Relaxed);
    }
}

pub(crate) fn is_save_folder(name: &[u16]) -> bool {
    is_one_of(name, SAVE_FOLDERS)
}

/// Looks at a bounded part of the tree, breadth first, plus the two files Git
/// touches on commit and checkout.
fn newest_source(project: &Path) -> u64 {
    const MAX_ENTRIES: usize = 2000;
    const MAX_LEVELS: u32 = 4;
    let git = project.join(".git");
    let mut newest = [git.join("index"), git.join("HEAD")]
        .iter()
        .filter_map(|file| Some(std::fs::metadata(file).ok()?.last_write_time()))
        .max()
        .unwrap_or_default();
    let mut queue = VecDeque::from([(verbatim(project), 0)]);
    let mut seen = 0;
    while let Some((dir, level)) = queue.pop_front() {
        for entry in walk::list(&dir).unwrap_or_default() {
            seen += 1;
            if seen > MAX_ENTRIES {
                queue.clear();
                break;
            }
            if entry.facts.is_link() {
                continue;
            }
            if !entry.is_dir() {
                newest = newest.max(entry.facts.modified.max(1));
                continue;
            }
            let name = entry.name.to_string_lossy().to_lowercase();
            let is_source = !NEVER_ENTERED.contains(&name.as_str()) && !is_output_name(&name);
            if is_source && level < MAX_LEVELS {
                queue.push_back((dir.join(entry.name), level + 1));
            }
        }
    }
    newest
}
