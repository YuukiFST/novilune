//! Third-party driver packages that a newer one from the same maker replaced.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::PathBuf;

use rayon::prelude::*;

use crate::paths::SystemPaths;
use crate::tools::system_command;
use crate::walk;

/// Packages that add to the driver of a device. No device is of this class.
const EXTENSION_CLASS: &str = "{e2f84ce7-8efa-411c-aa69-97454ca4cb57}";

pub(crate) struct SupersededDriver {
    /// Published name, e.g. `oem12.inf`.
    pub inf: String,
    pub original_name: String,
    pub provider: String,
    pub version: String,
    pub newer_version: String,
}

struct Candidate {
    inf: String,
    provider: String,
    class: String,
    version: Vec<u64>,
    version_text: String,
    is_outranked: bool,
    is_installed: bool,
}

/// Packages outranked on a device by an installed package of the same provider
/// and class with a higher version, and installed on no device at all.
pub(crate) fn superseded(paths: &SystemPaths) -> Vec<SupersededDriver> {
    // XML because the text output is translated on non-English Windows.
    let packages = pnputil(paths, &["/enum-drivers", "/format", "xml"]);
    let Some(devices) = devices_with_drivers(paths, packages.as_deref()) else {
        return Vec::new();
    };
    let mut in_use: BTreeSet<String> = BTreeSet::new();
    let mut replaced: BTreeMap<String, SupersededDriver> = BTreeMap::new();
    for device in devices.iter().flat_map(|devices| elements(devices, "Device")) {
        let (own, matching) = device.split_once("<MatchingDrivers>").unwrap_or((device, ""));
        let candidates: Vec<Candidate> =
            elements(matching, "DriverName").filter_map(parse_candidate).collect();
        // Extension packages show up in their own element, so any published
        // name in the header of the device counts as installed.
        in_use.extend(published_names(own));
        in_use.extend(
            candidates
                .iter()
                .filter(|candidate| candidate.is_installed)
                .map(|candidate| candidate.inf.clone()),
        );
        let installed_inf = text(own, "DriverName").unwrap_or_default().to_lowercase();
        let Some(installed) = candidates
            .iter()
            .find(|candidate| candidate.inf == installed_inf && is_published(&candidate.inf))
        else {
            continue;
        };
        for old in &candidates {
            let is_replaced = is_published(&old.inf)
                && old.is_outranked
                && old.provider == installed.provider
                && old.class == installed.class
                && !old.version.is_empty()
                && old.version < installed.version;
            if !is_replaced {
                continue;
            }
            replaced.entry(old.inf.clone()).or_insert_with(|| SupersededDriver {
                inf: old.inf.clone(),
                original_name: String::new(),
                provider: old.provider.clone(),
                version: old.version_text.clone(),
                newer_version: installed.version_text.clone(),
            });
        }
    }
    replaced.retain(|inf, _| !in_use.contains(inf));
    if replaced.is_empty() {
        return Vec::new();
    }
    let originals = packages.as_deref().map(original_names).unwrap_or_default();
    replaced
        .into_values()
        .map(|mut driver| {
            driver.original_name =
                originals.get(&driver.inf).cloned().unwrap_or_else(|| driver.inf.clone());
            driver
        })
        .collect()
}

/// Devices with the drivers that fit them, which Windows ranks one device at a
/// time. The class of a device is that of its driver, so only classes where a
/// provider has packages of different versions can hold a replaced one.
fn devices_with_drivers(paths: &SystemPaths, packages: Option<&str>) -> Option<Vec<String>> {
    let of_class = |class: &String| {
        pnputil(paths, &["/enum-devices", "/class", class, "/drivers", "/format", "xml"])
    };
    let some = packages.and_then(|packages| {
        classes_with_versions(packages).par_iter().map(of_class).collect::<Option<Vec<_>>>()
    });
    some.or_else(|| Some(vec![pnputil(paths, &["/enum-devices", "/drivers", "/format", "xml"])?]))
}

