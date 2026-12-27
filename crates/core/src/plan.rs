//! Makes sure each folder is counted and cleaned once, whatever item lists it.

use std::collections::{HashMap, HashSet};

use crate::model::{Group, Item, Sweep, Tally};
use crate::paths::fold;

pub(crate) struct PlannedSweep {
    pub sweep: Sweep,
    /// Folded paths inside the sweep that belong to another item.
    pub keep: Vec<String>,
    /// What it holds, when finding it already told.
    pub known: Option<Tally>,
}

struct Claim<'a> {
    item: usize,
    sweep: &'a Sweep,
    path: String,
    is_deep: bool,
    keep: Vec<String>,
    is_dropped: bool,
}

/// One list of sweeps per item. A folder inside another listed folder is
/// dropped, except that a `Deep` item never swallows a regular one: there the
/// outer sweep steps around the inner folder.
pub(crate) fn without_overlap(items: &[Item]) -> Vec<Vec<PlannedSweep>> {
    let mut claims: Vec<Claim> = items
        .iter()
        .enumerate()
        .flat_map(|(item, owner)| {
            owner.sweeps().iter().map(move |sweep| Claim {
                item,
                sweep,
                path: fold(sweep.path()),
                is_deep: owner.group == Group::Deep,
                keep: Vec::new(),
                is_dropped: false,
            })
        })
        .collect();

    let mut whole_folders: HashMap<String, usize> = HashMap::new();
    let mut seen: HashSet<&Sweep> = HashSet::new();
    for (index, claim) in claims.iter_mut().enumerate() {
        claim.is_dropped = !seen.insert(claim.sweep);
        if claim.is_dropped || matches!(claim.sweep, Sweep::Files { .. }) {
            continue;
        }
        if whole_folders.contains_key(&claim.path) {
            claim.is_dropped = true;
            continue;
        }
        whole_folders.insert(claim.path.clone(), index);
    }

    for inner in 0..claims.len() {
        if claims[inner].is_dropped {
            continue;
        }
        let covers_itself = matches!(claims[inner].sweep, Sweep::Files { .. });
        for outer in enclosing(&claims[inner].path, covers_itself, &whole_folders) {
            if claims[outer].is_deep && !claims[inner].is_deep {
                let path = claims[inner].path.clone();
                claims[outer].keep.push(path);
            } else {
                claims[inner].is_dropped = true;
                break;
            }
        }
    }

    let mut plans: Vec<Vec<PlannedSweep>> = items.iter().map(|_| Vec::new()).collect();
    for claim in claims.into_iter().filter(|claim| !claim.is_dropped) {
        let known = known_size(&items[claim.item], claim.sweep).filter(|_| claim.keep.is_empty());
        plans[claim.item].push(PlannedSweep {
            sweep: claim.sweep.clone(),
            keep: claim.keep,
            known,
        });
    }
    plans
}

fn known_size(item: &Item, sweep: &Sweep) -> Option<Tally> {
    let Sweep::Tree { path } = sweep else {
        return None;
    };
    let sizes = &item.artifact.as_ref()?.sizes;
    sizes.iter().find(|(output, _)| output == path).map(|(_, tally)| *tally)
}

fn enclosing(path: &str, include_self: bool, folders: &HashMap<String, usize>) -> Vec<usize> {
    let mut found = Vec::new();
    if include_self {
        found.extend(folders.get(path));
    }
    let mut rest = path;
    while let Some(end) = rest.rfind('\\') {
        rest = &rest[..end];
        found.extend(folders.get(rest));
    }
    found
}
