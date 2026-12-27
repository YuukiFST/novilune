//! Finds regenerable build output inside projects.

pub(crate) mod activity;
mod rules;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use rayon::prelude::*;

use crate::model::{Action, Artifact, Blocker, Cancel, Cost, Group, Item, ItemKey, Sweep, Text};
use crate::paths::{SystemPaths, fold, is_below, resolved};
use crate::processes::Processes;
use crate::store::Settings;

use activity::Holdings;
pub(crate) use rules::is_artifact;
use rules::{Ecosystem, Listing, Rule};

const MAX_DEPTH: u32 = 6;

/// Folders where people keep projects, in the home folder and on every drive.
const COMMON_ROOTS: &[&str] = &[
    "Desktop",
    "Documents",
    "Downloads",
    "source",
    "repos",
    "dev",
    "projects",
    "code",
    "workspace",
    "git",
    "work",
    "src",
    "GitHub",
];

/// Created by editors in the home folder.
const HOME_ROOTS: &[&str] = &[
    ".local\\share\\opencode\\worktree",
    ".t3\\scratch",
    ".t3\\worktrees",
    "AndroidStudioProjects",
    "CLionProjects",
    "GolandProjects",
    "IdeaProjects",
    "PhpstormProjects",
    "PycharmProjects",
    "RiderProjects",
    "RustroverProjects",
    "StudioProjects",
    "WebstormProjects",
];

const NEVER_ENTERED: &[&str] = &[
    ".git",
    ".hg",
    ".svn",
    ".venv",
    "venv",
    ".cargo",
    ".rustup",
    "appdata",
    "windows",
    "program files",
    "program files (x86)",
    "programdata",
    "$recycle.bin",
    "system volume information",
    "recovery",
    "vendor",
    "node_modules",
    "target",
];

const LOCKFILES: &[&str] = &[
    "package-lock.json",
    "npm-shrinkwrap.json",
    "yarn.lock",
    "pnpm-lock.yaml",
    "bun.lock",
    "bun.lockb",
];

struct Output {
    project: PathBuf,
    rule: &'static Rule,
    path: PathBuf,
    holds: Holdings,
}

/// One item per project and ecosystem.
pub(crate) fn discover(
    paths: &SystemPaths,
    settings: &Settings,
    processes: &Processes,
    cancel: &Cancel,
) -> Vec<Item> {
    let search = Search { cancel, outputs: Mutex::new(Vec::new()) };
    roots(paths, settings).par_iter().for_each(|root| search.folder(root, 0, None));
    let mut outputs = search.outputs.into_inner().unwrap_or_else(|poisoned| poisoned.into_inner());
    outputs.sort_by(|a, b| a.path.cmp(&b.path));

    let mut projects: BTreeMap<(PathBuf, Ecosystem), Vec<Output>> = BTreeMap::new();
    for output in outputs {
        let owner = (output.project.clone(), output.rule.ecosystem);
        projects.entry(owner).or_default().push(output);
    }
    let projects: Vec<_> = projects.into_iter().collect();
    projects
        .into_par_iter()
        .filter(|_| !cancel.is_cancelled())
        .map(|((project, ecosystem), outputs)| {
            project_item(&project, ecosystem, &outputs, settings, processes)
        })
        .collect()
}

fn project_item(
    project: &Path,
    ecosystem: Ecosystem,
    outputs: &[Output],
    settings: &Settings,
    processes: &Processes,
) -> Item {
    let needs_download = outputs.iter().any(|output| output.rule.cost == Cost::Download);
    let cost = if needs_download { Cost::Download } else { Cost::Rebuild };
    let newest_output = outputs.iter().map(|output| output.holds.newest).max().unwrap_or_default();
    let idle_days = activity::idle_days(project, newest_output);
    let is_idle = idle_days.is_some_and(|days| days >= settings.project_idle_days);
    // Without a lockfile a reinstall may bring other versions.
    let is_reproducible = ecosystem != Ecosystem::Node || !needs_download || has_lockfile(project);
    let key = ItemKey(format!("project/{}/{}", ecosystem.slug(), fold(project)));
    let name = project
        .file_name()
        .map_or_else(|| project.display().to_string(), |name| name.to_string_lossy().into_owned());
    Item {
        blocker: processes.holding(&key).map(Blocker::Running),
        in_use: false,
        key,
        group: Group::Projects,
        name: Text::same(name),
        about: ecosystem.about(cost),
        cost,
        action: Action::Sweep(
            outputs.iter().map(|output| Sweep::Tree { path: output.path.clone() }).collect(),
        ),
        recommended: is_idle
            && is_reproducible
            && !outputs.iter().any(|output| output.holds.has_user_data)
            && ecosystem != Ecosystem::PythonEnvironment,
        artifact: Some(Artifact {
            project: project.to_path_buf(),
            ecosystem: ecosystem.label(),
            idle_days,
            sizes: outputs.iter().map(|output| (output.path.clone(), output.holds.tally)).collect(),
        }),
    }
}

