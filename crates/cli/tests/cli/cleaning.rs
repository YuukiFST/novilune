//! What a cleaning removes and, above all, what it leaves alone.

use std::fs;

use crate::sandbox::{LOCAL, ROAMING, Sandbox};

fn discord(sandbox: &Sandbox) {
    for file in [
        "Local State",
        "Preferences",
        "Cache/data_0",
        "Code Cache/js/index",
        "logs/main.log",
        "Network/Cookies",
        "Local Storage/leveldb/000003.log",
        "IndexedDB/https_discord.com_0/000003.log",
        "Session Storage/000003.log",
    ] {
        sandbox.file(&format!("{ROAMING}/discord/{file}"), 1);
    }
}

#[test]
fn app_caches_go_while_logins_and_storage_stay() {
    let sandbox = Sandbox::new();
    discord(&sandbox);
    let profile = format!("{LOCAL}/Google/Chrome/User Data");
    sandbox.file(&format!("{profile}/Local State"), 1);
    for file in [
        "Preferences",
        "Cache/Cache_Data/f_000001",
        "Service Worker/CacheStorage/abc/index",
        "Service Worker/Database/000003.log",
        "Network/Cookies",
        "Extensions/abc/manifest.json",
        "Bookmarks",
    ] {
        sandbox.file(&format!("{profile}/Profile 1/{file}"), 1);
    }

    sandbox.clean(&["--group", "apps"]);

    for gone in ["Cache", "Code Cache", "logs"] {
        assert!(!sandbox.has(&format!("{ROAMING}/discord/{gone}")), "{gone}");
    }
    for kept in [
        "Local State",
        "Preferences",
        "Network/Cookies",
        "Local Storage/leveldb/000003.log",
        "IndexedDB/https_discord.com_0/000003.log",
        "Session Storage/000003.log",
    ] {
        assert!(sandbox.has(&format!("{ROAMING}/discord/{kept}")), "{kept}");
    }
    assert!(!sandbox.has(&format!("{profile}/Profile 1/Cache")));
    assert!(!sandbox.has(&format!("{profile}/Profile 1/Service Worker/CacheStorage")));
    for kept in [
        "Service Worker/Database/000003.log",
        "Network/Cookies",
        "Extensions/abc/manifest.json",
        "Bookmarks",
    ] {
        assert!(sandbox.has(&format!("{profile}/Profile 1/{kept}")), "{kept}");
    }
}

#[test]
fn an_app_with_many_caches_is_one_item() {
    let sandbox = Sandbox::new();
    discord(&sandbox);

    let apps: Vec<_> = sandbox.scan().into_iter().filter(|item| item["group"] == "apps").collect();

    assert_eq!(apps.len(), 1);
    assert_eq!(apps[0]["name"], "Discord");
    assert_eq!(apps[0]["files"], 3);
}

#[test]
fn links_are_removed_but_never_followed() {
    let sandbox = Sandbox::new();
    sandbox.file("D/photos/wedding.jpg", 400);
    sandbox.file(&format!("{LOCAL}/npm-cache/_cacache/index"), 1);
    sandbox.junction(&format!("{LOCAL}/npm-cache/_cacache/photos"), "D/photos");
    // A cache folder that is itself a link to somewhere else.
    sandbox.junction(&format!("{LOCAL}/pip/Cache"), "D/photos");

    sandbox.clean(&["--all"]);

    assert!(sandbox.has("D/photos/wedding.jpg"));
    assert!(!sandbox.has(&format!("{LOCAL}/npm-cache/_cacache/photos")));
    assert!(sandbox.has(&format!("{LOCAL}/pip/Cache/wedding.jpg")));
}

#[test]
fn a_link_on_the_way_to_a_cache_does_not_reach_personal_files() {
    let sandbox = Sandbox::new();
    sandbox.file("C/Users/me/Documents/Cache/thesis.docx", 400);
    sandbox.junction(&format!("{LOCAL}/pip"), "C/Users/me/Documents");

    sandbox.clean(&["--all"]);

    assert!(sandbox.has("C/Users/me/Documents/Cache/thesis.docx"));
}

