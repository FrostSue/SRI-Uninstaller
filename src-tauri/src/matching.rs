//! Decides which names belong to a removed program. Only whole normalized names count, and a
//! name that could also mean something else is dropped instead of guessed.

use crate::scanner::AppInfo;
use std::collections::HashSet;

const MIN_NAME_CHARS: usize = 4;

const GENERIC: &[&str] = &[
    "access",
    "adobe",
    "amazon",
    "android",
    "app",
    "appdata",
    "apple",
    "application",
    "applications",
    "apps",
    "asus",
    "backup",
    "bin",
    "cache",
    "classes",
    "client",
    "clients",
    "common",
    "commonfiles",
    "config",
    "crashdumps",
    "data",
    "default",
    "dell",
    "desktop",
    "documents",
    "downloads",
    "driver",
    "drivers",
    "explorer",
    "files",
    "framework",
    "games",
    "google",
    "help",
    "history",
    "install",
    "installer",
    "intel",
    "java",
    "javasoft",
    "khronos",
    "launcher",
    "lenovo",
    "local",
    "locallow",
    "logs",
    "manager",
    "microsoft",
    "microsoftcorporation",
    "mozilla",
    "mozillaplugins",
    "music",
    "network",
    "nvidia",
    "nvidiacorporation",
    "odbc",
    "office",
    "oracle",
    "packagecache",
    "packages",
    "pictures",
    "player",
    "plugins",
    "policies",
    "program",
    "programdata",
    "programfiles",
    "programs",
    "publishers",
    "python",
    "registeredapplications",
    "roaming",
    "runtime",
    "samsung",
    "security",
    "server",
    "service",
    "services",
    "settings",
    "setup",
    "software",
    "sony",
    "support",
    "system",
    "system32",
    "temp",
    "test",
    "tools",
    "uninstall",
    "uninstaller",
    "update",
    "updater",
    "updates",
    "user",
    "users",
    "utilities",
    "videos",
    "windows",
    "windowsnt",
    "wow6432node",
];

const COMPANY_WORDS: &[&str] = &[
    "ab",
    "ag",
    "as",
    "bv",
    "co",
    "company",
    "corp",
    "corporation",
    "foundation",
    "gmbh",
    "inc",
    "incorporated",
    "kg",
    "limited",
    "llc",
    "ltd",
    "nv",
    "oy",
    "plc",
    "pte",
    "pty",
    "sa",
    "sas",
    "sro",
    "srl",
    "team",
];

/// Trailing words that tell editions of one program apart, as in "Cursor (User)".
const EDITION_WORDS: &[&str] = &[
    "all", "edition", "machine", "per", "peruser", "system", "user", "users", "version", "wide",
];

const ARCHITECTURES: &[&str] = &[
    "x64", "x86", "x8664", "amd64", "arm64", "win32", "win64", "64bit", "32bit",
];

/// Lowercase letters and digits. '+' and '#' are kept: "Notepad++" is not "Notepad".
pub fn normalize(text: &str) -> String {
    text.chars()
        .flat_map(char::to_lowercase)
        .filter(|c| c.is_alphanumeric() || matches!(c, '+' | '#'))
        .collect()
}

pub fn is_generic(normalized: &str) -> bool {
    GENERIC.contains(&normalized)
}

fn words(text: &str) -> Vec<&str> {
    text.split(|c: char| c.is_whitespace() || matches!(c, '(' | ')' | '[' | ']' | ',' | '_'))
        .filter(|word| !word.is_empty())
        .collect()
}

fn is_architecture(word: &str) -> bool {
    ARCHITECTURES.contains(&normalize(word).as_str())
}

fn is_dotted_version(word: &str) -> bool {
    let digits = word.strip_prefix(['v', 'V']).unwrap_or(word);
    digits.contains('.')
        && digits.starts_with(|c: char| c.is_ascii_digit())
        && digits
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+'))
}

fn starts_like_version(word: &str) -> bool {
    word.strip_prefix(['v', 'V'])
        .unwrap_or(word)
        .starts_with(|c: char| c.is_ascii_digit())
}