fn has_lockfile(project: &Path) -> bool {
    project
        .ancestors()
        .take(3)
        .any(|folder| LOCKFILES.iter().any(|name| folder.join(name).is_file()))
}

/// Existing roots with links resolved, none inside another.
fn roots(paths: &SystemPaths, settings: &Settings) -> Vec<PathBuf> {
    let homes = std::iter::once(&paths.user).chain(&paths.drives);
    let mut roots: Vec<PathBuf> = homes
        .flat_map(|home| COMMON_ROOTS.iter().map(move |name| home.join(name)))
        .chain(HOME_ROOTS.iter().map(|name| paths.user.join(name)))
        // Desktop, Documents and Downloads may live elsewhere.
        .chain(paths.personal.iter().take(3).cloned())
        .chain(settings.project_roots.iter().cloned())
        .filter_map(|root| resolved(&root))
        .filter(|root| root.is_dir())
        .collect();
    roots.sort_by_key(|root| root.as_os_str().len());
    let mut kept: Vec<(String, PathBuf)> = Vec::new();
    for root in roots {
        let folded = fold(&root);
        let is_covered = kept.iter().any(|(known, _)| *known == folded || is_below(&folded, known));
        if !is_covered {
            kept.push((folded, root));
        }
    }
    kept.into_iter().map(|(_, root)| root).collect()
}

struct Search<'a> {
    cancel: &'a Cancel,
    outputs: Mutex<Vec<Output>>,
}

impl Search<'_> {
    /// `project` is the repository around `dir`, or without one the outermost
    /// folder with a manifest.
    fn folder(&self, dir: &Path, depth: u32, project: Option<&Path>) {
        if self.cancel.is_cancelled() {
            return;
        }
        let Some(listing) = Listing::read(dir) else {
            return;
        };
        if listing.is_installed_program() {
            return;
        }
        let is_repository =
            listing.has_folder(".git") || listing.files.iter().any(|file| file == ".git");
        let is_outermost = project.is_none() && depth > 0 && listing.has_manifest();
        let project = if is_repository || is_outermost { Some(dir) } else { project };
        let outputs = listing.outputs();
        // Sized while the search goes on, so that neither waits for the other.
        rayon::join(
            || self.size(&outputs, project.unwrap_or(dir)),
            || self.subfolders(dir, &listing, &outputs, depth, project),
        );
    }

    fn size(&self, outputs: &[(&'static Rule, PathBuf)], project: &Path) {
        outputs.par_iter().for_each(|(rule, path)| {
            let holds = activity::holdings(path, self.cancel);
            let output = Output { project: project.to_path_buf(), rule, path: path.clone(), holds };
            let mut found = self.outputs.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            found.push(output);
        });
    }

    fn subfolders(
        &self,
        dir: &Path,
        listing: &Listing,
        outputs: &[(&'static Rule, PathBuf)],
        depth: u32,
        project: Option<&Path>,
    ) {
        if depth >= MAX_DEPTH {
            return;
        }
        // `resources` beside a program is an installed Electron app: its
        // node_modules came with the installer and cannot be reinstalled.
        let holds_program = listing.files.iter().any(|file| file.ends_with(".exe"));
        listing.folders.par_iter().for_each(|(lowercase, name)| {
            let path = dir.join(name);
            let is_skipped = NEVER_ENTERED.contains(&lowercase.as_str())
                || (holds_program && lowercase == "resources")
                || outputs.iter().any(|(_, output)| *output == path);
            if !is_skipped {
                self.folder(&path, depth + 1, project);
            }
        });
    }
}
