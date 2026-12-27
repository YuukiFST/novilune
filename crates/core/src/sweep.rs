//! Runs one sweep, to measure it or to remove it.

use std::fs;
use std::io::ErrorKind;

use anyhow::Context;

use crate::guard::Guard;
use crate::model::{Cancel, Sweep, Tally};
use crate::paths::verbatim;
use crate::plan::PlannedSweep;
use crate::walk::{Mode, Walker, list};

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
    match fs::symlink_metadata(&long_path) {
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Tally::default()),
        read => read.with_context(|| format!("\"{}\" could not be read", path.display()))?,
    };
    match &planned.sweep {
        Sweep::Tree { .. } => {
            walker.boundary = guard.check_removal(path)?;
            if let (Mode::Measure, Some(tally)) = (&walker.mode, planned.known) {
                return Ok(tally);
            }
            Ok(walker.tree(&long_path))
        }
        Sweep::Contents { min_age, .. } => {
            walker.boundary = guard.check_emptying(path)?;
            walker.keep.extend(guard.own_below(path, &walker.boundary));
            if let Some(age) = min_age
                && !walker.spare_newer_than(*age)
            {
                return Ok(Tally::default());
            }
            Ok(walker.contents(&long_path))
        }
        Sweep::Files { names, .. } => {
            let mut tally = Tally::default();
            for file in list(&long_path)? {
                let is_match = names.matches(&file.name.to_string_lossy());
                if !is_match || file.is_dir() || cancel.is_cancelled() {
                    continue;
                }
                walker.boundary = guard.check_removal(&path.join(&file.name))?;
                tally += walker.tree(&long_path.join(&file.name));
            }
            Ok(tally)
        }
    }
}
