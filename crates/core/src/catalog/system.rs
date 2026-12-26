use std::time::Duration;

use super::{Draft, Machine, below};
use crate::model::{Cost, Group, Item, NamePattern, Text};

pub(super) fn items(machine: &Machine) -> Vec<Item> {
    let paths = machine.paths;
    let (local, windows, program_data) = (&paths.local, &paths.windows, &paths.program_data);
    let min_age = Duration::from_secs(u64::from(machine.settings.temp_min_age_hours) * 3600);
    let new = |slug: &str, name: Text, about: Text| Draft::new(Group::System, slug, name, about);

    let shader_caches = below(
        local,
        &[
            "D3DSCache",
            "NVIDIA\\DXCache",
            "NVIDIA\\GLCache",
            "AMD\\DxCache",
            "AMD\\DxcCache",
            "AMD\\GLCache",
            "AMD\\VkCache",
            "Intel\\ShaderCache",
        ],
    )
    .into_iter()
    .chain(below(
        &paths.local_low,
        &[
            "NVIDIA\\DXCache",
            "NVIDIA\\GLCache",
            "NVIDIA\\PerDriverVersion\\DXCache",
            "NVIDIA\\PerDriverVersion\\GLCache",
            "Intel\\ShaderCache",
        ],
    ))
    .chain([program_data.join("NVIDIA Corporation\\NV_Cache")]);

    machine.collect([
        new(
            "temp",
            Text::new("Temporary files", "Arquivos temporários"),
            Text::new(
                "Files that programs left in your temp folder and have not touched lately.",
                "Arquivos que programas deixaram na sua pasta temporária e não usam há algum tempo.",
            ),
        )
        .contents_older_than(min_age, [paths.temp.clone()]),
        new(
            "windows-temp",
            Text::new(
                "Windows temporary files",
                "Arquivos temporários do Windows",
            ),
            Text::new(
                "Files that Windows and its services left behind.",
                "Arquivos que o Windows e seus serviços deixaram para trás.",
            ),
        )
        .needs_admin()
        .contents_older_than(
            min_age,
            below(
                windows,
                &[
                    "Temp",
                    "SystemTemp",
                    "ServiceProfiles\\LocalService\\AppData\\Local\\Temp",
                    "ServiceProfiles\\NetworkService\\AppData\\Local\\Temp",
                    "System32\\config\\systemprofile\\AppData\\Local\\Temp",
                ],
            ),
        ),
        new(
            "crash-reports",
            Text::new("App crash reports", "Relatórios de falhas de apps"),
            Text::new(
                "Dumps and reports of apps that crashed.",
                "Despejos e relatórios de apps que travaram.",
            ),
        )
        .contents(below(local, &["Microsoft\\Windows\\WER", "CrashDumps"])),
        new(
            "windows-crash-reports",
            Text::new(
                "Windows crash reports",
                "Relatórios de falhas do Windows",
            ),
            Text::new(
                "Memory dumps from blue screens and system reports.",
                "Despejos de memória de telas azuis e relatórios do sistema.",
            ),
        )
        .needs_admin()
        .contents(below(windows, &["LiveKernelReports", "Minidump"]))
        .contents([program_data.join("Microsoft\\Windows\\WER")])
        .trees([windows.join("MEMORY.DMP")]),
        new(
            "logs",
            Text::new("Windows logs", "Logs do Windows"),
            Text::new(
                "Records of past updates and setup. Windows writes new ones.",
                "Registros de atualizações e instalações passadas. O Windows cria novos.",
            ),
        )
        .needs_admin()
        .contents(below(
            windows,
            &[
                "Logs\\CBS",
                "Logs\\DISM",
                "Logs\\WindowsUpdate",
                "Logs\\MoSetup",
                "Logs\\NetSetup",
                "Logs\\waasmedic",
                "Logs\\SIH",
                "Panther",
            ],
        )),
        new(
            "shader-caches",
            Text::new("Shader caches", "Caches de shaders"),
            Text::new(
                "Compiled graphics code. Games may stutter briefly while it is rebuilt.",
                "Código gráfico compilado. Jogos podem engasgar um pouco até ele ser refeito.",
            ),
        )
        .cost(Cost::Rebuild)
        .contents(shader_caches),
        new(
            "thumbnails",
            Text::new(
                "Thumbnails and icons",
                "Miniaturas e ícones",
            ),
            Text::new(
                "Previews shown by Explorer, which draws them again when needed.",
                "Prévias exibidas pelo Explorer, que as gera de novo quando precisa.",
            ),
        )
        .cost(Cost::Rebuild)
        .files(
            local.join("Microsoft\\Windows\\Explorer"),
            NamePattern::Affixes(vec![
                ("thumbcache_".into(), ".db".into()),
                ("iconcache".into(), ".db".into()),
            ]),
        ),
        new(
            "web-cache",
            Text::new("Windows web cache", "Cache web do Windows"),
            Text::new(
                "Web files stored by Windows components and older apps.",
                "Arquivos da web guardados por componentes do Windows e apps antigos.",
            ),
        )
        // Beside IE, Office keeps attachments that were opened and edited.
        .contents(below(
            local,
            &["Microsoft\\Windows\\INetCache\\IE", "Microsoft\\Windows\\INetCache\\Low\\IE"],
        )),
        new(
            "windows-update",
            Text::new(
                "Windows Update downloads",
                "Downloads do Windows Update",
            ),
            Text::new(
                "Installers of updates. Windows downloads again only what is still pending.",
                "Instaladores de atualizações. O Windows só baixa de novo o que estiver pendente.",
            ),
        )
        .cost(Cost::Download)
        .needs_admin()
        .contents([windows.join("SoftwareDistribution\\Download")]),
        new(
            "delivery-optimization",
            Text::new(
                "Delivery Optimization",
                "Otimização de Entrega",
            ),
            Text::new(
                "Copies of updates kept to share with other computers.",
                "Cópias de atualizações guardadas para compartilhar com outros computadores.",
            ),
        )
        .needs_admin()
        .contents([windows.join(
            "ServiceProfiles\\NetworkService\\AppData\\Local\\Microsoft\\Windows\\DeliveryOptimization\\Cache",
        )]),
        new(
            "nvidia-leftovers",
            Text::new(
                "NVIDIA driver leftovers",
                "Restos de drivers NVIDIA",
            ),
            Text::new(
                "Downloaded driver installers and old logs.",
                "Instaladores de driver baixados e logs antigos.",
            ),
        )
        .needs_admin()
        .contents([program_data.join("NVIDIA Corporation\\Downloader")])
        .files(
            program_data.join("NVIDIA"),
            NamePattern::Affixes(vec![(String::new(), ".log_backup".into())]),
        )
        .files(
            program_data.join("NVIDIA"),
            NamePattern::NumberedAfter(".log_backup".into()),
        ),
        new(
            "prefetch",
            Text::new("Prefetch data", "Dados de pré-carregamento"),
            Text::new(
                "Helps apps open faster. Everything launches slower until it is rebuilt.",
                "Ajuda os apps a abrir mais rápido. Tudo abre mais devagar até ser refeito.",
            ),
        )
        .cost(Cost::Rebuild)
        .not_recommended()
        .needs_admin()
        .contents([windows.join("Prefetch")]),
    ])
}
