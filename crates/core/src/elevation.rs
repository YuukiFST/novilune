use anyhow::Context;

use crate::paths::SANDBOX_VARIABLE;
use crate::win;

/// Whether this process may touch admin-only folders. A sandbox counts as
/// elevated unless `NOVILUNE_SANDBOX_USER=1`.
pub fn is_elevated() -> bool {
    if std::env::var_os(SANDBOX_VARIABLE).is_some() {
        return sandbox_is_elevated();
    }
    win::token_is_elevated()
}

pub(crate) fn sandbox_is_elevated() -> bool {
    std::env::var_os("NOVILUNE_SANDBOX_USER").is_none_or(|value| value != "1")
}

/// Starts this same executable through the UAC prompt with `args`. `Ok(false)`
/// when the user declines. The caller quits on `Ok(true)`.
pub fn relaunch_elevated(args: &[&str]) -> anyhow::Result<bool> {
    // The elevated process would not inherit the sandbox variable and would
    // open on the real machine.
    if std::env::var_os(SANDBOX_VARIABLE).is_some() {
        return Ok(false);
    }
    let program = std::env::current_exe().context("Could not find Novilune's own executable")?;
    let arguments: Vec<String> = args.iter().map(|argument| quoted(argument)).collect();
    win::run_as_admin(&program, &arguments.join(" ")).context(
        "Windows could not start Novilune as administrator. Right-click it and choose Run as administrator",
    )
}

/// Quoting understood by `CommandLineToArgvW`.
fn quoted(argument: &str) -> String {
    if !argument.is_empty() && !argument.contains([' ', '\t', '"']) {
        return argument.to_owned();
    }
    let mut quoted = String::from("\"");
    let mut backslashes = 0;
    for character in argument.chars() {
        match character {
            '\\' => backslashes += 1,
            '"' => {
                quoted.push_str(&"\\".repeat(backslashes + 1));
                backslashes = 0;
            }
            _ => backslashes = 0,
        }
        quoted.push(character);
    }
    quoted.push_str(&"\\".repeat(backslashes));
    quoted.push('"');
    quoted
}
