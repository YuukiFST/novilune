//! One test per bug found in the review of the deletion engine.

use std::fs;
use std::os::windows::fs::OpenOptionsExt;
use std::path::Path;
use std::process::Command;

use serde_json::{Value, json};

use crate::sandbox::{LOCAL, Sandbox};

const PROJECTS: &str = "D/Projects";
const SETTINGS: &str = "C/Users/me/AppData/Local/Novilune/settings.json";

fn write_settings(sandbox: &Sandbox, settings: &Value) {
    let path = sandbox.path(SETTINGS);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, settings.to_string()).unwrap();
}

fn rust_project(sandbox: &Sandbox, name: &str) -> String {
    let project = format!("{PROJECTS}/{name}");
    for file in ["Cargo.toml", "src/main.rs", "target/release/app.exe"] {
        sandbox.file(&format!("{project}/{file}"), 60);
    }
    project
}

#[test]
fn attachments_edited_in_outlook_stay() {
    let sandbox = Sandbox::new();
    let cache = format!("{LOCAL}/Microsoft/Windows/INetCache");
    let kept =
        ["Content.Outlook/A1B2/contract.docx", "Content.Word/draft.tmp", "Content.MSO/a.png"];
    let gone = ["IE/X9/page.htm", "Low/IE/X9/page.htm"];
    for file in kept.iter().chain(&gone) {
        sandbox.file(&format!("{cache}/{file}"), 5);
    }

    sandbox.clean(&["--all"]);

    for file in kept {
        assert!(sandbox.has(&format!("{cache}/{file}")), "{file}");
    }
    for file in gone {
        assert!(!sandbox.has(&format!("{cache}/{file}")), "{file}");
    }
}

#[test]
fn a_program_in_use_inside_an_idle_project_stays() {
    let sandbox = Sandbox::new();
    let daily = rust_project(&sandbox, "daily");
    sandbox.file(&format!("{daily}/target/release/app.log"), 0);
    // Last run long ago, but what it wrote exists nowhere else.
    let ledger = rust_project(&sandbox, "ledger");
    sandbox.file(&format!("{ledger}/target/release/ledger.sqlite"), 30);
    let game = rust_project(&sandbox, "game");
    sandbox.file(&format!("{game}/target/release/saves/slot1.dat"), 30);
    let idle = rust_project(&sandbox, "idle");

    sandbox.clean(&[]);

    assert!(sandbox.has(&format!("{daily}/target/release/app.log")));
    assert!(sandbox.has(&format!("{ledger}/target/release/ledger.sqlite")));
    assert!(sandbox.has(&format!("{game}/target/release/saves/slot1.dat")));
    assert!(!sandbox.has(&format!("{idle}/target")));
}

#[test]
fn the_epic_games_login_stays() {
    let sandbox = Sandbox::new();
    let web = format!("{LOCAL}/EpicGamesLauncher/Saved/webcache_4430");
    for file in ["Cookies", "Local Storage/leveldb/000003.log", "Cache/data_0", "GPUCache/data_0"] {
        sandbox.file(&format!("{web}/{file}"), 1);
    }

    sandbox.clean(&["--all"]);

    assert!(sandbox.has(&format!("{web}/Cookies")));
    assert!(sandbox.has(&format!("{web}/Local Storage/leveldb/000003.log")));
    assert!(!sandbox.has(&format!("{web}/Cache")));
    assert!(!sandbox.has(&format!("{web}/GPUCache")));
}

#[test]
fn only_the_files_of_electron_updater_leave_an_updater_folder() {
    let sandbox = Sandbox::new();
    let gone = ["installer.exe", "pending/update.exe", "current.blockmap", "package.7z"];
    for file in gone {
        sandbox.file(&format!("{LOCAL}/notes-updater/{file}"), 30);
    }
    sandbox.file(&format!("{LOCAL}/notes-updater/settings.json"), 30);
    sandbox.file(&format!("{LOCAL}/firmware-updater/devices.db"), 30);

    sandbox.clean(&["--all"]);

    for file in gone {
        assert!(!sandbox.has(&format!("{LOCAL}/notes-updater/{file}")), "{file}");
    }
    assert!(sandbox.has(&format!("{LOCAL}/notes-updater/settings.json")));
    assert!(sandbox.has(&format!("{LOCAL}/firmware-updater/devices.db")));
}

/// electron-updater installs what `pending` holds when the app opens again.
#[test]
fn an_update_that_was_just_downloaded_stays() {
    let sandbox = Sandbox::new();
    sandbox.file(&format!("{LOCAL}/notes-updater/pending/update.exe"), 2);

    sandbox.clean(&["--all"]);

    assert!(sandbox.has(&format!("{LOCAL}/notes-updater/pending/update.exe")));
}

