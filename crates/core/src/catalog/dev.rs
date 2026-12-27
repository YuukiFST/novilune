use std::path::PathBuf;
use std::time::Duration;

use super::versions::{name_and_version, parse_version, superseded};
use super::{Draft, Machine, below, file_name};
use crate::model::{Cost, Group, Item, NamePattern, Text, Tool};
use crate::{tools, walk};

/// Browsers Playwright downloads. Other tools keep profiles with logins in the
/// same folder, under names that also end in a number.
const PLAYWRIGHT_BROWSERS: &[&str] = &[
    "chromium",
    "chromium_headless_shell",
    "chromium_tip_of_tree",
    "chromium_tip_of_tree_headless_shell",
    "ffmpeg",
    "firefox",
    "firefox_beta",
    "webkit",
    "winldd",
];

const TWO_WEEKS: Duration = Duration::from_secs(14 * 86_400);

fn dev(slug: &str, name: Text, about: Text) -> Draft {
    Draft::new(Group::Dev, slug, name, about)
}

/// Package archives that are small enough to come back unnoticed.
fn package_cache(slug: &str, name: &str) -> Draft {
    dev(
        slug,
        Text::same(name),
        Text::new(
            "Downloaded packages. The next install downloads what it needs.",
            "Pacotes baixados. A próxima instalação baixa o que precisar.",
        ),
    )
    .cost(Cost::Download)
}

/// Gigabytes that most builds need, or that work offline only while they stay.
fn large_download(slug: &str, name: &str) -> Draft {
    dev(
        slug,
        Text::same(name),
        Text::new(
            "Downloaded dependencies. The next build downloads them again.",
            "Dependências baixadas. O próximo build baixa tudo de novo.",
        ),
    )
    .cost(Cost::Download)
    .not_recommended()
}

fn build_cache(slug: &str, name: &str) -> Draft {
    dev(
        slug,
        Text::same(name),
        Text::new(
            "Results of past builds. The next build takes longer.",
            "Resultados de builds passados. O próximo build demora mais.",
        ),
    )
    .cost(Cost::Rebuild)
}

fn old_versions(slug: &str, name: Text) -> Draft {
    dev(
        slug,
        name,
        Text::new(
            "Replaced by a newer version. A project that pins an old one downloads it again.",
            "Substituídas por uma versão nova. Um projeto que fixe uma antiga baixa de novo.",
        ),
    )
    .cost(Cost::Download)
    .not_recommended()
}

pub(super) fn items(machine: &Machine) -> Vec<Item> {
    let mut drafts = package_managers(machine);
    drafts.extend(toolchains(machine));
    drafts.extend(old_browsers(machine));
    drafts.extend(pnpm(machine));
    drafts.extend(editors(machine));
    drafts.extend(agent_leftovers(machine));
    machine.collect(drafts)
}

fn package_managers(machine: &Machine) -> Vec<Draft> {
    let (local, user) = (&machine.paths.local, &machine.paths.user);
    vec![
        // Beside them, npm-cache\_npx holds the programs that npx runs in place.
        package_cache("npm", "npm")
            .contents(below(local, &["npm-cache\\_cacache", "npm-cache\\_logs"])),
        package_cache("yarn", "Yarn")
            .contents(below(local, &["Yarn\\Cache", "Yarn\\Berry\\cache"])),
        package_cache("pnpm-metadata", "pnpm").contents([local.join("pnpm-cache")]),
        package_cache("bun", "Bun").contents([user.join(".bun\\install\\cache")]),
        package_cache("node-gyp", "node-gyp").contents([local.join("node-gyp\\Cache")]),
        package_cache("typescript", "TypeScript").contents([local.join("Microsoft\\TypeScript")]),
        package_cache("pip", "pip").contents([local.join("pip\\Cache")]),
        package_cache("uv", "uv").contents(uv_cache(machine)),
        // The virtual environments of Poetry live in the same Cache folder.
        package_cache("poetry", "Poetry")
            .contents(below(local, &["pypoetry\\Cache\\cache", "pypoetry\\Cache\\artifacts"])),
        package_cache("composer", "Composer")
            .contents(below(local, &["Composer\\files", "Composer\\repo", "Composer\\vcs"])),
        package_cache("nuget-http", "NuGet HTTP")
            .contents(below(local, &["NuGet\\v3-cache", "NuGet\\plugins-cache"])),
        package_cache("android", "Android SDK Manager").contents([user.join(".android\\cache")]),
        package_cache("deno", "Deno").trees(deno_caches(machine)),
        large_download("nuget", "NuGet").contents([user.join(".nuget\\packages")]),
        large_download("go-modules", "Go modules").contents([go_modules(machine)]),
        large_download("electron", "Electron")
            .contents(below(local, &["electron\\Cache", "electron-builder\\Cache"])),
        large_download("corepack", "Corepack").contents([local.join("node\\corepack")]),
        large_download("conda", "Conda").contents(conda_packages(machine)),
    ]
}

