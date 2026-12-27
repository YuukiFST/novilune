use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use rayon::prelude::*;

use crate::catalog::WINRE_AGENT_KEY;
use crate::guard::Guard;
use crate::model::{Action, Blocker, Cancel, Group, Item, ItemKey, Tally, Text, Tool};
use crate::paths::{SystemPaths, verbatim};
use crate::plan::{PlannedSweep, without_overlap};
use crate::processes::Processes;
use crate::walk::Mode;
use crate::{pool, projects, sweep, tools, win};

#[derive(Clone, Debug)]
pub enum Progress {
    Started(ItemKey),
    /// Bytes freed since the previous event of the same item.
    Freed {
        key: ItemKey,
        bytes: u64,
    },
    Finished {
        key: ItemKey,
        tally: Tally,
        error: Option<Text>,
        /// Cancelled on the way: some of it may still be there.
        stopped: bool,
    },
}

/// Removes `items`. Items with a blocker are refused. Events come from worker threads.
/// Cancelling stops between files; what was already removed stays removed.
pub fn clean(
    paths: &SystemPaths,
    items: Vec<Item>,
    cancel: &Cancel,
    on_progress: &(dyn Fn(Progress) + Sync),
) {
    // The scan may be hours old: what is running now is what counts.
    let processes = Processes::snapshot(paths);
    let mut accepted = Vec::with_capacity(items.len());
    for item in items {
        match refusal(&item, &processes) {
            Some(error) => on_progress(Progress::Finished {
                key: item.key,
                tally: Tally::default(),
                error: Some(error),
                stopped: false,
            }),
            None => accepted.push(item),
        }
    }

    let guard = Guard::new(paths);
    let plans = without_overlap(&accepted);
    let sweep_item = |(item, plan): (&Item, &Vec<PlannedSweep>)| {
        if matches!(item.action, Action::Sweep(_)) && !cancel.is_cancelled() {
            clean_sweeps(&guard, item, plan, cancel, on_progress);
        }
    };
    let is_locked = |item: &Item| item.key.0 == WINRE_AGENT_KEY;
    pool::run(|| {
        let regular = accepted.par_iter().zip(&plans).filter(|(item, _)| !is_locked(item));
        regular.for_each(sweep_item);
    });
    // Leftovers of an update belong to TrustedInstaller. They go by themselves
    // because the privileges hold for the whole process.
    if let Some(locked) = accepted.iter().zip(&plans).find(|(item, _)| is_locked(item)) {
        let _privileges = win::BackupPrivileges::enable();
        pool::run(|| sweep_item(locked));
    }

    // After the sweeps, so that pnpm sees the projects that are gone, and one
    // at a time because the servicing tools of Windows do not overlap.
    for item in &accepted {
        let Action::Run(tool) = &item.action else {
            continue;
        };
        if !cancel.is_cancelled() {
            run_tool(paths, item, tool, on_progress);
        }
    }
}

fn refusal(item: &Item, processes: &Processes) -> Option<Text> {
    if item.blocker == Some(Blocker::NeedsAdmin) {
        return Some(Text::new(
            "Needs administrator rights. Run Novilune as administrator",
            "Precisa de administrador. Execute o Novilune como administrador",
        ));
    }
    if item.blocker == Some(Blocker::RestartPending) {
        return Some(Text::new(
            "Windows still needs these files. Restart it and scan again",
            "O Windows ainda precisa destes arquivos. Reinicie e procure de novo",
        ));
    }
    let running = match &item.blocker {
        Some(Blocker::Running(name)) => Some(name.clone()),
        _ => processes.holding(&item.key),
    };
    running.map(|name| {
        Text::new(
            format!("{name} is running. Close it and scan again"),
            format!("{name} está aberto. Feche e procure de novo"),
        )
    })
}

fn clean_sweeps(
    guard: &Guard,
    item: &Item,
    plan: &[PlannedSweep],
    cancel: &Cancel,
    on_progress: &(dyn Fn(Progress) + Sync),
) {
    on_progress(Progress::Started(item.key.clone()));
    let meter = FreedMeter::new(&item.key, on_progress);
    let on_removed = |bytes| meter.add(bytes);
    let remove = |planned: &PlannedSweep| -> Result<Tally, Text> {
        let path = planned.sweep.path();
        if item.group == Group::Projects && verbatim(path).exists() && !projects::is_artifact(path)
        {
            let path = path.display();
            return Err(Text::new(
                format!("\"{path}\" no longer sits beside its project file. Scan again"),
                format!("\"{path}\" não está mais ao lado do arquivo do projeto. Procure de novo"),
            ));
        }
        sweep::run(guard, planned, cancel, Mode::Remove(&on_removed)).map_err(|refused| {
            Text::new(
                format!("{refused:#}. It was left alone"),
                format!("Ficou como estava. {refused:#}"),
            )
        })
    };
    let removals: Vec<Result<Tally, Text>> = plan.par_iter().map(remove).collect();
    let mut tally = Tally::default();
    let mut error = None;
    for removal in removals {
        match removal {
            Ok(removed) => tally += removed,
            Err(refused) => error = Some(refused),
        }
    }
    meter.flush();
    let stopped = cancel.is_cancelled();
    on_progress(Progress::Finished { key: item.key.clone(), tally, error, stopped });
}

fn run_tool(
    paths: &SystemPaths,
    item: &Item,
    tool: &Tool,
    on_progress: &(dyn Fn(Progress) + Sync),
) {
    let key = item.key.clone();
    on_progress(Progress::Started(key.clone()));
    let (tally, error) = match tools::run(paths, tool) {
        Ok(tally) => (tally, None),
        Err(error) => (Tally::default(), Some(Text::same(format!("{error:#}")))),
    };
    if tally.bytes > 0 {
        on_progress(Progress::Freed { key: key.clone(), bytes: tally.bytes });
    }
    on_progress(Progress::Finished { key, tally, error, stopped: false });
}

/// Turns one call per file into a few events per second.
struct FreedMeter<'a> {
    key: &'a ItemKey,
    on_progress: &'a (dyn Fn(Progress) + Sync),
    pending: AtomicU64,
    last_event: Mutex<Instant>,
}

impl<'a> FreedMeter<'a> {
    const INTERVAL: Duration = Duration::from_millis(50);
    const BURST: u64 = 64 * 1024 * 1024;

    fn new(key: &'a ItemKey, on_progress: &'a (dyn Fn(Progress) + Sync)) -> Self {
        Self {
            key,
            on_progress,
            pending: AtomicU64::new(0),
            last_event: Mutex::new(Instant::now()),
        }
    }

    fn add(&self, bytes: u64) {
        let pending = self.pending.fetch_add(bytes, Ordering::Relaxed) + bytes;
        // Another thread holding the lock is already reporting.
        let Ok(mut last_event) = self.last_event.try_lock() else {
            return;
        };
        if pending < Self::BURST && last_event.elapsed() < Self::INTERVAL {
            return;
        }
        *last_event = Instant::now();
        drop(last_event);
        self.flush();
    }

    fn flush(&self) {
        let bytes = self.pending.swap(0, Ordering::Relaxed);
        if bytes > 0 {
            (self.on_progress)(Progress::Freed { key: self.key.clone(), bytes });
        }
    }
}
