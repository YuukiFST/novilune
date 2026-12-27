//! The vocabulary shared by the engine, the app and the CLI.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Language {
    #[default]
    English,
    Portuguese,
}

/// A user-visible string in every language the app speaks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Text {
    pub en: String,
    pub pt: String,
}

impl Text {
    pub fn new(en: impl Into<String>, pt: impl Into<String>) -> Self {
        Self { en: en.into(), pt: pt.into() }
    }

    /// A proper name that reads the same everywhere.
    pub fn same(name: impl Into<String>) -> Self {
        let name = name.into();
        Self { en: name.clone(), pt: name }
    }

    pub fn get(&self, language: Language) -> &str {
        match language {
            Language::English => &self.en,
            Language::Portuguese => &self.pt,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Group {
    /// Temp folders, logs, dumps, update downloads.
    System,
    /// Browser and desktop app caches.
    Apps,
    /// Global caches of package managers and toolchains.
    Dev,
    /// Build output inside the user's projects.
    Projects,
    /// Large or irreversible items, never selected by default.
    Deep,
}

impl Group {
    pub const ALL: [Group; 5] =
        [Group::System, Group::Apps, Group::Dev, Group::Projects, Group::Deep];

    pub fn slug(self) -> &'static str {
        match self {
            Group::System => "system",
            Group::Apps => "apps",
            Group::Dev => "dev",
            Group::Projects => "projects",
            Group::Deep => "deep",
        }
    }

    /// The group of the item with this key, in any case.
    pub fn of_key(key: &str) -> Option<Self> {
        let prefix = key.split('/').next()?.to_lowercase();
        // The keys of projects say `project/rust/...`.
        let slug = if prefix == "project" { "projects" } else { &prefix };
        Self::ALL.into_iter().find(|group| group.slug() == slug)
    }
}

/// What the user pays for removing an item.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Cost {
    /// Nothing noticeable.
    None,
    /// The owner rebuilds it by itself: slower first launch or build.
    Rebuild,
    /// It has to be downloaded again.
    Download,
    /// It is gone for good (Recycle Bin, rollback of an update).
    Permanent,
}

/// One place an item removes files from.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Sweep {
    /// Everything inside the folder; the folder itself stays.
    Contents { dir: PathBuf, min_age: Option<Duration> },
    /// The folder (or file) itself.
    Tree { path: PathBuf },
    /// Files directly inside `dir` whose name matches.
    Files { dir: PathBuf, names: NamePattern },
}

impl Sweep {
    pub fn path(&self) -> &std::path::Path {
        match self {
            Sweep::Contents { dir, .. } | Sweep::Files { dir, .. } => dir,
            Sweep::Tree { path } => path,
        }
    }
}

/// Case-insensitive file name matcher.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum NamePattern {
    /// `prefix*suffix`, any of the pairs.
    Affixes(Vec<(String, String)>),
    /// `<anything><marker><digits>`, as in `trace.ndjson.12`.
    NumberedAfter(String),
}

impl NamePattern {
    pub fn matches(&self, name: &str) -> bool {
        let name = name.to_lowercase();
        match self {
            NamePattern::Affixes(pairs) => pairs.iter().any(|(prefix, suffix)| {
                name.len() >= prefix.len() + suffix.len()
                    && name.starts_with(&prefix.to_lowercase())
                    && name.ends_with(&suffix.to_lowercase())
            }),
            NamePattern::NumberedAfter(marker) => {
                let stem = name.trim_end_matches(|c: char| c.is_ascii_digit());
                stem.len() < name.len() && stem.ends_with(&marker.to_lowercase())
            }
        }
    }
}

/// Maintenance that only the owning tool can do.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Tool {
    PnpmStorePrune,
    /// `Dism /StartComponentCleanup /ResetBase`.
    ComponentStoreCleanup,
    /// `pnputil /delete-driver <inf>`, never with `/force`.
    RemoveDriver {
        inf: String,
    },
    /// Asks the shell to empty the Recycle Bin of one drive, e.g. `C:\`.
    EmptyRecycleBin {
        drive: PathBuf,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Sweep(Vec<Sweep>),
    Run(Tool),
}

/// Why an item cannot be cleaned right now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Blocker {
    NeedsAdmin,
    /// Display name of the process that is using it.
    Running(String),
    /// Windows finishes an update with these files on the next start.
    RestartPending,
}

/// Stable across runs: `apps/discord`, `project/rust/e:\dev\foo`.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ItemKey(pub String);

#[derive(Clone, Debug)]
pub struct Item {
    pub key: ItemKey,
    pub group: Group,
    pub name: Text,
    /// One short sentence: what it is and what happens after removing it.
    pub about: Text,
    pub cost: Cost,
    pub action: Action,
    pub blocker: Option<Blocker>,
    /// The app these files belong to is open. It can still be cleaned: what is
    /// locked stays.
    pub in_use: bool,
    /// Selected when the user has not said otherwise. Always false in `Deep`.
    pub recommended: bool,
    /// Present only in `Group::Projects`.
    pub artifact: Option<Artifact>,
}

impl Item {
    pub fn sweeps(&self) -> &[Sweep] {
        match &self.action {
            Action::Sweep(sweeps) => sweeps,
            Action::Run(_) => &[],
        }
    }
}

/// Build output found inside a project.
#[derive(Clone, Debug)]
pub struct Artifact {
    /// Folder that owns the output, e.g. `E:\dev\foo`.
    pub project: PathBuf,
    /// Rust, Node, Python, .NET, Unity...
    pub ecosystem: &'static str,
    /// Days since a file of the project or of its build output last changed.
    pub idle_days: Option<u32>,
    /// What each output held when it was found.
    pub(crate) sizes: Vec<(PathBuf, Tally)>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tally {
    pub bytes: u64,
    pub files: u64,
    /// Files in use or denied, left in place.
    pub skipped: u64,
}

impl std::ops::AddAssign for Tally {
    fn add_assign(&mut self, other: Self) {
        self.bytes += other.bytes;
        self.files += other.files;
        self.skipped += other.skipped;
    }
}

/// `tally` is `None` when the tool gives no cheap estimate.
#[derive(Clone, Debug)]
pub struct Measured {
    pub item: Item,
    pub tally: Option<Tally>,
}

/// Shared between the UI thread and a worker.
#[derive(Clone, Debug, Default)]
pub struct Cancel(Arc<AtomicBool>);

impl Cancel {
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}
