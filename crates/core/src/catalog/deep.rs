use std::path::{Path, PathBuf};

use super::{Draft, Machine, edge, file_name};
use crate::model::{Cost, Group, Item, Text, Tool};
use crate::{drivers, walk};

pub(crate) const WINRE_AGENT_KEY: &str = "deep/winre-agent";

fn deep(slug: impl Into<String>, name: Text, about: Text) -> Draft {
    Draft::new(Group::Deep, slug, name, about)
}

pub(super) fn items(machine: &Machine) -> Vec<Item> {
    let mut drafts: Vec<Draft> =
        machine.paths.drives.iter().map(|drive| recycle_bin(machine, drive)).collect();
    drafts.extend(downloads(machine));
    drafts.extend(update_leftovers(machine));
    drafts.push(edge::old_versions(machine));
    if !machine.paths.sandboxed {
        drafts.push(component_store());
    }
    machine.collect(drafts)
}

pub(super) fn old_drivers(machine: &Machine) -> Vec<Item> {
    if machine.paths.sandboxed {
        return Vec::new();
    }
    let superseded = drivers::superseded(machine.paths);
    machine.collect(superseded.iter().map(old_driver))
}

fn recycle_bin(machine: &Machine, drive: &Path) -> Draft {
    let letter = drive_letter(drive);
    let draft = deep(
        format!("recycle-bin-{}", letter.to_lowercase()),
        Text::new(format!("Recycle Bin ({letter}:)"), format!("Lixeira ({letter}:)")),
        Text::new(
            "Files you deleted. They cannot be restored afterwards.",
            "Arquivos que você apagou. Depois disso não dá para restaurar.",
        ),
    )
    .cost(Cost::Permanent);
    if machine.paths.sandboxed {
        return draft.contents([drive.join("$Recycle.Bin")]);
    }
    draft.tool(Tool::EmptyRecycleBin { drive: drive.to_path_buf() })
}

/// `C` for `C:\` and for the `...\C` folder of a sandbox.
fn drive_letter(drive: &Path) -> String {
    let text = drive.to_string_lossy();
    let name = text.trim_end_matches(['\\', ':']);
    name.rsplit('\\').next().unwrap_or(name).to_uppercase()
}

/// Large and slow to download again.
fn downloads(machine: &Machine) -> Vec<Draft> {
    let (user, local) = (&machine.paths.user, &machine.paths.local);
    let download = |slug: &str, name: &str, en: &str, pt: &str, dir: PathBuf| {
        deep(slug, Text::same(name), Text::new(en, pt)).cost(Cost::Download).contents([dir])
    };
    vec![
        download(
            "hugging-face",
            "Hugging Face",
            "Downloaded AI models and datasets. Programs download them again when used.",
            "Modelos de IA e datasets baixados. Os programas baixam de novo quando usarem.",
            machine
                .folder_from_env("HF_HOME")
                .map(|home| home.join("hub"))
                .filter(|hub| holds_models(hub))
                .unwrap_or_else(|| user.join(".cache\\huggingface\\hub")),
        ),
        download(
            "datalab",
            "Datalab",
            "Downloaded document recognition models. They are downloaded again when used.",
            "Modelos de reconhecimento de documentos. São baixados de novo quando usados.",
            local.join("datalab\\datalab\\Cache"),
        ),
        download(
            "ehdesktop",
            "EHDesktop",
            "Cached images. The app downloads them again when shown.",
            "Imagens em cache. O app baixa de novo quando exibir.",
            local.join("EHDesktop\\cache"),
        ),
        download(
            "opencode-plugins",
            "opencode plugins",
            "Installed plugins. opencode downloads them again on the next start.",
            "Plugins instalados. O opencode baixa de novo na próxima abertura.",
            user.join(".cache\\opencode\\npm"),
        ),
    ]
}

/// The layout Hugging Face gives its folder, wherever the user put it.
fn holds_models(hub: &Path) -> bool {
    walk::subfolders(hub).iter().any(|folder| {
        let name = file_name(folder);
        name.starts_with("models--") || name.starts_with("datasets--")
    })
}

fn update_leftovers(machine: &Machine) -> [Draft; 2] {
    let drive = &machine.paths.system_drive;
    [
        deep(
            "windows-old",
            Text::new(
                "Previous Windows installation",
                "Instalação anterior do Windows",
            ),
            Text::new(
                "Lets you go back to the version before the last upgrade, and may hold old files of yours.",
                "Permite voltar à versão anterior à última atualização e pode ter arquivos antigos seus.",
            ),
        )
        .cost(Cost::Permanent)
        .needs_admin()
        .trees([drive.join("Windows.old")]),
        deep(
            "winre-agent",
            Text::new(
                "Recovery update leftovers",
                "Restos de atualização da recuperação",
            ),
            Text::new(
                "Rollback files of an update of the Windows recovery environment.",
                "Arquivos de reversão de uma atualização do ambiente de recuperação do Windows.",
            ),
        )
        .cost(Cost::Permanent)
        .needs_admin()
        .trees([drive.join("$WinREAgent")]),
    ]
}

fn component_store() -> Draft {
    deep(
        "component-store",
        Text::new(
            "Replaced Windows components",
            "Componentes substituídos do Windows",
        ),
        Text::new(
            "Old versions of system files. Updates already installed cannot be uninstalled afterwards, and it takes several minutes.",
            "Versões antigas de arquivos do sistema. Atualizações já instaladas não poderão ser desinstaladas, e leva vários minutos.",
        ),
    )
    .cost(Cost::Permanent)
    .needs_admin()
    .tool(Tool::ComponentStoreCleanup)
}

fn old_driver(driver: &drivers::SupersededDriver) -> Draft {
    let drivers::SupersededDriver { inf, original_name, provider, version, newer_version } = driver;
    let stem = original_name.strip_suffix(".inf").unwrap_or(original_name);
    deep(
        format!("driver-{}", inf.trim_end_matches(".inf")),
        Text::new(
            format!("Old driver: {provider} {stem} {version}"),
            format!("Driver antigo: {provider} {stem} {version}"),
        ),
        Text::new(
            format!("Replaced by version {newer_version}. You can no longer roll back to it."),
            format!("Substituído pela versão {newer_version}. Não dá mais para voltar a ele."),
        ),
    )
    .cost(Cost::Permanent)
    .needs_admin()
    .tool(Tool::RemoveDriver { inf: inf.clone() })
}
