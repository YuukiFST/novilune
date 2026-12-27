use std::path::PathBuf;

use anyhow::{Context, bail};
use novilune_core::model::{Group, Language};

pub const HELP: &str = "\
Novilune finds and removes temporary and regenerable files.

Usage: novilune-cli <command> [options]

Commands:
  scan           List what can be cleaned and how much it takes. Changes nothing.
  clean          Show what would be removed. Add --yes to remove it.
  map [path]     Show the largest folders of a drive or folder.
  tips           Suggest things to do by hand, such as shrinking the page file.
  history        List past cleanings.

Options:
  --yes          With clean: really remove. Without it nothing is deleted.
  --group <name> Only this group: system, apps, dev, projects or deep. Repeatable.
  --all          Also items that are not recommended. Never includes deep, nor
                 what you turned off in the app, nor apps that are open.
  --only <key>   Exactly this item, by the key that scan prints. Repeatable.
                 The only way to remove deep and permanent items, and caches
                 of an app that is open.
  --json         Print JSON.
  --lang <en|pt> Language of names and numbers.
  -h, --help     Show this help.
  -V, --version  Show the version.

Exit codes: 0 done, 1 error, 2 clean ran without --yes and deleted nothing,
3 clean removed nothing because everything is in use.

Examples:
  novilune-cli scan --group projects
  novilune-cli clean --yes
  novilune-cli clean --yes --only deep/recycle-bin-c";

#[derive(Debug, PartialEq, Eq)]
pub enum Command {
    Scan,
    Clean { is_confirmed: bool },
    Map { path: Option<PathBuf> },
    Tips,
    History,
    Help,
    Version,
}

#[derive(Debug, Default)]
pub struct Filter {
    pub groups: Vec<Group>,
    pub everything: bool,
    pub only: Vec<String>,
}

#[derive(Debug)]
pub struct Arguments {
    pub command: Command,
    pub filter: Filter,
    pub is_json: bool,
    pub language: Option<Language>,
}

pub fn parse(arguments: impl IntoIterator<Item = String>) -> anyhow::Result<Arguments> {
    let mut arguments = arguments.into_iter();
    let mut words = Vec::new();
    let mut filter = Filter::default();
    let mut is_json = false;
    let mut is_confirmed = false;
    let mut language = None;
    let (mut wants_help, mut wants_version) = (false, false);
    while let Some(argument) = arguments.next() {
        let (name, inline) = match argument.split_once('=') {
            Some((name, value)) if name.starts_with("--") => {
                (name.to_owned(), Some(value.to_owned()))
            }
            _ => (argument, None),
        };
        let mut value = || {
            inline
                .clone()
                .or_else(|| arguments.next())
                .with_context(|| format!("{name} needs a value. See novilune-cli --help"))
        };
        match name.as_str() {
            "--yes" => is_confirmed = true,
            "--json" => is_json = true,
            "--all" => filter.everything = true,
            "--group" => filter.groups.push(parse_group(&value()?)?),
            "--only" => filter.only.push(value()?),
            "--lang" => language = Some(parse_language(&value()?)?),
            "-h" | "--help" => wants_help = true,
            "-V" | "--version" => wants_version = true,
            option if option.starts_with('-') => {
                bail!("Unknown option {option}. See novilune-cli --help")
            }
            _ => words.push(name),
        }
    }
    if !filter.only.is_empty() && (filter.everything || !filter.groups.is_empty()) {
        bail!("--only already names the items. Remove --all and --group");
    }
    let command = match (wants_help, wants_version) {
        (true, _) => Command::Help,
        (_, true) => Command::Version,
        _ => parse_command(words, is_confirmed)?,
    };
    if is_confirmed && matches!(command, Command::Scan | Command::Map { .. }) {
        bail!("--yes only works with clean. Remove it");
    }
    Ok(Arguments { command, filter, is_json, language })
}

fn parse_command(words: Vec<String>, is_confirmed: bool) -> anyhow::Result<Command> {
    let mut words = words.into_iter();
    let command = match words.next().as_deref() {
        None => Command::Help,
        Some("scan") => Command::Scan,
        Some("clean") => Command::Clean { is_confirmed },
        Some("map") => Command::Map { path: words.next().map(PathBuf::from) },
        Some("tips") => Command::Tips,
        Some("history") => Command::History,
        Some("help") => Command::Help,
        Some(other) => bail!("Unknown command \"{other}\". Use scan, clean, map, tips or history"),
    };
    if let Some(extra) = words.next() {
        bail!("Unexpected \"{extra}\". Put paths with spaces in quotes, or remove it");
    }
    Ok(command)
}

fn parse_group(name: &str) -> anyhow::Result<Group> {
    Group::ALL.into_iter().find(|group| group.slug() == name).with_context(|| {
        format!("Unknown group \"{name}\". Use system, apps, dev, projects or deep")
    })
}

fn parse_language(name: &str) -> anyhow::Result<Language> {
    match name {
        "en" => Ok(Language::English),
        "pt" => Ok(Language::Portuguese),
        other => bail!("Unknown language \"{other}\". Use en or pt"),
    }
}
