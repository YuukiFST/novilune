use std::io::{self, Write};
use std::time::{SystemTime, UNIX_EPOCH};

use novilune_core::disk::{Node, Tip};
use novilune_core::format::{count, size};
use novilune_core::model::{Blocker, Group, Item, Language, Measured, Sweep, Tally};
use novilune_core::store::{Run, Settings};
use serde_json::{Value, json};

use crate::commands::blocker_text;

/// `println!` that ends quietly when the reader closes the pipe (`scan | more`).
macro_rules! out {
    ($($argument:tt)*) => {
        if writeln!(io::stdout(), $($argument)*).is_err() {
            std::process::exit(0);
        }
    };
}

const SIZE_WIDTH: usize = 9;
const MAP_ROWS: usize = 25;

pub struct Report {
    pub language: Language,
    pub is_json: bool,
}

/// What happened to one item that was cleaned.
pub struct Removal {
    pub item: Item,
    pub tally: Tally,
    pub error: Option<String>,
}

pub fn bytes(measured: &Measured) -> u64 {
    measured.tally.unwrap_or_default().bytes
}

fn total_bytes<'a>(items: impl IntoIterator<Item = &'a Measured>) -> u64 {
    items.into_iter().map(bytes).sum()
}

impl Report {
    fn text<'a>(&self, english: &'a str, portuguese: &'a str) -> &'a str {
        match self.language {
            Language::English => english,
            Language::Portuguese => portuguese,
        }
    }

    fn size(&self, bytes: u64) -> String {
        format!("{:>SIZE_WIDTH$}", size(bytes, self.language))
    }

    fn json(&self, value: &Value) -> anyhow::Result<()> {
        out!("{}", serde_json::to_string_pretty(value)?);
        Ok(())
    }

