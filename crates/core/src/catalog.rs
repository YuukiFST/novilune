mod apps;
mod chromium;
mod deep;
mod dev;
mod edge;
mod system;
mod versions;

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::sync::mpsc::channel;
use std::time::Duration;

use rayon::prelude::*;

use crate::elevation::{is_elevated, sandbox_is_elevated};
use crate::guard::Guard;
use crate::model::{
    Action, Blocker, Cancel, Cost, Group, Item, ItemKey, Measured, NamePattern, Sweep, Text, Tool,
};
use crate::paths::{SystemPaths, fold, is_below, verbatim};
use crate::processes::Processes;
use crate::store::Settings;
use crate::{pool, projects, scan, walk};

pub(crate) use deep::WINRE_AGENT_KEY;

/// A folder that two items list belongs to the group that comes first.
const PRECEDENCE: [Group; 5] =
    [Group::System, Group::Apps, Group::Dev, Group::Deep, Group::Projects];

/// Every item of `groups` that exists on this machine, without sizes. Read-only.
pub fn discover(
    paths: &SystemPaths,
    settings: &Settings,
    groups: &[Group],
    cancel: &Cancel,
) -> Vec<Item> {
    let machine = Machine::new(paths, settings, cancel);
    pool::run(|| {
        let wanted = PRECEDENCE.into_par_iter().filter(|group| groups.contains(group));
        let (mut items, drivers): (Vec<Item>, _) = rayon::join(
            || wanted.flat_map_iter(|group| items_of(group, &machine)).collect(),
            || groups.contains(&Group::Deep).then(|| deep::old_drivers(&machine)),
        );
        items.extend(drivers.into_iter().flatten());
        items
    })
}

/// Finds and sizes everything, calling `on_measured` as each item is known.
/// Nothing waits for a slower search than its own: walking the disks for
/// projects can take minutes, and looking for apps reads all of AppData.
pub fn scan(
    paths: &SystemPaths,
    settings: &Settings,
    cancel: &Cancel,
    on_measured: &(dyn Fn(Measured) + Sync),
) {
    let machine = &Machine::new(paths, settings, cancel);
    let guard = &LazyLock::new(|| Guard::new(paths));
    let measure = |items: &[Item], is_wanted: &(dyn Fn(&Item) -> bool + Sync)| {
        scan::measure_among(paths, guard, items, is_wanted, cancel, on_measured);
    };
    std::thread::scope(|scope| {
        let (tell_places, places) = channel::<Vec<Item>>();
        scope.spawn(move || {
            let projects = pool::run_aside(|| items_of(Group::Projects, machine));
            let Ok(mut items) = places.recv() else { return };
            items.extend(projects);
            measure(&items, &|item| item.group == Group::Projects);
        });
        // They share no folder with any other item.
        scope.spawn(move || measure(&deep::old_drivers(machine), &|_| true));
        let apps = scope.spawn(move || pool::run(|| items_of(Group::Apps, machine)));

        let fixed = [Group::System, Group::Dev, Group::Deep].into_par_iter();
        let mut items: Vec<Item> =
            pool::run(|| fixed.flat_map_iter(|group| items_of(group, machine)).collect());
        let early = items.clone();
        scope.spawn(move || measure(&early, &|item| is_apart_from_apps(paths, item)));

        items.extend(apps.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic)));
        items.sort_by_key(|item| PRECEDENCE.iter().position(|group| *group == item.group));
        tell_places.send(items.clone()).ok();
        measure(&items, &|item| !is_apart_from_apps(paths, item));
    });
}

/// Whether no app cache, all of which are in AppData, can overlap `item`.
fn is_apart_from_apps(paths: &SystemPaths, item: &Item) -> bool {
    let app_data = [fold(&paths.roaming), fold(&paths.local)];
    item.group != Group::Apps
        && item.sweeps().iter().all(|sweep| {
            let path = fold(sweep.path());
            app_data
                .iter()
                .all(|base| path != *base && !is_below(&path, base) && !is_below(base, &path))
        })
}

fn items_of(group: Group, machine: &Machine) -> Vec<Item> {
    match group {
        Group::System => system::items(machine),
        Group::Apps => apps::items(machine),
        Group::Dev => dev::items(machine),
        Group::Projects => {
            projects::discover(machine.paths, machine.settings, &machine.processes, machine.cancel)
        }
        Group::Deep => deep::items(machine),
    }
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
        let drafts: Vec<Draft> = drafts.into_iter().collect();
        drafts.into_par_iter().filter_map(|draft| draft.finish(self)).collect()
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
    is_in_use: bool,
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
            is_in_use: false,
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

    fn in_use(mut self, is_in_use: bool) -> Self {
        self.is_in_use = is_in_use;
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
            in_use: self.is_in_use,
            recommended: self.is_recommended,
            artifact: None,
        })
    }
}

/// Present and not a link, or hidden from this user.
fn may_exist(path: &Path) -> bool {
    match fs::symlink_metadata(verbatim(path)) {
        Ok(metadata) => !walk::is_link(&metadata),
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
