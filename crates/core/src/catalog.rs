mod apps;
mod chromium;
mod deep;
mod dev;
mod edge;
mod system;
mod versions;

use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::elevation::{is_elevated, sandbox_is_elevated};
use crate::model::{
    Action, Blocker, Cancel, Cost, Group, Item, ItemKey, Measured, NamePattern, Sweep, Text, Tool,
};
use crate::paths::{SystemPaths, verbatim};
use crate::processes::Processes;
use crate::store::Settings;
use crate::walk::Entry;
use crate::{pool, projects, scan};

pub(crate) use deep::WINRE_AGENT_KEY;

/// Every item that exists on this machine, without sizes. Read-only.
pub fn discover(paths: &SystemPaths, settings: &Settings, cancel: &Cancel) -> Vec<Item> {
    let machine = Machine::new(paths, settings, cancel);
    pool::run(|| {
        let (mut items, projects) =
            rayon::join(|| fixed_places(&machine), || projects_of(&machine));
        items.extend(projects);
        items
    })
}

/// Finds and sizes everything, calling `on_measured` as each item is known. The
/// fixed places come first: walking the disks for projects can take minutes.
pub fn scan(
    paths: &SystemPaths,
    settings: &Settings,
    cancel: &Cancel,
    on_measured: &(dyn Fn(Measured) + Sync),
) {
    let machine = Machine::new(paths, settings, cancel);
    pool::run(|| {
        let measure_places = || {
            let places = fixed_places(&machine);
            scan::measure(paths, places.clone(), cancel, on_measured);
            places
        };
        let (places, projects) = rayon::join(measure_places, || projects_of(&machine));
        scan::measure_beside(paths, places, projects, cancel, on_measured);
    });
}

/// Everything but projects, whose places are known without walking the disks.
fn fixed_places(machine: &Machine) -> Vec<Item> {
    let ((mut items, apps), (dev, deep)) = rayon::join(
        || rayon::join(|| system::items(machine), || apps::items(machine)),
        || (dev::items(machine), deep::items(machine)),
    );
    items.extend(apps);
    items.extend(dev);
    items.extend(deep);
    items
}

fn projects_of(machine: &Machine) -> Vec<Item> {
    projects::discover(machine.paths, machine.settings, &machine.processes, machine.cancel)
}

/// Everything the catalogs look at.
struct Machine<'a> {
    paths: &'a SystemPaths,
    settings: &'a Settings,
    cancel: &'a Cancel,
    processes: Processes,
    is_elevated: bool,
}

impl<'a> Machine<'a> {
    fn new(paths: &'a SystemPaths, settings: &'a Settings, cancel: &'a Cancel) -> Self {
        let is_elevated = if paths.sandboxed { sandbox_is_elevated() } else { is_elevated() };
        Self { paths, settings, cancel, processes: Processes::snapshot(paths), is_elevated }
    }

    /// A folder the user moved with an environment variable. A sandbox does
    /// not see the variables of the real machine.
    fn folder_from_env(&self, variable: &str) -> Option<PathBuf> {
        if self.paths.sandboxed {
            return None;
        }
        std::env::var_os(variable).map(PathBuf::from).filter(|path| path.is_absolute())
    }

    fn collect(&self, drafts: impl IntoIterator<Item = Draft>) -> Vec<Item> {
        drafts.into_iter().filter_map(|draft| draft.finish(self)).collect()
    }
}

/// An item under construction. Starts free, recommended (except in `Deep`)
/// and open to every user.
struct Draft {
    group: Group,
    slug: String,
    name: Text,
    about: Text,
    cost: Cost,
    is_recommended: bool,
    needs_admin: bool,
    needs_restart: bool,
    sweeps: Vec<Sweep>,
    tool: Option<Tool>,
}

impl Draft {
    fn new(group: Group, slug: impl Into<String>, name: Text, about: Text) -> Self {
        Self {
            group,
            slug: slug.into(),
            name,
            about,
            cost: Cost::None,
            is_recommended: group != Group::Deep,
            needs_admin: false,
            needs_restart: false,
            sweeps: Vec::new(),
            tool: None,
        }
    }

    fn cost(mut self, cost: Cost) -> Self {
        self.cost = cost;
        self
    }

    fn not_recommended(mut self) -> Self {
        self.is_recommended = false;
        self
    }

    fn needs_admin(mut self) -> Self {
        self.needs_admin = true;
        self
    }

    fn needs_restart(mut self, is_pending: bool) -> Self {
        self.needs_restart = is_pending;
        self
    }

    fn contents(mut self, dirs: impl IntoIterator<Item = PathBuf>) -> Self {
        self.sweeps.extend(dirs.into_iter().map(|dir| Sweep::Contents { dir, min_age: None }));
        self
    }

    fn contents_older_than(
        mut self,
        age: Duration,
        dirs: impl IntoIterator<Item = PathBuf>,
    ) -> Self {
        self.sweeps.extend(dirs.into_iter().map(|dir| Sweep::Contents { dir, min_age: Some(age) }));
        self
    }

    fn trees(mut self, paths: impl IntoIterator<Item = PathBuf>) -> Self {
        self.sweeps.extend(paths.into_iter().map(|path| Sweep::Tree { path }));
        self
    }

    fn files(mut self, dir: PathBuf, names: NamePattern) -> Self {
        self.sweeps.push(Sweep::Files { dir, names });
        self
    }

    fn tool(mut self, tool: Tool) -> Self {
        self.tool = Some(tool);
        self
    }

    /// `None` when nothing of it is on this machine.
    fn finish(self, machine: &Machine) -> Option<Item> {
        let action = match self.tool {
            Some(tool) => Action::Run(tool),
            None => {
                let mut sweeps = self.sweeps;
                sweeps.retain(|sweep| may_exist(sweep.path()));
                if sweeps.is_empty() {
                    return None;
                }
                Action::Sweep(sweeps)
            }
        };
        let key = ItemKey(format!("{}/{}", self.group.slug(), self.slug));
        let blocker = if self.needs_admin && !machine.is_elevated {
            Some(Blocker::NeedsAdmin)
        } else if self.needs_restart {
            Some(Blocker::RestartPending)
        } else {
            machine.processes.holding(&key).map(Blocker::Running)
        };
        Some(Item {
            key,
            group: self.group,
            name: self.name,
            about: self.about,
            cost: self.cost,
            action,
            blocker,
            recommended: self.is_recommended,
            artifact: None,
        })
    }
}

/// Present and not a link, or hidden from this user.
fn may_exist(path: &Path) -> bool {
    match Entry::read(verbatim(path)) {
        Ok(entry) => !entry.is_link(),
        Err(error) => error.kind() == ErrorKind::PermissionDenied,
    }
}

/// `base` joined with each of the relative `paths`.
fn below(base: &Path, paths: &[&str]) -> Vec<PathBuf> {
    paths.iter().map(|path| base.join(path)).collect()
}

fn file_name(path: &Path) -> String {
    path.file_name().unwrap_or_default().to_string_lossy().into_owned()
}