/// Marked by uv itself, so a variable that points elsewhere is not trusted.
fn uv_cache(machine: &Machine) -> Vec<PathBuf> {
    let moved = machine
        .folder_from_env("UV_CACHE_DIR")
        .filter(|cache| cache.join("CACHEDIR.TAG").is_file());
    moved
        .into_iter()
        .chain(below(&machine.paths.local, &["uv\\cache", "hermes\\cache\\uv"]))
        .collect()
}

/// Whole, as `go clean -modcache` does: half a module cache breaks builds.
fn go_modules(machine: &Machine) -> PathBuf {
    let from_path = machine.folder_from_env("GOPATH").map(|path| path.join("pkg\\mod"));
    machine
        .folder_from_env("GOMODCACHE")
        .or(from_path)
        .filter(|modules| modules.join("cache\\download").is_dir())
        .unwrap_or_else(|| machine.paths.user.join("go\\pkg\\mod"))
}

/// The rest of the Deno folder holds `Deno.openKv` databases and Web Storage.
fn deno_caches(machine: &Machine) -> Vec<PathBuf> {
    let deno = machine.paths.local.join("deno");
    let mut caches = below(&deno, &["npm", "deps", "remote", "gen"]);
    let databases = walk::list(&deno).unwrap_or_default().into_iter();
    caches.extend(
        databases
            .filter(|entry| !entry.is_dir() && entry.name.to_string_lossy().contains("_cache_v"))
            .map(|entry| deno.join(entry.name)),
    );
    caches
}

fn conda_packages(machine: &Machine) -> Vec<PathBuf> {
    let user = &machine.paths.user;
    let mut packages: Vec<PathBuf> =
        below(user, &["miniconda3", "anaconda3", "miniforge3", "mambaforge"])
            .into_iter()
            .filter(|install| install.join("conda-meta").is_dir())
            .map(|install| install.join("pkgs"))
            .collect();
    packages.push(user.join(".conda\\pkgs"));
    packages
}

fn toolchains(machine: &Machine) -> Vec<Draft> {
    let (local, user) = (&machine.paths.local, &machine.paths.user);
    let cargo = machine.folder_from_env("CARGO_HOME").unwrap_or_else(|| user.join(".cargo"));
    let rustup = machine.folder_from_env("RUSTUP_HOME").unwrap_or_else(|| user.join(".rustup"));
    let mut gradle_homes = vec![user.join(".gradle")];
    gradle_homes.extend(machine.folder_from_env("GRADLE_USER_HOME"));
    gradle_homes.extend(machine.paths.drives.iter().map(|drive| drive.join(".gradle")));

    vec![
        large_download("cargo", "Cargo").contents(below(
            &cargo,
            &["registry\\cache", "registry\\src", "registry\\index", "git\\db", "git\\checkouts"],
        )),
        dev(
            "rustup",
            Text::new("rustup leftovers", "Restos do rustup"),
            Text::new(
                "Unfinished downloads and temporary files. Toolchains stay.",
                "Downloads incompletos e arquivos temporários. As toolchains ficam.",
            ),
        )
        .contents(below(&rustup, &["downloads", "tmp"])),
        large_download("gradle", "Gradle").contents(
            gradle_homes.iter().flat_map(|home| below(home, &["caches", "wrapper\\dists"])),
        ),
        build_cache("go-build", "Go build").contents([local.join("go-build")]),
        package_cache("onnxruntime", "ONNX Runtime (Rust)")
            .contents_older_than(TWO_WEEKS, [local.join("ort.pyke.io\\dfbin")]),
        build_cache("vcpkg", "vcpkg").not_recommended().contents([local.join("vcpkg\\archives")]),
        package_cache("scoop", "Scoop").contents([user.join("scoop\\cache")]),
        build_cache("sccache", "sccache").contents([local.join("Mozilla\\sccache")]),
    ]
}