fn classes_with_versions(packages: &str) -> Vec<String> {
    let mut versions: BTreeMap<(String, String), BTreeSet<String>> = BTreeMap::new();
    for package in elements(packages, "Driver") {
        let (Some(class), Some(provider)) =
            (text(package, "ClassGuid"), text(package, "ProviderName"))
        else {
            continue;
        };
        let version = text(package, "DriverVersion").unwrap_or_default();
        versions.entry((class, provider)).or_default().insert(version);
    }
    let has_several = versions.into_iter().filter(|(_, versions)| versions.len() > 1);
    let classes: BTreeSet<String> = has_several
        .map(|((class, _), _)| class)
        .filter(|class| !class.eq_ignore_ascii_case(EXTENSION_CLASS))
        .collect();
    classes.into_iter().collect()
}

/// Folder of the package in the driver store, found by comparing its INF.
pub(crate) fn package_folder(paths: &SystemPaths, inf: &str) -> Option<PathBuf> {
    let published = std::fs::read(paths.windows.join("INF").join(inf)).ok()?;
    let store = paths.windows.join("System32").join("DriverStore").join("FileRepository");
    walk::subfolders(&store).into_iter().find(|folder| {
        let name = folder.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
        let Some(end) = name.find(".inf_") else {
            return false;
        };
        let original = folder.join(&name[..end + ".inf".len()]);
        std::fs::metadata(&original).is_ok_and(|file| file.len() == published.len() as u64)
            && std::fs::read(&original).is_ok_and(|content| content == published)
    })
}

fn original_names(packages: &str) -> HashMap<String, String> {
    elements(packages, "Driver")
        .filter_map(|driver| {
            let inf = attribute(driver, "DriverName")?;
            Some((inf.to_lowercase(), text(driver, "OriginalName")?))
        })
        .collect()
}

fn pnputil(paths: &SystemPaths, arguments: &[&str]) -> Option<String> {
    let output = system_command(paths, "pnputil.exe").args(arguments).output().ok()?;
    let xml = String::from_utf8_lossy(&output.stdout).into_owned();
    // Older versions of Windows 10 do not know /format and print their help.
    (output.status.success() && xml.contains("<PnpUtil")).then_some(xml)
}

fn parse_candidate(driver: &str) -> Option<Candidate> {
    let status = text(driver, "Status")?;
    let version_text = text(driver, "DriverVersion")
        .and_then(|version| version.split_whitespace().last().map(str::to_owned))
        .unwrap_or_default();
    let version: Option<Vec<u64>> = version_text.split('.').map(|part| part.parse().ok()).collect();
    Some(Candidate {
        inf: attribute(driver, "DriverName")?.to_lowercase(),
        provider: text(driver, "ProviderName")?,
        class: text(driver, "ClassGuid")?,
        version: version.unwrap_or_default(),
        version_text,
        is_outranked: status.starts_with("Outranked"),
        is_installed: status.contains("Installed"),
    })
}

fn is_published(inf: &str) -> bool {
    inf.strip_prefix("oem")
        .and_then(|rest| rest.strip_suffix(".inf"))
        .is_some_and(|number| !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()))
}

fn published_names(xml: &str) -> Vec<String> {
    xml.split(|c: char| !(c.is_ascii_alphanumeric() || c == '.'))
        .map(str::to_lowercase)
        .filter(|word| is_published(word))
        .collect()
}

/// Bodies of `<name ...>...</name>`, attributes included. Elements that hold
/// only text (`<DriverName>x</DriverName>`) are not matched.
fn elements<'a>(xml: &'a str, name: &str) -> impl Iterator<Item = &'a str> {
    let open = format!("<{name} ");
    let close = format!("</{name}>");
    let mut rest = xml;
    std::iter::from_fn(move || {
        let start = rest.find(&open)? + open.len();
        let end = start + rest[start..].find(&close)?;
        let element = &rest[start..end];
        rest = &rest[end + close.len()..];
        Some(element)
    })
}

fn attribute(element: &str, name: &str) -> Option<String> {
    let start = element.find(&format!("{name}=\""))? + name.len() + 2;
    let end = start + element[start..].find('"')?;
    Some(unescaped(&element[start..end]))
}

fn text(xml: &str, name: &str) -> Option<String> {
    let open = format!("<{name}>");
    let start = xml.find(&open)? + open.len();
    let end = start + xml[start..].find("</")?;
    Some(unescaped(xml[start..end].trim()))
}

fn unescaped(text: &str) -> String {
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}
