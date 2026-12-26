//! The one recursive walk behind both measuring and removing.

use std::collections::HashMap;
use std::fs::{self, Metadata};
use std::io;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::SystemTime;

use rayon::prelude::*;

use crate::handle::{self, Held, Purpose};
use crate::model::{Cancel, Tally};
use crate::paths::{fold, is_below};

const ATTRIBUTE_DIRECTORY: u32 = 0x10;
const ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
/// Cloud files that are not on this disk.
const ATTRIBUTE_OFFLINE: u32 = 0x1000;
const ATTRIBUTE_RECALL_ON_DATA_ACCESS: u32 = 0x0040_0000;

/// Junctions, symbolic links and mount points alike.
pub(crate) fn is_link(metadata: &Metadata) -> bool {
    metadata.file_attributes() & ATTRIBUTE_REPARSE_POINT != 0
}

/// Bytes the file takes from this disk, as far as a directory listing tells.
pub(crate) fn local_bytes(metadata: &Metadata) -> u64 {
    if metadata.file_attributes() & (ATTRIBUTE_OFFLINE | ATTRIBUTE_RECALL_ON_DATA_ACCESS) != 0 {
        return 0;
    }
    metadata.len()
}

/// Real folders directly inside `dir`, links left out.
pub(crate) fn subfolders(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = list(dir) else {
        return Vec::new();
    };
    entries
        .into_iter()
        .filter(|entry| entry.is_dir() && !entry.is_link())
        .map(|entry| entry.path)
        .collect()
}

pub(crate) struct Entry {
    pub path: PathBuf,
    pub metadata: Metadata,
}

impl Entry {
    pub(crate) fn read(path: PathBuf) -> io::Result<Self> {
        let metadata = fs::symlink_metadata(&path)?;
        Ok(Self { path, metadata })
    }

    pub(crate) fn is_dir(&self) -> bool {
        self.metadata.file_attributes() & ATTRIBUTE_DIRECTORY != 0
    }

    pub(crate) fn is_link(&self) -> bool {
        is_link(&self.metadata)
    }
}

/// Extracting or copying keeps an old modification time but sets a new
/// creation time, so both count.
fn is_newer_than(metadata: &Metadata, limit: SystemTime) -> bool {
    [metadata.modified(), metadata.created()]
        .into_iter()
        .any(|time| time.is_ok_and(|time| time > limit))
}

/// Folder listing with the metadata Windows returns along with the names.
pub(crate) fn list(dir: &Path) -> io::Result<Vec<Entry>> {
    let entries = fs::read_dir(dir)?;
    Ok(entries
        .filter_map(|entry| {
            let entry = entry.ok()?;
            let metadata = entry.metadata().ok()?;
            Some(Entry { path: entry.path(), metadata })
        })
        .collect())
}

pub(crate) enum Mode<'a> {
    Measure,
    /// Called with the size of each removed file.
    Remove(&'a (dyn Fn(u64) + Sync)),
}

pub(crate) struct Walker<'a> {
    pub cancel: &'a Cancel,
    pub mode: Mode<'a>,
    /// Entries touched after this moment stay.
    pub untouched_since: Option<SystemTime>,
    /// Folded paths that stay, with everything in them.
    pub keep: Vec<String>,
    /// Folded real path the guard approved. Nothing outside it is removed.
    pub boundary: String,
    /// Names met so far of each file that has several.
    names_met: Mutex<HashMap<(u32, u64), u32>>,
}

const LARGE_FILE: u64 = 1024 * 1024;
const SKIPPED: Tally = Tally { bytes: 0, files: 0, skipped: 1 };

fn sum(mut left: Tally, right: Tally) -> Tally {
    left += right;
    left
}

impl<'a> Walker<'a> {
    pub(crate) fn new(cancel: &'a Cancel, mode: Mode<'a>) -> Self {
        Self {
            cancel,
            mode,
            untouched_since: None,
            keep: Vec::new(),
            boundary: String::new(),
            names_met: Mutex::default(),
        }
    }

    /// Everything inside `dir`, which itself stays. `dir` is verbatim.
    pub(crate) fn contents(&self, dir: &Path) -> Tally {
        if matches!(self.mode, Mode::Measure) {
            return self.children(dir);
        }
        let Ok(_held) = self.hold_folder(dir, Purpose::EmptyFolder) else {
            return SKIPPED;
        };
        self.children(dir)
    }

    /// `entry` and everything inside it.
    pub(crate) fn tree(&self, entry: &Entry) -> Tally {
        if !entry.is_dir() || entry.is_link() {
            return self.leaf(entry, &mut None);
        }
        self.folder(entry)
    }

