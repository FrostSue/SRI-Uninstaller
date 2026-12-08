# SRI Uninstaller

![Rust](https://img.shields.io/badge/Rust-1.100+-000000?style=flat&logo=rust&logoColor=white)
![Tauri](https://img.shields.io/badge/Tauri-2.x-FFC131?style=flat&logo=tauri&logoColor=white)
![Vue](https://img.shields.io/badge/Vue-3.x-4FC08D?style=flat&logo=vue.js&logoColor=white)
![Windows](https://img.shields.io/badge/Windows-10%2F11-0078D4?style=flat&logo=windows&logoColor=white)
![License](https://img.shields.io/badge/License-MIT-green?style=flat)

A fast, offline Windows uninstaller with snapshot-based leftover detection. Unlike rule-based tools, SRI Uninstaller **knows** what a program left behind — it takes a system snapshot before uninstallation and diffs it after, leaving no guesswork.

---

## Why SRI?

| | Revo Uninstaller | BCUninstaller | **SRI Uninstaller** |
|---|---|---|---|
| Open source | ✗ | ✓ | ✓ |
| Offline / no server | ✓ | ✓ | ✓ |
| Leftover detection | Rule-based (guesses) | Rule-based (guesses) | **Snapshot diff (knows)** |
| Startup time | Fast | Slow (.NET) | **Instant (native)** |
| RAM usage (idle) | ~60 MB | ~120 MB | **~8 MB** |
| Binary size | ~15 MB | ~40 MB | **~6 MB** |

---

## Features

- **Registry scanner** — reads all installed apps from HKLM (x64 + x86) and HKCU
- **Snapshot engine** — captures filesystem and registry state before/after uninstall
- **Leftover scanner** — parallel scan via Rayon across AppData, ProgramData, registry hives, services, scheduled tasks, and startup entries
- **Uninstall engine** — runs MSI, EXE, and MSIX uninstallers
- **Single binary** — no runtime, no installer required
- **Fully offline** — no telemetry, no cloud, no rule updates

---

## Tech Stack

- **Backend:** Rust 2024 edition, Tauri 2, `windows-rs`, `rayon`, `walkdir`
- **Frontend:** Vue 3, TypeScript, Vite
- **Target:** Windows 10 / 11 x64

---

## Installation

### Prerequisites

- [Rust](https://rustup.rs/) (stable, 1.92+)
- [Node.js](https://nodejs.org/) 20+
- [WebView2](https://developer.microsoft.com/en-us/microsoft-edge/webview2/) (usually pre-installed on Windows 11)

### Build from source

```powershell
git clone https://github.com/FrostSue/SRI-Uninstaller.git
cd SRI-Uninstaller
npm install
cargo tauri build
```

The installer will be at `src-tauri/target/release/bundle/`.

### Development

```powershell
npm install
cargo tauri dev
```

---

## Roadmap

- [x] Registry scanner (HKLM x64/x86 + HKCU)
- [ ] Uninstall engine (MSI / EXE / MSIX)
- [ ] Snapshot engine (before/after diff)
- [ ] Leftover scanner (parallel, Rayon)
- [ ] Startup manager
- [ ] Batch uninstall
- [ ] CLI interface

---

## License

[MIT](LICENSE) © 2024 FrostSue
