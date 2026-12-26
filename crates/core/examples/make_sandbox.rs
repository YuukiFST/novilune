//! Builds a fake machine to point `NOVILUNE_SANDBOX` at. Sizes are sparse:
//! about 40 GB on paper, a few megabytes on the disk.
//!
//! `cargo run -p novilune-core --example make_sandbox -- <new folder>`

use std::ffi::c_void;
use std::fs::{self, File, FileTimes};
use std::io;
use std::os::windows::fs::FileTimesExt;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

const KB: u64 = 1024;
const MB: u64 = 1024 * KB;
const DAY: Duration = Duration::from_secs(86_400);
const FSCTL_SET_SPARSE: u32 = 0x0009_00C4;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn DeviceIoControl(
        device: *mut c_void,
        code: u32,
        input: *const c_void,
        input_bytes: u32,
        output: *mut c_void,
        output_bytes: u32,
        returned: *mut u32,
        overlapped: *mut c_void,
    ) -> i32;
}

struct Machine {
    root: PathBuf,
}

impl Machine {
    fn file(&self, path: &str, bytes: u64, days: u32) -> io::Result<()> {
        let path = self.root.join(path.replace('/', "\\"));
        fs::create_dir_all(path.parent().unwrap_or(Path::new("")))?;
        let file = File::create(&path)?;
        let mut returned = 0;
        // SAFETY: the handle is open for writing and the call takes no buffers.
        let is_sparse = unsafe {
            DeviceIoControl(
                file.as_raw_handle(),
                FSCTL_SET_SPARSE,
                std::ptr::null(),
                0,
                std::ptr::null_mut(),
                0,
                &mut returned,
                std::ptr::null_mut(),
            )
        };
        if is_sparse == 0 {
            return Err(io::Error::last_os_error());
        }
        file.set_len(bytes)?;
        let time = SystemTime::now() - DAY * days;
        file.set_times(FileTimes::new().set_modified(time).set_created(time))
    }

    /// `total` bytes spread over `count` files of uneven sizes.
    fn files(&self, dir: &str, count: u64, total: u64, days: u32) -> io::Result<()> {
        let weights = count * (count + 1) / 2;
        for index in 1..=count {
            let bytes = total / weights * index;
            self.file(&format!("{dir}/{index:04x}.bin"), bytes, days)?;
        }
        Ok(())
    }

    fn project(&self, dir: &str, sources: &[&str], days: u32) -> io::Result<()> {
        for source in sources {
            self.file(&format!("{dir}/{source}"), 4 * KB, days)?;
        }
        Ok(())
    }
}

fn main() -> io::Result<()> {
    let Some(root) = std::env::args_os().nth(1).map(PathBuf::from) else {
        eprintln!("Pass the folder to create, for example %TEMP%\\novilune-sandbox");
        std::process::exit(1);
    };
    if root.exists() && fs::read_dir(&root)?.next().is_some() {
        eprintln!("\"{}\" is not empty. Pass a new folder", root.display());
        std::process::exit(1);
    }
    fs::create_dir_all(&root)?;
    let root = std::path::absolute(&root)?;
    let machine = Machine { root };
    personal_files(&machine)?;
    system(&machine)?;
    apps(&machine)?;
    dev(&machine)?;
    projects(&machine)?;
    deep(&machine)?;
    println!("$env:NOVILUNE_SANDBOX = \"{}\"", machine.root.display());
    Ok(())
}

/// Never cleaned; they give the disk map something to show.
fn personal_files(machine: &Machine) -> io::Result<()> {
    let user = "C/Users/me";
    machine.files(&format!("{user}/Pictures/Summer trip"), 40, 900 * MB, 200)?;
    machine.files(&format!("{user}/Videos/Recordings"), 12, 6200 * MB, 90)?;
    machine.files(&format!("{user}/Documents/Invoices"), 60, 80 * MB, 30)?;
    machine.files(&format!("{user}/Music/Albums"), 80, 1400 * MB, 500)?;
    machine.files("C/Program Files/Studio Suite", 50, 3800 * MB, 120)?;
    machine.files("C/Windows/System32", 80, 5200 * MB, 60)?;
    machine.files("D/Games/Starfall Odyssey", 30, 9400 * MB, 45)?;
    machine.file("C/hiberfil.sys", 6400 * MB, 1)?;
    machine.file("C/pagefile.sys", 8192 * MB, 1)
}

