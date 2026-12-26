//! Refuses to remove anything that is not clearly ours to remove.

use std::path::{Component, Path, Prefix};

use anyhow::{Context, bail};

use crate::handle::{Held, Purpose, leads_elsewhere};
use crate::paths::{SystemPaths, fold, is_below, resolved, verbatim};
use crate::projects;

/// `Ok` only when `path` may be deleted whole. Catalogs are not trusted: this
/// runs again right before each removal.
pub fn ensure_removable(paths: &SystemPaths, path: &Path) -> anyhow::Result<()> {
    Guard::new(paths).check_removal(path).map(drop)
}

/// [`ensure_removable`] with the protected folders already resolved.
pub(crate) struct Guard {
    drives: Vec<String>,
    /// Never removed, and neither is any folder that contains them.
    well_known: Vec<String>,
    /// Only a build artifact beside its manifest may go from here.
    personal: Vec<String>,
    /// A link from outside may not lead a removal into these.
    system: Vec<String>,
    /// Novilune's own executable and data.
    own: Vec<String>,
}

impl Guard {
    pub(crate) fn new(paths: &SystemPaths) -> Self {
        let mut own = vec![paths.data_dir()];
        own.extend(std::env::current_exe());

        let system =
            [paths.windows.clone(), paths.program_files.clone(), paths.program_files_x86.clone()];
        let mut well_known = vec![
            paths.user.clone(),
            paths.local.clone(),
            paths.local_low.clone(),
            paths.roaming.clone(),
            paths.program_data.clone(),
            paths.windows.join("System32"),
            paths.windows.join("SysWOW64"),
            paths.windows.join("WinSxS"),
        ];
        well_known.extend(system.iter().cloned());
        well_known.extend(paths.personal.iter().cloned());
        well_known.extend(paths.drives.iter().cloned());

        Self {
            drives: both_forms(&paths.drives),
            well_known: both_forms(&well_known),
            personal: both_forms(&paths.personal),
            system: both_forms(&system),
            own: both_forms(&own),
        }
    }

    /// Whether `path` itself may be deleted with everything in it. Returns
    /// where it really is, folded.
    pub(crate) fn check_removal(&self, path: &Path) -> anyhow::Result<String> {
        let real = self.check_emptying(path)?;
        if self.own.iter().any(|own| is_below(own, &fold(path)) || is_below(own, &real)) {
            bail!("\"{}\" contains Novilune itself", path.display());
        }
        Ok(real)
    }

    /// Whether the contents of `dir` may be deleted. The caller still has to
    /// step around [`Guard::own_below`]. Returns where it really is, folded.
    pub(crate) fn check_emptying(&self, dir: &Path) -> anyhow::Result<String> {
        ensure_plain_absolute(dir)?;
        let unreadable = || format!("\"{}\" could not be read", dir.display());
        // Verbatim as in the removal: without it "cache." would mean "cache".
        let held = Held::open(&verbatim(dir), Purpose::Look).with_context(unreadable)?;
        if leads_elsewhere(&held).with_context(unreadable)? {
            bail!("\"{}\" is a link to another place", dir.display());
        }
        let (written, real) = (fold(dir), held.real_path);
        self.check_place(&written, dir)?;
        if written != real {
            self.check_place(&real, dir)?;
            self.check_detour(&written, &real, dir)?;
        }
        Ok(real)
    }

    /// What belongs to Novilune inside `dir`, whose real path is `real`, spelled
    /// the way a walk of `dir` spells it.
    pub(crate) fn own_below(&self, dir: &Path, real: &str) -> Vec<String> {
        let dir = fold(dir);
        let inside = |own: &String| {
            let base = [real, dir.as_str()].into_iter().find(|base| is_below(own, base))?;
            Some(format!("{dir}{}", &own[base.len()..]))
        };
        self.own.iter().filter_map(inside).collect()
    }

    fn check_place(&self, folded: &str, path: &Path) -> anyhow::Result<()> {
        let shown = path.display();
        if !self.drives.iter().any(|drive| is_below(folded, drive)) {
            bail!("\"{shown}\" is not inside a fixed drive");
        }
        if self.well_known.iter().any(|known| known == folded || is_below(known, folded)) {
            bail!("\"{shown}\" is a folder Windows or you depend on");
        }
        if self.own.iter().any(|own| own == folded || is_below(folded, own)) {
            bail!("\"{shown}\" belongs to Novilune itself");
        }
        let is_personal = self.personal.iter().any(|personal| is_below(folded, personal));
        if is_personal && !projects::is_artifact(path) {
            bail!("\"{shown}\" is among your personal files");
        }
        Ok(())
    }

    fn check_detour(&self, written: &str, real: &str, path: &Path) -> anyhow::Result<()> {
        let enters = |zone: &String| is_below(real, zone) && !is_below(written, zone);
        if self.system.iter().chain(&self.personal).any(enters) {
            bail!("\"{}\" leads to a protected folder", path.display());
        }
        Ok(())
    }
}

fn both_forms<P: AsRef<Path>>(folders: &[P]) -> Vec<String> {
    let mut forms: Vec<String> = folders
        .iter()
        .flat_map(|folder| {
            let folder = folder.as_ref();
            [Some(fold(folder)), resolved(folder).map(|real| fold(&real))]
        })
        .flatten()
        .filter(|folder| !folder.is_empty())
        .collect();
    forms.sort();
    forms.dedup();
    forms
}

fn ensure_plain_absolute(path: &Path) -> anyhow::Result<()> {
    let mut components = path.components();
    let on_drive_letter = matches!(
        components.next(),
        Some(Component::Prefix(prefix)) if matches!(prefix.kind(), Prefix::Disk(_))
    );
    if !on_drive_letter || !path.is_absolute() {
        bail!("\"{}\" is not a full path", path.display());
    }
    if components.any(|component| matches!(component, Component::ParentDir)) {
        bail!("\"{}\" goes back up with \"..\"", path.display());
    }
    Ok(())
}
