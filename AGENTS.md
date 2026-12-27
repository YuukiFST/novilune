# Novilune

Disk cleaner for Windows, in Rust: `crates/core` (engine), `crates/cli`, `crates/app` (GPUI).

## Check a change

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

Try a cleaning only in a sandbox (README, "Development"): without `NOVILUNE_SANDBOX`, `clean --yes` deletes real files.

## Changelog

Every change a user notices goes in `CHANGELOG.md`, under `Unreleased`, in the same commit.
A release moves that section under its version and uses it as the text of the GitHub release.

- Sections, in this order, only those with content: `New`, `Faster`, `Fixed`.
- One line per change: what the user gets, in plain words. No introductions, adjectives or internal names.
- `Faster` is a table with one row per action the user recognizes, and the gain as "before divided by after":

  | What | Before | After | Gain |
  | --- | --- | --- | --- |
  | Opening the app: first results on screen | 3.5 s | 0.96 s | **3.7x** |

- Below the table: how many runs, on what machine, on how much data, disk cache warm or cold.
- Only measured numbers: medians of old and new builds run alternately on the same data. A gain within the noise stays out.

## Performance

Finding files and removing them come first.
The gate compares with the best numbers so far of this machine:

```sh
cargo build --release -p novilune-core --example perf
node .perf/bin/ratchet.mjs measure
node .perf/bin/ratchet.mjs check
```

It works on generated files inside `%TEMP%`; point `TEMP` at the fastest drive.
`node .perf/bin/launch.mjs --quit -- target/release/novilune.exe` times the launch.
A gain that makes something else slower, such as a later window, does not go in.

Tried without a gain, so not worth repeating: removing without POSIX semantics, other thread counts or batch sizes for removals, starting the scan before the window (the window opened about 1 s later), and [fff](https://github.com/dmtrKovalenko/fff), which lists folders with the same Windows call; the rest of its speed comes from an index kept in memory.
Closing the handle, where NTFS deletes the file, takes most of the time of a removal.