#[test]
fn read_only_and_deeply_nested_files_go() {
    let sandbox = Sandbox::new();
    let read_only = sandbox.file(&format!("{LOCAL}/npm-cache/_cacache/read-only"), 1);
    let mut permissions = fs::metadata(&read_only).unwrap().permissions();
    permissions.set_readonly(true);
    fs::set_permissions(&read_only, permissions).unwrap();
    let nested = "a-folder-with-a-rather-long-name/".repeat(12);
    sandbox.file(&format!("{LOCAL}/npm-cache/_cacache/{nested}package.json"), 1);

    sandbox.clean(&["--only", "dev/npm"]);

    let cache = sandbox.path(&format!("{LOCAL}/npm-cache/_cacache"));
    assert!(cache.is_dir(), "the root of the cache stays");
    assert_eq!(fs::read_dir(cache).unwrap().count(), 0);
}

#[test]
fn files_in_use_are_skipped_and_the_rest_goes() {
    use std::os::windows::fs::OpenOptionsExt;
    let sandbox = Sandbox::new();
    let in_use = sandbox.file(&format!("{LOCAL}/npm-cache/_cacache/in-use"), 1);
    sandbox.file(&format!("{LOCAL}/npm-cache/_cacache/idle"), 1);
    let _held = fs::OpenOptions::new().read(true).share_mode(0).open(&in_use).unwrap();

    sandbox.clean(&["--only", "dev/npm"]);

    assert!(in_use.exists());
    assert!(!sandbox.has(&format!("{LOCAL}/npm-cache/_cacache/idle")));
}

/// "If I am using Brave, Brave must not come ticked."
#[test]
fn an_app_that_is_open_is_not_selected() {
    use std::os::windows::fs::OpenOptionsExt;
    const SHARE_READ_WRITE: u32 = 3;
    let sandbox = Sandbox::new();
    discord(&sandbox);
    let brave = format!("{LOCAL}/BraveSoftware/Brave-Browser/User Data");
    sandbox.file(&format!("{brave}/Local State"), 1);
    for file in ["Preferences", "Cache/Cache_Data/f_000001"] {
        sandbox.file(&format!("{brave}/Default/{file}"), 1);
    }
    // A browser that is running holds this file like this.
    let lock = sandbox.file(&format!("{brave}/Default/Local Storage/leveldb/LOCK"), 1);
    let running =
        fs::OpenOptions::new().write(true).share_mode(SHARE_READ_WRITE).open(&lock).unwrap();
    let cache = format!("{brave}/Default/Cache");

    sandbox.clean(&["--all"]);
    assert!(sandbox.has(&cache));
    assert!(!sandbox.has(&format!("{ROAMING}/discord/Cache")));

    drop(running);
    sandbox.clean(&[]);
    assert!(!sandbox.has(&cache));
}

#[test]
fn recent_temp_files_stay() {
    let sandbox = Sandbox::new();
    sandbox.file(&format!("{LOCAL}/Temp/old.tmp"), 3);
    sandbox.file(&format!("{LOCAL}/Temp/session/old.tmp"), 3);
    sandbox.file(&format!("{LOCAL}/Temp/session/new.tmp"), 0);

    sandbox.clean(&["--group", "system"]);

    assert!(!sandbox.has(&format!("{LOCAL}/Temp/old.tmp")));
    assert!(!sandbox.has(&format!("{LOCAL}/Temp/session/old.tmp")));
    assert!(sandbox.has(&format!("{LOCAL}/Temp/session/new.tmp")));
}

#[test]
fn clean_without_yes_deletes_nothing() {
    let sandbox = Sandbox::new();
    discord(&sandbox);
    sandbox.file(&format!("{LOCAL}/Temp/old.tmp"), 3);
    let before = sandbox.everything();

    let output = sandbox.run(&["clean", "--all"]);

    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stdout).contains("--yes"));
    assert_eq!(sandbox.everything(), before);
}

#[test]
fn permanent_items_go_only_when_named() {
    let sandbox = Sandbox::new();
    let deleted = "C/$Recycle.Bin/S-1-5-21/$R1.txt";
    let windows_old = "C/Windows.old/Users/me/notes.txt";
    sandbox.file(deleted, 1);
    sandbox.file(windows_old, 40);

    sandbox.clean(&["--all"]);
    sandbox.clean(&["--all", "--group", "deep"]);
    assert!(sandbox.has(deleted));
    assert!(sandbox.has(windows_old));

    sandbox.clean(&["--only", "deep/recycle-bin-c"]);
    assert!(!sandbox.has(deleted));
    assert!(sandbox.has(windows_old));
}

