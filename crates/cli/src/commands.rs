use std::path::{PathBuf, absolute};
use std::process::ExitCode;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, bail};
use novilune_core::clean::{Progress, clean};
use novilune_core::model::{
    Blocker, Cancel, Cost, Group, Item, ItemKey, Language, Measured, Tally, Text,
};
use novilune_core::paths::SystemPaths;
use novilune_core::store::{Run, Settings, Store};
use novilune_core::{catalog, disk, scan};

use crate::args::Filter;
use crate::report::{self, Removal, Report};

const NOT_CONFIRMED: u8 = 2;
const ALL_IN_USE: u8 = 3;

pub struct Session {
    paths: SystemPaths,
    store: Store,
    settings: Settings,
    report: Report,
    cancel: Cancel,
}

impl Session {
    pub fn open(language: Option<Language>, is_json: bool) -> anyhow::Result<Self> {
        let paths = SystemPaths::detect()?;
        let store = Store::open(&paths);
        let settings = store.settings();
        let report = Report { language: language.unwrap_or(settings.language), is_json };
        Ok(Self { paths, store, settings, report, cancel: Cancel::default() })
    }

    pub fn scan(&self, filter: &Filter) -> anyhow::Result<ExitCode> {
        let mut items = self.discover(filter);
        if !filter.only.is_empty() {
            items = named(items, &filter.only)?;
        }
        items.retain(|item| filter.groups.is_empty() || filter.groups.contains(&item.group));
        let measured = self.measure(items);
        self.report.scan(&measured, &self.settings)?;
        Ok(ExitCode::SUCCESS)
    }

    pub fn clean(&self, filter: &Filter, is_confirmed: bool) -> anyhow::Result<ExitCode> {
        let items = self.discover(filter);
        let chosen = if filter.only.is_empty() {
            items.into_iter().filter(|item| self.is_chosen(item, filter)).collect()
        } else {
            named(items, &filter.only)?
        };
        let measured = self.measure(chosen);
        // Items named one by one are refused aloud, and cleaned even while their
        // app is open; the rest are left for later.
        let is_ready =
            |item: &Item| !filter.only.is_empty() || (item.blocker.is_none() && !item.in_use);
        if !is_confirmed {
            self.report.preview(&measured, is_ready)?;
            return Ok(ExitCode::from(NOT_CONFIRMED));
        }

        let (ready, blocked): (Vec<Measured>, Vec<Measured>) =
            measured.into_iter().partition(|measured| is_ready(&measured.item));
        let removals = self.remove(ready);
        // First, because the history may fail to save and the files are gone.
        self.report.removed(&removals, &blocked)?;
        self.record(&removals)?;
        if removals.iter().any(|removal| removal.error.is_some()) {
            return Ok(ExitCode::FAILURE);
        }
        let is_running = |measured: &Measured| {
            measured.item.in_use || matches!(measured.item.blocker, Some(Blocker::Running(_)))
        };
        let total = total(&removals);
        let has_in_use = total.skipped > 0 || blocked.iter().any(is_running);
        if has_in_use && total.files == 0 && total.bytes == 0 {
            return Ok(ExitCode::from(ALL_IN_USE));
        }
        Ok(ExitCode::SUCCESS)
    }

    /// Leaves out the groups that `filter` cannot choose from: looking for
    /// projects reads whole drives.
    fn discover(&self, filter: &Filter) -> Vec<Item> {
        let is_wanted = |group: &Group| {
            let has_key = |key: &String| Group::of_key(key) == Some(*group);
            if filter.only.is_empty() {
                filter.groups.is_empty() || filter.groups.contains(group)
            } else {
                filter.only.iter().any(has_key)
            }
        };
        let groups: Vec<Group> = Group::ALL.into_iter().filter(is_wanted).collect();
        catalog::discover(&self.paths, &self.settings, &groups, &self.cancel)
    }

    fn is_chosen(&self, item: &Item, filter: &Filter) -> bool {
        let is_in_group = filter.groups.is_empty() || filter.groups.contains(&item.group);
        let is_offered = self.settings.wants(item)
            || (filter.everything
                && item.group != Group::Deep
                && item.cost != Cost::Permanent
                && !self.settings.opted_out.contains(&item.key)
                && !self.settings.kept.contains(&item.key));
        is_in_group && is_offered
    }

