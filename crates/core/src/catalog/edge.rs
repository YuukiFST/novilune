//! Versions of Edge, WebView2 and EdgeCore that updates left installed.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use super::versions::{Version, parse_version};
use super::{Draft, Machine, file_name};
use crate::model::{Group, Text};
use crate::walk;
use crate::win::{self, Hive};

const PRODUCTS: &[&str] = &["Edge\\Application", "EdgeWebView\\Application", "EdgeCore"];
const PROCESSES: &[&str] = &["msedge", "msedgewebview2"];

pub(super) fn old_versions(machine: &Machine) -> Draft {
    let paths = machine.paths;
    Draft::new(
        Group::Deep,
        "edge-old-versions",
        Text::new("Old Edge and WebView2 versions", "Versões antigas do Edge e do WebView2"),
        Text::new(
            "Left behind by updates. The current version stays.",
            "Deixadas para trás por atualizações. A versão atual fica.",
        ),
    )
    .needs_admin()
    .trees(removable_folders(machine))
    .contents([paths.program_files_x86.join("Microsoft\\EdgeUpdate\\Download")])
}

fn removable_folders(machine: &Machine) -> Vec<PathBuf> {
    if machine.paths.sandboxed {
        return Vec::new();
    }
    let registered = registered_versions();
    let Some(oldest_registered) = registered.first() else {
        return Vec::new();
    };
    let bases: BTreeSet<&PathBuf> =
        BTreeSet::from([&machine.paths.program_files_x86, &machine.paths.program_files]);
    let old: Vec<(PathBuf, Version)> = bases
        .into_iter()
        .flat_map(|base| PRODUCTS.iter().map(move |product| base.join("Microsoft").join(product)))
        .flat_map(|product| walk::subfolders(&product))
        .filter_map(|folder| {
            let version = product_version(&file_name(&folder))?;
            let is_old = version < *oldest_registered && !registered.contains(&version);
            is_old.then_some((folder, version))
        })
        .collect();
    // Listing what every process of Edge has loaded takes longer than all of
    // the above, and usually there is nothing to compare it with.
    if old.is_empty() {
        return Vec::new();
    }
    let running: BTreeSet<Version> = match machine.processes.loaded_files(PROCESSES) {
        Some(files) => files.iter().filter_map(|file| version_in(file)).collect(),
        // Some copy of Edge hides its version, so any of them may be in use.
        None if machine.is_elevated => return Vec::new(),
        None => BTreeSet::new(),
    };
    let unused = old.into_iter().filter(|(_, version)| !running.contains(version));
    unused.map(|(folder, _)| folder).collect()
}

fn product_version(text: &str) -> Option<Version> {
    parse_version(text).filter(|version| version.len() == 4)
}

/// Versions EdgeUpdate considers installed, its own version left out.
fn registered_versions() -> BTreeSet<Version> {
    let clients = [
        (Hive::LocalMachine, "SOFTWARE\\WOW6432Node\\Microsoft\\EdgeUpdate\\Clients"),
        (Hive::LocalMachine, "SOFTWARE\\Microsoft\\EdgeUpdate\\Clients"),
        (Hive::CurrentUser, "Software\\Microsoft\\EdgeUpdate\\Clients"),
    ];
    let mut versions = BTreeSet::new();
    for (hive, clients) in clients {
        for client in win::registry_subkeys(hive, clients) {
            let key = format!("{clients}\\{client}");
            let name = win::registry_string(hive, &key, "name").unwrap_or_default();
            if name.contains("Update") {
                continue;
            }
            let version = win::registry_string(hive, &key, "pv");
            versions.extend(version.and_then(|version| product_version(&version)));
        }
    }
    versions
}

/// The version folder of an Edge product that `file` was loaded from.
fn version_in(file: &Path) -> Option<Version> {
    let parts: Vec<String> =
        file.iter().map(|part| part.to_string_lossy().to_lowercase()).collect();
    let product =
        parts.windows(2).position(|pair| pair[0] == "microsoft" && pair[1].starts_with("edge"))?;
    parts[product + 2..].iter().take(2).find_map(|part| product_version(part))
}
