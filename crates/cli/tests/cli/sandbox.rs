//! A fake Windows machine in a temporary folder, cleaned by the real binary.

use std::fs::{self, File, FileTimes};
use std::os::windows::fs::FileTimesExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{Duration, SystemTime};

use serde_json::Value;
use tempfile::TempDir;

pub const LOCAL: &str = "C/Users/me/AppData/Local";
pub const ROAMING: &str = "C/Users/me/AppData/Roaming";
const DAY: Duration = Duration::from_secs(86_400);

pub struct Sandbox {
    root: TempDir,
}

impl Sandbox {
    pub fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        fs::create_dir_all(root.path().join(LOCAL)).unwrap();
        fs::create_dir_all(root.path().join("D")).unwrap();
        Self { root }
    }

    pub fn path(&self, relative: &str) -> PathBuf {
        self.root.path().join(relative.replace('/', "\\"))
    }

    /// Creates a file last touched `days` ago.
    pub fn file(&self, relative: &str, days: u32) -> PathBuf {
        let path = self.path(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, b"0123456789").unwrap();
        let time = SystemTime::now() - DAY * days;
        let times = FileTimes::new().set_modified(time).set_created(time);
        File::options().write(true).open(&path).unwrap().set_times(times).unwrap();
        path
    }

    pub fn has(&self, relative: &str) -> bool {
        self.path(relative).exists()
    }

    /// Creates `link` as a directory junction to `target`.
    pub fn junction(&self, link: &str, target: &str) {
        let link = self.path(link);
        fs::create_dir_all(link.parent().unwrap()).unwrap();
        let status = Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .arg(link)
            .arg(self.path(target))
            .output()
            .unwrap();
        assert!(status.status.success(), "{status:?}");
    }

    pub fn command(&self, arguments: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_novilune-cli"));
        command
            .args(arguments)
            .args(["--lang", "en"])
            .env("NOVILUNE_SANDBOX", self.root.path())
            .env_remove("NOVILUNE_SANDBOX_USER");
        command
    }

    pub fn run(&self, arguments: &[&str]) -> Output {
        self.command(arguments).output().unwrap()
    }

    /// `clean --yes` with `arguments`, which has to succeed.
    pub fn clean(&self, arguments: &[&str]) {
        let output = self.run(&[&["clean", "--yes"], arguments].concat());
        assert!(output.status.success(), "{output:?}");
    }

    pub fn scan(&self) -> Vec<Value> {
        let output = self.run(&["scan", "--json"]);
        assert!(output.status.success(), "{output:?}");
        let report: Value = serde_json::from_slice(&output.stdout).unwrap();
        report["items"].as_array().unwrap().clone()
    }

    /// Every file and folder, links not followed.
    pub fn everything(&self) -> Vec<PathBuf> {
        let mut found = Vec::new();
        collect(self.root.path(), &mut found);
        found.sort();
        found
    }
}

fn collect(dir: &Path, found: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap().flatten() {
        found.push(entry.path());
        if entry.file_type().unwrap().is_dir() {
            collect(&entry.path(), found);
        }
    }
}