    fn measure(&self, items: Vec<Item>) -> Vec<Measured> {
        let measured = Mutex::new(Vec::new());
        scan::measure(&self.paths, items, &self.cancel, &|item| {
            if let Ok(mut measured) = measured.lock() {
                measured.push(item);
            }
        });
        let mut measured = measured.into_inner().unwrap_or_else(|poisoned| poisoned.into_inner());
        measured.sort_by(|a, b| {
            (a.item.group, report::bytes(b), &a.item.key).cmp(&(
                b.item.group,
                report::bytes(a),
                &b.item.key,
            ))
        });
        measured
    }

    fn remove(&self, chosen: Vec<Measured>) -> Vec<Removal> {
        let finished: Mutex<Vec<(ItemKey, Tally, Option<Text>)>> = Mutex::new(Vec::new());
        let items = chosen.iter().map(|measured| measured.item.clone()).collect();
        clean(&self.paths, items, &self.cancel, &|progress| {
            if let Progress::Finished { key, tally, error, .. } = progress
                && let Ok(mut finished) = finished.lock()
            {
                finished.push((key, tally, error));
            }
        });
        let finished = finished.into_inner().unwrap_or_else(|poisoned| poisoned.into_inner());
        chosen
            .into_iter()
            .filter_map(|measured| {
                let (_, tally, error) =
                    finished.iter().find(|(key, ..)| *key == measured.item.key)?;
                Some(Removal {
                    item: measured.item,
                    tally: *tally,
                    error: error.as_ref().map(|error| error.get(self.report.language).to_owned()),
                })
            })
            .collect()
    }

    fn record(&self, removals: &[Removal]) -> anyhow::Result<()> {
        let total = total(removals);
        if total.files == 0 && total.bytes == 0 {
            return Ok(());
        }
        let by_group = Group::ALL
            .into_iter()
            .map(|group| {
                let removals = removals.iter().filter(|removal| removal.item.group == group);
                (group, removals.map(|removal| removal.tally.bytes).sum())
            })
            .filter(|(_, bytes)| *bytes > 0)
            .collect();
        self.store.record(Run {
            finished_at_unix: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs(),
            bytes: total.bytes,
            files: total.files,
            skipped: total.skipped,
            by_group,
        })
    }

    pub fn map(&self, path: Option<PathBuf>) -> anyhow::Result<ExitCode> {
        let root = match path {
            Some(path) => absolute(&path)
                .with_context(|| format!("\"{}\" is not a valid path", path.display()))?,
            None => self.paths.system_drive.clone(),
        };
        if !root.is_dir() {
            bail!(
                "\"{}\" is not a folder. Pass a drive such as C:\\ or an existing folder",
                root.display()
            );
        }
        let node = disk::map(&root, &self.cancel, &|_| {}).context("The map was cancelled")?;
        self.report.map(&node)?;
        Ok(ExitCode::SUCCESS)
    }

    pub fn tips(&self) -> anyhow::Result<ExitCode> {
        self.report.tips(&disk::tips(&self.paths))?;
        Ok(ExitCode::SUCCESS)
    }

    pub fn history(&self) -> anyhow::Result<ExitCode> {
        self.report.history(&self.store.history())?;
        Ok(ExitCode::SUCCESS)
    }
}

fn total(removals: &[Removal]) -> Tally {
    let mut total = Tally::default();
    for removal in removals {
        total += removal.tally;
    }
    total
}

fn named(items: Vec<Item>, keys: &[String]) -> anyhow::Result<Vec<Item>> {
    let is_named = |item: &Item, key: &String| item.key.0.to_lowercase() == key.to_lowercase();
    if let Some(unknown) = keys.iter().find(|key| !items.iter().any(|item| is_named(item, key))) {
        bail!("No item has the key \"{unknown}\". Run novilune-cli scan to see the keys");
    }
    Ok(items.into_iter().filter(|item| keys.iter().any(|key| is_named(item, key))).collect())
}

pub fn blocker_text(blocker: &Blocker, language: Language) -> String {
    match (blocker, language) {
        (Blocker::NeedsAdmin, Language::English) => "needs administrator".to_owned(),
        (Blocker::NeedsAdmin, Language::Portuguese) => "exige administrador".to_owned(),
        (Blocker::RestartPending, Language::English) => "restart Windows first".to_owned(),
        (Blocker::RestartPending, Language::Portuguese) => "reinicie o Windows antes".to_owned(),
        (Blocker::Running(name), Language::English) => format!("{name} is running"),
        (Blocker::Running(name), Language::Portuguese) => format!("{name} está em execução"),
    }
}
