# Novilune

Disk cleaner for Windows. Finds temporary files, caches and build output, shows what each one is, and removes what you select.

![Clean page: what was found and what the selection frees](docs/clean.png)

## What it cleans

| Group | Examples | Selected by default |
| --- | --- | --- |
| Windows | Temp folders, update downloads, logs, crash dumps, shader caches | Mostly |
| Apps and browsers | Chromium and Electron caches, Firefox, Steam, Telegram, used installers | Yes |
| Developer tools | npm, pip, uv, Cargo, Gradle, NuGet, Go, Playwright, vcpkg | Only what is cheap to get back |
| Projects | `target`, `node_modules`, `.next`, `bin`/`obj`, Unity `Library`, `__pycache__` | Untouched for 14 days |
| Deep clean | Recycle Bin, Windows.old, old drivers, component store | Never |

It also maps a drive by folder size and keeps a history of what was freed.

| After a cleaning | Disk map |
| --- | --- |
| ![After a cleaning](docs/eclipse.png) | ![Disk map](docs/disk.png) |

## Safety

- Nothing is deleted before you press Clean.
- Cookies, sign-ins and settings are not targets.
- Junctions and symlinks are never followed.
- Build folders count only beside their manifest (`Cargo.toml`, `package.json`, ...).
- Files in use, and temporary files from the last 24 hours, stay.
- Apps that are open start unselected.
- Permanent removals ask first, by name.
- "Never clean this" keeps an item out of every cleaning.
- No telemetry.

## Install

Download the zip from [Releases](https://github.com/YuukiFST/novilune/releases) and run `novilune.exe`. Windows 10 or 11, 64-bit. The executable is not signed, so SmartScreen may warn.

From source, with [Rust](https://rustup.rs) and the Visual Studio C++ build tools:

```sh
cargo run --release -p novilune
```

## Command line

```sh
novilune-cli scan               # list what can go
novilune-cli clean --yes        # remove the recommended items
novilune-cli clean --group dev  # preview one group
novilune-cli map D:\            # largest folders
```

`--json` prints machine-readable output. `--help` lists every option.

## Development

Run against a fake machine, so no real file is at risk:

```powershell
cargo run -p novilune-core --example make_sandbox -- C:\novilune-sandbox
$env:NOVILUNE_SANDBOX = "C:\novilune-sandbox"
cargo run -p novilune
```

To add an app or tool, see [`crates/core/src/catalog`](crates/core/src/catalog). Interface decisions are in [DESIGN.md](DESIGN.md).

## License

[MIT](LICENSE). Third-party material: [THIRD_PARTY.md](THIRD_PARTY.md).
