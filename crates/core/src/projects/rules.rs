//! What counts as build output, and the manifest that proves it.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use crate::model::{Cost, Text};
use crate::paths::verbatim;
use crate::walk::{self, Entry};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Ecosystem {
    Rust,
    Node,
    Python,
    PythonEnvironment,
    DotNet,
    Java,
    Dart,
    Zig,
    CMake,
    Unity,
    Unreal,
    Godot,
    Elixir,
    Terraform,
}

impl Ecosystem {
    pub(crate) fn slug(self) -> &'static str {
        match self {
            Ecosystem::Rust => "rust",
            Ecosystem::Node => "node",
            Ecosystem::Python => "python",
            Ecosystem::PythonEnvironment => "python-venv",
            Ecosystem::DotNet => "dotnet",
            Ecosystem::Java => "java",
            Ecosystem::Dart => "dart",
            Ecosystem::Zig => "zig",
            Ecosystem::CMake => "cmake",
            Ecosystem::Unity => "unity",
            Ecosystem::Unreal => "unreal",
            Ecosystem::Godot => "godot",
            Ecosystem::Elixir => "elixir",
            Ecosystem::Terraform => "terraform",
        }
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Ecosystem::Rust => "Rust",
            Ecosystem::Node => "Node",
            Ecosystem::Python => "Python",
            Ecosystem::PythonEnvironment => "Python venv",
            Ecosystem::DotNet => ".NET",
            Ecosystem::Java => "Java",
            Ecosystem::Dart => "Dart",
            Ecosystem::Zig => "Zig",
            Ecosystem::CMake => "CMake",
            Ecosystem::Unity => "Unity",
            Ecosystem::Unreal => "Unreal",
            Ecosystem::Godot => "Godot",
            Ecosystem::Elixir => "Elixir",
            Ecosystem::Terraform => "Terraform",
        }
    }

    pub(crate) fn about(self, cost: Cost) -> Text {
        match self {
            Ecosystem::Rust => Text::new(
                "Compiled output in target. The next build takes longer.",
                "Resultado de compilação em target. A próxima compilação demora mais.",
            ),
            Ecosystem::Node if cost == Cost::Download => Text::new(
                "Installed packages and build caches. Run the package manager's install again to use the project.",
                "Pacotes instalados e caches de build. Instale os pacotes de novo para usar o projeto.",
            ),
            Ecosystem::Node => Text::new(
                "Build caches. The next build takes longer.",
                "Caches de build. O próximo build demora mais.",
            ),
            Ecosystem::Python => Text::new(
                "Bytecode, test and lint caches. Python recreates them.",
                "Caches de bytecode, testes e lint. O Python recria sozinho.",
            ),
            Ecosystem::PythonEnvironment => Text::new(
                "Virtual environments with installed packages. You have to create them again.",
                "Ambientes virtuais com pacotes instalados. Você precisa criá-los de novo.",
            ),
            Ecosystem::DotNet => Text::new(
                "Compiled output in bin and obj. The next build takes longer.",
                "Resultado de compilação em bin e obj. A próxima compilação demora mais.",
            ),
            Ecosystem::Java => Text::new(
                "Gradle or Maven build output. The next build takes longer.",
                "Resultado de build do Gradle ou Maven. O próximo build demora mais.",
            ),
            Ecosystem::Unity => Text::new(
                "Imported assets and packages. The next open imports all of it again, which can take long.",
                "Assets importados e pacotes. A próxima abertura importa tudo de novo e pode demorar.",
            ),
            Ecosystem::Unreal => Text::new(
                "Intermediate files and derived data. Unreal rebuilds them on the next open.",
                "Arquivos intermediários e dados derivados. A Unreal refaz tudo ao abrir.",
            ),
            Ecosystem::Godot => Text::new(
                "Imported assets. Godot imports them again on the next open.",
                "Assets importados. O Godot importa de novo ao abrir.",
            ),
            Ecosystem::Elixir => Text::new(
                "Compiled output and dependencies. Run mix deps.get to use the project again.",
                "Compilação e dependências. Rode mix deps.get para usar o projeto de novo.",
            ),
            Ecosystem::Terraform => Text::new(
                "Downloaded providers. Run terraform init to use the project again.",
                "Providers baixados. Rode terraform init para usar o projeto de novo.",
            ),
            Ecosystem::Dart | Ecosystem::Zig | Ecosystem::CMake => Text::new(
                "Build output. The next build takes longer.",
                "Resultado de build. O próximo build demora mais.",
            ),
        }
    }
}

enum Evidence {
    /// One of these files beside it, lowercase.
    File(&'static [&'static str]),
    /// A file with one of these extensions beside it.
    Extension(&'static [&'static str]),
    UnityProject,
    /// `pyvenv.cfg` inside, and a file that says how to create it again beside it.
    VirtualEnvironment,
    /// The name belongs to one tool only.
    OwnName,
}

