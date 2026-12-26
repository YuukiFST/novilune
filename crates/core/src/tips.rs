//! Advice about large files that only the user should decide on.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::disk::Tip;
use crate::elevation::is_elevated;
use crate::format::size;
use crate::model::{Language, Text};
use crate::paths::SystemPaths;
use crate::tools::{folder_bytes, hidden_command};
use crate::{walk, win};

const GIB: u64 = 1 << 30;

pub(crate) fn collect(paths: &SystemPaths) -> Vec<Tip> {
    let mut tips = Vec::new();
    if !paths.sandboxed {
        tips.extend(win::page_files().iter().filter_map(oversized_page_file));
    }
    tips.extend(hibernation_file(paths));
    tips.extend(duplicate_toolchains(paths));
    tips.sort_by_key(|tip| std::cmp::Reverse(tip.bytes));
    tips
}

fn oversized_page_file(file: &win::PageFile) -> Option<Tip> {
    if file.bytes < 4 * GIB || file.bytes < 2 * file.peak {
        return None;
    }
    let suggested = (file.peak + file.peak / 2).div_ceil(GIB).max(2) * GIB;
    let mebibytes = suggested >> 20;
    let show = |bytes, language| size(bytes, language);
    Some(Tip {
        title: Text::new("Oversized page file", "Arquivo de paginação grande demais"),
        how: Text::new(
            format!(
                "{} takes {} but peaked at {} since the last restart. A fixed size of {mebibytes} MB is enough: System, Advanced, Performance, Virtual memory.",
                file.path,
                show(file.bytes, Language::English),
                show(file.peak, Language::English),
            ),
            format!(
                "{} ocupa {}, mas o pico desde a última inicialização foi {}. Um tamanho fixo de {mebibytes} MB basta: Sistema, Avançado, Desempenho, Memória virtual.",
                file.path,
                show(file.bytes, Language::Portuguese),
                show(file.peak, Language::Portuguese),
            ),
        ),
        bytes: file.bytes.saturating_sub(suggested),
        command: Some("SystemPropertiesPerformance.exe".to_owned()),
    })
}

fn hibernation_file(paths: &SystemPaths) -> Option<Tip> {
    let file = std::fs::symlink_metadata(paths.system_drive.join("hiberfil.sys")).ok()?;
    Some(Tip {
        title: Text::new("Hibernation file", "Arquivo de hibernação"),
        how: Text::new(
            "If you never hibernate, turning it off removes the file. Fast startup goes away too.",
            "Se você nunca hiberna, desativar remove o arquivo. A inicialização rápida também deixa de funcionar.",
        ),
        bytes: file.len(),
        command: Some("powercfg /h off".to_owned()),
    })
}

struct Toolchain {
    name: String,
    folder: PathBuf,
    version: Vec<u64>,
}

/// Toolchains of the same `major.minor` series: usually `stable` next to a
/// pinned release of it.
fn duplicate_toolchains(paths: &SystemPaths) -> Vec<Tip> {
    let home = std::env::var_os("RUSTUP_HOME")
        .filter(|_| !paths.sandboxed)
        .map_or_else(|| paths.user.join(".rustup"), PathBuf::from);
    let mut series: BTreeMap<Vec<u64>, Vec<Toolchain>> = BTreeMap::new();
    for folder in walk::subfolders(&home.join("toolchains")) {
        let name = folder.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let Some(version) = toolchain_version(paths, &name, &folder) else {
            continue;
        };
        series.entry(version[..2].to_vec()).or_default().push(Toolchain { name, folder, version });
    }
    series
        .into_values()
        .flat_map(|mut toolchains| {
            // The channel ("stable") sorts after a pinned release of the same version.
            toolchains.sort_by(|a, b| (&a.version, &a.name).cmp(&(&b.version, &b.name)));
            let newest = toolchains.pop().map(|toolchain| toolchain.name);
            toolchains
                .into_iter()
                .map(move |old| toolchain_tip(&old, newest.as_deref().unwrap_or_default()))
        })
        .collect()
}

fn toolchain_tip(old: &Toolchain, newest: &str) -> Tip {
    let name = &old.name;
    Tip {
        title: Text::new(
            format!("Duplicate Rust toolchain: {name}"),
            format!("Toolchain Rust duplicada: {name}"),
        ),
        how: Text::new(
            format!(
                "{newest} is from the same series. Remove the older one unless a project pins it in rust-toolchain.toml."
            ),
            format!(
                "{newest} é da mesma série. Remova a mais antiga, a menos que um projeto a fixe em rust-toolchain.toml."
            ),
        ),
        bytes: folder_bytes(&old.folder),
        command: Some(format!("rustup toolchain uninstall {name}")),
    }
}

fn toolchain_version(paths: &SystemPaths, name: &str, folder: &Path) -> Option<Vec<u64>> {
    let parse = |text: &str| -> Option<Vec<u64>> {
        let version: Vec<u64> = text.split('.').map_while(|part| part.parse().ok()).collect();
        (version.len() == 3).then_some(version)
    };
    let from_name = name.split('-').next().and_then(parse);
    // An administrator does not run a program that any other can replace.
    if from_name.is_some() || paths.sandboxed || is_elevated() {
        return from_name;
    }
    let rustc = folder.join("bin").join("rustc.exe");
    let output = hidden_command(paths, &rustc).arg("--version").output().ok()?;
    let version = String::from_utf8_lossy(&output.stdout).into_owned();
    let version = version.split_whitespace().nth(1)?;
    parse(version.split('-').next()?)
}
