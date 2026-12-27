//! Settings and history, as JSON in `%LOCALAPPDATA%\Novilune`.

use std::collections::BTreeSet;
use std::fs;
use std::io::ErrorKind;
use std::path::PathBuf;

use anyhow::Context;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::accessibility::Motion;
use crate::model::{Cost, Group, Item, ItemKey, Language};
use crate::paths::SystemPaths;

const SETTINGS: &str = "settings";
const HISTORY: &str = "history";
const HISTORY_LIMIT: usize = 200;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub language: Language,
    pub motion: Motion,
    /// Extra folders to look for projects in.
    pub project_roots: Vec<PathBuf>,
    /// Temp files touched more recently than this stay.
    pub temp_min_age_hours: u32,
    /// Projects touched more recently than this are not selected by default.
    pub project_idle_days: u32,
    /// Items the user unticked although they are recommended.
    pub opted_out: BTreeSet<ItemKey>,
    /// Items the user ticked although they are not recommended. Never holds a
    /// `Cost::Permanent` item: those are chosen every time.
    pub opted_in: BTreeSet<ItemKey>,
    /// Items the user asked never to clean.
    pub kept: BTreeSet<ItemKey>,
}

/// English, 24 hours, 14 days.
impl Default for Settings {
    fn default() -> Self {
        Self {
            language: Language::English,
            motion: Motion::default(),
            project_roots: Vec::new(),
            temp_min_age_hours: 24,
            project_idle_days: 14,
            opted_out: BTreeSet::new(),
            opted_in: BTreeSet::new(),
            kept: BTreeSet::new(),
        }
    }
}

impl Settings {
    /// Whether `item` starts selected. Nothing of an app that is open does.
    pub fn selects(&self, item: &Item) -> bool {
        self.wants(item) && !item.in_use
    }

    /// The user's last choice, or else the recommendation. Never a permanent or
    /// kept item.
    pub fn wants(&self, item: &Item) -> bool {
        if item.cost == Cost::Permanent
            || self.kept.contains(&item.key)
            || self.opted_out.contains(&item.key)
        {
            return false;
        }
        item.recommended || self.opted_in.contains(&item.key)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Run {
    pub finished_at_unix: u64,
    pub bytes: u64,
    pub files: u64,
    pub skipped: u64,
    pub by_group: Vec<(Group, u64)>,
}

pub struct Store {
    dir: PathBuf,
}

impl Store {
    pub fn open(paths: &SystemPaths) -> Self {
        Self { dir: paths.data_dir() }
    }

    /// Defaults when missing; an unreadable file is kept aside as `settings.bad.json`.
    pub fn settings(&self) -> Settings {
        self.read(SETTINGS).unwrap_or_default()
    }

    /// Atomic: write to a temporary file, then rename.
    pub fn save_settings(&self, settings: &Settings) -> anyhow::Result<()> {
        self.write(SETTINGS, settings)
    }

    /// Newest first.
    pub fn history(&self) -> Vec<Run> {
        self.read(HISTORY).unwrap_or_default()
    }

    pub fn record(&self, run: Run) -> anyhow::Result<()> {
        let mut history = self.history();
        history.insert(0, run);
        history.truncate(HISTORY_LIMIT);
        self.write(HISTORY, &history)
    }

    fn read<T: DeserializeOwned>(&self, name: &str) -> Option<T> {
        let path = self.dir.join(format!("{name}.json"));
        let parsed = match fs::read_to_string(&path) {
            Ok(json) => serde_json::from_str(&json).ok(),
            Err(error) if error.kind() == ErrorKind::InvalidData => None,
            Err(_) => return None,
        };
        if parsed.is_none() {
            let _ = fs::rename(&path, self.dir.join(format!("{name}.bad.json")));
        }
        parsed
    }

    fn write<T: Serialize>(&self, name: &str, value: &T) -> anyhow::Result<()> {
        let path = self.dir.join(format!("{name}.json"));
        // The process id keeps the app and the CLI from sharing a draft.
        let draft = self.dir.join(format!("{name}.{}.tmp", std::process::id()));
        let json = serde_json::to_string_pretty(value)?;
        let saved = fs::create_dir_all(&self.dir)
            .and_then(|()| fs::write(&draft, json))
            .and_then(|()| fs::rename(&draft, &path));
        saved.with_context(|| {
            format!(
                "Could not save \"{}\". Check that you can write to that folder",
                path.display()
            )
        })
    }
}
