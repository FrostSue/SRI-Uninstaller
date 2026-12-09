# SRI Uninstaller

![Rust](https://img.shields.io/badge/Rust-1.92+-000000?style=flat&logo=rust&logoColor=white)
![Tauri](https://img.shields.io/badge/Tauri-2.x-FFC131?style=flat&logo=tauri&logoColor=white)
![Vue](https://img.shields.io/badge/Vue-3.x-4FC08D?style=flat&logo=vue.js&logoColor=white)
![Windows](https://img.shields.io/badge/Windows-10%2F11-0078D4?style=flat&logo=windows&logoColor=white)
![License](https://img.shields.io/badge/License-MIT-green?style=flat)
![Release](https://img.shields.io/badge/Release-v0.1.0%20tested-brightgreen?style=flat)

A fast, offline Windows uninstaller with deep leftover detection. SRI Uninstaller scans the registry and filesystem after uninstallation, finds exactly what was left behind, and lets you delete it — no guesswork, no rule databases.

---

## Why SRI?

| | Revo Uninstaller | BCUninstaller | **SRI Uninstaller** |
|---|---|---|---|
| Open source | ✗ | ✓ | ✓ |
| Offline / no server | ✓ | ✓ | ✓ |
| Leftover detection | Rule-based (guesses) | Rule-based (guesses) | **Deep scan (finds real leftovers)** |
| Startup time | Fast | Slow (.NET) | **Instant (native)** |
| RAM usage (idle) | ~60 MB | ~120 MB | **~8 MB** |
| Binary size | ~15 MB | ~40 MB | **~6 MB** |

---

## Features

- **Registry scanner** — reads all installed apps from HKLM (x64 + x86) and HKCU
- **Snapshot engine** — captures registry SOFTWARE keys (2 levels) + AppData/ProgramData filesystem state before uninstall; diffs after to find confirmed leftovers the uninstaller missed
- **Uninstall engine** — runs EXE and silent uninstallers; detects silent flags automatically where possible
- **Deep leftover scanner** — enumerates every SOFTWARE subkey under HKLM/HKCU, checks Run keys, AppData, ProgramData, and the app's install folder
- **Checkbox-based cleanup** — select individual or all leftover entries, then delete in one click
- **Admin-aware deletion** — detects access denied errors and offers to restart elevated via UAC runas
- **Custom in-app dialogs** — no browser-style "localhost says…" popups; all confirmations use native-looking in-app modals
- **Fully offline** — no telemetry, no cloud, no rule updates

---

## Tech Stack

- **Backend:** Rust 2024 edition, Tauri 2, `windows-rs 0.60`, `walkdir`
- **Frontend:** Vue 3, TypeScript, Vite
- **Target:** Windows 10 / 11 x64

---

## Installation

### Download (pre-built)

Grab the latest installer from the [Releases](https://github.com/FrostSue/SRI-Uninstaller/releases) page.  
Both NSIS (`.exe`) and MSI (`.msi`) installers are provided, built and tested on Windows 11 x64.

### Build from source

**Prerequisites:**
- [Rust](https://rustup.rs/) stable 1.92+
- [Node.js](https://nodejs.org/) 20+
- [WebView2](https://developer.microsoft.com/en-us/microsoft-edge/webview2/) (pre-installed on Windows 11; download for Windows 10)

```powershell
git clone https://github.com/FrostSue/SRI-Uninstaller.git
cd SRI-Uninstaller
npm install
cargo tauri build
```

Installers output to `src-tauri/target/release/bundle/`.

### Development

```powershell
npm install
cargo tauri dev
```

---

## Release testing

v0.1.0 was built as a release binary (`cargo tauri build`) and manually tested on **Windows 11 24H2 x64**:

| Test | Result |
|---|---|
| App launches, registry list loads | ✓ |
| Uninstall (EXE silent + normal) | ✓ |
| Leftover scanner finds registry / filesystem items | ✓ |
| Checkbox select all / deselect all | ✓ |
| Delete selected leftovers | ✓ |
| Access-denied triggers admin restart prompt | ✓ |
| No "localhost says" native dialogs | ✓ |
| NSIS installer produced and runs | ✓ |

---

## Roadmap

- [x] Registry scanner (HKLM x64/x86 + HKCU)
- [x] Uninstall engine (EXE silent / normal)
- [x] Deep leftover scanner (registry + filesystem)
- [x] Checkbox-based leftover cleanup
- [x] Admin-aware deletion with UAC restart
- [x] Snapshot engine (before/after diff — confirms leftovers the uninstaller missed)
- [ ] MSI / MSIX uninstaller support
- [ ] Startup manager
- [ ] Batch uninstall
- [ ] CLI interface

---

## License

[MIT](LICENSE) © 2026 FrostSue