fn system(machine: &Machine) -> io::Result<()> {
    let local = "C/Users/me/AppData/Local";
    machine.files(&format!("{local}/Temp/installer-cache"), 120, 1900 * MB, 12)?;
    machine.files(&format!("{local}/Temp/today"), 5, 40 * MB, 0)?;
    machine.files("C/Windows/Temp", 40, 310 * MB, 20)?;
    machine.files("C/Windows/Logs/CBS", 8, 420 * MB, 15)?;
    machine.files("C/Windows/Logs/DISM", 3, 18 * MB, 15)?;
    machine.files("C/Windows/SoftwareDistribution/Download", 24, 2300 * MB, 6)?;
    machine.files("C/Windows/Prefetch", 180, 24 * MB, 3)?;
    machine.file("C/Windows/MEMORY.DMP", 1150 * MB, 70)?;
    machine.files(&format!("{local}/NVIDIA/DXCache"), 60, 1300 * MB, 4)?;
    machine.files(&format!("{local}/D3DSCache/3f1c"), 20, 95 * MB, 4)?;
    let explorer = format!("{local}/Microsoft/Windows/Explorer");
    for size in ["32", "96", "256", "1280"] {
        machine.file(&format!("{explorer}/thumbcache_{size}.db"), 32 * MB, 2)?;
    }
    // An item that exists and weighs nothing.
    machine.file(&format!("{local}/CrashDumps/empty.dmp"), 0, 9)
}

fn electron(machine: &Machine, dir: &str, megabytes: u64) -> io::Result<()> {
    machine.project(
        dir,
        &["Local State", "Preferences", "Network/Cookies", "Local Storage/leveldb/000003.log"],
        1,
    )?;
    machine.files(&format!("{dir}/Cache/Cache_Data"), 40, megabytes * MB * 3 / 4, 2)?;
    machine.files(&format!("{dir}/Code Cache/js"), 25, megabytes * MB / 4, 2)
}

fn browser(machine: &Machine, dir: &str, profile: &str, megabytes: u64) -> io::Result<()> {
    machine.project(dir, &["Local State"], 1)?;
    electron(machine, &format!("{dir}/{profile}"), megabytes)?;
    fs::remove_file(machine.root.join(dir).join(profile).join("Local State"))
}

fn apps(machine: &Machine) -> io::Result<()> {
    let (local, roaming) = ("C/Users/me/AppData/Local", "C/Users/me/AppData/Roaming");
    let chrome = format!("{local}/Google/Chrome/User Data");
    browser(machine, &chrome, "Default", 1450)?;
    browser(machine, &chrome, "Profile 1", 380)?;
    browser(machine, &format!("{local}/Microsoft/Edge/User Data"), "Default", 610)?;
    electron(machine, &format!("{roaming}/discord"), 890)?;
    electron(machine, &format!("{roaming}/Code"), 540)?;
    electron(machine, &format!("{roaming}/Slack"), 460)?;
    electron(machine, &format!("{roaming}/obsidian"), 75)?;
    electron(
        machine,
        &format!("{local}/Northwind Collaborative Whiteboard for Distributed Teams/EBWebView"),
        130,
    )?;
    machine.files(
        &format!("{local}/Mozilla/Firefox/Profiles/k2x.default/cache2"),
        50,
        720 * MB,
        3,
    )?;
    machine.file(&format!("{local}/obsidian-updater/installer.exe"), 126 * MB, 33)?;
    machine.file(&format!("{local}/obsidian-updater/pending/update.exe"), 63 * MB, 33)
}