pub(crate) struct Rule {
    pub ecosystem: Ecosystem,
    /// Path from the folder that holds the manifest. A trailing `*` in the
    /// first part matches any ending.
    parts: &'static [&'static str],
    evidence: Evidence,
    pub cost: Cost,
}

const fn rule(
    ecosystem: Ecosystem,
    parts: &'static [&'static str],
    evidence: Evidence,
    cost: Cost,
) -> Rule {
    Rule { ecosystem, parts, evidence, cost }
}

const PACKAGE_JSON: &[&str] = &["package.json"];
const GRADLE: &[&str] =
    &["build.gradle", "build.gradle.kts", "settings.gradle", "settings.gradle.kts"];
const DOTNET: &[&str] = &["csproj", "fsproj", "vbproj"];
const PYTHON_MANIFESTS: &[&str] = &["requirements.txt", "pyproject.toml", "uv.lock", "pipfile"];

const RULES: &[Rule] = {
    use Cost::{Download, Rebuild};
    use Ecosystem::*;
    use Evidence::*;
    &[
        rule(Rust, &["target"], File(&["cargo.toml"]), Rebuild),
        rule(Java, &["target"], File(&["pom.xml"]), Rebuild),
        rule(Java, &["build"], File(GRADLE), Rebuild),
        rule(Java, &[".gradle"], File(GRADLE), Rebuild),
        rule(Node, &["node_modules"], File(PACKAGE_JSON), Download),
        rule(Node, &[".next"], File(PACKAGE_JSON), Rebuild),
        rule(Node, &[".nuxt"], File(PACKAGE_JSON), Rebuild),
        rule(Node, &[".svelte-kit"], File(PACKAGE_JSON), Rebuild),
        rule(Node, &[".turbo"], File(PACKAGE_JSON), Rebuild),
        rule(Node, &[".parcel-cache"], File(PACKAGE_JSON), Rebuild),
        rule(Node, &[".vite"], File(PACKAGE_JSON), Rebuild),
        rule(Node, &[".angular", "cache"], File(PACKAGE_JSON), Rebuild),
        rule(Node, &[".astro"], File(PACKAGE_JSON), Rebuild),
        rule(Python, &["__pycache__"], Extension(&["py"]), Rebuild),
        rule(Python, &[".pytest_cache"], OwnName, Rebuild),
        rule(Python, &[".mypy_cache"], OwnName, Rebuild),
        rule(Python, &[".ruff_cache"], OwnName, Rebuild),
        rule(
            PythonEnvironment,
            &[".tox"],
            File(&["tox.ini", "pyproject.toml", "setup.cfg"]),
            Download,
        ),
        rule(PythonEnvironment, &[".venv"], VirtualEnvironment, Download),
        rule(PythonEnvironment, &["venv"], VirtualEnvironment, Download),
        // Library\PackageCache comes from the network.
        rule(Unity, &["library"], UnityProject, Download),
        rule(Unity, &["temp"], UnityProject, Rebuild),
        rule(Unity, &["logs"], UnityProject, Rebuild),
        rule(Unity, &["obj"], UnityProject, Rebuild),
        rule(DotNet, &["obj"], Extension(DOTNET), Rebuild),
        // Only the standard configurations: people keep other things in bin.
        rule(DotNet, &["bin", "debug"], Extension(DOTNET), Rebuild),
        rule(DotNet, &["bin", "release"], Extension(DOTNET), Rebuild),
        rule(Dart, &[".dart_tool"], File(&["pubspec.yaml"]), Rebuild),
        rule(Dart, &["build"], File(&["pubspec.yaml"]), Rebuild),
        rule(Zig, &["zig-out"], File(&["build.zig"]), Rebuild),
        rule(Zig, &[".zig-cache"], File(&["build.zig"]), Rebuild),
        rule(Zig, &["zig-cache"], File(&["build.zig"]), Rebuild),
        rule(CMake, &["cmake-build-*"], File(&["cmakelists.txt"]), Rebuild),
        rule(Unreal, &["intermediate"], Extension(&["uproject"]), Rebuild),
        rule(Unreal, &["deriveddatacache"], Extension(&["uproject"]), Rebuild),
        rule(Godot, &[".godot"], File(&["project.godot"]), Rebuild),
        rule(Elixir, &["_build"], File(&["mix.exs"]), Rebuild),
        rule(Elixir, &["deps"], File(&["mix.exs"]), Download),
        // terraform.tfstate also lives in .terraform, so only the providers go.
        rule(Terraform, &[".terraform", "providers"], Extension(&["tf"]), Download),
    ]
};

const MANIFESTS: &[&str] = &[
    "cargo.toml",
    "package.json",
    "pyproject.toml",
    "requirements.txt",
    "setup.py",
    "pipfile",
    "pom.xml",
    "build.gradle",
    "build.gradle.kts",
    "settings.gradle",
    "settings.gradle.kts",
    "pubspec.yaml",
    "build.zig",
    "cmakelists.txt",
    "project.godot",
    "mix.exs",
];
const MANIFEST_EXTENSIONS: &[&str] = &["sln", "slnx", "csproj", "fsproj", "vbproj", "uproject"];

