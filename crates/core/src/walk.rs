//! The one recursive walk behind both measuring and removing.

use std::collections::HashMap;
use std::ffi::OsString;
use std::fs::Metadata;
use std::io;
use std::os::windows::ffi::OsStringExt;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, SystemTime};

use rayon::prelude::*;

use crate::folder::{self, Facts};
use crate::handle::{Held, Identity, Opened, Purpose};
use crate::model::{Cancel, Tally};
use crate::paths::{SANDBOX_VARIABLE, fold, is_below, verbatim};
use crate::projects::activity::{self, Witness};

pub(crate) const ATTRIBUTE_DIRECTORY: u32 = 0x10;
pub(crate) const ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
/// These may take less space than their size.
const ATTRIBUTE_SPARSE: u32 = 0x200;
const ATTRIBUTE_COMPRESSED: u32 = 0x800;
/// Cloud files that are not on this disk.
const ATTRIBUTE_OFFLINE: u32 = 0x1000;
const ATTRIBUTE_RECALL_ON_DATA_ACCESS: u32 = 0x0040_0000;

/// Junctions, symbolic links and mount points alike.
pub(crate) fn is_link(metadata: &Metadata) -> bool {
    metadata.file_attributes() & ATTRIBUTE_REPARSE_POINT != 0
}

/// Bytes the file takes from this disk, as far as a directory listing tells.
pub(crate) fn local_bytes(facts: Facts) -> u64 {
    // The files of a sandbox are holes that stand for real ones.
    static IS_SANDBOX: LazyLock<bool> =
        LazyLock::new(|| std::env::var_os(SANDBOX_VARIABLE).is_some());
    if facts.attributes & (ATTRIBUTE_OFFLINE | ATTRIBUTE_RECALL_ON_DATA_ACCESS) != 0 {
        return 0;
    }
    if facts.attributes & (ATTRIBUTE_SPARSE | ATTRIBUTE_COMPRESSED) != 0 && !*IS_SANDBOX {
        return facts.allocated;
    }
    facts.size
}

/// Real folders directly inside `dir`, links left out.
pub(crate) fn subfolders(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = list(dir) else {
        return Vec::new();
    };
    entries.into_iter().filter(Entry::is_real_dir).map(|entry| dir.join(entry.name)).collect()
}

pub(crate) struct Entry {
    pub name: OsString,
    pub facts: Facts,
}

impl Entry {
    pub(crate) fn is_dir(&self) -> bool {
        self.facts.is_dir()
    }

    pub(crate) fn is_real_dir(&self) -> bool {
        self.facts.is_dir() && !self.facts.is_link()
    }
}

/// Everything in `dir`, which may be a link to another folder.
pub(crate) fn list(dir: &Path) -> io::Result<Vec<Entry>> {
    let mut entries = Vec::new();
    let listed = Opened::open_target(&verbatim(dir))?.visit(|name, facts| {
        entries.push(Entry { name: OsString::from_wide(name), facts });
    });
    // What was listed before an error still counts.
    if entries.is_empty() { listed.map(|()| entries) } else { Ok(entries) }
}

pub(crate) enum Mode<'a> {
    Measure,
    /// Called with the size of each removed file.
    Remove(&'a (dyn Fn(u64) + Sync)),
}

pub(crate) struct Walker<'a> {
    pub cancel: &'a Cancel,
    pub mode: Mode<'a>,
    /// Entries touched after this moment stay. In the units of [`Facts`].
    untouched_since: Option<u64>,
    /// Folded paths that stay, with everything in them.
    pub keep: Vec<String>,
    /// Folded real path the guard approved. Nothing outside it is removed.
    pub boundary: String,
    /// Names met so far of each file that has several.
    names_met: Mutex<HashMap<u64, u32>>,
    /// Told about every file met while measuring.
    pub witness: Option<&'a Witness>,
}

struct Found {
    name: Box<[u16]>,
    facts: Facts,
}

/// A folder on the way down, with its folded path when something must stay.
struct Place {
    folder: Opened,
    path: Option<String>,
    /// Holds what the user saved, as far as its name or one above it tells.
    is_save_folder: bool,
}

/// Enough that handing them to another thread costs nothing beside the work.
const FILES_PER_TASK: usize = 256;
const LARGE_FILE: u64 = 1024 * 1024;
const SKIPPED: Tally = Tally { bytes: 0, files: 0, skipped: 1 };

fn sum(mut left: Tally, right: Tally) -> Tally {
    left += right;
    left
}

