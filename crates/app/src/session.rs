//! What was found, what is selected and what is being removed. Views read it;
//! the engine runs on worker threads and reports back in batches.

use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use gpui::Context;
use novilune_core::catalog;
use novilune_core::clean::{Progress, clean};
use novilune_core::disk::{self, Space};
use novilune_core::model::{
    Action, Blocker, Cancel, Cost, Group, Item, ItemKey, Language, Measured, Tally,
};
use novilune_core::paths::SystemPaths;
use novilune_core::store::{Run, Settings, Store};

use crate::row::{Mark, Row, RowState, Totals};

const BATCH: Duration = Duration::from_millis(33);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Scanning,
    Ready,
    Cleaning,
    Done,
}

pub struct Session {
    pub paths: SystemPaths,
    pub settings: Settings,
    pub stage: Stage,
    pub rows: Vec<Row>,
    pub freed: Tally,
    /// Size of the selection the current or last cleaning started with.
    pub planned: u64,
    pub failures: usize,
    pub took: Duration,
    pub space: Option<Space>,
    pub history: Vec<Run>,
    /// Shown until the next action: what failed and what to do about it.
    pub notice: Option<String>,
    /// When the list on screen was last built, for its entrance.
    pub listed_at: Instant,
    store: Store,
    cancel: Cancel,
    generation: u64,
}

impl Session {
    pub fn new(paths: SystemPaths, cx: &mut Context<Self>) -> Self {
        let store = Store::open(&paths);
        let mut session = Self {
            settings: store.settings(),
            history: store.history(),
            space: disk::space(&paths.system_drive).ok(),
            paths,
            stage: Stage::Scanning,
            rows: Vec::new(),
            freed: Tally::default(),
            planned: 0,
            failures: 0,
            took: Duration::ZERO,
            notice: None,
            listed_at: Instant::now(),
            store,
            cancel: Cancel::default(),
            generation: 0,
        };
        cx.set_reduce_motion(session.settings.motion.is_reduced());
        session.scan(cx);
        session
    }

    pub fn language(&self) -> Language {
        self.settings.language
    }

    pub fn tr<'a>(&self, en: &'a str, pt: &'a str) -> &'a str {
        match self.language() {
            Language::English => en,
            Language::Portuguese => pt,
        }
    }

    pub fn busy(&self) -> bool {
        matches!(self.stage, Stage::Scanning | Stage::Cleaning)
    }

    pub fn totals(&self, group: Option<Group>) -> Totals {
        let mut totals = Totals::default();
        for row in &self.rows {
            if group.is_some_and(|group| group != row.item.group) {
                continue;
            }
            totals.items += 1;
            totals.found += row.bytes();
            totals.selectable_items += row.selectable() as usize;
            if row.picked() {
                totals.selected += row.bytes();
                totals.selected_items += 1;
            }
        }
        totals
    }

    /// Share of the junk that is still there: the lit part of the moon.
    pub fn lit_share(&self) -> f32 {
        let totals = self.totals(None);
        match self.stage {
            Stage::Scanning | Stage::Ready => share(totals.selected, totals.found),
            Stage::Cleaning | Stage::Done => {
                let left = self.planned.saturating_sub(self.freed.bytes);
                share(left, self.planned) * share(self.planned, totals.found)
            }
        }
    }

    /// Nothing worth removing is left, or the last cleaning took nearly all of it.
    pub fn spotless(&self) -> bool {
        match self.stage {
            Stage::Ready => self.totals(None).found == 0,
            Stage::Done => share(self.freed.bytes, self.planned) > 0.9,
            Stage::Scanning | Stage::Cleaning => false,
        }
    }

    /// Size of the largest item of a group; the brightest row.
    pub fn largest_in(&self, group: Group) -> u64 {
        let rows = self.rows.iter().filter(|row| row.item.group == group);
        rows.map(Row::bytes).max().unwrap_or(0)
    }

    /// Part of the selection that sits on the Windows drive.
    pub fn selected_on_system_drive(&self) -> u64 {
        let on_drive = |row: &&Row| match &row.item.action {
            Action::Sweep(sweeps) => {
                sweeps.iter().any(|sweep| sweep.path().starts_with(&self.paths.system_drive))
            }
            Action::Run(_) => true,
        };
        self.rows.iter().filter(|row| row.picked()).filter(on_drive).map(Row::bytes).sum()
    }

    /// Bytes behind the administrator prompt.
    pub fn locked_bytes(&self) -> u64 {
        self.rows
            .iter()
            .filter(|row| row.item.blocker == Some(Blocker::NeedsAdmin))
            .map(Row::bytes)
            .sum()
    }

    pub fn permanent_picks(&self, group: Option<Group>) -> Vec<&Row> {
        self.rows
            .iter()
            .filter(|row| row.picked() && row.item.cost == Cost::Permanent)
            .filter(|row| group.is_none_or(|group| group == row.item.group))
            .collect()
    }

