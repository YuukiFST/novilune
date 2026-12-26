use std::path::PathBuf;

use super::chromium::{self, CACHES};
use super::{Draft, Machine, below, file_name};
use crate::model::{Cost, Group, Item, Text};
use crate::walk;
use crate::win::{self, Hive};

pub(super) fn items(machine: &Machine) -> Vec<Item> {
    let mut apps = chromium::caches_by_app(machine);
    for (name, caches) in other_apps(machine) {
        apps.entry(name.to_owned()).or_default().extend(caches);
    }
    let drafts = apps.into_iter().map(|(name, caches)| {
        Draft::new(
            Group::Apps,
            slug(&name),
            Text::same(name),
            Text::new(
                "Cached files. Logins, history and settings stay.",
                "Arquivos em cache. Logins, histórico e configurações ficam.",
            ),
        )
        .cost(Cost::Rebuild)
        .trees(caches)
    });
    machine.collect(drafts.chain([updaters(machine)]))
}

fn other_apps(machine: &Machine) -> Vec<(&'static str, Vec<PathBuf>)> {
    let local = &machine.paths.local;
    let mut apps = vec![
        ("Steam", steam_caches(machine)),
        (
            "Battle.net",
            vec![
                local.join("Battle.net\\Cache"),
                machine.paths.program_data.join("Blizzard Entertainment\\Battle.net\\Cache"),
            ],
        ),
        (
            "Epic Games",
            walk::subfolders(&local.join("EpicGamesLauncher\\Saved"))
                .into_iter()
                .filter(|folder| file_name(folder).to_lowercase().starts_with("webcache"))
                // The rest of webcache holds the login.
                .flat_map(|folder| below(&folder, CACHES))
                .collect(),
        ),
    ];
    for (name, profiles) in [
        ("Firefox", "Mozilla\\Firefox\\Profiles"),
        ("Thunderbird", "Thunderbird\\Profiles"),
        ("LibreWolf", "librewolf\\Profiles"),
        ("Zen Browser", "zen\\Profiles"),
    ] {
        let caches = walk::subfolders(&local.join(profiles))
            .iter()
            .flat_map(|profile| below(profile, &["cache2", "startupCache"]))
            .collect();
        apps.push((name, caches));
    }
    apps
}

fn steam_caches(machine: &Machine) -> Vec<PathBuf> {
    let web = machine.paths.local.join("Steam\\htmlcache");
    // The rest of htmlcache holds the cookies of the Steam pages.
    let mut caches = below(&web, CACHES);
    caches.extend(below(&web.join("Default"), CACHES));

    let install = if machine.paths.sandboxed {
        Some(machine.paths.program_files_x86.join("Steam"))
    } else {
        win::registry_string(Hive::CurrentUser, "Software\\Valve\\Steam", "SteamPath")
            .or_else(|| {
                win::registry_string(
                    Hive::LocalMachine,
                    "SOFTWARE\\WOW6432Node\\Valve\\Steam",
                    "InstallPath",
                )
            })
            .map(|path| PathBuf::from(path.replace('/', "\\")))
    };
    if let Some(install) = install.filter(|path| path.is_absolute()) {
        // appcache\stats may hold achievements earned offline.
        caches.extend(below(
            &install.join("appcache"),
            &["httpcache", "librarycache", "appinfo.vdf", "packageinfo.vdf"],
        ));
    }
    caches
}

/// Any program may call its folder `something-updater`, so only the names
/// electron-updater uses go.
const ELECTRON_UPDATER_FILES: &[&str] =
    &["installer.exe", "pending", "current.blockmap", "package.7z"];

/// Electron updaters keep the last installer after using it.
fn updaters(machine: &Machine) -> Draft {
    let leftovers = walk::subfolders(&machine.paths.local)
        .into_iter()
        .filter(|folder| file_name(folder).to_lowercase().ends_with("-updater"))
        .flat_map(|folder| below(&folder, ELECTRON_UPDATER_FILES));
    Draft::new(
        Group::Apps,
        "installers",
        Text::new("Used app installers", "Instaladores de apps já usados"),
        Text::new(
            "Downloaded by apps to update themselves and never deleted.",
            "Baixados por apps para se atualizar e nunca apagados.",
        ),
    )
    .trees(leftovers)
}

fn slug(name: &str) -> String {
    let words: Vec<String> = name
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
        .collect();
    words.join("-")
}