fn is_gone(error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::NotFound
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
            witness: None,
        }
    }

    /// Only what was not touched in the last `age` goes. `false` when nothing
    /// can be that old.
    pub(crate) fn spare_newer_than(&mut self, age: Duration) -> bool {
        self.untouched_since = SystemTime::now().checked_sub(age).and_then(file_time);
        self.untouched_since.is_some()
    }

    /// Everything inside `dir`, which itself stays. `dir` is verbatim.
    pub(crate) fn contents(&self, dir: &Path) -> Tally {
        self.open_root(dir, Purpose::EmptyFolder).map_or(SKIPPED, |place| self.children(&place))
    }

    /// The entry at `path`, which is verbatim, and everything inside it.
    pub(crate) fn tree(&self, path: &Path) -> Tally {
        match self.whole(path) {
            Ok(tally) => tally,
            Err(error) if is_gone(&error) => Tally::default(),
            Err(_) => SKIPPED,
        }
    }

    fn whole(&self, path: &Path) -> io::Result<Tally> {
        let facts = Opened::open(path, Purpose::Look)?.identity()?.facts;
        if facts.is_dir() && !facts.is_link() {
            let place = self
                .open_root(path, Purpose::RemoveFolder)
                .or_else(|_| self.open_root(path, Purpose::EmptyFolder))?;
            return Ok(self.folder(&place, facts));
        }
        if self.is_recent(facts) {
            return Ok(Tally::default());
        }
        let Mode::Remove(on_removed) = self.mode else {
            let file = Opened::open(path, Purpose::Look)?;
            let bytes = self.bytes_once(&file.identity()?);
            return Ok(Tally { bytes, files: 1, skipped: 0 });
        };
        let held = Held::open_within(path, Purpose::RemoveLeaf, &self.boundary)?;
        self.remove_leaf(&held.opened, on_removed)
    }

    /// Where the walk starts is the one place checked against the boundary:
    /// everything else is opened from a folder already held.
    fn open_root(&self, dir: &Path, purpose: Purpose) -> io::Result<Place> {
        let folder = match self.mode {
            Mode::Measure => Opened::open(dir, Purpose::ListFolder)?,
            Mode::Remove(_) => {
                let folder = Held::open_within(dir, purpose, &self.boundary)?.opened;
                ensure_real_folder(&folder)?;
                folder
            }
        };
        let path = (!self.keep.is_empty()).then(|| fold(dir));
        Ok(Place { folder, path, is_save_folder: false })
    }

    /// The subfolder `found` of `place`. While it is held to be removed, no
    /// program can rename it or any folder above it.
    fn enter(&self, place: &Place, found: &Found) -> io::Result<Place> {
        let open = |purpose| place.folder.entry(&found.name, purpose);
        let folder = match self.mode {
            Mode::Measure => open(Purpose::ListFolder)?,
            // A program that works in the folder may allow emptying it but not
            // removing it.
            Mode::Remove(_) => {
                let folder = open(Purpose::RemoveFolder).or_else(|_| open(Purpose::EmptyFolder))?;
                ensure_real_folder(&folder)?;
                folder
            }
        };
        let is_save_folder = self.witness.is_some()
            && (place.is_save_folder || activity::is_save_folder(&found.name));
        Ok(Place { folder, path: place.path_of(&found.name), is_save_folder })
    }

    fn folder(&self, place: &Place, facts: Facts) -> Tally {
        let mut tally = self.children(place);
        let is_measuring = matches!(self.mode, Mode::Measure);
        if is_measuring || self.cancel.is_cancelled() || self.is_recent(facts) {
            return tally;
        }
        // Fails, as it should, when something inside had to stay.
        if place.folder.remove().is_err() && is_empty(&place.folder) {
            tally += SKIPPED;
        }
        tally
    }

    fn children(&self, place: &Place) -> Tally {
        if self.cancel.is_cancelled() {
            return Tally::default();
        }
        let (mut files, mut folders) = (Vec::new(), Vec::new());
        let listed = place.folder.visit(|name, facts| {
            if place.path_of(name).is_some_and(|path| self.is_kept(&path)) {
                return;
            }
            let is_folder = facts.is_dir() && !facts.is_link();
            // Here, so that what was listed before an error still counts.
            if let Some(witness) = self.witness
                && !facts.is_dir()
                && !facts.is_link()
            {
                witness.saw(name, facts.modified, place.is_save_folder);
            }
            let group = if is_folder { &mut folders } else { &mut files };
            group.push(Found { name: name.into(), facts });
        });
        if listed.is_err() {
            return SKIPPED;
        }
        let tally = files
            .par_chunks(FILES_PER_TASK)
            .map(|files| self.leaves(place, files))
            .reduce(Tally::default, sum);
        // Not kept while everything below is walked.
        drop(files);
        let below = folders
            .par_iter()
            .map(|found| match self.enter(place, found) {
                Ok(subfolder) => self.folder(&subfolder, found.facts),
                Err(error) if is_gone(&error) => Tally::default(),
                Err(_) => SKIPPED,
            })
            .reduce(Tally::default, sum);
        sum(tally, below)
    }

    fn leaves(&self, place: &Place, files: &[Found]) -> Tally {
        let mut tally = Tally::default();
        let mut has_linked_files = None;
        for file in files {
            if self.cancel.is_cancelled() {
                break;
            }
            tally += self.leaf(place, file, &mut has_linked_files);
        }
        tally
    }

    /// A file, or a link that is removed without being followed.
    fn leaf(&self, place: &Place, found: &Found, has_linked_files: &mut Option<bool>) -> Tally {
        if self.is_recent(found.facts) {
            return Tally::default();
        }
        let Mode::Remove(on_removed) = self.mode else {
            let bytes = self.bytes_to_free(place, found, has_linked_files);
            return Tally { bytes, files: 1, skipped: 0 };
        };
        let removed = place
            .folder
            .entry(&found.name, Purpose::RemoveLeaf)
            .and_then(|file| self.remove_leaf(&file, on_removed));
        match removed {
            Ok(tally) => tally,
            Err(error) if is_gone(&error) => Tally::default(),
            Err(_) => SKIPPED,
        }
    }

    /// Nothing when the file was touched since it was listed.
    fn remove_leaf(&self, file: &Opened, on_removed: &(dyn Fn(u64) + Sync)) -> io::Result<Tally> {
        let Identity { facts, links, .. } = file.identity()?;
        if self.is_recent(facts) {
            return Ok(Tally::default());
        }
        file.remove()?;
        // The last name to go is the one that frees the space.
        let frees_nothing = facts.is_link() || links > 1;
        let bytes = if frees_nothing { 0 } else { local_bytes(facts) };
        on_removed(bytes);
        Ok(Tally { bytes, files: 1, skipped: 0 })
    }

    /// Opening every file to ask for its names makes a scan several times
    /// slower. Package managers link whole folders, so the first file answers
    /// for the small ones beside it; removing asks each file.
    fn bytes_to_free(
        &self,
        place: &Place,
        found: &Found,
        has_linked_files: &mut Option<bool>,
    ) -> u64 {
        let facts = found.facts;
        let bytes = if facts.is_link() { 0 } else { local_bytes(facts) };
        if bytes == 0 || (bytes < LARGE_FILE && *has_linked_files == Some(false)) {
            return bytes;
        }
        let Ok((links, file_id)) = place.folder.names_of(&found.name) else {
            return bytes;
        };
        has_linked_files.get_or_insert(links > 1);
        self.bytes_once(&Identity { facts, links, file_id })
    }

    /// A file with several names counts once, when all of them are in here.
    fn bytes_once(&self, file: &Identity) -> u64 {
        if file.facts.is_link() {
            return 0;
        }
        let bytes = local_bytes(file.facts);
        if file.links <= 1 {
            return bytes;
        }
        let mut names_met = self.names_met.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let met = names_met.entry(file.file_id).or_default();
        *met += 1;
        if *met == file.links { bytes } else { 0 }
    }

    /// Extracting or copying keeps an old modification time but sets a new
    /// creation time, so both count.
    fn is_recent(&self, facts: Facts) -> bool {
        self.untouched_since.is_some_and(|limit| facts.modified.max(facts.created) > limit)
    }

    fn is_kept(&self, path: &str) -> bool {
        self.keep.iter().any(|kept| kept == path || is_below(path, kept))
    }
}

impl Place {
    fn path_of(&self, name: &[u16]) -> Option<String> {
        let path = self.path.as_ref()?;
        Some(format!("{path}\\{}", folder::text(name).to_lowercase()))
    }
}

/// A folder that is, itself, not a link to another.
fn ensure_real_folder(folder: &Opened) -> io::Result<()> {
    let facts = folder.identity()?.facts;
    if facts.is_dir() && !facts.is_link() {
        return Ok(());
    }
    Err(io::ErrorKind::PermissionDenied.into())
}

fn is_empty(folder: &Opened) -> bool {
    let mut is_empty = true;
    folder.visit(|_, _| is_empty = false).is_ok() && is_empty
}

/// In the 100 ns units Windows counts since 1601.
pub(crate) fn file_time(time: SystemTime) -> Option<u64> {
    const UNIX_EPOCH_IN_WINDOWS: u64 = 116_444_736_000_000_000;
    let since_epoch = time.duration_since(SystemTime::UNIX_EPOCH).ok()?;
    let ticks = u64::try_from(since_epoch.as_nanos() / 100).ok()?;
    ticks.checked_add(UNIX_EPOCH_IN_WINDOWS)
}