#[test]
fn what_the_user_asked_never_to_clean_stays() {
    let sandbox = Sandbox::new();
    let cached = format!("{LOCAL}/pip/Cache/wheel");
    sandbox.file(&cached, 30);
    let settings = sandbox.file(&format!("{LOCAL}/Novilune/settings.json"), 0);
    std::fs::write(settings, r#"{"kept":["dev/pip"]}"#).unwrap();

    sandbox.clean(&["--all"]);

    assert!(sandbox.has(&cached));
}

#[test]
fn an_installed_electron_app_without_an_exe_beside_it_keeps_its_modules() {
    let sandbox = Sandbox::new();
    let apps = [("Paint/v2/resources", "app/package.json"), ("Chat/v2/resources", "app.asar")];
    for (resources, proof) in apps {
        sandbox.file(&format!("{PROJECTS}/{resources}/{proof}"), 300);
        for file in ["package.json", "package-lock.json", "node_modules/ui/a.js"] {
            sandbox.file(&format!("{PROJECTS}/{resources}/app/{file}"), 300);
        }
    }

    sandbox.clean(&["--all"]);

    for (resources, _) in apps {
        assert!(sandbox.has(&format!("{PROJECTS}/{resources}/app/node_modules/ui/a.js")));
    }
}

#[test]
fn novilune_in_the_root_of_a_drive_or_in_the_home_folder_still_cleans() {
    for place in ["D", "C/Users/me"] {
        let sandbox = Sandbox::new();
        let program = sandbox.path(&format!("{place}/novilune-cli.exe"));
        fs::create_dir_all(program.parent().unwrap()).unwrap();
        fs::copy(env!("CARGO_BIN_EXE_novilune-cli"), &program).unwrap();
        let project = rust_project(&sandbox, "idle");
        sandbox.file(&format!("{LOCAL}/npm-cache/_cacache/index"), 1);

        let output = Command::new(&program)
            .args(["clean", "--yes"])
            .env("NOVILUNE_SANDBOX", sandbox.path(""))
            .env_remove("NOVILUNE_SANDBOX_USER")
            .output()
            .unwrap();

        assert!(output.status.success(), "{output:?}");
        assert!(!sandbox.has(&format!("{project}/target")), "{place}");
        assert!(!sandbox.has(&format!("{LOCAL}/npm-cache/_cacache/index")), "{place}");
        assert!(program.exists());
    }
}

#[test]
fn an_age_beyond_the_calendar_deletes_nothing() {
    let sandbox = Sandbox::new();
    sandbox.file(&format!("{LOCAL}/Temp/old.tmp"), 300);
    write_settings(&sandbox, &json!({ "temp_min_age_hours": u32::MAX }));

    sandbox.clean(&[]);

    assert!(sandbox.has(&format!("{LOCAL}/Temp/old.tmp")));
}

#[test]
fn all_leaves_what_the_user_turned_off() {
    let sandbox = Sandbox::new();
    sandbox.file(&format!("{LOCAL}/npm-cache/_cacache/index"), 1);
    sandbox.file(&format!("{LOCAL}/pip/Cache/index"), 1);
    write_settings(&sandbox, &json!({ "opted_out": ["dev/npm"] }));

    sandbox.clean(&["--all"]);

    assert!(sandbox.has(&format!("{LOCAL}/npm-cache/_cacache/index")));
    assert!(!sandbox.has(&format!("{LOCAL}/pip/Cache/index")));
}

#[test]
fn the_report_appears_even_when_the_history_cannot_be_saved() {
    let sandbox = Sandbox::new();
    sandbox.file(&format!("{LOCAL}/npm-cache/_cacache/index"), 1);
    fs::create_dir_all(sandbox.path(&format!("{LOCAL}/Novilune/history.json"))).unwrap();

    let output = sandbox.run(&["clean", "--yes", "--json"]);

    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["files"], 1);
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).contains("history.json"));
}

#[test]
fn a_file_with_a_name_elsewhere_frees_nothing() {
    let sandbox = Sandbox::new();
    let link = |original: &Path, name: &str| fs::hard_link(original, sandbox.path(name)).unwrap();
    let shared = sandbox.file(&format!("{LOCAL}/npm-cache/_cacache/shared"), 1);
    link(&shared, "D/shared");
    // Both names of this one go, so its ten bytes are freed once.
    let twice = sandbox.file(&format!("{LOCAL}/npm-cache/_cacache/twice"), 1);
    link(&twice, &format!("{LOCAL}/npm-cache/_cacache/twice-again"));

    assert_eq!(sandbox.scan()[0]["bytes"], 10);
    let output = sandbox.run(&["clean", "--yes", "--json"]);

    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["total_bytes"], 10);
    assert_eq!(report["files"], 3);
    assert!(sandbox.has("D/shared"));
}

#[test]
fn a_cleaning_that_finds_everything_in_use_says_so() {
    let sandbox = Sandbox::new();
    let in_use = sandbox.file(&format!("{LOCAL}/npm-cache/_cacache/in-use"), 1);
    let _held = fs::OpenOptions::new().read(true).share_mode(0).open(&in_use).unwrap();

    let output = sandbox.run(&["clean", "--yes"]);

    assert_eq!(output.status.code(), Some(3));
    assert!(String::from_utf8_lossy(&sandbox.run(&["--help"]).stdout).contains("3 clean"));
}

#[test]
fn a_folder_that_stays_because_it_is_in_use_is_counted() {
    let sandbox = Sandbox::new();
    sandbox.file(&format!("{LOCAL}/npm-cache/_cacache/package/index"), 1);
    let folder = sandbox.path(&format!("{LOCAL}/npm-cache/_cacache/package"));
    // A program working in a folder holds it like this.
    let mut worker = Command::new("cmd")
        .args(["/c", "pause"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .current_dir(&folder)
        .spawn()
        .unwrap();
    // Its first output proves it started.
    std::io::Read::read_exact(worker.stdout.as_mut().unwrap(), &mut [0]).unwrap();

    let output = sandbox.run(&["clean", "--yes", "--json"]);
    worker.kill().unwrap();
    worker.wait().unwrap();

    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(folder.is_dir());
    assert_eq!(report["files"], 1);
    assert_eq!(report["skipped"], 1);
}
