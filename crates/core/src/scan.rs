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
    measure_among(paths, &Guard::new(paths), &items, &|_| true, cancel, on_measured);
}

/// Like [`measure`], only for the items that `is_wanted` picks. The others
/// still count when folders overlap.
pub(crate) fn measure_among(
    paths: &SystemPaths,
    guard: &Guard,
    items: &[Item],
    is_wanted: &(dyn Fn(&Item) -> bool + Sync),
    cancel: &Cancel,
    on_measured: &(dyn Fn(Measured) + Sync),
) {
    let plans = without_overlap(items);
    pool::run(|| {
        items.par_iter().zip(plans).for_each(|(item, plan)| {
            if !is_wanted(item) || cancel.is_cancelled() {
                return;
            }
            let estimate = match &item.action {
                Action::Sweep(_) => estimate_sweeps(guard, item, &plan, cancel),
                Action::Run(tool) => tools::estimate(paths, tool, cancel),
            };
            let tally = match estimate {
                _ if cancel.is_cancelled() => return,
                Estimate::Nothing => return,
                Estimate::Unknown => None,
                Estimate::Known(tally) => Some(tally),
            };
            on_measured(Measured { item: item.clone(), tally });
        });
    });
}

fn estimate_sweeps(guard: &Guard, item: &Item, plan: &[PlannedSweep], cancel: &Cancel) -> Estimate {
    // A refused place is not going to be cleaned, so it has no size to show.
    let refused = Tally { skipped: 1, ..Tally::default() };
    let sizes = plan
        .par_iter()
        .map(|planned| sweep::run(guard, planned, cancel, Mode::Measure).unwrap_or(refused));
    let total = sizes.reduce(Tally::default, |mut left, right| {
        left += right;
        left
    });
    if total.files > 0 {
        return Estimate::Known(total);
    }
    if total.skipped > 0 && item.blocker == Some(Blocker::NeedsAdmin) {
        return Estimate::Unknown;
    }
    Estimate::Nothing
}