/// A language tag such as "en-US", or a bare "de" as in "Mozilla Firefox (x64 de)".
fn is_locale(word: &str) -> bool {
    let is_language = |text: &str| text.chars().all(|c| c.is_ascii_lowercase());
    match word.split_once('-') {
        Some((language, region)) => {
            matches!(language.len(), 2 | 3)
                && is_language(language)
                && region.len() == 2
                && region.chars().all(|c| c.is_ascii_alphanumeric())
        }
        None => word.len() == 2 && is_language(word),
    }
}

/// The name as shown, and the name without a trailing version, architecture and language.
fn own_names(app: &AppInfo) -> HashSet<String> {
    let mut words = words(&app.name);
    let mut dropped_version = false;
    let is_version_word =
        |word: &str| is_dotted_version(word) || app.version.as_deref() == Some(word);
    // Elsewhere a short word may be part of the name.
    if let [_, .., before, last] = words[..]
        && is_locale(last)
        && (is_architecture(before) || is_version_word(before))
    {
        words.pop();
    }
    while words.len() > 1 {
        let last = words[words.len() - 1];
        let is_version = is_version_word(last);
        let is_label =
            dropped_version && matches!(normalize(last).as_str(), "version" | "ver" | "v" | "");
        if !(is_version || is_architecture(last) || is_label) {
            break;
        }
        dropped_version |= is_version;
        words.pop();
    }
    HashSet::from([normalize(&app.name), normalize(&words.concat())])
}

/// The name without its leading publisher words ("Google Chrome" by "Google LLC" -> "Chrome").
fn without_publisher(app: &AppInfo) -> Option<&str> {
    let publishers = publisher_names(app.publisher.as_deref()?);
    separators(&app.name)
        .filter(|&end| publishers.contains(&normalize(&app.name[..end])))
        .last()
        .map(|end| &app.name[end..])
}

/// Every name another installed program may be known by. Wider than `own_names` on purpose:
/// "Python 3.11.2 Core Interpreter" also claims "Python", and "Cursor (User)" claims "Cursor".
pub fn claimed_names(app: &AppInfo) -> HashSet<String> {
    let mut names = own_names(app);
    let mut depth = 0;
    let unbracketed: String = app
        .name
        .chars()
        .filter(|c| {
            let inside = depth > 0;
            match c {
                '(' | '[' => depth += 1,
                ')' | ']' if inside => depth -= 1,
                _ => return !inside,
            }
            false
        })
        .collect();
    let short = without_publisher(app);
    for name in [Some(app.name.as_str()), Some(&unbracketed), short] {
        let words = words(name.unwrap_or_default());
        let base = words
            .iter()
            .skip(1)
            .position(|word| starts_like_version(word) || is_architecture(word))
            .map_or(words.len(), |index| index + 1);
        let mut words = &words[..base];
        names.insert(normalize(&words.concat()));
        while let [rest @ .., last] = words
            && !rest.is_empty()
            && last
                .split('-')
                .all(|part| part.is_empty() || EDITION_WORDS.contains(&normalize(part).as_str()))
        {
            words = rest;
        }
        names.insert(normalize(&words.concat()));
    }
    if let Some(short) = short.map(normalize).filter(|short| is_generic(short)) {
        names.remove(&short);
    }
    names.remove("");
    names
}

/// Positions in `text` where a word may end.
fn separators(text: &str) -> impl Iterator<Item = usize> {
    text.char_indices()
        .filter(|(_, c)| !c.is_alphanumeric() && !matches!(c, '+' | '#'))
        .map(|(index, _)| index)
}

/// The normalized text of every run of leading words: "Foo Bar 2" -> foo, foobar, foobar2.
fn leading_names(text: &str) -> HashSet<String> {
    separators(text)
        .chain([text.len()])
        .map(|end| normalize(&text[..end]))
        .collect()
}

/// The publisher as written, and without its company form ("Discord Inc." -> "discord").
pub fn publisher_names(publisher: &str) -> HashSet<String> {
    let mut words: Vec<&str> = words(publisher);
    while words.len() > 1 && COMPANY_WORDS.contains(&normalize(words[words.len() - 1]).as_str()) {
        words.pop();
    }
    let mut names = HashSet::from([normalize(publisher), normalize(&words.concat())]);
    names.remove("");
    names
}

