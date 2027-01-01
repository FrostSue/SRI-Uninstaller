# SRI Uninstaller

![Rust](https://img.shields.io/badge/Rust-1.92+-000000?style=flat&logo=rust&logoColor=white)
![Tauri](https://img.shields.io/badge/Tauri-2.x-FFC131?style=flat&logo=tauri&logoColor=white)
![Vue](https://img.shields.io/badge/Vue-3.x-4FC08D?style=flat&logo=vue.js&logoColor=white)
![Windows](https://img.shields.io/badge/Windows-10%2F11-0078D4?style=flat&logo=windows&logoColor=white)
![License](https://img.shields.io/badge/License-MIT-green?style=flat)

An open source Windows uninstaller that runs a program's own uninstaller, then looks for the folders, files and registry entries it left behind.

> [!WARNING]
> **Do not use the leftover cleanup in v0.1.0.** It can delete startup entries and registry keys of other programs. Use 0.1.1 or later, or build from source. See the [changelog](CHANGELOG.md).

> [!IMPORTANT]
> **Deletion is permanent for now.** Leftovers do not go to the Recycle Bin and there is no undo. Read the listed paths before you confirm.

---

## Features

- **Program list** from the machine-wide (64-bit and 32-bit) and current user Uninstall keys, with search, sorting and a separate tab for system components
- **Uninstall** with the command the program registered. Silent uninstall is offered only if the program registered a quiet command
- **Removal check**: a program counts as removed only after its Uninstall key is gone. Until then, leftovers cannot be scanned
- **Leftover scan** of:
  - the program's install folder
  - AppData (Roaming, Local, LocalLow) and ProgramData, directly or inside the publisher's folder
  - keys directly under `SOFTWARE` and `SOFTWARE\WOW6432Node`, or inside the publisher's key
  - startup entries in the `Run` keys
- **Strict matching** on whole names. Short, generic or shared names are skipped, so some leftovers will not be found
- **Protected locations**: Windows folders, personal folders, shared vendor keys and folders of other installed programs are refused when scanning and again right before each delete
- **Confirmation** with the exact paths before every delete, and a reason for each item that could not be deleted
- **No telemetry**, account or cloud service

### Current limits

- Items that need administrator rights can only be deleted when SRI runs as administrator. Restarting it as administrator loses the current leftover list, so start it that way if you expect machine-wide leftovers.
- Uninstallers that need administrator rights cannot be started unless SRI runs as administrator. SRI offers the restart when Windows refuses to start one.
- Inside a publisher's folder or key, only the full program name is matched. `Google\Chrome` is not found for "Google Chrome".
- If a program is named like its publisher, such as "Discord" by "Discord Inc.", only its registered install folder is offered.
- A folder or key that contains anything named after an installed program is not offered, even if that is only a bundled copy.
- Some MSI programs register a command that opens repair or change options instead of uninstalling.
- Services, scheduled tasks, shortcuts and file associations are not scanned.
- Microsoft Store apps are not listed.

---

## Installation

### Download

Installers are published on the [Releases](https://github.com/FrostSue/SRI-Uninstaller/releases) page. Choose 0.1.1 or later. If it is not there yet, build from source.

### Build from source

You need:

- Windows 10 or 11, x64
- [Microsoft C++ Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/) with the "Desktop development with C++" workload
- [Rust](https://rustup.rs/) 1.92 or newer, with the MSVC toolchain
- [Node.js](https://nodejs.org/) 20 or newer
- [WebView2](https://developer.microsoft.com/en-us/microsoft-edge/webview2/), which Windows 11 already includes

The Tauri CLI is installed by `npm ci`.

```powershell
git clone https://github.com/FrostSue/SRI-Uninstaller.git
cd SRI-Uninstaller
npm ci
npm run tauri build
```

The app is written to `src-tauri/target/release/`, and the NSIS and MSI installers to `src-tauri/target/release/bundle/`.

---

## Usage

1. Select a program and choose **Uninstall**, or **Silent Uninstall** if it is offered.
2. Finish the program's own uninstaller, then choose **Check again**.
3. Once the program is shown as removed, choose **Scan for leftovers**.
4. Select what you want to delete, read the paths in the confirmation and confirm.

---

## Development

```powershell
npm ci
npm run tauri dev
```

Build the window once before running the Rust checks, because the Rust build embeds it:

```powershell
npm run build
cd src-tauri
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

The tests use only temporary folders, private registry files and one uniquely named key under `HKEY_CURRENT_USER\Software`, which they remove again. They do not change your programs or their settings. CI runs the same checks on every pull request and every push to `main`.

### Structure

| Path | Contents |
|---|---|
| `ui/src` | Vue 3 and TypeScript window |
| `src-tauri/src/commands.rs` | Commands the window may call |
| `src-tauri/src/scanner.rs` | Installed program list |
| `src-tauri/src/launch.rs` | Uninstall command parsing and start |
| `src-tauri/src/matching.rs` | Which names belong to a program |
| `src-tauri/src/safety.rs` | Decides what may be deleted |
| `src-tauri/src/leftovers.rs` | Leftover scan and deletion |
| `src-tauri/src/registry.rs` | Registry access |
| `src-tauri/src/session.rs` | Latest scan and its item ids |
| `src-tauri/src/icons.rs` | Program icons |

---

## Roadmap

- [ ] Undo through a quarantine instead of permanent deletion
- [ ] Verified uninstall with UAC and MSI support
- [ ] Elevated cleanup without restarting the app
- [ ] Evidence for each leftover: why it was matched
- [ ] Microsoft Store apps
- [ ] Batch uninstall
- [ ] Startup manager
- [ ] Command line interface

---

## License

[MIT](LICENSE) © 2026 FrostSue