fn first_part_matches(rule: &Rule, name: &str) -> bool {
    match rule.parts[0].strip_suffix('*') {
        Some(prefix) => name.starts_with(prefix),
        None => name == rule.parts[0],
    }
}

/// Whether a folder of this name belongs to a build and not to the source.
pub(crate) fn is_output_name(name: &str) -> bool {
    RULES
        .iter()
        // "temp", "logs" and "library" are too common to mean Unity by themselves.
        .filter(|rule| rule.ecosystem != Ecosystem::Unity)
        .any(|rule| first_part_matches(rule, name))
}

/// Names inside one folder, lowercase, plus the real spelling of the folders.
pub(crate) struct Listing {
    pub dir: PathBuf,
    pub files: Vec<String>,
    pub folders: Vec<(String, OsString)>,
}

impl Listing {
    pub(crate) fn read(dir: &Path) -> Option<Self> {
        let mut listing = Self { dir: dir.to_path_buf(), files: Vec::new(), folders: Vec::new() };
        for entry in walk::list(&verbatim(dir)).ok()? {
            let Some(name) = entry.path.file_name() else {
                continue;
            };
            let lowercase = name.to_string_lossy().to_lowercase();
            if !entry.is_dir() {
                listing.files.push(lowercase);
            } else if !entry.is_link() {
                listing.folders.push((lowercase, name.to_os_string()));
            }
        }
        Some(listing)
    }

    fn has_file(&self, names: &[&str]) -> bool {
        self.files.iter().any(|file| names.contains(&file.as_str()))
    }

    fn has_extension(&self, extensions: &[&str]) -> bool {
        self.files.iter().any(|file| {
            file.rsplit_once('.').is_some_and(|(_, extension)| extensions.contains(&extension))
        })
    }

    pub(crate) fn has_folder(&self, name: &str) -> bool {
        self.folders.iter().any(|(folder, _)| folder == name)
    }

    pub(crate) fn has_manifest(&self) -> bool {
        self.has_file(MANIFESTS)
            || self.has_extension(MANIFEST_EXTENSIONS)
            || self.is_unity_project()
    }

    /// `resources` of an Electron app: its node_modules came with the installer
    /// and cannot be reinstalled.
    pub(crate) fn is_installed_program(&self) -> bool {
        self.dir.file_name().is_some_and(|name| name.eq_ignore_ascii_case("resources"))
            && (self.has_file(&["app.asar"]) || self.dir.join("app").join("package.json").is_file())
    }

    fn is_unity_project(&self) -> bool {
        self.has_folder("assets")
            && self.has_folder("projectsettings")
            && self.dir.join("ProjectSettings").join("ProjectVersion.txt").is_file()
    }

    fn proves(&self, rule: &Rule, output: &Path) -> bool {
        match &rule.evidence {
            Evidence::File(names) => self.has_file(names),
            Evidence::Extension(extensions) => self.has_extension(extensions),
            Evidence::UnityProject => self.is_unity_project(),
            Evidence::VirtualEnvironment => {
                output.join("pyvenv.cfg").is_file() && self.has_file(PYTHON_MANIFESTS)
            }
            Evidence::OwnName => true,
        }
    }

    /// Build output directly under this folder, each path once.
    pub(crate) fn outputs(&self) -> Vec<(&'static Rule, PathBuf)> {
        let mut found: Vec<(&'static Rule, PathBuf)> = Vec::new();
        for rule in RULES {
            for (lowercase, name) in &self.folders {
                if !first_part_matches(rule, lowercase) {
                    continue;
                }
                let mut output = self.dir.join(name);
                output.extend(&rule.parts[1..]);
                let is_new = !found.iter().any(|(_, known)| *known == output);
                if is_new && self.proves(rule, &output) && is_real_folder(&output) {
                    found.push((rule, output));
                }
            }
        }
        found
    }
}

fn is_real_folder(path: &Path) -> bool {
    Entry::read(verbatim(path)).is_ok_and(|entry| entry.is_dir() && !entry.is_link())
}

/// Whether `path` still is build output with its manifest beside it.
pub(crate) fn is_artifact(path: &Path) -> bool {
    RULES
        .iter()
        .any(|rule| manifest_folder(rule, path).is_some_and(|listing| listing.proves(rule, path)))
}

fn manifest_folder(rule: &Rule, path: &Path) -> Option<Listing> {
    let mut rest = path;
    for (index, part) in rule.parts.iter().enumerate().rev() {
        let name = rest.file_name()?.to_string_lossy().to_lowercase();
        let is_match = if index == 0 { first_part_matches(rule, &name) } else { name == *part };
        if !is_match {
            return None;
        }
        rest = rest.parent()?;
    }
    Listing::read(rest)
}