#[test]
fn novilunes_own_data_survives() {
    let sandbox = Sandbox::new();
    let settings = format!("{LOCAL}/Novilune/settings.json");
    fs::create_dir_all(sandbox.path(&settings).parent().unwrap()).unwrap();
    fs::write(sandbox.path(&settings), r#"{"temp_min_age_hours":0}"#).unwrap();
    sandbox.file(&format!("{LOCAL}/Temp/old.tmp"), 3);

    sandbox.clean(&["--all"]);

    assert!(sandbox.has(&settings));
    let output = sandbox.run(&["history", "--json"]);
    let history: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(history[0]["files"], 1);
}

#[test]
fn only_the_newest_version_of_a_tool_stays() {
    let sandbox = Sandbox::new();
    let playwright = format!("{LOCAL}/ms-playwright");
    for folder in ["chromium-999", "chromium-1001", "firefox-1", "mcp-chrome-7"] {
        sandbox.file(&format!("{playwright}/{folder}/app.exe"), 1);
    }
    for folder in ["v3", "v10"] {
        sandbox.file(&format!("{LOCAL}/pnpm/store/{folder}/files/00"), 1);
    }

    sandbox.clean(&["--all"]);

    assert!(!sandbox.has(&format!("{playwright}/chromium-999")));
    for kept in ["chromium-1001", "firefox-1", "mcp-chrome-7"] {
        assert!(sandbox.has(&format!("{playwright}/{kept}")), "{kept}");
    }
    assert!(!sandbox.has(&format!("{LOCAL}/pnpm/store/v3")));
    assert!(sandbox.has(&format!("{LOCAL}/pnpm/store/v10/files/00")));
}

#[test]
fn only_rotated_logs_go() {
    let sandbox = Sandbox::new();
    let logs = "C/Users/me/.t3/userdata/logs";
    for file in ["trace.ndjson", "trace.ndjson.12", "notes.12"] {
        sandbox.file(&format!("{logs}/{file}"), 1);
    }

    sandbox.clean(&[]);

    assert!(!sandbox.has(&format!("{logs}/trace.ndjson.12")));
    assert!(sandbox.has(&format!("{logs}/trace.ndjson")));
    assert!(sandbox.has(&format!("{logs}/notes.12")));
}

#[test]
fn deno_databases_and_poetry_environments_stay() {
    let sandbox = Sandbox::new();
    let deno = format!("{LOCAL}/deno");
    let poetry = format!("{LOCAL}/pypoetry/Cache");
    for file in ["npm/a", "location_data/x/kv.sqlite3", "check_cache_v2"] {
        sandbox.file(&format!("{deno}/{file}"), 1);
    }
    for file in ["cache/a", "virtualenvs/api-py3.12/pyvenv.cfg"] {
        sandbox.file(&format!("{poetry}/{file}"), 1);
    }

    sandbox.clean(&["--all"]);

    assert!(!sandbox.has(&format!("{deno}/npm")));
    assert!(!sandbox.has(&format!("{deno}/check_cache_v2")));
    assert!(sandbox.has(&format!("{deno}/location_data/x/kv.sqlite3")));
    assert!(!sandbox.has(&format!("{poetry}/cache/a")));
    assert!(sandbox.has(&format!("{poetry}/virtualenvs/api-py3.12/pyvenv.cfg")));
}

#[test]
fn admin_items_are_listed_but_refused_for_a_regular_user() {
    let sandbox = Sandbox::new();
    let log = "C/Windows/Logs/CBS/CBS.log";
    sandbox.file(log, 30);

    let mut command = sandbox.command(&["clean", "--yes", "--json"]);
    let output = command.env("NOVILUNE_SANDBOX_USER", "1").output().unwrap();

    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["blocked"][0]["key"], "system/logs");
    assert_eq!(report["blocked"][0]["blocker"]["kind"], "needs-admin");
    assert_eq!(report["blocked"][0]["bytes"], 10);
    assert!(sandbox.has(log));

    sandbox.clean(&[]);
    assert!(!sandbox.has(log));
}

#[test]
fn errors_say_how_to_go_on() {
    let sandbox = Sandbox::new();
    for (arguments, fix) in [
        (&["clean", "--only", "apps/nope"][..], "novilune-cli scan"),
        (&["scan", "--group", "junk"][..], "system, apps, dev"),
        (&["sweep"][..], "scan, clean, map"),
    ] {
        let output = sandbox.run(arguments);
        assert_eq!(output.status.code(), Some(1));
        let error = String::from_utf8_lossy(&output.stderr).into_owned();
        assert!(error.contains(fix), "{error}");
    }
}
