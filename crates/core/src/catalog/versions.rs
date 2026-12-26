//! Tools that install each version in its own folder and never clean up.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use super::file_name;
use crate::walk;

pub(super) type Version = Vec<u64>;

pub(super) fn parse_version(text: &str) -> Option<Version> {
    text.split('.').map(|part| part.parse().ok()).collect()
}

/// Folders inside `dir` that have a newer sibling of the same product.
/// `parse` splits a folder name into product and version; a name it does not
/// know is left alone.
pub(super) fn superseded(
    dir: &Path,
    parse: impl Fn(&str) -> Option<(String, Version)>,
) -> Vec<PathBuf> {
    let mut products: BTreeMap<String, Vec<(Version, PathBuf)>> = BTreeMap::new();
    for folder in walk::subfolders(dir) {
        if let Some((product, version)) = parse(&file_name(&folder)) {
            products.entry(product).or_default().push((version, folder));
        }
    }
    products
        .into_values()
        .flat_map(|mut versions| {
            versions.sort();
            versions.pop();
            versions
        })
        .map(|(_, folder)| folder)
        .collect()
}

/// `chrome-win64-131.0.1` into `("chrome-win64", 131.0.1)`.
pub(super) fn name_and_version(name: &str) -> Option<(String, Version)> {
    let (product, version) = name.rsplit_once('-')?;
    Some((product.to_owned(), parse_version(version)?))
}