    pub fn scan(&mut self, cx: &mut Context<Self>) {
        if self.stage == Stage::Cleaning {
            return;
        }
        let generation = self.begin(Stage::Scanning);
        self.rows.clear();
        self.freed = Tally::default();
        self.failures = 0;
        self.space = disk::space(&self.paths.system_drive).ok();

        let (paths, settings, cancel) =
            (self.paths.clone(), self.settings.clone(), self.cancel.clone());
        let events = spawn_worker(move |events: Sender<Measured>| {
            catalog::scan(&paths, &settings, &cancel, &|measured| {
                events.send(measured).ok();
            });
        });
        self.follow(events, generation, cx, Self::add_measured, |this, _| {
            this.stage = Stage::Ready;
        });
    }

    /// Removes the selection, or only the part of it in `group`.
    pub fn clean(&mut self, group: Option<Group>, cx: &mut Context<Self>) {
        if self.busy() {
            return;
        }
        let items: Vec<Item> = self
            .rows
            .iter()
            .filter(|row| row.picked() && group.is_none_or(|group| group == row.item.group))
            .map(|row| row.item.clone())
            .collect();
        if items.is_empty() {
            return;
        }
        self.planned = self.totals(group).selected;
        let generation = self.begin(Stage::Cleaning);
        self.freed = Tally::default();
        self.failures = 0;
        let started = Instant::now();

        let (paths, cancel) = (self.paths.clone(), self.cancel.clone());
        let events = spawn_worker(move |events: Sender<Progress>| {
            clean(&paths, items, &cancel, &|progress| {
                events.send(progress).ok();
            });
        });
        self.follow(events, generation, cx, Self::add_progress, move |this, _| {
            this.took = started.elapsed();
            this.finish_cleaning();
        });
    }

    pub fn stop(&mut self) {
        self.cancel.cancel();
    }

    pub fn toggle(&mut self, index: usize, cx: &mut Context<Self>) {
        let selected = !self.rows[index].selected;
        self.select(&[index], selected, cx);
    }

    /// Ticks everything reachable in the group, or clears it when all of it is ticked.
    pub fn toggle_group(&mut self, group: Group, cx: &mut Context<Self>) {
        let selected = self.totals(Some(group)).mark() != Mark::All;
        let indices: Vec<usize> =
            (0..self.rows.len()).filter(|&index| self.rows[index].item.group == group).collect();
        self.select(&indices, selected, cx);
    }

    pub fn select(&mut self, indices: &[usize], selected: bool, cx: &mut Context<Self>) {
        if self.stage == Stage::Cleaning {
            return;
        }
        for &index in indices {
            let row = &mut self.rows[index];
            if !row.selectable() {
                continue;
            }
            row.selected = selected;
            let key = &row.item.key;
            self.settings.opted_in.remove(key);
            self.settings.opted_out.remove(key);
            // Permanent items are chosen every time, never remembered.
            if selected && !row.item.recommended && row.item.cost != Cost::Permanent {
                self.settings.opted_in.insert(key.clone());
            }
            if !selected && row.item.recommended {
                self.settings.opted_out.insert(key.clone());
            }
        }
        self.save_settings();
        cx.notify();
    }

    pub fn select_recommended(&mut self, cx: &mut Context<Self>) {
        if self.stage == Stage::Cleaning {
            return;
        }
        self.settings.opted_in.clear();
        self.settings.opted_out.clear();
        for row in &mut self.rows {
            row.selected = row.item.recommended;
        }
        self.save_settings();
        cx.notify();
    }