    fn folder(&self, entry: &Entry) -> Tally {
        if self.cancel.is_cancelled() {
            return Tally::default();
        }
        if matches!(self.mode, Mode::Measure) {
            return self.children(&entry.path);
        }
        // A program that works in the folder may allow emptying it but not
        // removing it.
        let held = self
            .hold_folder(&entry.path, Purpose::RemoveFolder)
            .or_else(|_| self.hold_folder(&entry.path, Purpose::EmptyFolder));
        let held = match held {
            Ok(held) => held,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Tally::default(),
            Err(_) => return SKIPPED,
        };
        let mut tally = self.children(&entry.path);
        if self.cancel.is_cancelled() || self.is_recent(&entry.metadata) {
            return tally;
        }
        // Fails, as it should, when something inside had to stay.
        if held.remove().is_err() && list(&entry.path).is_ok_and(|rest| rest.is_empty()) {
            tally += SKIPPED;
        }
        tally
    }

    /// Keeps other programs from swapping `dir` for a link meanwhile.
    fn hold_folder(&self, dir: &Path, purpose: Purpose) -> io::Result<Held> {
        let held = Held::open_within(dir, purpose, &self.boundary)?;
        if handle::leads_elsewhere(&held)? {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        Ok(held)
    }

    fn children(&self, dir: &Path) -> Tally {
        let Ok(entries) = list(dir) else {
            return SKIPPED;
        };
        let mut tally = Tally::default();
        let mut folders = Vec::new();
        let mut has_linked_files = None;
        for entry in entries {
            if self.cancel.is_cancelled() {
                return tally;
            }
            if self.is_kept(&entry.path) {
                continue;
            }
            if entry.is_dir() && !entry.is_link() {
                folders.push(entry);
            } else {
                tally += self.leaf(&entry, &mut has_linked_files);
            }
        }
        let below =
            folders.par_iter().map(|folder| self.folder(folder)).reduce(Tally::default, sum);
        sum(tally, below)
    }

    /// A file, or a link that is removed without being followed.
    fn leaf(&self, entry: &Entry, has_linked_files: &mut Option<bool>) -> Tally {
        if self.is_recent(&entry.metadata) {
            return Tally::default();
        }
        let Mode::Remove(on_removed) = self.mode else {
            let bytes = self.bytes_to_free(entry, has_linked_files);
            return Tally { bytes, files: 1, skipped: 0 };
        };
        match self.remove_leaf(&entry.path) {
            Ok(Some(bytes)) => {
                on_removed(bytes);
                Tally { bytes, files: 1, skipped: 0 }
            }
            Ok(None) => Tally::default(),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Tally::default(),
            Err(_) => SKIPPED,
        }
    }

    /// Bytes freed, or `None` when the file was touched since it was listed.
    fn remove_leaf(&self, path: &Path) -> io::Result<Option<u64>> {
        let held = Held::open_within(path, Purpose::RemoveLeaf, &self.boundary)?;
        let metadata = held.metadata()?;
        if self.is_recent(&metadata) {
            return Ok(None);
        }
        // The last name to go is the one that frees the space.
        let frees_nothing = is_link(&metadata) || held.has_other_names();
        held.remove()?;
        Ok(Some(if frees_nothing { 0 } else { local_bytes(&metadata) }))
    }

    /// A file with several names counts once, when all of them are in here.
    /// Opening every file to ask makes a scan several times slower. Package
    /// managers link whole folders, so the first file answers for the small
    /// ones beside it; removing asks each file.
    fn bytes_to_free(&self, entry: &Entry, has_linked_files: &mut Option<bool>) -> u64 {
        let bytes = if entry.is_link() { 0 } else { local_bytes(&entry.metadata) };
        if bytes == 0 || (bytes < LARGE_FILE && *has_linked_files == Some(false)) {
            return bytes;
        }
        let Ok(links) = handle::links_of(&entry.path) else {
            return bytes;
        };
        has_linked_files.get_or_insert(links.count > 1);
        if links.count <= 1 {
            return bytes;
        }
        let mut names_met = self.names_met.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let met = names_met.entry(links.file_id).or_default();
        *met += 1;
        if *met == links.count { bytes } else { 0 }
    }

    fn is_recent(&self, metadata: &Metadata) -> bool {
        self.untouched_since.is_some_and(|limit| is_newer_than(metadata, limit))
    }

    fn is_kept(&self, path: &Path) -> bool {
        if self.keep.is_empty() {
            return false;
        }
        let path = fold(path);
        self.keep.iter().any(|kept| *kept == path || is_below(&path, kept))
    }
}