    fn group(&self, group: Group) -> &'static str {
        let (english, portuguese) = match group {
            Group::System => ("System", "Sistema"),
            Group::Apps => ("Apps", "Apps"),
            Group::Dev => ("Developer tools", "Ferramentas de desenvolvimento"),
            Group::Projects => ("Projects", "Projetos"),
            Group::Deep => ("Deep cleaning", "Limpeza profunda"),
        };
        match self.language {
            Language::English => english,
            Language::Portuguese => portuguese,
        }
    }

    pub fn scan(&self, items: &[Measured], settings: &Settings) -> anyhow::Result<()> {
        let is_ready = |measured: &&Measured| {
            settings.selects(&measured.item) && measured.item.blocker.is_none()
        };
        let selected = total_bytes(items.iter().filter(is_ready));
        if self.is_json {
            return self.json(&json!({
                "items": items.iter().map(|item| self.item_json(item)).collect::<Vec<_>>(),
                "total_bytes": total_bytes(items),
                "selected_bytes": selected,
            }));
        }
        self.table(items, |measured| if settings.selects(&measured.item) { "*" } else { " " });
        out!(
            "\n{} {}   {} {}",
            self.text("Found", "Encontrado"),
            size(total_bytes(items), self.language),
            self.text("Selected (*)", "Selecionado (*)"),
            size(selected, self.language),
        );
        Ok(())
    }

    /// `is_ready` tells the items that `--yes` would remove or refuse aloud.
    pub fn preview(
        &self,
        items: &[Measured],
        is_ready: impl Fn(&Item) -> bool,
    ) -> anyhow::Result<()> {
        let ready = items
            .iter()
            .filter(|measured| is_ready(&measured.item) && measured.item.blocker.is_none());
        let total = total_bytes(ready);
        if self.is_json {
            return self.json(&json!({
                "dry_run": true,
                "items": items.iter().map(|item| self.item_json(item)).collect::<Vec<_>>(),
                "total_bytes": total,
            }));
        }
        self.table(items, |_| " ");
        out!(
            "\n{} {}. {}",
            self.text("Would free", "Liberaria"),
            size(total, self.language),
            self.text(
                "Nothing was deleted. Run again with --yes to remove it.",
                "Nada foi apagado. Rode de novo com --yes para remover."
            ),
        );
        Ok(())
    }

    pub fn removed(&self, removals: &[Removal], blocked: &[Measured]) -> anyhow::Result<()> {
        let mut total = Tally::default();
        for removal in removals {
            total += removal.tally;
        }
        if self.is_json {
            let removals: Vec<Value> = removals
                .iter()
                .map(|removal| {
                    json!({
                        "key": removal.item.key,
                        "name": removal.item.name.get(self.language),
                        "bytes": removal.tally.bytes,
                        "files": removal.tally.files,
                        "skipped": removal.tally.skipped,
                        "error": removal.error,
                    })
                })
                .collect();
            return self.json(&json!({
                "dry_run": false,
                "items": removals,
                "blocked": blocked.iter().map(|item| self.item_json(item)).collect::<Vec<_>>(),
                "total_bytes": total.bytes,
                "files": total.files,
                "skipped": total.skipped,
            }));
        }
        for removal in removals {
            let in_use = match removal.tally.skipped {
                0 => String::new(),
                skipped => format!(
                    "  ({} {})",
                    count(skipped, self.language),
                    self.text("in use, kept", "em uso, mantidos")
                ),
            };
            out!("{}  {}{in_use}", self.size(removal.tally.bytes), self.name(&removal.item));
            if let Some(error) = &removal.error {
                eprintln!("{}: {error}.", removal.item.key.0);
            }
        }
        for measured in blocked {
            out!(
                "{:>SIZE_WIDTH$}  {}{}",
                "-",
                self.name(&measured.item),
                self.note(&measured.item)
            );
        }
        out!(
            "\n{} {}   {} {}   {} {}",
            self.text("Freed", "Liberado"),
            size(total.bytes, self.language),
            self.text("Files", "Arquivos"),
            count(total.files, self.language),
            self.text("In use", "Em uso"),
            count(total.skipped, self.language),
        );
        Ok(())
    }

    fn table<'a>(&self, items: &'a [Measured], mark: impl Fn(&'a Measured) -> &'static str) {
        if items.is_empty() {
            out!("{}", self.text("Nothing to clean.", "Nada para limpar."));
            return;
        }
        for group in Group::ALL {
            let rows: Vec<&Measured> =
                items.iter().filter(|measured| measured.item.group == group).collect();
            if rows.is_empty() {
                continue;
            }
            out!(
                "\n{}  {}",
                self.group(group),
                size(total_bytes(rows.iter().copied()), self.language)
            );
            for row in rows {
                let size = match row.tally {
                    Some(tally) => self.size(tally.bytes),
                    None => format!("{:>SIZE_WIDTH$}", "?"),
                };
                out!(
                    "{} {size}  {}  [{}]{}",
                    mark(row),
                    self.name(&row.item),
                    row.item.key.0,
                    self.note(&row.item)
                );
            }
        }
    }

    fn name(&self, item: &Item) -> String {
        let name = item.name.get(self.language);
        let Some(artifact) = &item.artifact else {
            return name.to_owned();
        };
        let idle = match artifact.idle_days {
            None => String::new(),
            Some(1) => format!(", 1 {}", self.text("day idle", "dia parado")),
            Some(days) => format!(", {days} {}", self.text("days idle", "dias parado")),
        };
        format!("{name} ({}{idle})", artifact.ecosystem)
    }

    /// Why the item is not cleaned by default right now.
    fn note(&self, item: &Item) -> String {
        match &item.blocker {
            Some(blocker) => format!("  ({})", blocker_text(blocker, self.language)),
            None if item.in_use => format!("  ({})", self.text("open now", "aberto agora")),
            None => String::new(),
        }
    }

    fn item_json(&self, measured: &Measured) -> Value {
        let item = &measured.item;
        let paths: Vec<_> = item.sweeps().iter().map(Sweep::path).collect();
        json!({
            "key": item.key,
            "group": item.group,
            "name": item.name.get(self.language),
            "about": item.about.get(self.language),
            "cost": item.cost,
            "recommended": item.recommended,
            "blocker": item.blocker.as_ref().map(|blocker| match blocker {
                Blocker::NeedsAdmin => json!({ "kind": "needs-admin" }),
                Blocker::RestartPending => json!({ "kind": "restart-pending" }),
                Blocker::Running(name) => json!({ "kind": "running", "name": name }),
            }),
            "in_use": item.in_use,
            "bytes": measured.tally.map(|tally| tally.bytes),
            "files": measured.tally.map(|tally| tally.files),
            "skipped": measured.tally.map(|tally| tally.skipped),
            "paths": paths,
            "project": item.artifact.as_ref().map(|artifact| json!({
                "path": artifact.project,
                "ecosystem": artifact.ecosystem,
                "idle_days": artifact.idle_days,
            })),
        })
    }

    pub fn map(&self, root: &Node) -> anyhow::Result<()> {
        if self.is_json {
            return self.json(&node_json(root));
        }
        out!("{}  {}\n", self.size(root.bytes), root.name);
        for child in root.children.iter().take(MAP_ROWS) {
            out!("{}  {}", self.size(child.bytes), child.name);
        }
        let hidden: u64 = root.children.iter().skip(MAP_ROWS).map(|node| node.bytes).sum();
        let other = root.other_bytes + hidden;
        if other > 0 {
            out!("{}  {}", self.size(other), self.text("(everything else)", "(todo o resto)"));
        }
        Ok(())
    }

    pub fn tips(&self, tips: &[Tip]) -> anyhow::Result<()> {
        if self.is_json {
            let tips: Vec<Value> = tips
                .iter()
                .map(|tip| {
                    json!({
                        "title": tip.title.get(self.language),
                        "how": tip.how.get(self.language),
                        "bytes": tip.bytes,
                        "command": tip.command,
                    })
                })
                .collect();
            return self.json(&Value::Array(tips));
        }
        if tips.is_empty() {
            out!("{}", self.text("No tips.", "Nenhuma dica."));
        }
        for tip in tips {
            out!("{}  {}", self.size(tip.bytes), tip.title.get(self.language));
            out!("{:SIZE_WIDTH$}  {}", "", tip.how.get(self.language));
            if let Some(command) = &tip.command {
                out!("{:SIZE_WIDTH$}  > {command}", "");
            }
        }
        Ok(())
    }

    pub fn history(&self, runs: &[Run]) -> anyhow::Result<()> {
        if self.is_json {
            return self.json(&serde_json::to_value(runs)?);
        }
        if runs.is_empty() {
            out!("{}", self.text("No cleanings yet.", "Nenhuma limpeza ainda."));
        }
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
        for run in runs {
            let days = now.saturating_sub(run.finished_at_unix) / 86_400;
            let when = match (days, self.language) {
                (0, Language::English) => "in the last 24 hours".to_owned(),
                (0, Language::Portuguese) => "nas últimas 24 horas".to_owned(),
                (1, Language::English) => "1 day ago".to_owned(),
                (1, Language::Portuguese) => "há 1 dia".to_owned(),
                (days, Language::English) => format!("{days} days ago"),
                (days, Language::Portuguese) => format!("há {days} dias"),
            };
            out!(
                "{}  {when}, {} {}",
                self.size(run.bytes),
                count(run.files, self.language),
                self.text("files", "arquivos"),
            );
        }
        Ok(())
    }
}

fn node_json(node: &Node) -> Value {
    json!({
        "name": node.name,
        "bytes": node.bytes,
        "is_dir": node.is_dir,
        "other_bytes": node.other_bytes,
        "children": node.children.iter().map(node_json).collect::<Vec<_>>(),
    })
}
