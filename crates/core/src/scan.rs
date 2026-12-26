use rayon::prelude::*;

use crate::guard::Guard;
use crate::model::{Action, Blocker, Cancel, Item, Measured, Tally};
use crate::paths::SystemPaths;
use crate::plan::{PlannedSweep, without_overlap};
use crate::tools::{self, Estimate};
use crate::walk::Mode;
use crate::{pool, sweep};

/// Sizes `items` in parallel and calls `on_measured` as each one finishes, from
/// worker threads. Items that hold nothing are not reported. Read-only.
pub fn measure(
    paths: &SystemPaths,
    items: Vec<Item>,
    cancel: &Cancel,
    on_measured: &(dyn Fn(Measured) + Sync),
) {
    measure_beside(paths, Vec::new(), items, cancel, on_measured);
}

/// Like [`measure`], leaving out what the items in `known` already cover.
pub(crate) fn measure_beside(
    paths: &SystemPaths,
    known: Vec<Item>,
    items: Vec<Item>,
    cancel: &Cancel,
    on_measured: &(dyn Fn(Measured) + Sync),
) {
    let guard = Guard::new(paths);
    let skipped = known.len();
    let all: Vec<Item> = known.into_iter().chain(items).collect();
    let plans = without_overlap(&all);
    pool::run(|| {
        all.into_par_iter().zip(plans).skip(skipped).for_each(|(item, plan)| {
            if cancel.is_cancelled() {
                return;
            }
            let estimate = match &item.action {
                Action::Sweep(_) => estimate_sweeps(&guard, &item, &plan, cancel),
                Action::Run(tool) => tools::estimate(paths, tool, cancel),
            };
            let tally = match estimate {
                _ if cancel.is_cancelled() => return,
                Estimate::Nothing => return,
                Estimate::Unknown => None,
                Estimate::Known(tally) => Some(tally),
            };
            on_measured(Measured { item, tally });
        });
    });
}

fn estimate_sweeps(guard: &Guard, item: &Item, plan: &[PlannedSweep], cancel: &Cancel) -> Estimate {
    let mut total = Tally::default();
    for planned in plan {
        // A refused place is not going to be cleaned, so it has no size to show.
        match sweep::run(guard, planned, cancel, Mode::Measure) {
            Ok(tally) => total += tally,
            Err(_) => total.skipped += 1,
        }
    }
    if total.files > 0 {
        return Estimate::Known(total);
    }
    if total.skipped > 0 && item.blocker == Some(Blocker::NeedsAdmin) {
        return Estimate::Unknown;
    }
    Estimate::Nothing
}
