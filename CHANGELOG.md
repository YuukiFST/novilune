# Changelog

## Unreleased

### Fixed

- Novilune opens on a Windows without the Visual C++ Redistributable, instead of asking for `VCRUNTIME140.dll`.

## 0.2.1

### Faster

| What | Before | After | Gain |
| --- | --- | --- | --- |
| Full scan (`scan`) | 6.1 s | 2.4 s | **2.5x** |
| Scan of one group (`scan --group system`) | 1.86 s | 0.10 s | **19.5x** |
| Scan of projects (`scan --group projects`) | 5.1 s | 1.2 s | **4.1x** |
| Opening the app: first results on screen | 3.5 s | 0.96 s | **3.7x** |
| Opening the app: scan complete | 6.9 s | 3.2 s | **2.1x** |

Median of 7 runs on one Windows 11 PC, 6 cores and 12 threads, 42 items found, 320,000 files, disk cache warm.

- Build folders are read once instead of twice.
- `--group` and `--only` search only the groups they name.
- Results no longer wait for the search for projects and old drivers.

The speed of removing files did not change.

## 0.2.0 and earlier

See [Releases](https://github.com/YuukiFST/novilune/releases).
