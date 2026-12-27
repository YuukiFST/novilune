use std::path::{Path, PathBuf};
use std::time::Duration;

use rayon::prelude::*;

use super::chromium::{self, CACHES};
use super::{Draft, Machine, below, file_name};
use crate::model::{Cost, Group, Item, Text};
use crate::walk;
use crate::win::{self, Hive};

pub(super) fn items(machine: &Machine) -> Vec<Item> {
    let (mut apps, (updaters, installers)) = rayon::join(
        || chromium::apps(machine),
        || rayon::join(|| updaters(machine), || browser_installers(machine)),
    );
    for (name, is_open, caches) in other_apps(machine) {
        let app = apps.entry(name.to_owned()).or_default();
        app.caches.extend(caches);
        app.is_open |= is_open;
    }
    let drafts = apps.into_iter().map(|(name, app)| {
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
        .in_use(app.is_open)
        .trees(app.caches)
    });
    machine.collect(drafts.chain([updaters, installers, unity_downloads(machine)]))
}

/// `(name, whether it is open, caches)`.
fn other_apps(machine: &Machine) -> Vec<(&'static str, bool, Vec<PathBuf>)> {
    let local = &machine.paths.local;
    let is_open = |process: &str| machine.processes.is_running(process);
    let mut apps = vec![
        ("Steam", is_open("steam"), steam_caches(machine)),
        (
            "Battle.net",
            is_open("battle.net"),
            vec![
                local.join("Battle.net\\Cache"),
                machine.paths.program_data.join("Blizzard Entertainment\\Battle.net\\Cache"),
            ],
        ),
        ("Telegram", is_open("telegram"), telegram_caches(machine)),
        (
            "Epic Games Overlay",
            // The search for Chromium apps, which finds it too, tells.
            false,
            walk::subfolders(&local.join("Epic Games\\EOSOverlay\\BrowserCache"))
                .iter()
                .flat_map(|folder| below(folder, CACHES))
                .collect(),
        ),
        (
            "Epic Games",
            is_open("epicgameslauncher"),
            walk::subfolders(&local.join("EpicGamesLauncher\\Saved"))
                .into_iter()
                .filter(|folder| file_name(folder).to_lowercase().starts_with("webcache"))
                // The rest of webcache holds the login.
                .flat_map(|folder| below(&folder, CACHES))
                .collect(),
        ),
    ];
    for (name, process, profiles) in [
        ("Firefox", "firefox", "Mozilla\\Firefox\\Profiles"),
        ("Thunderbird", "thunderbird", "Thunderbird\\Profiles"),
        ("LibreWolf", "librewolf", "librewolf\\Profiles"),
        ("Zen Browser", "zen", "zen\\Profiles"),
    ] {
        let caches = walk::subfolders(&local.join(profiles))
            .iter()
            .flat_map(|profile| below(profile, &["cache2", "startupCache"]))
            .collect();
        apps.push((name, is_open(process), caches));
    }
    apps
}

/// The rest of `tdata` is the login.
fn telegram_caches(machine: &Machine) -> Vec<PathBuf> {
    walk::subfolders(&machine.paths.roaming.join("Telegram Desktop\\tdata"))
        .iter()
        .filter(|folder| file_name(folder).starts_with("user_data"))
        .flat_map(|account| below(account, &["cache", "media_cache"]))
        .collect()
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

const WEEK: Duration = Duration::from_secs(7 * 86_400);
const MONTH: Duration = Duration::from_secs(30 * 86_400);

/// Any program may call its folder `something-updater`, so only the names
/// electron-updater uses go.
const ELECTRON_UPDATER_FILES: &[&str] = &["installer.exe", "current.blockmap", "package.7z"];

/// Electron updaters keep the last installer after using it.
fn updaters(machine: &Machine) -> Draft {
    let folders: Vec<PathBuf> = walk::subfolders(&machine.paths.local)
        .into_iter()
        .filter(|folder| file_name(folder).to_lowercase().ends_with("-updater"))
        .collect();
    let leftovers = folders.iter().flat_map(|folder| below(folder, ELECTRON_UPDATER_FILES));
    // `pending` may hold an update that installs when the app opens again.
    let pending = folders.iter().map(|folder| folder.join("pending"));
    Draft::new(
        Group::Apps,
        "installers",
        Text::new("Used app installers", "Instaladores de apps já usados"),
        Text::new(
            "Downloaded by apps to update themselves and never deleted.",
            "Baixados por apps para se atualizar e nunca apagados.",
        ),
    )
    .cost(Cost::Download)
    .trees(leftovers)
    .contents_older_than(WEEK, pending)
}

/// Chromium keeps the archive it was installed from in each version folder;
/// newer releases delete it themselves.
fn browser_installers(machine: &Machine) -> Draft {
    let archives: Vec<PathBuf> = walk::subfolders(&machine.paths.local)
        .into_par_iter()
        .flat_map_iter(|vendor| {
            let mut products = walk::subfolders(&vendor);
            products.push(vendor);
            products
        })
        .flat_map_iter(|product| walk::subfolders(&product.join("Application")))
        .map(|version| version.join("Installer"))
        .filter(|installer| installer.join("setup.exe").is_file())
        .map(|installer| installer.join("chrome.7z"))
        .filter(|archive| is_older_than(WEEK, archive))
        .collect();
    Draft::new(
        Group::Apps,
        "browser-installers",
        Text::new("Used browser installers", "Instaladores de navegadores já usados"),
        Text::new(
            "The archive each browser was installed from. Only an offline repair needs it.",
            "O pacote de onde cada navegador foi instalado. Só um reparo sem internet precisa dele.",
        ),
    )
    .cost(Cost::Download)
    .trees(archives)
}

/// Content that Unity games fetch from their servers: `<game>\\<bundle>\\<hash>`
/// with `__data` and `__info` inside.
fn unity_downloads(machine: &Machine) -> Draft {
    let bundles = walk::subfolders(&machine.paths.local_low.join("Unity"))
        .into_iter()
        .flat_map(|game| walk::subfolders(&game))
        .filter(|bundle| {
            let versions = walk::subfolders(bundle);
            !versions.is_empty()
                && versions.iter().all(|version| {
                    let data = version.join("__data");
                    version.join("__info").is_file() && is_older_than(MONTH, &data)
                })
        });
    Draft::new(
        Group::Apps,
        "unity-downloads",
        Text::new("Unity game downloads", "Conteúdo baixado por jogos Unity"),
        Text::new(
            "Not used for a month. The game downloads it again, unless its servers have closed.",
            "Sem uso há um mês. O jogo baixa de novo, a não ser que o servidor dele tenha fechado.",
        ),
    )
    .cost(Cost::Download)
    .not_recommended()
    .trees(bundles)
}

fn is_older_than(age: Duration, path: &Path) -> bool {
    let written = path.metadata().and_then(|metadata| metadata.modified());
    written.is_ok_and(|time| time.elapsed().is_ok_and(|elapsed| elapsed > age))
}

fn slug(name: &str) -> String {
    let words: Vec<String> = name
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
        .collect();
    words.join("-")
}
