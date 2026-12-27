use std::collections::BTreeSet;
use std::path::PathBuf;

use crate::model::ItemKey;
use crate::paths::SystemPaths;
use crate::win;

/// What was running when the snapshot was taken. Empty in a sandbox.
pub(crate) struct Processes(Vec<(u32, String)>);

/// `(key prefix, process names, name shown to the user)`. App caches are not
/// here: they can go while the app is open, and only start unselected. A toolchain that loses half of its
/// cache in the middle of a build fails in confusing ways.
const TOOLCHAINS: &[(&str, &[&str], &str)] = &[
    ("dev/cargo", &["cargo", "rustc"], "Cargo"),
    ("dev/rustup", &["rustup", "cargo", "rustc"], "Rust"),
    ("project/rust/", &["cargo", "rustc"], "Cargo"),
    ("dev/uv", &["uv", "uvx"], "uv"),
    ("dev/go-", &["go"], "Go"),
    ("dev/onnxruntime", &["cargo", "rustc"], "Cargo"),
    ("dev/gradle", &["java", "javaw"], "Java"),
    ("project/java/", &["java", "javaw"], "Java"),
    ("project/dotnet/", &["devenv"], "Visual Studio"),
    ("project/dotnet/", &["msbuild"], "MSBuild"),
    ("project/unity/", &["unity"], "Unity"),
    ("project/unreal/", &["unrealeditor", "ue4editor"], "Unreal Editor"),
    ("dev/visual-studio", &["devenv"], "Visual Studio"),
    ("dev/jetbrains", &["idea64"], "IntelliJ IDEA"),
    ("dev/jetbrains", &["pycharm64"], "PyCharm"),
    ("dev/jetbrains", &["webstorm64"], "WebStorm"),
    ("dev/jetbrains", &["phpstorm64"], "PhpStorm"),
    ("dev/jetbrains", &["rider64"], "Rider"),
    ("dev/jetbrains", &["clion64"], "CLion"),
    ("dev/jetbrains", &["goland64"], "GoLand"),
    ("dev/jetbrains", &["rubymine64"], "RubyMine"),
    ("dev/jetbrains", &["datagrip64"], "DataGrip"),
    ("dev/jetbrains", &["rustrover64"], "RustRover"),
    ("dev/jetbrains", &["studio64"], "Android Studio"),
];

impl Processes {
    pub(crate) fn snapshot(paths: &SystemPaths) -> Self {
        if paths.sandboxed {
            return Self(Vec::new());
        }
        let lowercase_stem = |name: String| {
            let name = name.to_lowercase();
            name.strip_suffix(".exe").unwrap_or(&name).to_owned()
        };
        Self(win::processes().into_iter().map(|(pid, name)| (pid, lowercase_stem(name))).collect())
    }

    pub(crate) fn is_running(&self, name: &str) -> bool {
        self.0.iter().any(|(_, running)| running == name)
    }

    pub(crate) fn has_pid(&self, pid: u32) -> bool {
        self.0.iter().any(|(running, _)| *running == pid)
    }

    /// The program that forbids cleaning `key` right now.
    pub(crate) fn holding(&self, key: &ItemKey) -> Option<String> {
        TOOLCHAINS
            .iter()
            .filter(|(prefix, ..)| key.0.starts_with(prefix))
            .find(|(_, names, _)| names.iter().any(|name| self.is_running(name)))
            .map(|(.., label)| (*label).to_owned())
    }

    /// Files loaded by every process called one of `names`; `None` when some
    /// process hides them.
    pub(crate) fn loaded_files(&self, names: &[&str]) -> Option<BTreeSet<PathBuf>> {
        let mut files = BTreeSet::new();
        for (pid, _) in self.0.iter().filter(|(_, name)| names.contains(&name.as_str())) {
            let modules =
                win::module_paths(*pid).or_else(|| win::image_path(*pid).map(|path| vec![path]))?;
            files.extend(modules);
        }
        Some(files)
    }
}
