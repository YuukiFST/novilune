mod args;
mod commands;
mod report;

use std::process::ExitCode;

use args::{Arguments, Command};
use commands::Session;

fn main() -> ExitCode {
    match run() {
        Ok(code) => code,
        Err(error) => {
            eprintln!("Error: {error:#}.");
            ExitCode::FAILURE
        }
    }
}

fn run() -> anyhow::Result<ExitCode> {
    let Arguments { command, filter, is_json, language } = args::parse(std::env::args().skip(1))?;
    match &command {
        Command::Help => {
            println!("{}", args::HELP);
            return Ok(ExitCode::SUCCESS);
        }
        Command::Version => {
            println!("novilune-cli {}", env!("CARGO_PKG_VERSION"));
            return Ok(ExitCode::SUCCESS);
        }
        _ => {}
    }
    let session = Session::open(language, is_json)?;
    match command {
        Command::Scan => session.scan(&filter),
        Command::Clean { is_confirmed } => session.clean(&filter, is_confirmed),
        Command::Map { path } => session.map(path),
        Command::Tips => session.tips(),
        Command::History => session.history(),
        Command::Help | Command::Version => Ok(ExitCode::SUCCESS),
    }
}