    pub fn update_settings(
        &mut self,
        rescan: bool,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut Settings),
    ) {
        change(&mut self.settings);
        self.save_settings();
        if rescan {
            self.scan(cx);
        }
        cx.notify();
    }

    fn save_settings(&mut self) {
        if let Err(error) = self.store.save_settings(&self.settings) {
            self.notice = Some(format!(
                "{}: {error:#}",
                self.tr("Settings were not saved", "As configurações não foram salvas")
            ));
        }
    }

    fn begin(&mut self, stage: Stage) -> u64 {
        self.cancel.cancel();
        self.cancel = Cancel::default();
        self.generation += 1;
        self.stage = stage;
        self.notice = None;
        self.generation
    }

    /// Applies worker events in batches until the worker ends. Events of a run
    /// that was replaced by a newer one are dropped.
    fn follow<E: Send + 'static>(
        &mut self,
        events: Receiver<E>,
        generation: u64,
        cx: &mut Context<Self>,
        apply: fn(&mut Self, Vec<E>),
        finish: impl FnOnce(&mut Self, &mut Context<Self>) + 'static,
    ) {
        cx.notify();
        cx.spawn(async move |this, cx| {
            let mut ended = false;
            while !ended {
                cx.background_executor().timer(BATCH).await;
                let mut batch = Vec::new();
                loop {
                    match events.try_recv() {
                        Ok(event) => batch.push(event),
                        Err(TryRecvError::Empty) => break,
                        Err(TryRecvError::Disconnected) => {
                            ended = true;
                            break;
                        }
                    }
                }
                let current = this.update(cx, |this, cx| {
                    if this.generation != generation {
                        return false;
                    }
                    if !batch.is_empty() {
                        apply(this, batch);
                        cx.notify();
                    }
                    true
                });
                if !current.unwrap_or(false) {
                    return;
                }
            }
            this.update(cx, |this, cx| {
                finish(this, cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn add_measured(&mut self, batch: Vec<Measured>) {
        if self.rows.is_empty() {
            self.listed_at = Instant::now();
        }
        for Measured { item, tally } in batch {
            let wanted = self.settings.selects(&item);
            self.rows.push(Row {
                selected: wanted,
                item,
                tally,
                state: RowState::Waiting,
                freed: 0,
            });
        }
        self.rows.sort_by(|a, b| {
            (a.item.group, std::cmp::Reverse(a.bytes()), &a.item.key).cmp(&(
                b.item.group,
                std::cmp::Reverse(b.bytes()),
                &b.item.key,
            ))
        });
    }

    fn add_progress(&mut self, batch: Vec<Progress>) {
        let index: HashMap<ItemKey, usize> =
            self.rows.iter().enumerate().map(|(i, row)| (row.item.key.clone(), i)).collect();
        for progress in batch {
            match progress {
                Progress::Started(key) => {
                    if let Some(&i) = index.get(&key) {
                        self.rows[i].state = RowState::Cleaning;
                    }
                }
                Progress::Freed { key, bytes } => {
                    self.freed.bytes += bytes;
                    if let Some(&i) = index.get(&key) {
                        self.rows[i].freed += bytes;
                    }
                }
                Progress::Finished { key, tally, error } => {
                    self.freed.files += tally.files;
                    self.freed.skipped += tally.skipped;
                    self.failures += error.is_some() as usize;
                    if let Some(&i) = index.get(&key) {
                        self.rows[i].state = match error {
                            Some(error) => RowState::Failed(error),
                            None => RowState::Cleaned(tally),
                        };
                    }
                }
            }
        }
    }

    fn finish_cleaning(&mut self) {
        self.stage = Stage::Done;
        self.space = disk::space(&self.paths.system_drive).ok();
        let mut by_group: Vec<(Group, u64)> = Vec::new();
        for group in Group::ALL {
            let bytes = self.rows.iter().filter(|row| row.item.group == group);
            let bytes = bytes.map(|row| match &row.state {
                RowState::Cleaned(tally) => tally.bytes,
                _ => 0,
            });
            match bytes.sum() {
                0 => {}
                bytes => by_group.push((group, bytes)),
            }
        }
        // The per-item totals are exact; the running counter may miss the last tick.
        self.freed.bytes = by_group.iter().map(|(_, bytes)| bytes).sum();
        if self.freed.files == 0 {
            return;
        }
        let run = Run {
            finished_at_unix: unix_now(),
            bytes: self.freed.bytes,
            files: self.freed.files,
            skipped: self.freed.skipped,
            by_group,
        };
        if let Err(error) = self.store.record(run) {
            self.notice = Some(format!(
                "{}: {error:#}",
                self.tr(
                    "This run was not added to the history",
                    "Esta limpeza não entrou no histórico"
                )
            ));
        }
        self.history = self.store.history();
    }

    pub fn ecosystems(&self) -> Vec<(&'static str, usize)> {
        let mut seen = HashSet::new();
        let mut counts: Vec<(&'static str, usize)> = Vec::new();
        for artifact in self.rows.iter().filter_map(|row| row.item.artifact.as_ref()) {
            if seen.insert(artifact.ecosystem) {
                counts.push((artifact.ecosystem, 0));
            }
            if let Some(entry) = counts.iter_mut().find(|(name, _)| *name == artifact.ecosystem) {
                entry.1 += 1;
            }
        }
        counts.sort_by_key(|(name, count)| (std::cmp::Reverse(*count), *name));
        counts
    }
}

pub fn share(part: u64, whole: u64) -> f32 {
    if whole == 0 { 0.0 } else { (part as f64 / whole as f64) as f32 }
}

pub fn unix_now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |elapsed| elapsed.as_secs())
}

fn spawn_worker<E: Send + 'static>(work: impl FnOnce(Sender<E>) + Send + 'static) -> Receiver<E> {
    let (sender, receiver) = channel();
    std::thread::spawn(move || work(sender));
    receiver
}
