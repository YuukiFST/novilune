//! Times the scan and the cleaning the way the app runs them, on a fake machine
//! that is the same in every run.
//!
//! `perf scan [folder]` and `perf clean [folder]` create the machine in a new
//! folder inside `folder` (the temp folder by default), print their times as
//! JSON and remove it. `perf scan-here` scans the real machine, read-only.

use std::fs::{self, File, FileTimes};
use std::io;
use std::os::windows::fs::FileTimesExt;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};

use novilune_core::catalog;
use novilune_core::clean::{Progress, clean};
use novilune_core::model::{Cancel, Measured, Tally};
use novilune_core::paths::SystemPaths;
use novilune_core::store::Settings;

/// The first scan warms the file cache and is left out.
const SCANS: usize = 10;
const LOCAL: &str = "C/Users/me/AppData/Local";
const ROAMING: &str = "C/Users/me/AppData/Roaming";
const DAY: Duration = Duration::from_secs(86_400);

fn main() -> anyhow::Result<()> {
    let mut arguments = std::env::args_os().skip(1);
    let command = arguments.next().unwrap_or_default();
    let parent = arguments.next().map_or_else(std::env::temp_dir, PathBuf::from);
    match command.to_str() {
        Some("scan") => {
            let machine = Machine::create(&parent)?;
            time_scan(&SystemPaths::sandbox(&machine.root), SCANS);
        }
        Some("scan-here") => time_scan(&SystemPaths::detect()?, 1),
        Some("clean") => {
            let machine = Machine::create(&parent)?;
            time_clean(&SystemPaths::sandbox(&machine.root));
        }
        _ => anyhow::bail!("Use: perf scan [folder], perf clean [folder] or perf scan-here"),
    }
    Ok(())
}

struct Scan {
    took: Duration,
    first_result: Duration,
    found: Vec<Measured>,
}

fn scan(paths: &SystemPaths) -> Scan {
    let found = Mutex::new(Vec::new());
    let first = OnceLock::new();
    let started = Instant::now();
    catalog::scan(paths, &Settings::default(), &Cancel::default(), &|measured| {
        first.get_or_init(|| started.elapsed());
        found.lock().unwrap().push(measured);
    });
    Scan {
        took: started.elapsed(),
        first_result: first.get().copied().unwrap_or_default(),
        found: found.into_inner().unwrap(),
    }
}

fn time_scan(paths: &SystemPaths, count: usize) {
    let mut scans: Vec<Scan> = (0..count).map(|_| scan(paths)).collect();
    if count > 1 {
        scans.remove(0);
    }
    let total = sum(scans[0].found.iter().filter_map(|measured| measured.tally));
    println!(
        "{{\"scan_us\":{},\"first_result_us\":{},\"items\":{},\"files\":{},\"bytes\":{},\"skipped\":{}}}",
        median(scans.iter().map(|scan| scan.took)),
        median(scans.iter().map(|scan| scan.first_result)),
        scans[0].found.len(),
        total.files,
        total.bytes,
        total.skipped
    );
}

fn median(times: impl Iterator<Item = Duration>) -> u128 {
    let mut times: Vec<Duration> = times.collect();
    times.sort();
    times[times.len() / 2].as_micros()
}

fn time_clean(paths: &SystemPaths) {
    let items = scan(paths).found.into_iter().map(|measured| measured.item).collect();
    let tallies = Mutex::new(Vec::new());
    let started = Instant::now();
    clean(paths, items, &Cancel::default(), &|progress| {
        if let Progress::Finished { tally, .. } = progress {
            tallies.lock().unwrap().push(tally);
        }
    });
    let took = started.elapsed().as_micros();
    let total = sum(tallies.into_inner().unwrap());
    println!(
        "{{\"clean_us\":{took},\"files\":{},\"bytes\":{},\"skipped\":{}}}",
        total.files, total.bytes, total.skipped
    );
}

fn sum(tallies: impl IntoIterator<Item = Tally>) -> Tally {
    let mut total = Tally::default();
    for tally in tallies {
        total += tally;
    }
    total
}

