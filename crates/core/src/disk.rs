use std::ffi::OsString;
use std::fs;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::Command;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use anyhow::Context;
use rayon::prelude::*;

use crate::model::{Cancel, Text};
use crate::paths::{SystemPaths, verbatim};
use crate::{pool, walk, win};

#[derive(Clone, Copy, Debug)]
pub struct Space {
    pub free: u64,
    pub total: u64,
}

pub fn space(drive: &Path) -> anyhow::Result<Space> {
    let (free, total) = win::disk_space(drive).with_context(|| {
        format!(
            "Could not read the free space of {}. Check that the drive is connected",
            drive.display()
        )
    })?;
    Ok(Space { free, total })
}

/// One folder (or large file) and what it holds, children sorted by size.
#[derive(Clone, Debug)]
pub struct Node {
    pub name: String,
    pub bytes: u64,
    pub is_dir: bool,
    /// Children below the reporting threshold are folded into `other_bytes`.
    pub children: Vec<Node>,
    pub other_bytes: u64,
}

/// Levels of children kept below the root of a map.
const MAP_DEPTH: u32 = 8;
const SMALLEST_NODE: u64 = 1024 * 1024;
/// 0.05% of the parent.
const SMALLEST_SHARE: u64 = 2000;

/// Measures a whole tree without following links. `on_progress` receives the
/// running total of bytes, at most a few times per second. `None` if cancelled.
pub fn map(root: &Path, cancel: &Cancel, on_progress: &(dyn Fn(u64) + Sync)) -> Option<Node> {
    let mapper = Mapper {
        cancel,
        on_progress,
        total: AtomicU64::new(0),
        last_event: Mutex::new(Instant::now()),
    };
    let node = pool::run(|| mapper.folder(&verbatim(root), root.display().to_string(), 0));
    (!cancel.is_cancelled()).then_some(node)
}

struct Mapper<'a> {
    cancel: &'a Cancel,
    on_progress: &'a (dyn Fn(u64) + Sync),
    total: AtomicU64,
    last_event: Mutex<Instant>,
}

struct Listing {
    folders: Vec<OsString>,
    large_files: Vec<Node>,
    file_bytes: u64,
}

impl Mapper<'_> {
    fn folder(&self, path: &Path, name: String, depth: u32) -> Node {
        let mut node = Node { name, bytes: 0, is_dir: true, children: Vec::new(), other_bytes: 0 };
        if depth == MAP_DEPTH {
            node.bytes = self.bytes_below(path);
            node.other_bytes = node.bytes;
            return node;
        }
        let listing = self.list(path, true);
        let mut children: Vec<Node> = listing
            .folders
            .into_par_iter()
            .map(|name| {
                let shown = name.to_string_lossy().into_owned();
                self.folder(&path.join(name), shown, depth + 1)
            })
            .collect();
        node.bytes = listing.file_bytes + children.iter().map(|child| child.bytes).sum::<u64>();
        children.extend(listing.large_files);
        let threshold = SMALLEST_NODE.max(node.bytes / SMALLEST_SHARE);
        children.retain(|child| child.bytes >= threshold);
        children.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.name.cmp(&b.name)));
        children.shrink_to_fit();
        node.other_bytes = node.bytes - children.iter().map(|child| child.bytes).sum::<u64>();
        node.children = children;
        node
    }

    fn bytes_below(&self, path: &Path) -> u64 {
        let listing = self.list(path, false);
        let below: u64 =
            listing.folders.into_par_iter().map(|name| self.bytes_below(&path.join(name))).sum();
        listing.file_bytes + below
    }

    fn list(&self, path: &Path, keep_large_files: bool) -> Listing {
        let mut listing = Listing { folders: Vec::new(), large_files: Vec::new(), file_bytes: 0 };
        if self.cancel.is_cancelled() {
            return listing;
        }
        let Ok(entries) = fs::read_dir(path) else {
            return listing;
        };
        for entry in entries.flatten() {
            let Ok(metadata) = entry.metadata() else {
                continue;
            };
            if metadata.is_dir() {
                listing.folders.push(entry.file_name());
                continue;
            }
            if metadata.is_symlink() {
                continue;
            }
            let bytes = walk::local_bytes(&metadata);
            listing.file_bytes += bytes;
            if keep_large_files && bytes >= SMALLEST_NODE {
                listing.large_files.push(Node {
                    name: entry.file_name().to_string_lossy().into_owned(),
                    bytes,
                    is_dir: false,
                    children: Vec::new(),
                    other_bytes: 0,
                });
            }
        }
        self.advance(listing.file_bytes);
        listing
    }

    fn advance(&self, bytes: u64) {
        const INTERVAL: Duration = Duration::from_millis(100);
        let total = self.total.fetch_add(bytes, Ordering::Relaxed) + bytes;
        let Ok(mut last_event) = self.last_event.try_lock() else {
            return;
        };
        if last_event.elapsed() >= INTERVAL {
            *last_event = Instant::now();
            (self.on_progress)(total);
        }
    }
}

/// Something worth doing by hand that Novilune never does by itself
/// (oversized page file, hibernation file, duplicate Rust toolchains).
#[derive(Clone, Debug)]
pub struct Tip {
    pub title: Text,
    pub how: Text,
    pub bytes: u64,
    /// Command to copy, when there is one.
    pub command: Option<String>,
}

pub fn tips(paths: &SystemPaths) -> Vec<Tip> {
    crate::tips::collect(paths)
}

/// Shows the path selected in Explorer.
pub fn reveal(path: &Path) -> anyhow::Result<()> {
    let windows = win::windows_folder()
        .context("Windows did not say where its folder is. Restart it and try again")?;
    // Explorer parses its own command line, so the quotes go inside the switch.
    Command::new(windows.join("explorer.exe"))
        .current_dir(windows.join("System32"))
        .raw_arg(format!("/select,\"{}\"", path.display()))
        .spawn()
        .context("Explorer did not open. Restart Windows Explorer and try again")?;
    Ok(())
}