/// The names that may be used to find leftovers of `app` while `installed` is still present.
/// A name that could also be the program's own publisher is dropped: "Logitech" by
/// "Logitech Inc." must not lead to the folder that holds every Logitech product.
pub fn usable_names(app: &AppInfo, installed: &[AppInfo]) -> HashSet<String> {
    let publisher = leading_names(app.publisher.as_deref().unwrap_or_default());
    let mut names = install_names(app, installed);
    names.retain(|name| !publisher.contains(name));
    names
}

/// The names the registered install folder may have. Here the program's own publisher is fine,
/// because the registry itself says that the folder belongs to this program.
pub fn install_names(app: &AppInfo, installed: &[AppInfo]) -> HashSet<String> {
    let mut taken: HashSet<String> = HashSet::new();
    for other in installed {
        taken.extend(claimed_names(other));
        // "Python Launcher" keeps its data below "Python", so the shorter name is not free.
        taken.extend(leading_names(&other.name));
        taken.extend(
            without_publisher(other)
                .map(leading_names)
                .unwrap_or_default(),
        );
        if let Some(publisher) = &other.publisher {
            taken.extend(leading_names(publisher));
        }
    }
    let mut names = own_names(app);
    names.retain(|name| {
        name.chars().count() >= MIN_NAME_CHARS && !is_generic(name) && !taken.contains(name)
    });
    names
}

#[cfg(test)]
pub mod testing {
    use crate::scanner::{AppCategory, AppInfo, AppSource};