fn dev(machine: &Machine) -> io::Result<()> {
    let (local, user) = ("C/Users/me/AppData/Local", "C/Users/me");
    machine.files(&format!("{local}/npm-cache/_cacache"), 90, 1650 * MB, 8)?;
    machine.files(&format!("{local}/pip/Cache/http-v2"), 40, 980 * MB, 21)?;
    machine.files(&format!("{local}/uv/cache/wheels-v5"), 40, 1240 * MB, 5)?;
    machine.files(&format!("{local}/go-build/00"), 40, 640 * MB, 18)?;
    machine.files(&format!("{user}/.cargo/registry/cache/index"), 60, 870 * MB, 11)?;
    machine.files(&format!("{user}/.cargo/registry/src/index"), 90, 1500 * MB, 11)?;
    machine.files(&format!("{user}/.gradle/caches/modules-2"), 60, 2700 * MB, 48)?;
    machine.files(&format!("{user}/.nuget/packages/newtonsoft.json"), 20, 310 * MB, 80)?;
    for (revision, days) in [(1181, 160), (1208, 70), (1255, 9)] {
        machine.files(&format!("{local}/ms-playwright/chromium-{revision}"), 12, 340 * MB, days)?;
    }
    Ok(())
}

fn projects(machine: &Machine) -> io::Result<()> {
    let at = |name: &str| format!("D/Projects/{name}");
    let rust = |name: &str, megabytes: u64, days: u32| {
        machine.project(&at(name), &["Cargo.toml", "Cargo.lock", "src/main.rs"], days)?;
        machine.files(&format!("{}/target/debug/deps", at(name)), 80, megabytes * MB, days)
    };
    let node = |name: &str, megabytes: u64, days: u32| {
        machine.project(&at(name), &["package.json", "package-lock.json", "src/app.tsx"], days)?;
        machine.files(&format!("{}/node_modules/vendor", at(name)), 90, megabytes * MB, days)?;
        machine.files(&format!("{}/.next/cache/webpack", at(name)), 6, megabytes * MB / 5, days)
    };
    rust("lunar-tides", 6400, 96)?;
    rust("kestrel-parser", 2100, 1)?;
    node("harbor-dashboard", 740, 34)?;
    node("paper-lanterns", 510, 3)?;
    node("moss-weather-station-firmware-updater-and-telemetry-collector", 390, 400)?;

    let python = at("field-notes-api");
    machine.project(&python, &["requirements.txt", "app.py", "jobs/mail.py"], 58)?;
    machine.files(&format!("{python}/__pycache__"), 6, 3 * MB, 58)?;
    machine.files(&format!("{python}/jobs/__pycache__"), 4, MB, 58)?;
    machine.project(&python, &[".venv/pyvenv.cfg"], 58)?;
    machine.files(&format!("{python}/.venv/Lib/site-packages"), 50, 860 * MB, 58)?;

    let dotnet = at("atlas-invoices");
    machine.project(&dotnet, &["Atlas.csproj", "Program.cs"], 143)?;
    machine.files(&format!("{dotnet}/bin/Debug/net9.0"), 20, 210 * MB, 143)?;
    machine.files(&format!("{dotnet}/obj/Debug"), 20, 64 * MB, 143)?;

    let unity = "D/Projects/Cinder Valley";
    machine.project(
        unity,
        &["ProjectSettings/ProjectVersion.txt", "Assets/Scenes/Harbor.unity"],
        22,
    )?;
    machine.files(&format!("{unity}/Library/Artifacts"), 90, 4900 * MB, 22)?;

    let flutter = at("tide-clock");
    machine.project(&flutter, &["pubspec.yaml", "lib/main.dart"], 210)?;
    machine.files(&format!("{flutter}/build/app"), 20, 430 * MB, 210)
}

fn deep(machine: &Machine) -> io::Result<()> {
    machine.files("C/$Recycle.Bin/S-1-5-21-1000", 14, 1700 * MB, 10)?;
    machine.files("D/$Recycle.Bin/S-1-5-21-1000", 3, 260 * MB, 25)?;
    machine.files("C/Windows.old/Windows/System32", 40, 5600 * MB, 19)?;
    let models = "C/Users/me/.cache/huggingface/hub/models--aurora--text-small/blobs";
    machine.files(models, 5, 3100 * MB, 37)
}