fn fill(machine: &Machine) -> io::Result<()> {
    machine.tree(&format!("{LOCAL}/Temp"), 300, 40, "tmp")?;
    machine.tree(&format!("{LOCAL}/npm-cache/_cacache"), 3000, 4, "blob")?;
    machine.tree(&format!("{LOCAL}/pip/Cache"), 2, 4000, "whl")?;
    for app in 0..12 {
        let app = format!("{ROAMING}/App {app}");
        machine.file(&format!("{app}/Local State"))?;
        machine.file(&format!("{app}/Preferences"))?;
        machine.tree(&format!("{app}/Cache/Cache_Data"), 1, 500, "")?;
    }
    // Folders of programs that keep nothing to clean, but have to be searched.
    machine.tree(&format!("{LOCAL}/Vendor"), 3000, 2, "dat")?;
    for project in 0..30 {
        let project = format!("D/Projects/web-{project}");
        machine.file(&format!("{project}/package.json"))?;
        machine.file(&format!("{project}/package-lock.json"))?;
        machine.tree(&format!("{project}/src"), 20, 10, "ts")?;
        machine.tree(&format!("{project}/node_modules"), 250, 5, "js")?;
    }
    for project in 0..10 {
        let project = format!("D/Projects/engine-{project}");
        machine.file(&format!("{project}/Cargo.toml"))?;
        machine.tree(&format!("{project}/src"), 5, 10, "rs")?;
        machine.tree(&format!("{project}/target/debug/deps"), 2, 1000, "rlib")?;
        machine.tree(&format!("{project}/target/debug/incremental"), 100, 10, "o")?;
    }
    // Like a package manager that links its store into the project.
    for index in 0..2000 {
        let folder = format!("D/Projects/web-0/node_modules/linked/{}", index / 10);
        fs::create_dir_all(machine.path(&folder))?;
        let (shared, name) = (index / 10 % 50, index % 5);
        let store = format!("D/Projects/web-1/node_modules/{shared}/{name}.js");
        let store = machine.path(&store);
        fs::hard_link(store, machine.path(&format!("{folder}/{index}.js")))?;
    }
    Ok(())
}

struct Machine {
    root: PathBuf,
}

/// Only ever removes the folder that `create` made.
impl Drop for Machine {
    fn drop(&mut self) {
        if let Err(error) = fs::remove_dir_all(&self.root) {
            eprintln!("\"{}\" was not removed: {error}", self.root.display());
        }
    }
}

impl Machine {
    fn create(parent: &Path) -> io::Result<Self> {
        let root = parent.join(format!("novilune-perf-{}", std::process::id()));
        fs::create_dir(&root)?;
        let machine = Self { root };
        fill(&machine)?;
        Ok(machine)
    }

    fn path(&self, relative: &str) -> PathBuf {
        self.root.join(relative.replace('/', "\\"))
    }

    fn file(&self, relative: &str) -> io::Result<()> {
        let path = self.path(relative);
        fs::create_dir_all(path.parent().unwrap_or(&self.root))?;
        self.write(&path)
    }

    /// 60 days old, and too large to live inside the file table.
    fn write(&self, path: &Path) -> io::Result<()> {
        fs::write(path, [7; 3000])?;
        let time = SystemTime::now() - DAY * 60;
        let times = FileTimes::new().set_modified(time).set_created(time);
        File::options().write(true).open(path)?.set_times(times)
    }

    /// `folders` folders, 50 in each level, with `files` files in each.
    fn tree(&self, dir: &str, folders: u32, files: u32, extension: &str) -> io::Result<()> {
        const THREADS: u32 = 8;
        let fill = |folder: u32| {
            let nested = if folder < 50 { String::new() } else { format!("{}/", folder % 50) };
            let folder = self.path(&format!("{dir}/{nested}{folder}"));
            fs::create_dir_all(&folder)?;
            (0..files).try_for_each(|file| self.write(&folder.join(format!("{file}.{extension}"))))
        };
        std::thread::scope(|scope| {
            let workers: Vec<_> = (0..THREADS)
                .map(|first| {
                    scope.spawn(move || {
                        (first..folders).step_by(THREADS as usize).try_for_each(fill)
                    })
                })
                .collect();
            workers.into_iter().try_for_each(|worker| worker.join().unwrap())
        })
    }
}