    pub fn app(name: &str, publisher: &str) -> AppInfo {
        AppInfo {
            id: name.into(),
            name: name.into(),
            version: None,
            publisher: Some(publisher.into()).filter(|p: &String| !p.is_empty()),
            install_location: None,
            install_date: None,
            uninstall_string: None,
            quiet_uninstall_string: None,
            estimated_size_kb: None,
            source: AppSource::HklmX64,
            category: AppCategory::Regular,
            icon_path: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::testing::app;
    use super::*;

    fn sorted(names: HashSet<String>) -> Vec<String> {
        let mut names: Vec<_> = names.into_iter().collect();
        names.sort();
        names
    }

    #[test]
    fn usable_names_without_other_programs() {
        let cases: &[(&str, &str, &[&str])] = &[
            (
                "Notepad++ (64-bit x64)",
                "Don Ho",
                &["notepad++", "notepad++64bitx64"],
            ),
            ("7-Zip 24.07 (x64)", "Igor Pavlov", &["7zip", "7zip2407x64"]),
            (
                "Foo Bar version 1.2.3",
                "Foo Ltd",
                &["foobar", "foobarversion123"],
            ),
            ("Photoshop 2024", "Adobe Inc.", &["photoshop2024"]),
            (
                "Mozilla Firefox (x64 en-US)",
                "Mozilla",
                &["mozillafirefox", "mozillafirefoxx64enus"],
            ),
            (
                "Mozilla Firefox 115.2 (x64 tr)",
                "Mozilla",
                &["mozillafirefox", "mozillafirefox1152x64tr"],
            ),
            ("Foobar en-US", "", &["foobarenus"]),
            ("Foobar x64 HD", "", &["foobarx64hd"]),
            // Too short
            ("Git", "The Git Development Community", &[]),
            ("Git 2.44.0", "The Git Development Community", &["git2440"]),
            ("VLC", "VideoLAN", &[]),
            // Generic
            ("Microsoft", "Microsoft Corporation", &[]),
            ("Microsoft Corporation", "Microsoft", &[]),
            ("Update", "Somebody", &[]),
            ("Google", "Google LLC", &[]),
            ("Common", "Somebody", &[]),
            ("WINDOWS", "Somebody", &[]),
            // Equal to its own publisher
            ("Logitech", "Logitech", &[]),
            ("Logitech", "Logitech Inc.", &[]),
            ("Logitech", "Logitech Europe S.A.", &[]),
            ("Discord", "Discord Inc.", &[]),
            // Nothing left after normalizing
            ("", "", &[]),
            ("..", "", &[]),
            ("....", "", &[]),
            ("!!!!!", "", &[]),
            ("\u{2122}\u{00ae} - .", "", &[]),
        ];
        for (name, publisher, expected) in cases {
            let names = sorted(usable_names(&app(name, publisher), &[]));
            assert_eq!(names, *expected, "{name:?}");
        }
    }

    #[test]
    fn names_shared_with_installed_programs_are_dropped() {
        let cases: &[(&str, (&str, &str), &[&str])] = &[
            // Same product, other edition
            ("Foobar (x64)", ("Foobar (x86)", ""), &["foobarx64"]),
            ("Foobar", ("foobar", ""), &[]),
            ("Foobar", ("Foobar 2.1", ""), &[]),
            ("Foobar 1.0", ("Foobar 2023", ""), &["foobar10"]),
            (
                "Python 3.12.1 (64-bit)",
                (
                    "Python 3.11.2 Core Interpreter (64-bit)",
                    "Python Software Foundation",
                ),
                &["python312164bit"],
            ),
            (
                "Python 3.12.1 (64-bit)",
                ("Anaconda3 2023.09-0 (Python 3.11.5 64-bit)", "Anaconda"),
                &["python312164bit"],
            ),
            // Name of another program's publisher
            ("Discord", ("Discord PTB", "Discord Inc."), &[]),
            ("Valve", ("Steam", "Valve Corporation"), &[]),
            // Unrelated names sharing a prefix or a part
            ("Logitech G HUB", ("Git", ""), &["logitechghub"]),
            ("Foobar", ("Foobarista", "Acme"), &["foobar"]),
            // Another edition or a companion of the same product
            ("Cursor", ("Cursor (User)", "Anysphere"), &[]),
            ("Cursor", ("Cursor - per-user", "Anysphere"), &[]),
            ("Foobar", ("Foobar Studio", "Acme"), &[]),
            ("Foobar Studio", ("Foobar", "Acme"), &["foobarstudio"]),
            ("Firefox", ("Mozilla Firefox ESR", "Mozilla"), &[]),
        ];
        for (name, (other, publisher), expected) in cases {
            let names = sorted(usable_names(&app(name, ""), &[app(other, publisher)]));
            assert_eq!(names, *expected, "{name:?} next to {other:?}");
        }
    }

    #[test]
    fn claimed_names_cover_editions_and_short_names() {
        for (name, publisher, claimed) in [
            ("Cursor (User)", "Anysphere", "cursor"),
            ("Cursor [all users] 1.2", "Anysphere", "cursor"),
            ("Cursor per-user", "Anysphere", "cursor"),
            ("Cursor System 1.2.3", "Anysphere", "cursor"),
            ("Google Chrome", "Google LLC", "chrome"),
        ] {
            let names = claimed_names(&app(name, publisher));
            assert!(names.contains(claimed), "{name:?}: {names:?}");
        }
        assert!(!claimed_names(&app("Google Update", "Google LLC")).contains("update"));
        assert!(claimed_names(&app("...", "")).is_empty());
    }

    #[test]
    fn a_bare_display_version_is_recognized() {
        let mut info = app("Foobar 24", "");
        info.version = Some("24".into());
        assert_eq!(sorted(usable_names(&info, &[])), ["foobar", "foobar24"]);
    }

    #[test]
    fn publisher_names_drop_the_company_form() {
        for (publisher, expected) in [
            (
                "Microsoft Corporation",
                vec!["microsoft", "microsoftcorporation"],
            ),
            ("Acme Co., Ltd.", vec!["acme", "acmecoltd"]),
            ("Valve", vec!["valve"]),
            ("...", vec![]),
        ] {
            assert_eq!(sorted(publisher_names(publisher)), expected);
        }
    }

    #[test]
    fn similar_names_normalize_differently() {
        for (a, b) in [("Notepad++", "Notepad"), ("C#", "C"), ("Git", "Logitech")] {
            assert_ne!(normalize(a), normalize(b));
        }
        assert_eq!(normalize("Foo-Bar 2"), normalize("foo bar2"));
    }
}
