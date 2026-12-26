//! Runs one sweep, to measure it or to remove it.

use std::io::ErrorKind;
use std::time::SystemTime;

use anyhow::Context;

use crate::guard::Guard;
use crate::model::{Cancel, Sweep, Tally};
use crate::paths::verbatim;
use crate::plan::PlannedSweep;
use crate::walk::{Entry, Mode, Walker, list};

/// `Err` when the place cannot be read or the guard refuses it.
pub(crate) fn run(
    guard: &Guard,
    planned: &PlannedSweep,
    cancel: &Cancel,
    mode: Mode,
) -> anyhow::Result<Tally> {
    let mut walker = Walker::new(cancel, mode);
    walker.keep = planned.keep.clone();
    let path = planned.sweep.path();
    let long_path = verbatim(path);
    let entry = match Entry::read(long_path.clone()) {
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Tally::default()),
        read => read.with_context(|| format!("\"{}\" could not be read", path.display()))?,
    };
    match &planned.sweep {
        Sweep::Tree { .. } => {
            walker.boundary = guard.check_removal(path)?;
            Ok(walker.tree(&entry))
        }
        Sweep::Contents { min_age, .. } => {
            walker.boundary = guard.check_emptying(path)?;
            walker.keep.extend(guard.own_below(path, &walker.boundary));
            if let Some(age) = min_age {
                let Some(limit) = SystemTime::now().checked_sub(*age) else {
                    // Nothing is older than the calendar.
                    return Ok(Tally::default());
                };
                walker.untouched_since = Some(limit);
            }
            Ok(walker.contents(&long_path))
        }
        Sweep::Files { names, .. } => {
            let mut tally = Tally::default();
            for file in list(&long_path)? {
                let name = file.path.file_name().unwrap_or_default();
                let is_match = names.matches(&name.to_string_lossy());
                if !is_match || file.is_dir() || cancel.is_cancelled() {
                    continue;
                }
                walker.boundary = guard.check_removal(&path.join(name))?;
                tally += walker.tree(&file);
            }
            Ok(tally)
        }
    }
}