fn old_browsers(machine: &Machine) -> [Draft; 3] {
    let local = &machine.paths.local;
    let playwright = machine
        .folder_from_env("PLAYWRIGHT_BROWSERS_PATH")
        .unwrap_or_else(|| local.join("ms-playwright"));
    let playwright_revision = |name: &str| {
        name_and_version(name)
            .filter(|(browser, _)| PLAYWRIGHT_BROWSERS.contains(&browser.as_str()))
    };
    let puppeteer = machine.paths.user.join(".cache\\puppeteer");
    [
        old_versions(
            "playwright",
            Text::new("Old Playwright browsers", "Navegadores antigos do Playwright"),
        )
        .trees(superseded(&playwright, playwright_revision)),
        old_versions(
            "puppeteer",
            Text::new("Old Puppeteer browsers", "Navegadores antigos do Puppeteer"),
        )
        .trees(
            walk::subfolders(&puppeteer)
                .iter()
                .flat_map(|browser| superseded(browser, name_and_version)),
        ),
        old_versions("cypress", Text::new("Old Cypress versions", "Versões antigas do Cypress"))
            .trees(superseded(&local.join("Cypress\\Cache"), |name| {
                Some((String::new(), parse_version(name)?))
            })),
    ]
}

fn pnpm(machine: &Machine) -> Vec<Draft> {
    let store = tools::pnpm_store(machine.paths);
    let old_layouts =
        superseded(&store, |name| Some((String::new(), parse_version(name.strip_prefix('v')?)?)));
    let mut drafts = vec![
        old_versions("pnpm-old-stores", Text::new("Old pnpm stores", "Stores antigos do pnpm"))
            .trees(old_layouts),
    ];
    let can_prune = !machine.paths.sandboxed && store.is_dir() && tools::pnpm_program().is_some();
    if can_prune {
        drafts.push(
            dev(
                "pnpm-prune",
                Text::new("Unused pnpm packages", "Pacotes pnpm sem uso"),
                Text::new(
                    "Packages that no project uses anymore, removed by pnpm itself.",
                    "Pacotes que nenhum projeto usa mais, removidos pelo próprio pnpm.",
                ),
            )
            .tool(Tool::PnpmStorePrune),
        );
    }
    drafts
}

fn editors(machine: &Machine) -> [Draft; 2] {
    let local = &machine.paths.local;
    let jetbrains = walk::subfolders(&local.join("JetBrains"));
    let android_studio = walk::subfolders(&local.join("Google"))
        .into_iter()
        .filter(|folder| file_name(folder).starts_with("AndroidStudio"));
    let visual_studio = walk::subfolders(&local.join("Microsoft\\VisualStudio"));
    [
        dev(
            "jetbrains",
            Text::same("JetBrains IDEs"),
            Text::new(
                "Indexes and logs. The IDE indexes your projects again; local history stays.",
                "Índices e logs. A IDE indexa seus projetos de novo; o histórico local fica.",
            ),
        )
        .cost(Cost::Rebuild)
        .not_recommended()
        .contents(
            jetbrains
                .into_iter()
                .chain(android_studio)
                .flat_map(|ide| below(&ide, &["caches", "log"])),
        ),
        dev(
            "visual-studio",
            Text::same("Visual Studio"),
            Text::new(
                "Extension cache. Visual Studio rebuilds it on the next start.",
                "Cache de extensões. O Visual Studio refaz na próxima abertura.",
            ),
        )
        .cost(Cost::Rebuild)
        .contents(visual_studio.iter().map(|version| version.join("ComponentModelCache"))),
    ]
}

fn agent_leftovers(machine: &Machine) -> [Draft; 2] {
    let user = &machine.paths.user;
    // opencode copies its service binary once per process id.
    let opencode = user.join(".cache\\opencode");
    let stale_binaries = walk::list(&opencode)
        .unwrap_or_default()
        .into_iter()
        .filter(|entry| !entry.is_dir())
        .filter(|entry| {
            opencode_service_pid(&entry.name.to_string_lossy())
                .is_some_and(|pid| !machine.processes.has_pid(pid))
        })
        .map(|entry| opencode.join(entry.name));
    [
        dev(
            "opencode",
            Text::new("opencode leftovers", "Restos do opencode"),
            Text::new(
                "Copies of its service from sessions that ended.",
                "Cópias do serviço de sessões que já terminaram.",
            ),
        )
        .trees(stale_binaries),
        dev(
            "t3-logs",
            Text::new("T3 Code logs", "Logs do T3 Code"),
            Text::new(
                "Old logs that were already rotated. The current one stays.",
                "Logs antigos já rotacionados. O atual fica.",
            ),
        )
        .files(user.join(".t3\\userdata\\logs"), NamePattern::NumberedAfter(".ndjson.".into()))
        .files(
            user.join(".t3\\userdata\\logs\\provider"),
            NamePattern::NumberedAfter(".log.".into()),
        ),
    ]
}

/// `opencode-service-1234-abc.exe` belongs to process 1234.
fn opencode_service_pid(name: &str) -> Option<u32> {
    let rest = name.strip_prefix("opencode-service-")?;
    if !name.ends_with(".exe") {
        return None;
    }
    rest.split_once('-')?.0.parse().ok()
}
