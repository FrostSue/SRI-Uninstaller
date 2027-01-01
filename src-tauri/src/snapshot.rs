use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use walkdir::WalkDir;

use crate::{LeftoverItem, reg_enum_subkeys, reg_read_value_names};

// ─── Snapshot data ────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Default)]
#[allow(dead_code)]
pub struct SystemSnapshot {
    /// Registry entries: full dotted path like "HKLM\SOFTWARE\Foo\Bar" or
    /// "HKLM\...\Run\ValueName"
    pub reg_entries: HashSet<String>,
    /// Filesystem paths (files and directories)
    pub fs_entries: HashSet<String>,
}

// ─── Capture ──────────────────────────────────────────────────────────────────

pub fn capture() -> SystemSnapshot {
    let mut snap = SystemSnapshot::default();
    capture_registry(&mut snap);
    capture_filesystem(&mut snap);
    snap
}

fn capture_registry(snap: &mut SystemSnapshot) {
    #[cfg(windows)]
    capture_registry_windows(snap);
}

#[cfg(windows)]
fn capture_registry_windows(snap: &mut SystemSnapshot) {
    {
        use windows::Win32::System::Registry::*;

        let sw_roots: &[(&str, HKEY, &[&str])] = &[
            (
                "HKLM",
                HKEY_LOCAL_MACHINE,
                &["SOFTWARE", "SOFTWARE\\WOW6432Node"],
            ),
            ("HKCU", HKEY_CURRENT_USER, &["SOFTWARE"]),
        ];
        for (label, root, bases) in sw_roots {
            for base in *bases {
                for sub in reg_enum_subkeys(*root, base) {
                    snap.reg_entries
                        .insert(format!("{}\\{}\\{}", label, base, sub));
                    // One level deeper to catch CompanyName\ProductName patterns
                    let deeper = format!("{}\\{}", base, sub);
                    for sub2 in reg_enum_subkeys(*root, &deeper) {
                        snap.reg_entries
                            .insert(format!("{}\\{}\\{}", label, deeper, sub2));
                    }
                }
            }
        }

        // Run / startup values
        let run_paths: &[(&str, HKEY, &str)] = &[
            (
                "HKLM",
                HKEY_LOCAL_MACHINE,
                "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Run",
            ),
            (
                "HKLM",
                HKEY_LOCAL_MACHINE,
                "SOFTWARE\\WOW6432Node\\Microsoft\\Windows\\CurrentVersion\\Run",
            ),
            (
                "HKCU",
                HKEY_CURRENT_USER,
                "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Run",
            ),
        ];
        for (label, root, path) in run_paths {
            if let Some(vals) = reg_read_value_names(*root, path) {
                for v in vals {
                    snap.reg_entries
                        .insert(format!("{}\\{}\\{}", label, path, v));
                }
            }
        }
    }
}

fn capture_filesystem(snap: &mut SystemSnapshot) {
    // AppData dirs: depth 3 (Roaming\Company\App\Data)
    for env_var in &["APPDATA", "LOCALAPPDATA"] {
        if let Ok(base) = std::env::var(env_var) {
            for entry in WalkDir::new(&base)
                .min_depth(1)
                .max_depth(3)
                .follow_links(false)
                .into_iter()
                .filter_map(|e| e.ok())
            {
                snap.fs_entries
                    .insert(entry.path().to_string_lossy().to_string());
            }
        }
    }
    // ProgramData: depth 2
    if let Ok(base) = std::env::var("PROGRAMDATA") {
        for entry in WalkDir::new(&base)
            .min_depth(1)
            .max_depth(2)
            .follow_links(false)
            .into_iter()
            .filter_map(|e| e.ok())
        {
            snap.fs_entries
                .insert(entry.path().to_string_lossy().to_string());
        }
    }
    // Program Files: depth 1 (folder names only, expensive to go deeper)
    for env_var in &["ProgramFiles", "ProgramFiles(x86)"] {
        if let Ok(base) = std::env::var(env_var) {
            for entry in WalkDir::new(&base)
                .min_depth(1)
                .max_depth(1)
                .follow_links(false)
                .into_iter()
                .filter_map(|e| e.ok())
            {
                snap.fs_entries
                    .insert(entry.path().to_string_lossy().to_string());
            }
        }
    }
}

// ─── Diff ─────────────────────────────────────────────────────────────────────

/// Compares two snapshots and returns items that survived the uninstall and
/// match the target application by name or publisher.
///
/// Logic: entries present in BOTH before AND after that match the app name are
/// confirmed leftovers — they existed during installation and were not cleaned.
pub fn diff_leftovers(
    before: &SystemSnapshot,
    after: &SystemSnapshot,
    app_name: &str,
    publisher: Option<&str>,
) -> Vec<LeftoverItem> {
    let name_norm = normalize(app_name);
    let pub_norm = publisher.map(normalize).unwrap_or_default();

    let mut results: Vec<LeftoverItem> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();

    let matches_app = |s: &str| -> bool {
        let n = normalize(s);
        (name_norm.len() >= 3 && n.contains(&name_norm))
            || (!pub_norm.is_empty() && pub_norm.len() >= 3 && n.contains(&pub_norm))
    };

    // Registry: entries that survived (present in both before and after)
    for entry in before.reg_entries.intersection(&after.reg_entries) {
        // Extract the last path component (the key/value name) for matching
        let leaf = entry.rsplit('\\').next().unwrap_or(entry);
        if !matches_app(leaf) && !matches_app(entry) {
            continue;
        }
        if !seen.insert(entry.clone()) {
            continue;
        }

        // Parse "ROOT\rest" into reg_root + reg_subkey
        let (reg_root, reg_subkey) = split_reg_path(entry);
        results.push(LeftoverItem {
            kind: "registry".into(),
            path: format!("HKEY_{}\\{}", reg_root, reg_subkey),
            reg_root: reg_root.to_string(),
            reg_subkey: reg_subkey.to_string(),
            description: "Snapshot diff: registry entry survived uninstall".into(),
        });
    }

    // Filesystem: entries that survived
    for entry in before.fs_entries.intersection(&after.fs_entries) {
        // Match against any component of the path
        let any_component = entry.split(['/', '\\']).any(|c| matches_app(c));
        if !any_component {
            continue;
        }
        if !seen.insert(entry.clone()) {
            continue;
        }
        let is_dir = std::path::Path::new(entry).is_dir();
        results.push(LeftoverItem {
            kind: if is_dir { "folder" } else { "file" }.into(),
            path: entry.clone(),
            reg_root: String::new(),
            reg_subkey: String::new(),
            description: "Snapshot diff: filesystem entry survived uninstall".into(),
        });
    }

    results
}

// ─── Helpers ──────────────────────────────────────────────────────────────────

fn normalize(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect()
}

/// Splits "HKLM\SOFTWARE\Foo" into ("HKLM", "SOFTWARE\\Foo").
fn split_reg_path(entry: &str) -> (&str, &str) {
    if let Some(pos) = entry.find('\\') {
        (&entry[..pos], &entry[pos + 1..])
    } else {
        (entry, "")
    }
}

// ─── Snapshot state (Tauri managed state) ────────────────────────────────────

#[derive(Default)]
pub struct SnapshotState(pub std::sync::Mutex<Option<SystemSnapshot>>);

// ─── Serializable diff result ─────────────────────────────────────────────────

#[derive(Serialize, Deserialize)]
pub struct SnapshotStatus {
    pub taken: bool,
    pub reg_count: usize,
    pub fs_count: usize,
}
